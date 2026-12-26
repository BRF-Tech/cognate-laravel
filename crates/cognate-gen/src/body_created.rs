//! What PHP's model holds after a create.
//!
//! `create()` gives a model with the attributes it was given, then what `performInsert()` adds:
//! a relation's foreign key, a unique id, `updated_at`, `created_at`, the new key. The columns it
//! wasn't given aren't there: its JSON leaves them out, and reading one is null, whatever the
//! table's default put in the row (Laravel 13 `Model::performInsert`, `Builder::create`,
//! `HasOneOrMany::create`). The generated model is the whole row. Its JSON is written as PHP's
//! where the attributes are known here ([`Held`]) and answers 501 where they aren't
//! ([`CREATED_JSON`]).

use std::collections::BTreeSet;

use super::app::{AppE, AppS, column_of, column_of_name};
use super::{E, S, T, Ty};
use crate::hooks;
use crate::ir::{self, FieldType};
use crate::names;
use crate::php::{self, Expr, Stmt};
use crate::report::GapClass;

pub(super) const CREATED_JSON: &str = "JSON of a model the request created";
pub(super) const CREATED_STATUS: &str = "a returned model that may be new";
pub(super) const CREATED_READ: &str = "read of a column a create() wasn't given";

/// The attributes of a model the body created.
#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    /// The model (a Rust struct).
    pub model: String,
    /// The columns PHP's model has, in its order, as far as they are known.
    pub columns: Vec<String>,
    /// Why its JSON can't be written: a value PHP keeps in another form, a set in a branch.
    pub why: Option<String>,
    /// `firstOrCreate()`, `updateOrCreate()`: a row that was there has every column.
    pub found: bool,
    /// The columns it has only when the request sent them (`body_mass.rs`).
    pub sent: super::mass::Sent,
    pub moved: super::mass::Moved,
    /// The values the request sent for some columns, where their type may be another than the
    /// column's (`body_given.rs`).
    pub given: Vec<(String, E)>,
}

/// Whether the request created the model (`wasRecentlyCreated`): PHP answers 201 with a new model
/// returned from a route, 200 with one that was there (`Router::toResponse`). `refresh()` and
/// `save()` keep it, `fresh()` gives another object.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Recent {
    #[default]
    No,
    Yes,
    Maybe,
}

impl Recent {
    pub(super) fn or(self, other: Self) -> Self {
        if self == other { self } else { Self::Maybe }
    }
}

/// The values an expression may give, when it chooses one or passes one on.
fn choices(v: &E) -> Vec<&E> {
    match v {
        E::IfElse(_, a, b) | E::UnwrapOr(a, b) | E::Elvis(a, b, _) => vec![&**a, &**b],
        E::Some(x) | E::OnConnection(_, x) => vec![&**x],
        E::App(a) => match &**a {
            AppE::MatchSome { some, none, .. } => vec![some, none],
            AppE::Widen(x, _) => vec![&**x],
            AppE::OptChain { body, .. } | AppE::OptThen { body, .. } => vec![&**body],
            AppE::Php { args, .. } => args.first().into_iter().collect(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// The variables an upsert binds that the body makes JSON: whether the call created the model
/// decides what the JSON shows.
pub(super) fn upserts_shown(body: &[Stmt]) -> BTreeSet<String> {
    let (mut bound, mut set, mut shown) = (BTreeSet::new(), Vec::new(), BTreeSet::new());
    let mut show = |e: &Expr| {
        if let Expr::Var(v) = e {
            shown.insert(v.clone());
        }
    };
    for s in body {
        php::visit_stmt(s, &mut |e| match e {
            Expr::Assign { target, value, .. } => {
                if let Expr::Var(v) = &**target {
                    set.push(v.clone());
                    if let Expr::MethodCall { method, .. } | Expr::StaticCall { method, .. } =
                        &**value
                        && matches!(method.as_str(), "firstOrCreate" | "updateOrCreate")
                    {
                        bound.insert(v.clone());
                    }
                }
            }
            Expr::Array(items) => items.iter().for_each(|i| show(&i.value)),
            Expr::MethodCall { method, args, .. } if method == "json" => {
                args.iter().for_each(|a| show(&a.value));
            }
            _ => {}
        });
        returned(s, &mut show);
    }
    bound
        .into_iter()
        .filter(|v| shown.contains(v) && set.iter().filter(|x| *x == v).count() == 1)
        .collect()
}

fn returned(s: &Stmt, f: &mut dyn FnMut(&Expr)) {
    match s {
        Stmt::Return(_, Some(e)) => f(e),
        Stmt::If {
            branches,
            otherwise,
            ..
        } => {
            for (_, b) in branches {
                b.iter().for_each(|s| returned(s, f));
            }
            if let Some(b) = otherwise {
                b.iter().for_each(|s| returned(s, f));
            }
        }
        Stmt::Foreach { body, .. } | Stmt::While { body, .. } | Stmt::Try { body, .. } => {
            body.iter().for_each(|s| returned(s, f));
        }
        _ => {}
    }
}

impl T<'_, '_> {
    /// How PHP holds a value given to a column, or why its JSON may differ from the row's.
    fn held_kind(
        &mut self,
        line: u32,
        m: &ir::Model,
        column: &str,
        value: &Expr,
    ) -> Result<(), String> {
        let marks = (
            self.json_gaps.borrow().len(),
            self.json_left_out.borrow().len(),
            self.json_extras.borrow().len(),
            self.json_uncast_time.borrow().len(),
            self.json_sqlite_dates.borrow().len(),
            self.sqlite_tiny_reads.borrow().len(),
        );
        let kind = self.raw_kind(line, m, column, value);
        // The value was translated for its type only.
        self.json_gaps.borrow_mut().truncate(marks.0);
        self.json_left_out.borrow_mut().truncate(marks.1);
        self.json_extras.borrow_mut().truncate(marks.2);
        self.json_uncast_time.borrow_mut().truncate(marks.3);
        self.json_sqlite_dates.borrow_mut().truncate(marks.4);
        self.sqlite_tiny_reads.borrow_mut().truncate(marks.5);
        match kind {
            // Shown as the request sent it, or only as the row gives it back.
            Err(_) if self.held_converted(line, m, column, value) => Ok(()),
            kind => kind.map(|_| ()),
        }
    }

    /// Whether the column takes the value by a conversion of its own (`body_number.rs`).
    fn held_converted(&mut self, line: u32, m: &ir::Model, column: &str, value: &Expr) -> bool {
        let Some(f) = m.fields.iter().find(|f| column_of(f) == column).cloned() else {
            return false;
        };
        let mark = self.gaps.len();
        let probe = self.expr(line, value);
        self.gaps.truncate(mark);
        probe.is_some_and(|(_, ty)| self.converts(m, &f, &ty))
    }

    /// The attributes a create of `m` leaves: `items` filled in order (a key given again keeps
    /// its place), the foreign keys a relation sets (`fk`, fields), then `performInsert()`'s.
    pub(super) fn held_after_create(
        &mut self,
        line: u32,
        m: &ir::Model,
        items: &[&php::ArrayItem],
        fk: &[String],
        found: bool,
    ) -> Held {
        let mut why = None;
        if self.model_has_default_attributes(&m.class) {
            why = Some("the model's `$attributes` defaults come before the given ones".to_owned());
        }
        let mut columns: Vec<String> = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let Some(Expr::Str(k)) = &item.key else {
                why.get_or_insert_with(|| "a computed key".to_owned());
                continue;
            };
            // Only the last value given for a key counts.
            if !items[i + 1..].iter().any(|x| x.key == item.key)
                && let Err(w) = self.held_kind(line, m, k, &item.value)
            {
                why.get_or_insert(w);
            }
            if !columns.contains(k) {
                columns.push(k.clone());
            }
        }
        let mut add = |c: String| {
            if !columns.contains(&c) {
                columns.push(c);
            }
        };
        for f in fk {
            add(column_of_name(m, f));
        }
        let key = m.fields.iter().find(|f| f.name == "id" || f.key);
        let counts =
            key.is_some_and(|k| matches!(k.ty, FieldType::I64 | FieldType::I32 | FieldType::I16));
        if let Some(k) = key
            && !counts
        {
            let c = k.column.clone().unwrap_or_else(|| k.name.clone());
            match self.unique_ids(&m.class) {
                Ok(true) => add(c),
                Ok(false) if items.iter().any(|i| i.key == Some(Expr::Str(c.clone()))) => {}
                Ok(false) => {
                    why.get_or_insert_with(|| format!("where `{c}` comes from"));
                }
                Err(w) => {
                    why.get_or_insert(w);
                }
            }
        }
        for ts in ["updated_at", "created_at"] {
            if m.stamps(ts) {
                add(ts.to_owned());
            }
        }
        if let Some(k) = key
            && counts
        {
            add(k.column.clone().unwrap_or_else(|| k.name.clone()));
        }
        Held {
            model: m.name.clone(),
            columns,
            why,
            found,
            sent: Vec::new(),
            moved: Vec::new(),
            given: Vec::new(),
        }
    }

    /// Whether PHP gives a new model of the class its key (`HasUuids`, `HasUlids`,
    /// `HasVersion4Uuids`: `Model::setUniqueIds()`, before the timestamps). `Err`: the class says
    /// more about it.
    fn unique_ids(&self, class: &str) -> Result<bool, String> {
        let Some((_, parsed)) = self.app().and_then(|a| a.facts.class(class)) else {
            return Err("its class isn't found".to_owned());
        };
        let Some(c) = parsed.class(class) else {
            return Err("its class isn't found".to_owned());
        };
        let facts = self.app().ok_or("outside the app")?.facts;
        for name in ["uniqueIds", "newUniqueId", "usesUniqueIds"] {
            let method = hooks::Member::Method(name);
            let found = hooks::find(facts, class, method, hooks::MODEL);
            if let hooks::Found::Own(_) = found {
                return Err("the model's own unique ids".to_owned());
            }
            if let Some(why) = found.elsewhere(method) {
                return Err(why);
            }
        }
        let app_parent = c
            .extends
            .as_deref()
            .is_some_and(|p| p.trim_start_matches('\\').starts_with("App\\"));
        let gives = |t: &str| {
            matches!(
                t.trim_start_matches('\\'),
                "Illuminate\\Database\\Eloquent\\Concerns\\HasUuids"
                    | "Illuminate\\Database\\Eloquent\\Concerns\\HasUlids"
                    | "Illuminate\\Database\\Eloquent\\Concerns\\HasVersion4Uuids"
                    | "Illuminate\\Database\\Eloquent\\Concerns\\HasVersion7Uuids"
            )
        };
        let has = c.traits.iter().any(|t| gives(t));
        if !has && hooks::lineage(facts, class).iter().any(|t| gives(t)) {
            return Err("a key that a trait of its trait, or of its parent, gives".to_owned());
        }
        if !has && app_parent {
            return Err("a key its parent class may give".to_owned());
        }
        Ok(has)
    }

    /// What PHP's model holds of `v`; `None`: every column, a row the body read.
    pub(super) fn held_by(&self, v: &E) -> Option<Held> {
        match v {
            E::Var(name, _) => self
                .created
                .get(&names::ident(name))
                .map(|(h, _)| h.clone()),
            E::Load { value, .. } => self.held_by(value),
            E::App(a) => match &**a {
                AppE::ViewLoad { value, .. } => self.held_by(value),
                AppE::Create { held, .. } => held.clone(),
                AppE::Upsert(u) => u.held.clone(),
                AppE::Call { function, args, .. } => {
                    let loads = self.app()?.loads_of(function)?;
                    if let Some(h) = loads.created {
                        return Some(h);
                    }
                    if !loads.returns_param {
                        return None;
                    }
                    args.iter().find_map(|x| {
                        let v = match x {
                            E::App(r) => match &**r {
                                AppE::RefMut { var, model } => {
                                    &E::Var(var.clone(), Ty::Model(model.clone()))
                                }
                                _ => x,
                            },
                            _ => x,
                        };
                        let mut h = self.held_by(v)?;
                        h.why = Some(format!("`{function}()` returns it"));
                        Some(h)
                    })
                }
                _ => self.held_choice(v),
            },
            _ => self.held_choice(v),
        }
    }

    /// A value chosen from several (`$found ?? Model::create(..)`), one of them created here.
    fn held_choice(&self, v: &E) -> Option<Held> {
        let from = choices(v);
        let mut held = from.iter().find_map(|x| self.held_by(x))?;
        if from.len() > 1 {
            held.why = Some("created in one case only".to_owned());
        }
        Some(held)
    }

    /// Whether the request created `v` ([`Recent`]).
    pub(super) fn recent_of(&self, v: &E) -> Recent {
        match v {
            E::Var(name, _) => self
                .recent
                .get(&names::ident(name))
                .copied()
                .unwrap_or_default(),
            E::Load { value, .. } => self.recent_of(value),
            E::App(a) => match &**a {
                AppE::ViewLoad { value, .. } => self.recent_of(value),
                AppE::Create { .. } => Recent::Yes,
                AppE::Upsert(_) => Recent::Maybe,
                AppE::RefMut { var, .. } => self
                    .recent
                    .get(&names::ident(var))
                    .copied()
                    .unwrap_or_default(),
                AppE::Call { function, args, .. } => {
                    let Some(loads) = self.app().and_then(|a| a.loads_of(function)) else {
                        return Recent::No;
                    };
                    let given = args.iter().any(|x| self.recent_of(x) != Recent::No);
                    if loads.returns_param && given {
                        Recent::Maybe
                    } else {
                        loads.recent
                    }
                }
                _ => self.recent_choice(v),
            },
            _ => self.recent_choice(v),
        }
    }

    fn recent_choice(&self, v: &E) -> Recent {
        choices(v)
            .into_iter()
            .map(|x| self.recent_of(x))
            .reduce(Recent::or)
            .unwrap_or_default()
    }

    /// The status PHP's router gives a returned model.
    pub(super) fn model_status(&mut self, line: u32, v: &E) -> Option<u16> {
        match self.recent_of(v) {
            Recent::No => Some(200),
            Recent::Yes => Some(201),
            Recent::Maybe => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    CREATED_STATUS,
                    "PHP answers 201 with a model the request created and 200 with a row it found"
                        .to_owned(),
                );
                None
            }
        }
    }

    /// `$name = v`: whether the variable's model is one the body created.
    pub(super) fn hold(&mut self, name: &str, v: &E) {
        let mut held = self.held_by(v);
        if let (Some(h), E::Var(..)) = (&mut held, v) {
            h.why = Some("it has two names".to_owned());
        }
        self.hold_as(name, held, self.recent_of(v));
    }

    /// The variable `$name` is given a model the body created, or another value.
    pub(super) fn hold_as(&mut self, name: &str, held: Option<Held>, recent: Recent) {
        let name = names::ident(name);
        let scope = self.scopes.last().copied().unwrap_or(0);
        let before = self.set_in.insert(name.clone(), scope);
        let was = self.recent.get(&name).copied().unwrap_or_default();
        let other = before.is_some_and(|b| b != scope);
        self.recent
            .insert(name.clone(), if other { was.or(recent) } else { recent });
        match held {
            Some(mut h) => {
                if before.is_some_and(|b| b != scope) {
                    h.why = Some("the variable is set in two branches".to_owned());
                }
                self.created.insert(name, (h, scope));
            }
            None if before.is_some_and(|b| b != scope) => {
                if let Some((h, _)) = self.created.get_mut(&name) {
                    h.why = Some("the variable is set in two branches".to_owned());
                }
            }
            None => {
                self.created.remove(&name);
            }
        }
    }

    /// A model `firstOrNew()` gave: new or a row, its attributes set one by one.
    pub(super) fn hold_draft(&mut self, name: &str, model: &str) {
        let held = Held {
            model: model.to_owned(),
            columns: Vec::new(),
            why: Some("`firstOrNew()` gave it".to_owned()),
            found: true,
            sent: Vec::new(),
            moved: Vec::new(),
            given: Vec::new(),
        };
        self.recent.insert(names::ident(name), Recent::Maybe);
        self.created.insert(names::ident(name), (held, 0));
    }

    /// After a statement: the attributes it set on a model the body created.
    pub(super) fn held_stmt(&mut self, s: &Stmt, out: &[S]) {
        if self.created.is_empty() {
            return;
        }
        let Stmt::Expr(line, e) = s else {
            return;
        };
        // The columns PHP's statement sets on `$var`, with their values.
        let mut sets: Vec<(String, Option<Expr>)> = Vec::new();
        let var = match e {
            Expr::Assign { target, value, op } => match &**target {
                Expr::Prop { object, name, .. } => {
                    let plain = *op == php::AssignOp::Assign;
                    sets.push((name.clone(), plain.then(|| (**value).clone())));
                    Some(&**object)
                }
                _ => None,
            },
            Expr::MethodCall {
                object,
                method,
                args,
                ..
            } => match (method.as_str(), Expr::positional(args, 0)) {
                ("update", Some(Expr::Array(items))) if !items.iter().any(|i| i.spread) => {
                    for i in items {
                        if let Some(Expr::Str(k)) = &i.key {
                            sets.push((k.clone(), Some(i.value.clone())));
                        }
                    }
                    Some(&**object)
                }
                // The keys of an array the body holds: which of them were sent isn't known here.
                ("update", Some(_)) => {
                    if let Expr::Var(v) = &**object
                        && let Some((h, _)) = self.created.get_mut(&names::ident(v))
                    {
                        h.why
                            .get_or_insert_with(|| "an array the body holds fills it".to_owned());
                    }
                    None
                }
                ("increment" | "decrement", Some(Expr::Str(k))) => {
                    sets.push((k.clone(), None));
                    Some(&**object)
                }
                ("save" | "refresh", None) => Some(&**object),
                _ => None,
            },
            _ => None,
        };
        let var = match var {
            Some(Expr::Var(v)) => names::ident(v),
            _ => String::new(),
        };
        let scope = self.scopes.last().copied().unwrap_or(0);
        if let Some((held, at)) = self.created.get(&var).cloned() {
            if matches!(e, Expr::MethodCall { method, .. } if method == "refresh") {
                if at == scope {
                    self.created.remove(&var);
                } else if let Some((h, _)) = self.created.get_mut(&var) {
                    h.why = Some("it is read again in a branch".to_owned());
                }
                return;
            }
            let Some(m) = self.app().and_then(|a| a.model(&held.model)).cloned() else {
                return;
            };
            let mut held = held;
            for (column, value) in sets {
                // What `fill()` drops isn't set; an assignment sets any column.
                if matches!(e, Expr::MethodCall { method, .. } if method == "update")
                    && m.writes.fill(&column) == crate::model_writes::Fill::Dropped
                {
                    continue;
                }
                if let Some(v) = value
                    && let Err(w) = self.held_kind(*line, &m, &column, &v)
                {
                    held.why.get_or_insert(w);
                }
                if held.sent.iter().any(|(c, _)| *c == column) {
                    held.why.get_or_insert_with(|| {
                        format!("`{column}`, which the request may leave out, is set later")
                    });
                }
                if !held.columns.contains(&column) {
                    if at != scope {
                        held.why
                            .get_or_insert_with(|| format!("`{column}` is set in a branch"));
                    }
                    held.columns.push(column);
                }
            }
            self.created.insert(var.clone(), (held, at));
        }
        // Any other write the translation made.
        for x in out {
            let S::App(a) = x else { continue };
            let (AppS::Write { var: v, .. }
            | AppS::SetField { var: v, .. }
            | AppS::Save { var: v, .. }
            | AppS::Fill { var: v, .. }) = &**a
            else {
                continue;
            };
            let v = names::ident(v);
            if v != var
                && let Some((h, _)) = self.created.get_mut(&v)
            {
                h.why
                    .get_or_insert_with(|| "a statement that writes it".to_owned());
            }
        }
    }

    /// A model passed to one of the app's functions: what the function does with it that PHP's
    /// model answers another way.
    pub(super) fn held_passed(
        &mut self,
        param: &super::app::FnParam,
        f: &super::app::AppFn,
        v: &E,
    ) {
        let name = names::ident(&param.name);
        let var = match v {
            E::Var(x, _) => Some(names::ident(x)),
            E::App(a) => match &**a {
                AppE::RefMut { var, .. } => Some(names::ident(var)),
                _ => None,
            },
            _ => None,
        };
        let held = match &var {
            Some(x) => self.created.get(x).map(|(h, _)| h.clone()),
            None => self.held_by(v),
        };
        let Some(held) = held else {
            // This body's own parameter, perhaps: its callers are told.
            if let Some(x) = var
                && f.loads.shown.contains(&name)
            {
                self.shown.borrow_mut().insert(x);
            }
            return;
        };
        if f.loads.shown.contains(&name) {
            self.json_extras.borrow_mut().push((
                CREATED_JSON,
                format!("`{}`: `{}` makes it JSON", held.model, f.key),
            ));
        }
        for read in f.loads.params.get(&name).into_iter().flatten() {
            self.held_read(&held, read);
        }
        if param.by_ref
            && let Some(x) = var
            && let Some((h, _)) = self.created.get_mut(&x)
        {
            h.why
                .get_or_insert_with(|| format!("`{}` writes it", f.key));
        }
    }

    /// A read of `column` on a created model: null in PHP when the create wasn't given it, and
    /// the table's default in the row.
    fn held_read(&self, held: &Held, column: &str) {
        let Some(m) = self.app().and_then(|a| a.model(&held.model)) else {
            return;
        };
        let sent = held.sent.iter().any(|(c, _)| c == column);
        if held.columns.is_empty() || (held.columns.iter().any(|c| c == column) && !sent) {
            return;
        }
        let set_by_table = m
            .fields
            .iter()
            .any(|f| f.has_default && f.column.as_deref().unwrap_or(&f.name) == column);
        if set_by_table {
            self.json_extras.borrow_mut().push((
                CREATED_READ,
                format!(
                    "`{}::{column}`: null in PHP, the table's default here",
                    m.name
                ),
            ));
        }
    }

    /// A model given to a view: the columns it reads, by any name it reads in it, and all of them
    /// where it calls one of the model's methods (`called`).
    pub(super) fn held_shown(&self, of: &E, props: &BTreeSet<String>, called: bool) {
        let Some(held) = self.held_by(of) else {
            return;
        };
        let Some(m) = self.app().and_then(|a| a.model(&held.model)) else {
            return;
        };
        for column in m.fields.iter().map(column_of) {
            if called || props.contains(column) {
                self.held_read(&held, column);
            }
        }
    }

    /// Whether PHP's `$x->column` is null as the create that made `$x` wasn't given the column,
    /// whatever the table's default put in the row.
    pub(super) fn held_null(&self, of: &E, column: &str) -> bool {
        let Some(held) = self.held_by(of) else {
            return false;
        };
        let is_column = self
            .app()
            .and_then(|a| a.model(&held.model))
            .is_some_and(|m| m.fields.iter().any(|f| column_of(f) == column));
        is_column
            && held.why.is_none()
            && !held.found
            && !held.columns.is_empty()
            && !held.columns.iter().any(|c| c == column)
    }

    /// `$x->column`, `of` the translated `$x`.
    pub(super) fn held_field(&self, of: &E, column: &str) {
        if let Some(h) = self.held_by(of) {
            self.held_read(&h, column);
        }
    }

    /// A created model's JSON as PHP's; `None`: the ordinary one (with the statement's gap, when
    /// what PHP holds isn't known).
    pub(super) fn held_json(&self, v: &E, ty: &Ty) -> Option<E> {
        if !matches!(ty, Ty::Model(_) | Ty::OptModel(_)) {
            return None;
        }
        let Some(held) = self.held_by(v) else {
            let var = match v {
                E::Load { value, .. } => value,
                other => other,
            };
            if let E::Var(x, _) = var {
                self.shown.borrow_mut().insert(names::ident(x));
            }
            return None;
        };
        let gap = |why: String| {
            self.json_extras
                .borrow_mut()
                .push((CREATED_JSON, format!("`{}`: {why}", held.model)));
            None
        };
        if let Some(why) = &held.why {
            return gap(why.clone());
        }
        if matches!(ty, Ty::OptModel(_)) {
            return gap("it may be null".to_owned());
        }
        let m = self.app()?.model(&held.model)?;
        let left = m
            .fields
            .iter()
            .filter(|f| !f.hidden)
            .map(|f| f.column.clone().unwrap_or_else(|| f.name.clone()))
            .filter(|c| !held.columns.contains(c))
            .collect();
        let mut of = v.clone();
        let mut when = None;
        if held.found {
            match &mut of {
                E::Var(x, _) => match self.created_vars.get(x.as_str()) {
                    Some(Some(flag)) => when = Some(E::Var(flag.clone(), Ty::Bool)),
                    _ => return gap("whether it was created isn't known here".to_owned()),
                },
                E::App(a) => match &mut **a {
                    AppE::Upsert(u) => u.with_created = true,
                    _ => return gap("whether it was created isn't known here".to_owned()),
                },
                _ => return gap("whether it was created isn't known here".to_owned()),
            }
        }
        Some(E::App(Box::new(AppE::Held {
            of: Box::new(of),
            columns: held.columns.clone(),
            left,
            when: when.map(Box::new),
            sent: held.sent.clone(),
            moved: held.moved.clone(),
        })))
    }

    /// `return v;` of one of the app's functions.
    pub(super) fn held_return(&mut self, v: &E) {
        let mut held = self.held_by(v);
        if let Some(h) = &mut held
            && !h.sent.is_empty()
        {
            // The caller has no such request variable.
            h.why
                .get_or_insert_with(|| "keys the request may leave out".to_owned());
        }
        self.returns_held.push(held);
        self.returns_recent.push(self.recent_of(v));
        self.returns_order.push(self.load_order(v));
        if let E::Var(x, _) = v {
            self.returns_vars.insert(names::ident(x));
        }
    }

    /// What the function returns, for its callers: a created model, one of its parameters.
    pub(super) fn held_loads(
        &self,
        params: &[super::app::FnParam],
        loads: &mut super::loads::Loads,
    ) {
        loads.shown = self.shown.borrow().clone();
        loads.returns_param = params
            .iter()
            .any(|p| self.returns_vars.contains(&names::ident(&p.name)));
        loads.recent = self
            .returns_recent
            .iter()
            .copied()
            .reduce(Recent::or)
            .unwrap_or_default();
        loads.created = one_held(&self.returns_held, "function");
        loads.order_shown = self.order_shown.borrow().clone();
        loads.order = match self.returns_order.as_slice() {
            [] => Some(Vec::new()),
            [first, rest @ ..] if rest.iter().all(|o| o == first) => first.clone(),
            _ => None,
        };
    }
}

/// The created model the `return`s of a function or a closure give.
pub(super) fn one_held(returns: &[Option<Held>], of: &str) -> Option<Held> {
    let first = returns.first()?;
    let same = returns.iter().all(|h| h == first);
    match first {
        Some(h) if same => Some(Held {
            why: h.why.clone().or_else(|| {
                h.found
                    .then(|| format!("the {of} that found or created it"))
            }),
            ..h.clone()
        }),
        _ => returns.iter().flatten().next().map(|h| Held {
            why: Some(format!("the {of} returns it on one path only")),
            ..h.clone()
        }),
    }
}
