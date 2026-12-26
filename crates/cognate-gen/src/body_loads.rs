//! The relations PHP holds on a model when it turns it into JSON.
//!
//! PHP loads a relation on the model object: `$post->load('author')`, and a read of
//! `$post->author` too. The JSON of `$post` then shows it, wherever the object went in between.
//! The generated model holds only what an eager load (`with()`) or `load()` as a value put on
//! it: a relation read queries where it stands. JSON of a model that PHP loaded more on answers
//! 501 ([`LOADED_JSON`]), and so does JSON of a many-to-many relation's models, which PHP shows
//! with their `pivot` ([`PIVOT_JSON`]).

use std::collections::{BTreeMap, BTreeSet};

use super::app::{AppE, LoadPath, QEnd, eager_paths};
use super::login::LoginE;
use super::{E, T, Ty};
use crate::ir::RelationKind;
use crate::names;
use crate::php::{self, Expr, Stmt};

pub(super) const LOADED_JSON: &str = "JSON of a model with a relation PHP loaded on it";
pub(super) const PIVOT_JSON: &str = "JSON of a many-to-many relation's models";
const HIDDEN_JSON: &str = "JSON of a model that hides a relation loaded on it";
const ORDER_JSON: &str = "JSON of a model whose relations are loaded in an order that varies";

/// Variable (its generated name) -> the relations, or other properties, PHP reads or loads on it.
pub(super) type Touched = BTreeMap<String, BTreeSet<String>>;

/// What a translated function leaves on the models that pass through it.
#[derive(Debug, Clone, Default)]
pub struct Loads {
    /// Parameter -> what the function loads on the caller's object.
    pub params: Touched,
    /// What it loads on the model or models it returns.
    pub returned: BTreeSet<String>,
    /// The variables it makes JSON that it didn't create, its parameters among them.
    pub shown: BTreeSet<String>,
    /// The model it returns when it created it.
    pub created: Option<super::created::Held>,
    /// Whether the model it returns is one it created.
    pub recent: super::created::Recent,
    /// Whether it returns one of its parameters.
    pub returns_param: bool,
    /// The relations it loads on what it returns, in that order; `None`: it differs by path.
    pub order: Option<Vec<String>>,
    /// The variables whose models it makes JSON, its parameters among them.
    pub order_shown: BTreeSet<String>,
}

/// The relation a `load()` path starts with: `author.team:id` is `author`.
fn head(path: &str) -> String {
    path.split(['.', ':']).next().unwrap_or_default().to_owned()
}

fn var(e: &Expr) -> Option<String> {
    match e {
        Expr::Var(v) => Some(names::ident(v)),
        _ => None,
    }
}

fn statements(body: &[Stmt], f: &mut dyn FnMut(&Stmt)) {
    for s in body {
        f(s);
        match s {
            Stmt::If {
                branches,
                otherwise,
                ..
            } => {
                for (_, b) in branches {
                    statements(b, f);
                }
                if let Some(b) = otherwise {
                    statements(b, f);
                }
            }
            Stmt::Foreach { body, .. } | Stmt::While { body, .. } => statements(body, f),
            Stmt::Try {
                body,
                catches,
                finally,
                ..
            } => {
                statements(body, f);
                for c in catches {
                    statements(&c.body, f);
                }
                if let Some(b) = finally {
                    statements(b, f);
                }
            }
            _ => {}
        }
    }
}

/// Every property read and `load()`, `loadMissing()` of a body, by variable, wherever in the body
/// they stand. A loop's variable and a closure's parameter are the collection's own objects, and
/// `$a = $b` is one object under two names.
pub(super) fn touched(body: &[Stmt]) -> Touched {
    let mut out = Touched::new();
    // What is loaded on the first is loaded on the second.
    let mut same: Vec<(String, String)> = Vec::new();
    statements(body, &mut |s| {
        if let Stmt::Foreach { subject, value, .. } = s
            && let (Some(from), Some(to)) = (var(value), var(subject))
        {
            same.push((from, to));
        }
    });
    for s in body {
        php::visit_stmt(s, &mut |e| match e {
            Expr::Prop { object, name, .. } => {
                if let Some(v) = var(object) {
                    out.entry(v).or_default().insert(name.clone());
                }
            }
            Expr::MethodCall {
                object,
                method,
                args,
                ..
            } => {
                let Some(v) = var(object) else {
                    return;
                };
                for a in args {
                    if let Expr::Closure(c) = &a.value {
                        same.extend(
                            c.params
                                .iter()
                                .take(1)
                                .map(|p| (names::ident(&p.name), v.clone())),
                        );
                    }
                }
                if !matches!(method.as_str(), "load" | "loadMissing") {
                    return;
                }
                let on = out.entry(v).or_default();
                for a in args {
                    match &a.value {
                        Expr::Str(p) => {
                            on.insert(head(p));
                        }
                        Expr::Array(items) => {
                            for i in items {
                                if let Some(Expr::Str(p)) = &i.key {
                                    on.insert(head(p));
                                } else if let Expr::Str(p) = &i.value {
                                    on.insert(head(p));
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            Expr::Assign { target, value, .. } => {
                if let (Some(a), Some(b)) = (var(target), var(value)) {
                    same.push((a.clone(), b.clone()));
                    same.push((b, a));
                }
            }
            _ => {}
        });
    }
    loop {
        let mut changed = false;
        for (from, to) in &same {
            let Some(more) = out.get(from).cloned() else {
                continue;
            };
            let on = out.entry(to.clone()).or_default();
            let before = on.len();
            on.extend(more);
            changed |= on.len() != before;
        }
        if !changed {
            return out;
        }
    }
}

/// Where a body uses a variable's model in a way that matters to a `load()` with a condition.
#[derive(Debug, Default)]
pub(super) struct Uses {
    /// The variables whose model has a second name (`$a = $b`).
    pub two_names: BTreeSet<String>,
    /// The line of a `$v->loadMissing(..)` of the body's own block -> the properties of `$v` read
    /// in the statements before it: PHP keeps a relation it read.
    pub read_before: BTreeMap<u32, BTreeSet<String>>,
    /// The variables a branch or a loop sets: what they hold after it isn't certain.
    pub set_inside: BTreeSet<String>,
}

pub(super) fn uses(body: &[Stmt]) -> Uses {
    let mut out = Uses::default();
    let mut read = Touched::new();
    for s in body {
        let inside = !matches!(s, Stmt::Expr(..) | Stmt::Return(..));
        if let Stmt::Expr(line, Expr::MethodCall { object, method, .. }) = s
            && method == "loadMissing"
            && let Some(on) = var(object).and_then(|v| read.get(&v))
        {
            out.read_before
                .entry(*line)
                .or_default()
                .extend(on.iter().cloned());
        }
        php::visit_stmt(s, &mut |e| match e {
            Expr::Prop { object, name, .. } => {
                if let Some(v) = var(object) {
                    read.entry(v).or_default().insert(name.clone());
                }
            }
            Expr::Assign { target, value, .. } => {
                if inside {
                    out.set_inside.extend(var(target));
                }
                if let (Some(a), Some(b)) = (var(target), var(value)) {
                    out.two_names.extend([a, b]);
                }
            }
            _ => {}
        });
    }
    out
}

/// The variables a body returns.
fn returned(body: &[Stmt]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    statements(body, &mut |s| {
        if let Stmt::Return(_, Some(e)) = s {
            php::visit_expr(e, &mut |x| {
                if let Some(v) = var(x) {
                    out.insert(v);
                }
            });
        }
    });
    out
}

impl T<'_, '_> {
    /// The eager loads a value is known to carry; `None`: any.
    fn carried_by(&self, v: &E) -> Option<BTreeSet<String>> {
        match v {
            E::Var(name, _) => self.carried.get(&names::ident(name)).cloned().flatten(),
            E::Load {
                model,
                value,
                relations,
                paths: _,
                soft: _,
            } => {
                let mut out = self.carried_by(value)?;
                let app = self.app()?;
                for path in relations {
                    let (mut m, mut names) = (app.model(model), Vec::new());
                    for step in path.split('.') {
                        let r = m?.relations.iter().find(|r| r.field == step)?;
                        names.push(r.php_name.clone());
                        out.insert(names.join("."));
                        m = app.model(&r.target);
                    }
                }
                Some(out)
            }
            E::Find { .. } | E::FindOrFail { .. } | E::Bind { .. } | E::All { .. } => {
                Some(BTreeSet::new())
            }
            E::App(a) => match &**a {
                AppE::Create { .. } | AppE::Upsert(_) | AppE::Fresh { .. } => Some(BTreeSet::new()),
                AppE::ViewLoad { value, paths, .. } => {
                    let mut out = self.carried_by(value)?;
                    for path in paths {
                        let mut at = Vec::new();
                        for (model, field) in path {
                            let m = self.app()?.model(model)?;
                            let r = m.relations.iter().find(|r| &r.field == field)?;
                            at.push(r.php_name.clone());
                            out.insert(at.join("."));
                        }
                    }
                    Some(out)
                }
                AppE::Query(q) if q.with.is_empty() && !matches!(q.end, QEnd::Pluck(_)) => {
                    Some(BTreeSet::new())
                }
                _ => eager_paths(v),
            },
            _ => None,
        }
    }

    /// Whether `$name = v` is the handler's read of the logged-in user, on whom nothing is loaded:
    /// PHP keeps one user for the request, so no other code the request runs may load a relation
    /// on it. What the handler itself loads is in `touched`.
    fn is_read_user(&self, name: &str, v: &E) -> bool {
        let of = |v: &E| match v {
            E::App(a) => match &**a {
                AppE::Login(LoginE::User { model, .. }) => Some(model.clone()),
                _ => None,
            },
            _ => None,
        };
        let user = match v {
            E::App(a) => match &**a {
                AppE::Php {
                    op: "must_some",
                    args,
                } => args.first().and_then(of),
                _ => of(v),
            },
            _ => None,
        };
        let (Some(user), Some(app)) = (user, self.app()) else {
            return false;
        };
        let guard = app.guard.borrow();
        !guard.helped
            && guard
                .user
                .as_deref()
                .is_some_and(|u| names::ident(u) == name)
            && !app.user_is_loaded(&user)
    }

    /// `$name = v`: what the variable carries from here on.
    pub(super) fn carry(&mut self, name: &str, v: &E) {
        let name = names::ident(name);
        let paths = if self.is_read_user(&name, v) {
            Some(BTreeSet::new())
        } else {
            self.carried_by(v)
        };
        self.may_carry(name.clone(), paths);
        if let Some(more) = self.returned_loads(v) {
            self.touched.entry(name).or_default().extend(more);
        }
    }

    /// A variable set twice (in two branches, say) may hold either value.
    fn may_carry(&mut self, name: String, paths: Option<BTreeSet<String>>) {
        let on = self
            .carried
            .entry(name)
            .or_insert_with(|| Some(BTreeSet::new()));
        match (on.as_mut(), paths) {
            (Some(on), Some(paths)) => on.extend(paths),
            _ => *on = None,
        }
    }

    /// What the function a value comes from loaded on it.
    fn returned_loads(&self, v: &E) -> Option<BTreeSet<String>> {
        let E::App(a) = v else {
            return None;
        };
        let AppE::Call { function, .. } = &**a else {
            return None;
        };
        self.app()?.loads_of(function).map(|l| l.returned)
    }

    /// The objects a call passes: what the function loads on them stays loaded. `None`: the
    /// function reads a relation loaded with a condition, which its own query wouldn't have.
    pub(super) fn passed(
        &mut self,
        line: u32,
        param: &str,
        loads: &Loads,
        arg: &Expr,
    ) -> Option<()> {
        let (Some(v), Some(more)) = (var(arg), loads.params.get(&names::ident(param))) else {
            return Some(());
        };
        let mut narrowed = self.narrowed.get(&v).into_iter().flatten();
        if let Some(p) = narrowed.find(|p| more.contains(&head(p))) {
            let evidence = format!("`{p}` on `${v}`");
            self.app_gap(
                line,
                "a relation loaded with a constraint, read in a method the model is passed to",
                evidence,
            );
            return None;
        }
        for on in [&mut self.touched, &mut self.read_by_calls] {
            on.entry(v.clone())
                .or_default()
                .extend(more.iter().cloned());
        }
        Some(())
    }

    /// The relation paths surely loaded on `$var`'s model here, and whether another may be: one the
    /// variable's value came with, or any on a model whose loads aren't known.
    pub(super) fn loaded_before(
        &self,
        var: &str,
    ) -> (BTreeSet<String>, impl Fn(&str) -> bool + use<>) {
        let v = names::ident(var);
        let carried = self.carried.get(&v).cloned().flatten();
        let mut sure = self.loaded.get(var).cloned().unwrap_or_default();
        // The loaded model in a variable of its own (`shown_loads`) is set once.
        if var.starts_with("cognate_") {
            sure.extend(carried.iter().flatten().cloned());
        }
        if self.load_uses.set_inside.contains(&v) {
            sure.clear();
        }
        let known = sure.clone();
        let unsure = move |p: &str| match &carried {
            Some(on) => on.contains(p) && !known.contains(p),
            None => true,
        };
        (sure, unsure)
    }

    /// The gap of a `$var->load(..)` whose condition PHP would show in a way the generated code
    /// doesn't follow: the model has another name, the relation was read before a
    /// `loadMissing()`, or the path goes through a relation loaded with a condition.
    pub(super) fn narrowed_load(
        &self,
        line: u32,
        var: &str,
        method: &str,
        wanted: &[(String, Option<&php::FunctionLike>)],
        before: &BTreeSet<String>,
    ) -> Option<(&'static str, String)> {
        let v = names::ident(var);
        let through = |p: &str| {
            let mut on = self.narrowed.get(&v).into_iter().flatten();
            on.any(|n| p.starts_with(&format!("{n}.")))
        };
        for (p, f) in wanted {
            if through(p) {
                return Some((
                    "load() through a relation loaded with a constraint",
                    format!("`{p}` on `${var}`"),
                ));
            }
            if f.is_none() {
                continue;
            }
            if self.load_uses.two_names.contains(&v) {
                return Some((
                    "load() with a constraint on a model with two names",
                    format!("`${var}`"),
                ));
            }
            if method != "loadMissing" {
                continue;
            }
            let first = head(p);
            let read = |on: Option<&BTreeSet<String>>| on.is_some_and(|on| on.contains(&first));
            let loaded = before.contains(&first)
                || (self.php_loaded.iter()).any(|(w, _, q)| w == var && head(q) == first);
            if loaded
                || read(self.load_uses.read_before.get(&line))
                || read(self.read_by_calls.get(&v))
            {
                return Some((
                    "loadMissing() with a constraint of a relation read or loaded before",
                    format!("`{p}` on `${var}`"),
                ));
            }
        }
        None
    }

    /// What this body, translated, leaves on its parameters and on what it returns.
    pub(super) fn body_loads(&self, params: &[super::app::FnParam], body: &[Stmt]) -> Loads {
        let mut params_out = Touched::new();
        for p in params {
            let name = names::ident(&p.name);
            if let Some(on) = self.touched.get(&name) {
                params_out.insert(name, on.clone());
            }
        }
        let mut out = BTreeSet::new();
        for v in returned(body) {
            let has = self.carried.get(&v).cloned().flatten().unwrap_or_default();
            out.extend(
                self.touched
                    .get(&v)
                    .into_iter()
                    .flatten()
                    .filter(|r| !has.contains(*r))
                    .cloned(),
            );
        }
        Loads {
            params: params_out,
            returned: out,
            ..Loads::default()
        }
    }

    /// The relations a value made JSON shows, when they are known.
    pub(super) fn eager_shown(&self, v: &E) -> Option<BTreeSet<String>> {
        self.carried_by(v)
    }

    /// The gaps of `v`, one or more of model `name`, made JSON, for the relations on it.
    pub(super) fn relations_shown(&self, v: &E, name: &str) -> Vec<(&'static str, String)> {
        let Some(app) = self.app() else {
            return Vec::new();
        };
        let Some(m) = app.model(name) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let carried = self.carried_by(v);
        let on = match v {
            E::Var(var, _) => self.touched.get(&names::ident(var)).cloned(),
            E::Load { value, .. } => match &**value {
                E::Var(var, _) => self.touched.get(&names::ident(var)).cloned(),
                other => self.returned_loads(other),
            },
            other => self.returned_loads(other),
        }
        .unwrap_or_default();
        let given: &[String] = match v {
            E::Load { relations, .. } => relations,
            _ => &[],
        };
        let missing: Vec<String> = on
            .iter()
            .filter(|r| {
                m.relations.iter().any(|x| {
                    x.php_name == **r
                        && !given
                            .iter()
                            .any(|g| g.split('.').next() == Some(x.field.as_str()))
                        && !carried.as_ref().is_some_and(|c| c.contains(*r))
                }) || app.kept_relation(name, r).is_some()
            })
            .map(|r| format!("`{name}::{r}`"))
            .collect();
        if !missing.is_empty() {
            out.push((
                LOADED_JSON,
                format!(
                    "{}: PHP's JSON of the model shows a relation once it is loaded, by `load()` or a read of it; the generated model doesn't hold it",
                    missing.join(", ")
                ),
            ));
        }
        let hidden = self.hidden_on(name, carried.as_ref());
        if !hidden.is_empty() {
            out.push((
                HIDDEN_JSON,
                format!(
                    "{}: PHP leaves out a relation `$hidden` names, or `$visible` doesn't; the generated model shows each one loaded",
                    hidden.join(", ")
                ),
            ));
        }
        let pivots = match carried {
            Some(paths) => self.pivots_on(name, &paths),
            None => self.pivots_reachable(name),
        };
        if !pivots.is_empty() {
            out.push((
                PIVOT_JSON,
                format!(
                    "{}: PHP shows each of them with its `pivot`, which the generated model doesn't read",
                    pivots.join(", ")
                ),
            ));
        }
        out
    }

    /// Forgets what [`relations_shown`](Self::relations_shown) found since `at`: the JSON is a
    /// view's data, and the view reads only columns of it.
    pub(super) fn only_columns_read(&self, at: usize) {
        let mut extras = self.json_extras.borrow_mut();
        let since = extras.split_off(at);
        extras.extend(since.into_iter().filter(|(what, _)| {
            ![LOADED_JSON, PIVOT_JSON, HIDDEN_JSON, ORDER_JSON].contains(what)
        }));
    }

    /// The many-to-many relations along eager paths of a model.
    fn pivots_on(&self, name: &str, paths: &BTreeSet<String>) -> Vec<String> {
        let mut out = Vec::new();
        for path in paths {
            let mut cur = name.to_owned();
            for seg in path.split('.') {
                let Some(r) = self
                    .app()
                    .and_then(|a| a.model(&cur))
                    .and_then(|m| m.relations.iter().find(|r| r.php_name == seg))
                else {
                    break;
                };
                let is = format!("`{cur}::{seg}`");
                if r.kind == RelationKind::BelongsToMany && !out.contains(&is) {
                    out.push(is);
                }
                cur = r.target.clone();
            }
        }
        out
    }

    /// The relations PHP's JSON of the model leaves out among those `carried` on it, or, when
    /// they aren't known, among those the app's source names (as [`Self::pivots_reachable`]).
    fn hidden_on(&self, name: &str, carried: Option<&BTreeSet<String>>) -> Vec<String> {
        let Some(app) = self.app() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut note = |model: &str, relation: &str| {
            let is = format!("`{model}::{relation}`");
            if !out.contains(&is) && app.hides_relation(model, relation) {
                out.push(is);
            }
        };
        let Some(paths) = carried else {
            let mut seen = BTreeSet::from([name.to_owned()]);
            let mut todo = vec![name.to_owned()];
            while let Some(cur) = todo.pop() {
                for r in app.model(&cur).map_or(&[][..], |m| &m.relations) {
                    if app.names_relation(&r.php_name) {
                        note(&cur, &r.php_name);
                    }
                    if app.model(&r.target).is_some() && seen.insert(r.target.clone()) {
                        todo.push(r.target.clone());
                    }
                }
            }
            return out;
        };
        for path in paths {
            let mut cur = name.to_owned();
            for segment in path.split('.') {
                let relations = app.model(&cur).map_or(&[][..], |m| &m.relations);
                let Some(r) = relations.iter().find(|r| r.php_name == segment) else {
                    break;
                };
                note(&cur, segment);
                cur.clone_from(&r.target);
            }
        }
        out
    }

    /// The many-to-many relations a model whose loads aren't known may carry: those reachable
    /// from it that the app's source names in a string (an eager load does).
    fn pivots_reachable(&self, name: &str) -> Vec<String> {
        let Some(app) = self.app() else {
            return Vec::new();
        };
        let mut seen = BTreeSet::from([name.to_owned()]);
        let mut todo = vec![name.to_owned()];
        let mut out = Vec::new();
        while let Some(cur) = todo.pop() {
            for r in app.model(&cur).map_or(&[][..], |m| &m.relations) {
                if r.kind == RelationKind::BelongsToMany && app.names_relation(&r.php_name) {
                    out.push(format!("`{cur}::{}`", r.php_name));
                }
                if app.model(&r.target).is_some() && seen.insert(r.target.clone()) {
                    todo.push(r.target.clone());
                }
            }
        }
        out
    }

    /// A model a loop or a closure takes from a collection carries what the collection does.
    pub(super) fn carry_item(&mut self, item: &str, list: &Expr) {
        if let Some(order) = var(list).and_then(|v| self.load_order.get(&v).cloned()) {
            self.set_order(names::ident(item), order);
        }
        if let Some(from) = var(list) {
            self.order_from.insert(names::ident(item), from);
        }
        let paths = var(list).and_then(|v| self.carried.get(&v).cloned().flatten());
        self.may_carry(names::ident(item), paths);
    }

    /// A route's model, bound by a query of its own: nothing is loaded on it.
    pub(super) fn carry_bound(&mut self, name: &str, ty: &Ty) {
        if matches!(ty, Ty::Model(_) | Ty::OptModel(_)) {
            self.may_carry(names::ident(name), Some(BTreeSet::new()));
        }
    }

    /// `$var->load(..)` as a statement of the body's own block: the relations are on the model
    /// from here on.
    pub(super) fn loaded_here(&mut self, var: &str, names: &[String], paths: &[LoadPath]) {
        let var = names::ident(var);
        if let Some(Some(on)) = self.carried.get_mut(&var) {
            on.extend(names.iter().flat_map(|p| [head(p), p.clone()]));
        }
        let on = self
            .load_order
            .entry(var)
            .or_insert_with(|| Some(Vec::new()));
        if let Some(on) = on {
            on.extend(paths.iter().map(dotted));
        }
    }

    /// `$model->load(..)` as a value, of a nested path or a relation its definition orders.
    /// `None`: a path that isn't one of generated relations a query of their own can load.
    /// `Some(None)`: a gap.
    pub(super) fn load_paths(
        &mut self,
        line: u32,
        value: &E,
        model: &str,
        wanted: &[String],
    ) -> Option<Option<E>> {
        let mut paths = Vec::new();
        for p in wanted {
            let steps = self.relation_steps(model, p)?;
            for (m, field) in &steps {
                let r = self
                    .app()?
                    .model(m)?
                    .relations
                    .iter()
                    .find(|r| &r.field == field)?;
                if !matches!(
                    r.kind,
                    RelationKind::HasMany | RelationKind::HasOne | RelationKind::BelongsTo
                ) {
                    return None;
                }
            }
            paths.push(steps);
        }
        // `load()` reads a relation again, and this one only where it isn't loaded.
        let before = self.load_order(value)?;
        let again = |p: &LoadPath| {
            let first = p.first().map(|(_, f)| f.as_str());
            before.iter().any(|b| b.split('.').next() == first)
        };
        if paths.iter().any(again) {
            return None;
        }
        let Some(clauses) = self.relation_orders(line, &paths) else {
            return Some(None);
        };
        Some(Some(E::App(Box::new(AppE::ViewLoad {
            value: Box::new(value.clone()),
            many: false,
            paths,
            clauses,
        }))))
    }

    /// The relation paths loaded on `v`, in PHP's order. `None`: it depends on the path taken.
    pub(super) fn load_order(&self, v: &E) -> Option<Vec<String>> {
        let both = |a: &E, b: &E| {
            let (a, b) = (self.load_order(a)?, self.load_order(b)?);
            // A null, or a value of its own, beside the model.
            match (a.is_empty(), b.is_empty()) {
                (true, _) => Some(b),
                (_, true) => Some(a),
                _ => (a == b).then_some(a),
            }
        };
        match v {
            E::Var(name, _) => self
                .load_order
                .get(&names::ident(name))
                .cloned()
                .unwrap_or_else(|| Some(Vec::new())),
            E::Load {
                value, relations, ..
            } => {
                let mut out = self.load_order(value)?;
                out.extend(relations.iter().cloned());
                Some(out)
            }
            E::Some(x) | E::OnConnection(_, x) => self.load_order(x),
            E::IfElse(_, a, b) | E::UnwrapOr(a, b) | E::Elvis(a, b, _) => both(a, b),
            E::App(a) => match &**a {
                AppE::Query(q) => Some(q.with_rust.iter().map(dotted).collect()),
                AppE::ViewLoad { value, paths, .. } => {
                    let mut out = self.load_order(value)?;
                    out.extend(paths.iter().map(dotted));
                    Some(out)
                }
                AppE::Loaded { of, field, .. } => {
                    let of = self.load_order(of)?;
                    let under = format!("{field}.");
                    let under = |p: &String| p.strip_prefix(&under).map(str::to_owned);
                    Some(of.iter().filter_map(under).collect())
                }
                AppE::RefMut { var, .. } => self.load_order(&E::Var(var.clone(), Ty::Null)),
                AppE::Call { function, args, .. } => {
                    let Some(loads) = self.app().and_then(|a| a.loads_of(function)) else {
                        return Some(Vec::new());
                    };
                    let given = |x: &E| self.load_order(x).is_none_or(|o| !o.is_empty());
                    if loads.returns_param && args.iter().any(given) {
                        return None;
                    }
                    loads.order
                }
                _ => Some(Vec::new()),
            },
            _ => Some(Vec::new()),
        }
    }

    /// `$name = v`: the order of the relations on it from here on.
    pub(super) fn order_loads(&mut self, name: &str, v: &E) {
        let order = self.load_order(v);
        let name = names::ident(name);
        if let Some(from) = owner(v)
            && from != name
        {
            self.order_from.insert(name.clone(), from);
        }
        self.set_order(name, order);
    }

    /// The models of `$var` are made JSON: so are those of the variable they come from.
    fn show_order(&self, var: String) {
        let mut shown = self.order_shown.borrow_mut();
        let mut at = Some(var);
        while let Some(var) = at.filter(|v| !shown.contains(v)) {
            at = self.order_from.get(&var).cloned();
            shown.insert(var);
        }
    }

    /// A model passed to one of the app's functions that makes it JSON. The function is
    /// translated once and doesn't know what its callers loaded: its JSON has the relations as
    /// the class declares them.
    pub(super) fn order_passed(&self, param: &super::app::FnParam, f: &super::app::AppFn, v: &E) {
        let name = names::ident(&param.name);
        if !f.loads.order_shown.contains(&name) {
            return;
        }
        // This body's own parameter, perhaps: its callers are told.
        if let Some(var) = owner(v) {
            self.show_order(var);
        }
        let (Ty::Model(model) | Ty::OptModel(model) | Ty::Models(model)) = &param.ty else {
            return;
        };
        let known = self.load_order(v).is_some_and(|paths| {
            let given: Vec<&str> = paths.iter().map(String::as_str).collect();
            let loads_more = || {
                let m = self.app().and_then(|a| a.model(model));
                let on = f.loads.params.get(&name);
                m.zip(on)
                    .is_some_and(|(m, on)| m.relations.iter().any(|r| on.contains(&r.php_name)))
            };
            given.is_empty() || (self.as_declared(model, &given) && !loads_more())
        });
        if !known {
            self.order_gap(model, format!("`{model}`: `{}` makes it JSON", f.key));
        }
    }

    fn order_gap(&self, model: &str, why: String) {
        let m = self.app().and_then(|a| a.model(model));
        if m.is_some_and(|m| m.relations.len() > 1) {
            self.json_extras.borrow_mut().push((ORDER_JSON, why));
        }
    }

    fn set_order(&mut self, name: String, order: Option<Vec<String>>) {
        let branch = !self.scopes.is_empty();
        let on = self.load_order.entry(name).or_insert_with(|| order.clone());
        if *on != order {
            // Only one of the branches runs.
            *on = if branch { None } else { order };
        }
    }

    /// The JSON `out` of `v` with the relations in the order PHP loaded them
    /// (`Model::relationsToArray()`). The Rust model writes them as its class declares them.
    pub(super) fn in_load_order(&self, v: &E, ty: &Ty, out: E) -> E {
        let (Ty::Model(model) | Ty::OptModel(model) | Ty::Models(model)) = ty else {
            return out;
        };
        if let Some(var) = owner(v) {
            self.show_order(var);
        }
        let Some(paths) = self.load_order(v) else {
            self.order_gap(model, format!("`{model}`"));
            return out;
        };
        let given: Vec<&str> = paths.iter().map(String::as_str).collect();
        if self.as_declared(model, &given) {
            return out;
        }
        E::App(Box::new(AppE::Php {
            op: LOAD_ORDER,
            args: vec![out, E::Str(paths.join(","))],
        }))
    }

    /// Whether paths loaded on `model` are in the order its class declares their relations.
    fn as_declared(&self, model: &str, paths: &[&str]) -> bool {
        let Some(m) = self.app().and_then(|a| a.model(model)) else {
            return true;
        };
        let mut firsts: Vec<&str> = Vec::new();
        for p in paths {
            let first = p.split('.').next().unwrap_or_default();
            if !firsts.contains(&first) {
                firsts.push(first);
            }
        }
        let at: Vec<Option<usize>> = firsts
            .iter()
            .map(|f| m.relations.iter().position(|r| r.field == *f))
            .collect();
        at.windows(2).all(|w| w[0] < w[1])
            && firsts.iter().zip(&at).all(|(first, at)| {
                let under: Vec<&str> = paths
                    .iter()
                    .filter_map(|p| p.strip_prefix(first)?.strip_prefix('.'))
                    .collect();
                under.is_empty()
                    || at.is_none_or(|n| self.as_declared(&m.relations[n].target, &under))
            })
    }
}

/// `AppE::Php`'s operator that puts a model's relations in the order they were loaded: the JSON
/// and the paths, comma-separated. laravel-go's models remember the order themselves.
const LOAD_ORDER: &str = "load_order";

/// The variable a model comes from: the model itself, or what it is a relation of.
fn owner(v: &E) -> Option<String> {
    match v {
        E::Var(name, _) => Some(names::ident(name)),
        E::Load { value, .. } => owner(value),
        E::Some(x) | E::OnConnection(_, x) => owner(x),
        E::App(a) => match &**a {
            AppE::ViewLoad { value, .. } => owner(value),
            AppE::Loaded { of, .. } => owner(of),
            AppE::RefMut { var, .. } => Some(names::ident(var)),
            _ => None,
        },
        _ => None,
    }
}

/// A relation path by its fields.
fn dotted(path: &LoadPath) -> String {
    let fields: Vec<&str> = path.iter().map(|(_, f)| f.as_str()).collect();
    fields.join(".")
}

/// Whether a file beside the handlers (a middleware, a policy, a service) that has the logged-in
/// user may load one of `relations` on it.
fn loads_user(path: &str, text: &str, relations: &[String]) -> bool {
    let has_user = path.contains("/Policies/")
        || ["user()", "Auth::", "auth()"]
            .iter()
            .any(|x| text.contains(x));
    let reads = |r: &String| {
        text.match_indices(&format!("->{r}")).any(|(at, found)| {
            text[at + found.len()..]
                .chars()
                .next()
                .is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == '('))
        })
    };
    has_user
        && !path.contains("/Controllers/")
        && !path.starts_with("resources/views")
        && (["->load(", "->loadMissing("]
            .iter()
            .any(|x| text.contains(x))
            || relations.iter().any(reads))
}

impl super::app::AppCtx<'_> {
    /// Whether code beside the handlers may load a relation on the logged-in user, a `user`.
    fn user_is_loaded(&self, user: &str) -> bool {
        *self.user_loaded.get_or_init(|| {
            let relations: Vec<String> = self
                .model(user)
                .map(|m| m.relations.iter().map(|r| r.php_name.clone()).collect())
                .unwrap_or_default();
            self.facts.app_php_files().iter().any(|rel| {
                std::fs::read_to_string(self.facts.app_dir.join(rel))
                    .map_or(true, |text| loads_user(rel, &text, &relations))
            })
        })
    }

    /// Whether PHP's JSON of `model` leaves out a relation loaded under `name`.
    pub(super) fn hides_relation(&self, model: &str, name: &str) -> bool {
        self.model(model)
            .is_some_and(|m| crate::models::hides_relation(self.facts, &m.class, name))
    }

    /// Whether a string of the app's source names relation `name` as an eager load does: alone,
    /// or as a step of a dotted path.
    fn names_relation(&self, name: &str) -> bool {
        self.eager_names
            .get_or_init(|| {
                let mut out = BTreeSet::new();
                for rel in self.facts.app_php_files() {
                    let Ok(text) = std::fs::read_to_string(self.facts.app_dir.join(&rel)) else {
                        continue;
                    };
                    for quote in ['\'', '"'] {
                        for s in text.split(quote) {
                            if s.len() < 200
                                && s.chars()
                                    .all(|c| c.is_ascii_alphanumeric() || "_.:,".contains(c))
                            {
                                out.extend(
                                    s.split(':')
                                        .next()
                                        .unwrap_or_default()
                                        .split('.')
                                        .map(str::to_owned),
                                );
                            }
                        }
                    }
                }
                out
            })
            .contains(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_beside_the_handlers_may_load_the_user() {
        let relations = ["teams".to_owned()];
        let is = |path: &str, text: &str| loads_user(path, text, &relations);
        let middleware = "app/Http/Middleware/Team.php";
        assert!(is(middleware, "$request->user()->teams->first()"));
        assert!(is(middleware, "$u = Auth::user(); $u->load('teams');"));
        assert!(!is(middleware, "$request->user()->teams()->exists()"));
        assert!(!is(middleware, "$request->user()->teams_count"));
        assert!(!is(middleware, "$post->teams"));
        assert!(is("app/Policies/PostPolicy.php", "return $user->teams;"));
    }

    fn of(code: &str) -> Touched {
        let file =
            php::parse(format!("<?php class A {{ public function m() {{ {code} }} }}").as_bytes());
        touched(&file.class("A").unwrap().methods[0].body)
    }

    #[test]
    fn a_body_s_reads_before_a_load_missing_are_known() {
        let file = php::parse(
            b"<?php class A { public function m() {
$p->loadMissing(['author' => $f]);
if ($p->author) { $q = $p; }
$r = $s->first();
$n = $p->tags->count();
$p->loadMissing(['tags' => $f]);
$r->loadMissing(['tags' => $f]);
} }",
        );
        let uses = uses(&file.class("A").unwrap().methods[0].body);
        let names = |on: &BTreeSet<String>| on.iter().cloned().collect::<Vec<_>>().join(" ");
        assert_eq!(names(&uses.two_names), "p q");
        assert_eq!(names(&uses.set_inside), "q");
        let read: Vec<_> = (uses.read_before.iter())
            .map(|(line, on)| (*line, names(on)))
            .collect();
        assert_eq!(read, [(6, "author tags".to_owned())]);
    }

    /// PHP loads on the object, so every name of it shows the relation.
    #[test]
    fn a_relation_loaded_under_one_name_is_loaded_under_all() {
        let cases = [
            (
                "$p->load('author.team', 'tags:id');",
                &["author", "tags"][..],
            ),
            (
                "$p->loadMissing(['author' => fn ($q) => $q->latest(), 'tags']);",
                &["author", "tags"],
            ),
            ("return [$p->author->name, $p];", &["author"]),
            ("$q = $p; $q->load('author');", &["author"]),
            (
                "foreach ($p as $x) { if ($x->id) { $x->load('author'); } }",
                &["author", "id"],
            ),
            ("$p->each(fn ($x) => $x->load('author'));", &["author"]),
            ("$p->author()->get();", &[]),
        ];
        for (code, want) in cases {
            let got: Vec<String> = of(code).remove("p").into_iter().flatten().collect();
            assert_eq!(got, want, "{code}");
        }
    }
}
