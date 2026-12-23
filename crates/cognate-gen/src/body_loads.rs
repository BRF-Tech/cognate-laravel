//! The relations PHP holds on a model when it turns it into JSON.
//!
//! PHP loads a relation on the model object: `$post->load('author')`, and a read of
//! `$post->author` too. The JSON of `$post` then shows it, wherever the object went in between.
//! The generated model holds only what an eager load (`with()`) or `load()` as a value put on
//! it: a relation read queries where it stands. JSON of a model that PHP loaded more on answers
//! 501 ([`LOADED_JSON`]), and so does JSON of a many-to-many relation's models, which PHP shows
//! with their `pivot` ([`PIVOT_JSON`]).

use std::collections::{BTreeMap, BTreeSet};

use super::app::{AppE, QEnd, eager_paths};
use super::{E, T, Ty};
use crate::ir::RelationKind;
use crate::names;
use crate::php::{self, Expr, Stmt};

pub(super) const LOADED_JSON: &str = "JSON of a model with a relation PHP loaded on it";
pub(super) const PIVOT_JSON: &str = "JSON of a many-to-many relation's models";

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
                soft: _,
            } => {
                let mut out = self.carried_by(value)?;
                let m = self.app()?.model(model)?;
                out.extend(
                    m.relations
                        .iter()
                        .filter(|r| relations.contains(&r.field))
                        .map(|r| r.php_name.clone()),
                );
                Some(out)
            }
            E::Find { .. } | E::FindOrFail { .. } | E::Bind { .. } | E::All { .. } => {
                Some(BTreeSet::new())
            }
            E::App(a) => match &**a {
                AppE::Create { .. } | AppE::Fresh { .. } => Some(BTreeSet::new()),
                AppE::Query(q) if q.with.is_empty() && !matches!(q.end, QEnd::Pluck(_)) => {
                    Some(BTreeSet::new())
                }
                _ => eager_paths(v),
            },
            _ => None,
        }
    }

    /// `$name = v`: what the variable carries from here on.
    pub(super) fn carry(&mut self, name: &str, v: &E) {
        let name = names::ident(name);
        let paths = self.carried_by(v);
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

    /// The objects a call passes: what the function loads on them stays loaded.
    pub(super) fn passed(&mut self, param: &str, loads: &Loads, arg: &Expr) {
        if let (Some(v), Some(more)) = (var(arg), loads.params.get(&names::ident(param))) {
            self.touched
                .entry(v)
                .or_default()
                .extend(more.iter().cloned());
        }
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
                        && !given.contains(&x.field)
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
        extras.extend(
            since
                .into_iter()
                .filter(|(what, _)| *what != LOADED_JSON && *what != PIVOT_JSON),
        );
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
        let paths = var(list).and_then(|v| self.carried.get(&v).cloned().flatten());
        self.may_carry(names::ident(item), paths);
    }

    /// A route's model, bound by a query of its own: nothing is loaded on it.
    pub(super) fn carry_bound(&mut self, name: &str, ty: &Ty) {
        if matches!(ty, Ty::Model(_) | Ty::OptModel(_)) {
            self.may_carry(names::ident(name), Some(BTreeSet::new()));
        }
    }
}

impl super::app::AppCtx<'_> {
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

    fn of(code: &str) -> Touched {
        let file =
            php::parse(format!("<?php class A {{ public function m() {{ {code} }} }}").as_bytes());
        touched(&file.class("A").unwrap().methods[0].body)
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
