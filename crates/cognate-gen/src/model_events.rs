//! Which listeners PHP runs around a model's reads and writes.
//!
//! Laravel fires `eloquent.<event>: <class>` on its event dispatcher around every hydration and
//! write of a model, and a listener can be registered from anywhere: a provider
//! (`X::creating(fn ..)`, `Event::listen('eloquent.*', ..)`), the model's boot, an attribute, a
//! package. A translated read or write without one of them differs from PHP and shows no error,
//! so a model's reads and writes are generated only when its listeners are known and all of them
//! are translated. Two sources say so:
//!
//! 1. php-facts has them from the booted app's dispatcher: model:show lists each model's
//!    (`observers`, and its `$dispatchesEvents` as `events`), `laravel.events` the wildcard
//!    patterns. That covers every registration made while the app boots, packages' ones too.
//!    Facts without one of the two say nothing about it, so the model stays in PHP until they
//!    are collected again.
//! 2. What the app registers later, or only under a condition, isn't in the dispatcher then. The
//!    app's own source is read for registrations that don't run on every boot ([`Site`]). One
//!    whose model or event can't be told counts for every model.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::facts::Facts;
use crate::names;
use crate::php::{self, BinOp, Class, Expr, FunctionLike, Stmt};

/// What the dispatcher of the booted PHP app holds for one model (model:show's
/// `ModelInspector`).
#[derive(Debug, Clone, Default)]
pub struct ModelEvents {
    /// Event (`creating`) -> its listeners in the order the dispatcher calls them, wildcard ones
    /// left out: `App\Observers\PostObserver@creating`, or `Closure` for anything else.
    pub listeners: BTreeMap<String, Vec<String>>,
    /// The model's `$dispatchesEvents`: event -> the class PHP dispatches for it.
    pub dispatches: BTreeMap<String, String>,
}

/// The model events Laravel lets a model register a closure for
/// (`HasEvents::getObservableEvents`, plus the ones `SoftDeletes` adds).
pub const MODEL_EVENTS: &[&str] = &[
    "retrieved",
    "creating",
    "created",
    "updating",
    "updated",
    "saving",
    "saved",
    "deleting",
    "deleted",
    "trashed",
    "forceDeleting",
    "forceDeleted",
    "restoring",
    "restored",
    "replicating",
];

/// The events a model's reads fire: `retrieved` for each row made a model, and the ones around
/// the model's first use.
pub(crate) const READ_EVENTS: &[&str] = &["retrieved", "booting", "booted"];

const EVENT_FACADE: &str = "Illuminate\\Support\\Facades\\Event";

/// What a registration in the app's source is for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    /// `X::creating(..)`, `X::observe(..)`: the class it names and the event (`None`: any).
    /// `family`: made in `X`'s own code on `static`/`self`, so also for what extends or uses it.
    Model {
        class: String,
        family: bool,
        event: Option<String>,
    },
    /// An event name given to the dispatcher, `*` for each part the code computes.
    Pattern(String),
}

/// A registration in the app's source that doesn't run on every boot, so that php-facts' booted
/// app may not have shown it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    target: Target,
    /// The call, for the reason: `X::creating()`.
    what: String,
    /// `file:line`.
    at: String,
}

impl Site {
    fn reaches(&self, class: &str, lineage: &BTreeSet<String>, event: &str) -> bool {
        match &self.target {
            Target::Model {
                class: named,
                family,
                event: on,
            } => {
                (named.eq_ignore_ascii_case(class)
                    || (*family && lineage.iter().any(|l| l.eq_ignore_ascii_case(named))))
                    && on.as_deref().is_none_or(|e| e.eq_ignore_ascii_case(event))
            }
            Target::Pattern(p) => str_is(p, &format!("eloquent.{event}: {class}")),
        }
    }
}

/// `Str::is`: whether `pattern` matches the whole of `value`, `*` standing for any text.
fn str_is(pattern: &str, value: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    let [first, middle @ .., last] = parts.as_slice() else {
        return pattern == value;
    };
    let Some(mut rest) = value.strip_prefix(first) else {
        return false;
    };
    for part in middle {
        let Some(at) = rest.find(part) else {
            return false;
        };
        rest = &rest[at + part.len()..];
    }
    rest.ends_with(last)
}

/// Why PHP keeps the model `class`: something runs whenever it reads a row of the model, which
/// the generator doesn't translate, or its listeners aren't known. `None`: nothing does.
pub fn kept(facts: &Facts, class: &str) -> Option<String> {
    unproven(facts, class, READ_EVENTS, &[])
}

/// Why the listeners PHP runs for `events` on the model `class` aren't exactly the methods of the
/// `translated` observers, called in that order: a listener the generator doesn't translate, or a
/// registration it can't rule out. `None`: they are.
pub fn unproven(
    facts: &Facts,
    class: &str,
    events: &[&str],
    translated: &[String],
) -> Option<String> {
    let class = class.trim_start_matches('\\');
    let base = names::basename(class);
    let Some(held) = facts.model_events.get(class) else {
        return Some(format!(
            "php-facts doesn't record which listeners PHP runs on `{base}`'s events (model:show's `observers` and `events`): collect the facts again"
        ));
    };
    let Some(dispatcher) = &facts.events else {
        return Some(format!(
            "php-facts doesn't record the app's wildcard event listeners (`laravel.events`), which PHP may run on `{base}`'s events: collect the facts again"
        ));
    };
    for event in events {
        if let Some(to) = held.dispatches.get(*event) {
            return Some(format!(
                "`{base}`'s `$dispatchesEvents` sends `{}` on `{event}`; not translated yet",
                names::basename(to)
            ));
        }
        let name = format!("eloquent.{event}: {class}");
        if let Some(w) = dispatcher.wildcards.iter().find(|w| str_is(w, &name)) {
            return Some(format!(
                "PHP runs the wildcard listeners of `{w}` on `{base}`'s `{event}` event, which aren't translated"
            ));
        }
        let mut expected = translated.iter().filter(|o| has_method(facts, o, event));
        for listener in held.listeners.get(*event).into_iter().flatten() {
            let ours = listener.split_once('@').is_some_and(|(c, method)| {
                method.eq_ignore_ascii_case(event)
                    && expected
                        .next()
                        .is_some_and(|o| o.eq_ignore_ascii_case(c.trim_start_matches('\\')))
            });
            if !ours {
                return Some(format!(
                    "PHP runs {} on `{base}`'s `{event}` event, which isn't translated",
                    match listener.split_once('@') {
                        Some((c, method)) => format!("`{c}::{method}()`"),
                        None if listener == "Closure" => "a closure".to_owned(),
                        None => format!("`{listener}`"),
                    }
                ));
            }
        }
        if let Some(o) = expected.next() {
            return Some(format!(
                "`{}` observes `{base}` in the source, but the booted app didn't have its `{event}()` registered",
                names::basename(o)
            ));
        }
    }
    let runs = |o: &&String| events.iter().any(|e| has_method(facts, o, e));
    for o in translated.iter().filter(runs) {
        if let Some(why) = deferred(facts, o) {
            return Some(format!(
                "`{}` {why}, so PHP doesn't run it where the event fires; not translated yet",
                names::basename(o)
            ));
        }
    }
    let lineage = lineage(facts, class);
    let site = facts
        .model_event_sites()
        .iter()
        .find(|s| events.iter().any(|e| s.reaches(class, &lineage, e)))?;
    Some(format!(
        "{} ({}) may register a listener for `{base}`'s events after the app has booted, or only sometimes",
        site.what, site.at
    ))
}

/// Why the dispatcher holds back an observer's calls (`Dispatcher::createClassCallable`): the
/// queue runs them, or the end of the transaction.
fn deferred(facts: &Facts, observer: &str) -> Option<String> {
    for name in lineage(facts, observer) {
        let Some((_, file)) = facts.class(&name) else {
            continue;
        };
        let Some(c) = file.class(&name) else {
            continue;
        };
        if let Some(i) = c
            .implements
            .iter()
            .map(|i| names::basename(i))
            .find(|i| i.starts_with("ShouldQueue") || *i == "ShouldHandleEventsAfterCommit")
        {
            return Some(format!("implements `{i}`"));
        }
        if c.property("afterCommit").is_some() {
            return Some("sets `$afterCommit`".to_owned());
        }
    }
    None
}

/// Whether the class itself declares the method, which is what the generator translates; one it
/// inherits shows as a listener that isn't expected.
fn has_method(facts: &Facts, class: &str, method: &str) -> bool {
    facts
        .class(class)
        .and_then(|(_, p)| p.class(class).map(|c| c.method(method).is_some()))
        .unwrap_or(false)
}

/// The class, its app ancestors and every app trait of those, transitively.
fn lineage(facts: &Facts, class: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut queue = vec![class.to_owned()];
    while let Some(name) = queue.pop() {
        let name = name.trim_start_matches('\\').to_owned();
        if !out.insert(name.clone()) {
            continue;
        }
        if let Some((_, file)) = facts.class(&name)
            && let Some(c) = file.class(&name)
        {
            queue.extend(c.extends.iter().chain(&c.traits).cloned());
        }
    }
    out
}

/// The registrations of model event listeners in the app's own code that may run after the app
/// has booted, or not on every boot. `Facts::model_event_sites` keeps them.
pub fn sites(facts: &Facts) -> Vec<Site> {
    let models: BTreeSet<String> = facts
        .model_events
        .keys()
        .flat_map(|class| lineage(facts, class))
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let mut out: Vec<Site> = Vec::new();
    for rel in facts.app_php_files() {
        // Views register nothing, and seeders and factories run in a process of their own.
        if rel.starts_with("resources/") || rel.starts_with("database/") {
            continue;
        }
        let Some(file) = facts.parse(&rel) else {
            continue;
        };
        let mut scan = Scan {
            facts,
            rel: &rel,
            on_boot: HashSet::new(),
            quiet: HashSet::new(),
            read: HashSet::new(),
            calls: 0,
            opaque: file.parse_errors > 0,
            out: &mut out,
        };
        for c in &file.classes {
            scan.boot(c, models.contains(&c.fqn.to_ascii_lowercase()));
        }
        scan.body(&file.statements, None);
        for f in &file.functions {
            scan.body(&f.body, None);
        }
        for c in &file.classes {
            for m in &c.methods {
                scan.body(&m.body, Some(&c.fqn));
            }
            let defaults = c
                .properties
                .iter()
                .filter_map(|p| Some((p.default.as_ref()?, p.line)))
                .chain(c.constants.iter().map(|(_, v)| (v, c.line)));
            for (value, line) in defaults {
                // A loaded provider's `$listen` and `$observers` are registered on boot.
                if loaded_provider(facts, c) {
                    php::visit_expr(value, &mut |e| {
                        scan.quiet.insert(e);
                    });
                }
                scan.visit(value, line, Some(&c.fqn));
            }
        }
        scan.unread_code();
    }
    let mut unique: Vec<Site> = Vec::new();
    for s in out {
        if !unique.contains(&s) {
            unique.push(s);
        }
    }
    unique
}

/// Whether the booted app had loaded the provider `c`, so that its `register()` and `boot()` ran.
fn loaded_provider(facts: &Facts, c: &Class) -> bool {
    facts
        .providers
        .as_ref()
        .is_some_and(|p| p.iter().any(|p| p.eq_ignore_ascii_case(&c.fqn)))
}

struct Scan<'a> {
    facts: &'a Facts,
    rel: &'a str,
    /// Expressions that run on every boot, by address: php-facts' booted app ran them.
    on_boot: HashSet<*const Expr>,
    /// Expressions of an event name registered on every boot.
    quiet: HashSet<*const Expr>,
    /// Parts of an event name already read.
    read: HashSet<*const Expr>,
    /// How many of the registrations [`registrations_in`] finds in the text were parsed.
    calls: usize,
    /// The file has code the parser doesn't read.
    opaque: bool,
    out: &'a mut Vec<Site>,
}

impl Scan<'_> {
    /// Marks what runs whenever the app boots: a loaded provider's `register()` and `boot()`, and
    /// a model's `boot()`, `booting()`, `booted()` and `boot<Trait>()` (model:show makes an
    /// instance of every model). The methods they call on `$this` count; a call under a condition
    /// doesn't.
    fn boot(&mut self, c: &Class, of_a_model: bool) {
        let provider = loaded_provider(self.facts, c);
        let trait_boot = format!("boot{}", names::basename(&c.fqn));
        for m in &c.methods {
            let is = |name: &str| m.name.eq_ignore_ascii_case(name);
            let runs = (provider && (is("register") || is("boot")))
                || (of_a_model && (is("boot") || is("booting") || is("booted") || is(&trait_boot)));
            if runs {
                self.always(c, m, &mut Vec::new());
            }
        }
    }

    fn always(&mut self, c: &Class, m: &FunctionLike, stack: &mut Vec<String>) {
        let name = m.name.to_ascii_lowercase();
        if stack.contains(&name) {
            return;
        }
        stack.push(name);
        self.always_in(c, &m.body, stack);
        stack.pop();
    }

    /// Marks what every run of `body` runs. Returns whether a run may leave it early.
    fn always_in(&mut self, c: &Class, body: &[Stmt], stack: &mut Vec<String>) -> bool {
        for s in body {
            match s {
                Stmt::Expr(_, e) => self.always_expr(c, e, stack),
                Stmt::Echo(_, es) | Stmt::Unset(_, es) => {
                    for e in es {
                        self.always_expr(c, e, stack);
                    }
                }
                Stmt::Foreach { subject, body, .. } => {
                    self.always_expr(c, subject, stack);
                    if self.always_in(c, body, stack) {
                        return true;
                    }
                }
                Stmt::Return(_, e) => {
                    if let Some(e) = e {
                        self.always_expr(c, e, stack);
                    }
                    return true;
                }
                Stmt::If { branches, .. } => {
                    if let Some((cond, _)) = branches.first() {
                        self.always_expr(c, cond, stack);
                    }
                }
                Stmt::While { .. } | Stmt::Try { .. } => {}
                Stmt::Break(_) | Stmt::Continue(_) | Stmt::Unsupported(..) => return true,
            }
            if leaves(s) {
                return true;
            }
        }
        false
    }

    fn always_expr(&mut self, c: &Class, e: &Expr, stack: &mut Vec<String>) {
        self.on_boot.insert(e);
        match e {
            Expr::Closure(_) => return,
            Expr::Binary(BinOp::And | BinOp::Or | BinOp::Coalesce, l, _) => {
                return self.always_expr(c, l, stack);
            }
            Expr::Ternary { cond, .. } => return self.always_expr(c, cond, stack),
            Expr::Match { subject, .. } => return self.always_expr(c, subject, stack),
            Expr::MethodCall {
                object,
                nullsafe: true,
                ..
            } => return self.always_expr(c, object, stack),
            Expr::MethodCall { object, method, .. } if matches!(&**object, Expr::Var(v) if v == "this") => {
                if let Some(m) = c.method(method) {
                    self.always(c, m, stack);
                }
            }
            Expr::StaticCall { class, method, .. } if class.eq_ignore_ascii_case(&c.fqn) => {
                if let Some(m) = c.method(method) {
                    self.always(c, m, stack);
                }
            }
            _ => {}
        }
        php::for_each_child(e, &mut |x| self.always_expr(c, x, stack));
    }

    fn body(&mut self, body: &[Stmt], within: Option<&str>) {
        for s in body {
            self.stmt(s, within);
        }
    }

    /// Visits `s`, each expression with the line of the innermost statement it is in.
    fn stmt(&mut self, s: &Stmt, within: Option<&str>) {
        let line = s.line();
        match s {
            Stmt::If {
                branches,
                otherwise,
                ..
            } => {
                for (cond, b) in branches {
                    self.visit(cond, line, within);
                    self.body(b, within);
                }
                self.body(otherwise.as_deref().unwrap_or(&[]), within);
            }
            Stmt::Foreach { subject, body, .. } => {
                self.visit(subject, line, within);
                self.body(body, within);
            }
            Stmt::While { cond, body, .. } => {
                self.visit(cond, line, within);
                self.body(body, within);
            }
            Stmt::Try {
                body,
                catches,
                finally,
                ..
            } => {
                self.body(body, within);
                for c in catches {
                    self.body(&c.body, within);
                }
                self.body(finally.as_deref().unwrap_or(&[]), within);
            }
            Stmt::Unsupported(..) => self.opaque = true,
            Stmt::Expr(..)
            | Stmt::Return(..)
            | Stmt::Echo(..)
            | Stmt::Unset(..)
            | Stmt::Break(_)
            | Stmt::Continue(_) => {
                php::for_each_expr_in_stmt(s, &mut |e| self.visit(e, line, within));
            }
        }
    }

    fn visit(&mut self, e: &Expr, line: u32, within: Option<&str>) {
        self.expr(e, line, within);
        if let Expr::Closure(f) = e {
            return self.body(&f.body, within);
        }
        php::for_each_child(e, &mut |x| self.visit(x, line, within));
    }

    fn expr(&mut self, e: &Expr, line: u32, within: Option<&str>) {
        // (the class it is called on, the method, its arguments, the call as the reason names it)
        let (on, method, args, what) = match e {
            Expr::Unsupported(_) => {
                self.opaque = true;
                return;
            }
            Expr::Str(_) | Expr::Interp(_) | Expr::Binary(BinOp::Concat, ..) => {
                return self.name(e, line);
            }
            Expr::StaticCall {
                class,
                method,
                args,
            } => (
                Some(class.trim_start_matches('\\')),
                method.as_str(),
                args.as_slice(),
                format!("`{}::{method}()`", names::basename(class)),
            ),
            Expr::VarStaticCall { var, method, args } => (
                None,
                method.as_str(),
                args.as_slice(),
                format!("`${var}::{method}()`"),
            ),
            Expr::MethodCall { method, args, .. } => (
                None,
                method.as_str(),
                args.as_slice(),
                format!("`->{method}()`"),
            ),
            _ => return,
        };
        let instance = matches!(e, Expr::MethodCall { .. });
        let dispatcher = instance || on.is_some_and(|c| c == EVENT_FACADE || c == "Event");
        let event = MODEL_EVENTS
            .iter()
            .find(|x| !instance && x.eq_ignore_ascii_case(method))
            .map(|x| (*x).to_owned());
        let is = |m: &str| method.eq_ignore_ascii_case(m);
        if event.is_some() || is("observe") || is("listen") || is("registerModelEvent") {
            self.calls += 1;
        }
        let first = Expr::positional(args, 0);
        let on_model = |event: Option<String>| match on {
            Some(c) => {
                let parent = c.eq_ignore_ascii_case("parent");
                Target::Model {
                    class: if parent { within.unwrap_or(c) } else { c }.to_owned(),
                    family: parent || within.is_some_and(|w| w.eq_ignore_ascii_case(c)),
                    event,
                }
            }
            None => Target::Pattern(format!("eloquent.{}: *", event.as_deref().unwrap_or("*"))),
        };
        let any = || Target::Pattern("*".to_owned());
        // Named or spread arguments: which one is first isn't read.
        let unread = first.is_none() && !args.is_empty();
        let facade = dispatcher && !instance;
        let any_model = is("setEventDispatcher")
            || is("unsetEventDispatcher")
            || (facade && (is("swap") || method.to_ascii_lowercase().starts_with("fake")))
            || (dispatcher && unread && (is("listen") || is("subscribe")));
        let targets: Vec<Target> = if any_model {
            vec![any()]
        } else if dispatcher && is("listen") {
            listened(first).into_iter().map(Target::Pattern).collect()
        } else if dispatcher && is("subscribe") {
            // A subscriber of the app's own is read itself.
            let known = match first {
                Some(Expr::ClassName(c) | Expr::New { class: c, .. }) => {
                    self.facts.class(c.trim_start_matches('\\')).is_some()
                }
                None | Some(Expr::Str(_) | Expr::Int(_) | Expr::Closure(_)) => true,
                Some(_) => false,
            };
            if known { Vec::new() } else { vec![any()] }
        } else if is("observe") || (is("flushEventListeners") && !instance) {
            vec![on_model(None)]
        } else if is("registerModelEvent") {
            vec![on_model(match first {
                Some(Expr::Str(s)) => Some(s.clone()),
                _ => None,
            })]
        } else if event.is_some() && !args.is_empty() {
            vec![on_model(event)]
        } else {
            Vec::new()
        };
        if targets.is_empty() {
            return;
        }
        if self.on_boot.contains(&std::ptr::from_ref(e)) {
            if let Some(first) = first {
                php::visit_expr(first, &mut |x| {
                    self.quiet.insert(x);
                });
            }
            return;
        }
        for target in targets {
            self.out.push(Site {
                target,
                what: what.clone(),
                at: format!("{}:{line}", self.rel),
            });
        }
    }

    /// A model event's name in the code, wherever it stands (`$listen`'s keys, a subscriber's
    /// map): what registers it may be anywhere.
    fn name(&mut self, e: &Expr, line: u32) {
        if self.read.contains(&std::ptr::from_ref(e)) {
            return;
        }
        let name = rendered(e);
        if !name.starts_with("eloquent.") {
            return;
        }
        // Its own literal parts aren't names of their own.
        php::visit_expr(e, &mut |x| {
            if matches!(x, Expr::Str(s) if s.starts_with("eloquent.")) {
                self.calls += 1;
            }
            self.read.insert(x);
        });
        if self.quiet.contains(&std::ptr::from_ref(e)) {
            return;
        }
        let pattern = if name.contains('%') {
            "eloquent.*".to_owned()
        } else if name.ends_with(": ") || !name.contains(": ") {
            format!("{name}*")
        } else {
            name.clone()
        };
        self.out.push(Site {
            target: Target::Pattern(pattern),
            what: format!("the event name `{name}`"),
            at: format!("{}:{line}", self.rel),
        });
    }

    /// In a file with code the parser doesn't read (`switch`, `for`), a registration in the text
    /// that no parsed one accounts for counts for every model.
    fn unread_code(&mut self) {
        if !self.opaque {
            return;
        }
        let text = std::fs::read_to_string(self.facts.app_dir.join(self.rel)).unwrap_or_default();
        let mut found = 0;
        let mut first = None;
        for (n, l) in text.lines().enumerate() {
            let code = l.trim_start();
            if code.starts_with("//") || code.starts_with('*') || code.starts_with("/*") {
                continue;
            }
            let hits = registrations_in(code);
            if hits > 0 {
                first.get_or_insert(n + 1);
            }
            found += hits;
        }
        if found > self.calls {
            self.out.push(Site {
                target: Target::Pattern("*".to_owned()),
                what: "code the generator doesn't read".to_owned(),
                at: format!("{}:{}", self.rel, first.unwrap_or(1)),
            });
        }
    }
}

/// Whether a run may leave the body `s` is in at `s`: a `return`, `break`, `continue`, `throw` or
/// `exit` under a condition or in a loop.
fn leaves(s: &Stmt) -> bool {
    fn throws(e: &Expr) -> bool {
        match e {
            Expr::Throw(_) | Expr::Unsupported(_) => true,
            Expr::Closure(_) => false,
            _ => {
                let mut found = false;
                php::for_each_child(e, &mut |c| found |= throws(c));
                found
            }
        }
    }
    let any = |b: &[Stmt]| {
        b.iter().any(|s| {
            matches!(
                s,
                Stmt::Return(..) | Stmt::Break(_) | Stmt::Continue(_) | Stmt::Unsupported(..)
            ) || leaves(s)
        })
    };
    match s {
        Stmt::Expr(_, e) => throws(e),
        Stmt::If {
            branches,
            otherwise,
            ..
        } => {
            branches.iter().any(|(c, b)| throws(c) || any(b))
                || otherwise.as_deref().is_some_and(any)
        }
        Stmt::Foreach { body, .. } | Stmt::While { body, .. } => any(body),
        Stmt::Try {
            body,
            catches,
            finally,
            ..
        } => {
            any(body) || catches.iter().any(|c| any(&c.body)) || finally.as_deref().is_some_and(any)
        }
        _ => false,
    }
}

/// The event names `listen()`'s first argument gives, a part the code computes as `*`. A class or
/// a closure names an event class, never a model's event.
fn listened(first: Option<&Expr>) -> Vec<String> {
    match first {
        None | Some(Expr::ClassName(_) | Expr::Closure(_) | Expr::Int(_)) => Vec::new(),
        Some(Expr::Array(items)) => items
            .iter()
            .flat_map(|i| {
                if i.spread {
                    vec!["*".to_owned()]
                } else {
                    listened(Some(&i.value))
                }
            })
            .collect(),
        Some(e) => vec![rendered(e)],
    }
}

/// The text of `e`, `*` for each part that isn't a literal.
fn rendered(e: &Expr) -> String {
    match e {
        Expr::Str(s) => s.clone(),
        Expr::ClassName(c) => c.trim_start_matches('\\').to_owned(),
        Expr::Interp(parts) => parts.iter().map(rendered).collect(),
        Expr::Binary(BinOp::Concat, l, r) => rendered(l) + &rendered(r),
        _ => "*".to_owned(),
    }
}

/// How many registrations of listeners a line of PHP text holds.
fn registrations_in(line: &str) -> usize {
    static CALLS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(&format!(
            r#"(?i)(?:(?:->|::)\s*(?:observe|listen|registerModelEvent)|::\s*(?:{}))\s*\(|['"]eloquent\."#,
            MODEL_EVENTS.join("|")
        ))
        .expect("a valid pattern")
    });
    CALLS.find_iter(line).count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::body::tx::WriteKind;

    /// `tests/fixtures/model-event-cases.php`'s recordings, one entry for each Laravel major.
    fn recorded() -> Vec<serde_json::Value> {
        serde_json::from_str(include_str!("../tests/fixtures/model-event-cases.json"))
            .expect("the recordings")
    }

    #[test]
    fn the_events_checked_are_the_ones_laravel_fires() {
        for laravel in recorded() {
            let fired = |operation: &str| -> Vec<String> {
                serde_json::from_value(laravel["events"][operation].clone()).expect(operation)
            };
            for read in ["find", "first", "get", "paginate", "value"] {
                assert_eq!(fired(read), ["retrieved"], "{read}");
            }
            for query in [
                "count",
                "exists",
                "sum",
                "query update",
                "query delete",
                "query insert",
                "query upsert",
                "saveQuietly",
            ] {
                assert_eq!(fired(query), [""; 0], "{query}");
            }
            for (write, kind) in [
                ("create", WriteKind::Create),
                ("update", WriteKind::Update),
                ("increment", WriteKind::Increment),
            ] {
                let (before, after) = kind.events();
                assert_eq!(fired(write), [before, after].concat(), "{write}");
            }
            let ways = laravel["registered"].as_object().expect("the ways");
            assert!(ways.values().all(|ran| ran == true), "{ways:?}");
        }
    }

    #[test]
    fn a_pattern_matches_as_laravels_does() {
        let event = "eloquent.created: App\\Models\\Post";
        for (pattern, matches) in [
            ("*", true),
            ("eloquent.*", true),
            ("eloquent.*: App\\Models\\Post", true),
            ("eloquent.created: *", true),
            (event, true),
            ("eloquent.created", false),
            ("eloquent.*: App\\Models\\Tag", false),
            ("eloquent.saved: *", false),
            ("App\\Events\\*", false),
        ] {
            assert_eq!(str_is(pattern, event), matches, "{pattern}");
        }
        // The parts a pattern names don't overlap.
        assert!(!str_is("ab*ba", "aba"));
    }

    /// The facts `tests/fixtures/listener-facts/record.php` recorded with each Laravel major,
    /// changed by `edit`, over the app they were recorded of.
    fn recorded_facts(
        edit: impl Fn(&serde_json::Value, &mut serde_json::Value),
        check: impl Fn(&Facts),
    ) {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/listener-facts");
        let text = std::fs::read_to_string(format!("{dir}/listener-facts.json")).unwrap();
        let majors: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap();
        assert_eq!(majors.len(), 2);
        for major in majors {
            let mut doc = major["facts"].clone();
            edit(&major, &mut doc);
            let tmp = tempfile::tempdir().unwrap();
            let path = tmp.path().join("php-facts.json");
            std::fs::write(&path, doc.to_string()).unwrap();
            let app = std::path::PathBuf::from(format!("{dir}/app"));
            check(&Facts::load(&app, &path, None).expect("facts"));
        }
    }

    const CREATE: &[&str] = &["saving", "creating", "created", "saved"];

    /// model:show has the listener however the booted app registered it.
    #[test]
    fn the_facts_show_every_listener_registered_while_the_app_boots() {
        let write = |facts: &Facts, model: &str, translated: &[&str]| {
            let translated: Vec<String> = translated.iter().map(|o| (*o).to_owned()).collect();
            unproven(facts, &format!("App\\Models\\{model}"), CREATE, &translated)
        };
        let note = "App\\Observers\\NoteObserver";
        recorded_facts(
            |_, _| {},
            |facts| {
                assert_eq!(write(facts, "Plain", &[]), None);
                assert_eq!(kept(facts, "App\\Models\\Plain"), None);
                for (model, event) in [
                    ("ByClosure", "creating"),
                    ("ByName", "saving"),
                    ("Elsewhere", "creating"),
                    ("ByTrait", "creating"),
                ] {
                    let why = write(facts, model, &[]).expect(model);
                    let says = format!("PHP runs a closure on `{model}`'s `{event}` event");
                    assert!(why.starts_with(&says), "{why}");
                    assert_eq!(kept(facts, &format!("App\\Models\\{model}")), None);
                }
                let why = kept(facts, "App\\Models\\OnRead").expect("retrieved");
                assert!(why.contains("a closure on `OnRead`'s `retrieved`"), "{why}");
                for model in ["Observed", "ByAttribute"] {
                    assert_eq!(write(facts, model, &[note]), None, "{model}");
                    let why = write(facts, model, &[]).expect(model);
                    assert!(
                        why.contains("`App\\Observers\\NoteObserver::created()`"),
                        "{why}"
                    );
                }
                // Registered after the boot: only the source shows it.
                assert!(facts.model_events["App\\Models\\Late"].listeners.is_empty());
                let why = write(facts, "Late", &[]).expect("Late");
                assert!(why.contains("app/Support/Later.php"), "{why}");
            },
        );
    }

    /// model:show leaves wildcard listeners out: `laravel.events` is what shows them.
    #[test]
    fn a_wildcard_listener_shows_in_laravel_events_only() {
        let plain = "App\\Models\\Plain";
        for (pattern, reads) in [("eloquent.*", true), ("eloquent.saving: *", false)] {
            recorded_facts(
                |major, doc| {
                    let with = &major["wildcards"][pattern];
                    assert_eq!(with["observers_changed"], false, "{pattern}");
                    assert_eq!(with["events"]["wildcards"], serde_json::json!([pattern]));
                    doc["laravel"]["events"] = with["events"].clone();
                },
                |facts| {
                    let why = unproven(facts, plain, CREATE, &[]).expect(pattern);
                    assert!(why.contains(pattern), "{why}");
                    assert_eq!(kept(facts, plain).is_some(), reads, "{pattern}");
                },
            );
        }
        // No listener of the app's own events: `{}` or, from PHP's empty array, `[]`.
        for none in [serde_json::json!({}), serde_json::json!([])] {
            recorded_facts(
                |_, doc| doc["laravel"]["events"]["events"] = none.clone(),
                |facts| {
                    let read = facts.events.as_ref().expect("the listeners");
                    assert!(read.listeners.is_empty() && read.wildcards.is_empty());
                    assert_eq!(kept(facts, plain), None);
                },
            );
        }
        // Facts without the field may hide one.
        recorded_facts(
            |_, doc| {
                doc["laravel"].as_object_mut().unwrap().remove("events");
            },
            |facts| {
                let why = kept(facts, plain).expect("kept");
                assert!(why.contains("collect the facts again"), "{why}");
            },
        );
    }
}
