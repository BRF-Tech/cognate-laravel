//! The run-time guards the report names (docs/generate.md, "Run-time guards"): the calls of
//! `round()` and `number_format()` that stop a request on a value PHP 8.3 and PHP 8.4 round
//! differently, when the app's PHP range admits both. A translated unit keeps its status and says
//! so in `details.run_time_guards`, and so does each route whose code reaches such a call: through
//! its handler, its middleware, the app's functions and the services, at any depth.
//!
//! [`read`] finds the calls while the app's PHP is at hand. [`found`] says which units reach them
//! once a target knows what it writes as a stub: nothing of a stub runs, so it has no guard.

use std::collections::{BTreeMap, BTreeSet};

use crate::body::walk::reached;
use crate::body::{Body, S};
use crate::facts::Facts;
use crate::ir::{App, MiddlewareRef, MiddlewareStub, RouteTarget};
use crate::php_ir::{
    Block, CONSTRUCTOR, ClassBody, ClassItem, CtorBody, Expr, ExprKind, MethodBody, RtFn, Stmt,
    member_key,
};
use crate::php_range::Rounding;
use crate::report::{Report, Status, Unit};

/// The key of the calls in a unit's `details`.
pub const DETAIL: &str = "run_time_guards";

/// One call that can stop a request.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Call {
    pub file: String,
    pub line: u32,
    /// `round` or `number_format`.
    pub name: String,
}

/// The calls of the code the analysis translated.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Guards {
    /// Why a call can stop the request; empty when none can.
    why: String,
    /// By unit id, and by `php_ir::member_key` for the services' members.
    calls: BTreeMap<String, BTreeSet<Call>>,
}

/// The calls in the PHP of what `app` translates; none when every PHP version the app admits
/// rounds alike.
pub fn read(facts: &Facts, app: &App, units: &[Unit]) -> Guards {
    let Some(Rounding::Both(why)) = &app.rounding else {
        return Guards::default();
    };
    let mut source = Source {
        facts,
        files: BTreeMap::new(),
    };
    let mut calls = BTreeMap::new();
    let translated = translated(app);
    for unit in units {
        let Some(cut) = translated.get(&unit.id) else {
            continue;
        };
        if let Some((file, regions)) = crate::dynamic::regions(facts, unit) {
            let mut found = source.calls(&file, &regions);
            // Nothing of the body from a guard prefix's end on runs. Its first line is the unit's.
            if let Some((end, first)) = cut.as_deref().and_then(line_of).zip(unit_line(unit)) {
                let body = regions.iter().find(|(a, _)| *a == first);
                found.retain(|(c, _)| {
                    !body.is_some_and(|(a, b)| (*a..=*b).contains(&c.line)) || c.line < end
                });
            }
            calls.insert(unit.id.clone(), found.into_iter().map(|(c, _)| c).collect());
        }
    }
    for item in app.services.iter().flat_map(|m| &m.items) {
        for (key, file, regions, trees) in members(facts, item) {
            let ints = int_variables(trees);
            let found = source
                .calls(&file, &regions)
                .into_iter()
                // PHP formats an int without rounding a float.
                .filter(|(c, arg)| {
                    c.name != "number_format" || !arg.as_ref().is_some_and(|a| ints.contains(a))
                })
                .map(|(c, _)| c)
                .collect();
            calls.insert(key, found);
        }
    }
    calls.retain(|_, c: &mut BTreeSet<Call>| !c.is_empty());
    Guards {
        why: why.clone(),
        calls,
    }
}

/// The calls of the app's PHP files, each file read once.
struct Source<'f> {
    facts: &'f Facts,
    files: BTreeMap<String, Vec<(Call, Option<String>)>>,
}

impl Source<'_> {
    /// Those inside `regions` of `file`, each with its first argument when that is a variable.
    fn calls(&mut self, file: &str, regions: &[(u32, u32)]) -> Vec<(Call, Option<String>)> {
        self.files
            .entry(file.to_owned())
            .or_insert_with(|| {
                crate::dynamic::rounds_in(self.facts, file)
                    .into_iter()
                    .map(|r| {
                        let call = Call {
                            file: file.to_owned(),
                            line: r.line,
                            name: r.name,
                        };
                        (call, r.variable)
                    })
                    .collect()
            })
            .iter()
            .filter(|(c, _)| regions.iter().any(|(a, b)| (*a..=*b).contains(&c.line)))
            .cloned()
            .collect()
    }
}

/// The units the analysis translated, the services' classes apart, each with where its guard
/// prefix ends.
fn translated(app: &App) -> BTreeMap<String, Option<String>> {
    let mut out = BTreeMap::new();
    for h in app.handlers.iter().flat_map(|m| &m.handlers) {
        if let Body::Translated(t) = &h.body {
            let cut = t.cut.as_ref().map(|c| c.location.clone());
            out.insert(format!("handler:{}", h.php), cut);
        }
    }
    for f in app.app_fns.iter().filter(|f| f.body.is_ok()) {
        let cut = f.cut.as_ref().map(|c| c.location.clone());
        out.insert(format!("function:{}", f.key), cut);
    }
    let whole = app
        .middleware
        .iter()
        .filter(|m| m.body.is_some())
        .map(middleware_unit)
        .chain(
            app.jobs
                .iter()
                .filter(|j| j.body.is_some())
                .map(|j| format!("job:{}", j.php_class)),
        )
        .chain(
            app.commands
                .iter()
                .filter(|c| c.body.is_some())
                .map(|c| format!("command:{}", c.name)),
        )
        .chain(
            app.policies
                .iter()
                .filter(|p| p.methods.iter().any(|m| m.body.is_some()))
                .map(|p| format!("policy:{}", p.php_class)),
        );
    out.extend(whole.map(|id| (id, None)));
    out
}

fn middleware_unit(m: &MiddlewareStub) -> String {
    format!("middleware:{}", m.php_class)
}

fn line_of(location: &str) -> Option<u32> {
    location.rsplit_once(':')?.1.parse().ok()
}

fn unit_line(unit: &Unit) -> Option<u32> {
    line_of(unit.source.as_deref()?)
}

type Member<'a> = (String, String, Vec<(u32, u32)>, &'a Block);

/// The translated members of a class: the key, the file, the lines and the tree of each.
fn members<'a>(facts: &Facts, item: &'a ClassItem) -> Vec<Member<'a>> {
    let mut out = Vec::new();
    let methods = match &item.body {
        ClassBody::Struct(s) => {
            if let CtorBody::Translated { block, .. } = &s.ctor.body
                && let Some((file, lines)) = constructor(facts, &item.class.fqn)
            {
                let key = member_key(&item.class.fqn, CONSTRUCTOR);
                out.push((key, file, vec![lines], block));
            }
            &s.methods[..]
        }
        ClassBody::Enum(e) => &e.methods[..],
        ClassBody::Trait(_) => &[],
    };
    for m in methods {
        if let MethodBody::Translated { block, .. } = &m.body
            && let Some(parsed) = facts.parse(&m.file)
            && let Some(f) = parsed
                .classes
                .iter()
                .flat_map(|c| &c.methods)
                .find(|f| f.line == m.line && f.name.eq_ignore_ascii_case(&m.member.php))
        {
            let key = member_key(&item.class.fqn, &m.member.php);
            out.push((key, m.file.clone(), vec![(f.line, f.end_line)], block));
        }
    }
    out
}

/// Where the constructor `new fqn` runs is: the class's own or the nearest inherited one.
fn constructor(facts: &Facts, fqn: &str) -> Option<(String, (u32, u32))> {
    std::iter::once(fqn.to_owned())
        .chain(facts.ancestors(fqn))
        .find_map(|c| {
            let (file, parsed) = facts.class(&c)?;
            let f = parsed.class(&c)?.method(CONSTRUCTOR)?;
            Some((file, (f.line, f.end_line)))
        })
}

/// The variables every `number_format()` of which formats an int, by the translator's types.
fn int_variables(block: &Block) -> BTreeSet<String> {
    type Seen = std::cell::RefCell<BTreeMap<String, bool>>;
    fn expr(seen: &Seen, e: &mut Expr) {
        if let ExprKind::Rt { f, args } = &e.kind
            && matches!(
                f,
                RtFn::NumberFormat | RtFn::NumberFormatLong | RtFn::NumberFormatValue
            )
            && let Some(Some(first)) = args.first()
        {
            let int = *f == RtFn::NumberFormatLong;
            let mut note = |name: &str| {
                *seen.borrow_mut().entry(name.to_owned()).or_insert(true) &= int;
            };
            match &first.kind {
                ExprKind::Var(name) => note(name),
                // A conversion around a variable: which one isn't an int's.
                _ if !int => converted(&mut first.clone(), &mut note),
                _ => {}
            }
        }
        e.for_each_child_mut(&mut |s| stmt(seen, s), &mut |x| expr(seen, x));
    }
    fn stmt(seen: &Seen, s: &mut Stmt) {
        s.for_each_child_mut(&mut |s| stmt(seen, s), &mut |x| expr(seen, x));
    }
    // Only through what holds one expression: `$a * $b` formats neither variable.
    fn converted(e: &mut Expr, note: &mut dyn FnMut(&str)) {
        if let ExprKind::Var(name) = &e.kind {
            note(name);
        }
        let mut inner = Vec::new();
        e.for_each_child_mut(&mut |_| {}, &mut |x| inner.push(x.clone()));
        if let [one] = &mut inner[..] {
            converted(one, note);
        }
    }
    let seen = Seen::default();
    for s in &block.stmts {
        stmt(&seen, &mut s.clone());
    }
    seen.into_inner()
        .into_iter()
        .filter_map(|(name, int)| int.then_some(name))
        .collect()
}

/// The guards of each unit that has any, a route's with what it reaches, for a target that writes
/// `stubbed` (services' members, by `php_ir::member_key`) and the units `stub` names as stubs.
pub fn found(
    app: &App,
    stubbed: &BTreeSet<String>,
    stub: &dyn Fn(&str) -> bool,
) -> BTreeMap<String, Vec<String>> {
    let guards = &app.guards;
    let mut of: BTreeMap<String, BTreeSet<&Call>> = BTreeMap::new();
    if guards.calls.is_empty() {
        return BTreeMap::new();
    }
    for (id, calls) in &guards.calls {
        if !stub(id) {
            of.entry(id.clone()).or_default().extend(calls);
        }
    }
    // A services class's unit has its members'.
    for item in app.services.iter().flat_map(|m| &m.items) {
        for (member, _) in item.callees() {
            let Some(calls) = of.remove(&member) else {
                continue;
            };
            let unit = format!("service:{}", item.class.fqn);
            if !stubbed.contains(&member) && !stub(&unit) {
                of.entry(unit).or_default().extend(calls);
            }
        }
    }
    // What a body reaches: its own calls, and those of the functions and members it runs.
    let reach = |id: &str, body: &[S]| -> BTreeSet<&Call> {
        let ran = reached(app, body, &|member| stubbed.contains(member));
        let functions = app
            .app_fns
            .iter()
            .filter(|f| ran.functions.contains(&f.rust))
            .map(|f| format!("function:{}", f.key));
        let members = ran.members.into_iter().filter(|m| !stubbed.contains(m));
        std::iter::once(id.to_owned())
            .chain(functions)
            .chain(members)
            .filter(|id| !stub(id))
            .filter_map(|id| guards.calls.get(&id))
            .flatten()
            .collect()
    };
    let mut routes: BTreeMap<String, BTreeSet<&Call>> = BTreeMap::new();
    for h in app.handlers.iter().flat_map(|m| &m.handlers) {
        let id = format!("handler:{}", h.php);
        if let Body::Translated(t) = &h.body
            && !stub(&id)
        {
            let calls = reach(&id, &t.stmts);
            for r in &h.routes {
                routes
                    .entry(format!("route:{r}"))
                    .or_default()
                    .extend(&calls);
            }
        }
    }
    let mut closed: BTreeSet<String> = BTreeSet::new();
    let registered = app.routes.web.iter().chain(&app.routes.api);
    for r in registered.chain(&app.routes.plain) {
        let units: Vec<String> = match &r.target {
            RouteTarget::Handler { .. } => {
                vec![format!("route:{} {}", r.methods.join("|"), r.php_uri)]
            }
            RouteTarget::Dispatch { function } => app
                .dispatchers
                .iter()
                .filter(|d| &d.function == function)
                .flat_map(|d| &d.candidates)
                .map(|c| format!("route:{}", c.php_route))
                .collect(),
        };
        for path in r.middleware.iter().filter_map(|m| match m {
            MiddlewareRef::Stub(path) => Some(path),
            _ => None,
        }) {
            let module = path.split("::").next().unwrap_or(path);
            let Some(m) = app.middleware.iter().find(|m| m.module == module) else {
                continue;
            };
            let id = middleware_unit(m);
            match &m.body {
                Some(body) if !stub(&id) => {
                    let calls = reach(&id, body);
                    for u in &units {
                        routes.entry(u.clone()).or_default().extend(&calls);
                    }
                }
                // It answers 501 before the handler runs.
                _ => closed.extend(units.iter().cloned()),
            }
        }
    }
    routes.retain(|id, _| !closed.contains(id) && !stub(id));
    of.into_iter()
        .chain(routes)
        .filter(|(_, calls)| !calls.is_empty())
        .map(|(id, calls)| {
            let texts = calls
                .into_iter()
                .map(|c| format!("{}() at {}:{}: {}", c.name, c.file, c.line, guards.why));
            (id, texts.collect())
        })
        .collect()
}

/// Writes what [`found`] gives into the report. No unit's status or count changes.
pub fn note(report: &mut Report, found: &BTreeMap<String, Vec<String>>) {
    for unit in &mut report.units {
        if matches!(unit.status, Status::Generated | Status::Partial)
            && let Some(guards) = found.get(&unit.id)
        {
            unit.details
                .insert(DETAIL.to_owned(), serde_json::json!(guards));
        }
    }
}
