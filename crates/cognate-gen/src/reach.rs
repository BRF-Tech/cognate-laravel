//! The code a route may run, and which columns it looks at.
//!
//! PHP casts a stored date or JSON when the code asks for the column. The generated code reads it
//! with the row, so a value it can't hold stops it earlier. Where the whole route is known never to
//! look at the column, by name or with the whole model, in a middleware, the handler, a view, an
//! observer or a job, that stop isn't PHP's (`open_stops.rs`). The columns are looked for in the
//! code's text, so one of the same name on another model counts as looked at too, unless a query
//! only names it or the clock's time is written there.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::body::app::{AppE, AppS};
use crate::body::walk::{Visit, each_call_in_stmts};
use crate::body::{E, S, Ty};
use crate::ir::{App, Model, Relation, Route};
use crate::late::{self, Step};

/// The code a route may run.
pub(crate) struct Reach<'a> {
    app: &'a App,
    bodies: Vec<&'a [S]>,
    names: BTreeSet<String>,
    /// All of it is known.
    whole: bool,
}

impl<'a> Reach<'a> {
    /// All of the route `r`, whose handler's body is `body`.
    pub(crate) fn route(app: &'a App, r: &'a Route, body: &'a [S]) -> Self {
        let mut reach = Self::of(app);
        for m in late::translated_middleware(app, r) {
            reach.add(m.body.as_deref().unwrap_or_default());
        }
        reach.add(body);
        reach.whole &= !late::has_untranslated_middleware(app, r);
        reach
    }

    fn of(app: &'a App) -> Self {
        Self {
            app,
            bodies: Vec::new(),
            names: BTreeSet::new(),
            whole: true,
        }
    }

    fn add(&mut self, body: &'a [S]) {
        self.bodies.push(body);
        let mut called = Vec::new();
        each_call_in_stmts(body, &mut |v| {
            if matches!(v, Visit::Stmt(S::NotTranslated(_))) {
                self.whole = false;
            }
            if let Some(step @ (Step::Call(_) | Step::Job(_))) = crate::body::step_of(v) {
                called.push(step);
            }
        });
        for step in called {
            match step {
                Step::Call(name) if self.names.insert(format!("fn {name}")) => {
                    let f = self.app.app_fns.iter().find(|f| f.rust == name);
                    match f.map(|f| (&f.body, &f.cut)) {
                        Some((Ok(body), None)) => self.add(body),
                        _ => self.whole = false,
                    }
                }
                Step::Job(name) if self.names.insert(format!("job {name}")) => {
                    let j = self.app.jobs.iter().find(|j| j.name == name);
                    match j.and_then(|j| Some((j.body.as_ref()?, &j.failed))) {
                        Some((body, failed)) => {
                            self.add(body);
                            if let Some((_, body)) = failed {
                                self.add(body);
                            }
                        }
                        None => self.whole = false,
                    }
                }
                _ => {}
            }
        }
    }

    fn each(&self, f: &mut dyn FnMut(Visit<'_>)) {
        for body in &self.bodies {
            each_call_in_stmts(body, f);
        }
    }

    /// Whether the code may look at what a row read from the database holds in `column`. The
    /// column's name in a query's conditions and order, and a time written there, don't.
    pub(crate) fn takes(&self, model: &Model, column: &str) -> bool {
        !self.whole
            || self.compares(&model.name, column)
            || self.names(&model.name, column)
            || self.names_relation(model)
            || self.shown_or_checked(model, column)
            || !self.only_parts(&model.name)
    }

    /// Whether the code may load the relation of that name, which `refresh()` then loads again.
    pub(crate) fn loads(&self, r: &Relation) -> bool {
        let text = format!("{:?}", self.bodies);
        !self.whole
            || text.contains(&format!("{:?}", r.field))
            || text.contains(&format!("{:?}", r.php_name))
    }

    /// Whether a write of a row that was read compares the column with what it held: `save()` sends
    /// only what changed, and asks so of each attribute that was set, `updated_at` too.
    fn compares(&self, name: &str, column: &str) -> bool {
        let stamp = column == "updated_at";
        let mut found = false;
        self.each(&mut |v| {
            found |= match v {
                Visit::Expr(E::App(a)) => matches!(
                    &**a,
                    AppE::Upsert(u) if u.model == name && u.update
                        && (stamp && u.touch.is_some() || u.values.iter().any(|(c, _)| c == column))
                ),
                // Whose row it is isn't always known.
                Visit::Stmt(S::Update { fields, model, .. }) => {
                    model.as_ref().is_none_or(|m| m == name)
                        && (stamp || fields.iter().any(|(c, _)| c == column))
                }
                Visit::Stmt(S::App(a)) => match &**a {
                    AppS::Save {
                        model,
                        fields,
                        touch,
                        ..
                    } => {
                        model == name
                            && (stamp && touch.is_some() || fields.iter().any(|(c, _)| c == column))
                    }
                    AppS::Fill {
                        model, sets, touch, ..
                    } => {
                        model == name
                            && (stamp && touch.is_some() || sets.iter().any(|(c, ..)| c == column))
                    }
                    AppS::DraftSave(d) => {
                        d.model == name
                            && (stamp && d.touch.is_some()
                                || d.compare.iter().any(|(c, _)| c == column))
                    }
                    AppS::Write { model, sets, .. } => {
                        model == name && sets.iter().any(|(c, ..)| c == column)
                    }
                    _ => false,
                },
                _ => false,
            };
        });
        found
    }

    /// Whether the code names the column anywhere but where a query compares or sorts by it, where
    /// the clock's time is written, or on another model than `name`.
    fn names(&self, name: &str, column: &str) -> bool {
        let count = |text: String| text.matches(column).count();
        let mut own = 0;
        // Each place once: what is counted twice would hide a read.
        let mut places = BTreeSet::new();
        self.each(&mut |v| {
            let place = match v {
                Visit::Stmt(s) => (0, std::ptr::from_ref(s).cast::<()>()),
                Visit::Query(q) => (1, std::ptr::from_ref(q).cast::<()>()),
                Visit::Expr(e) => (2, std::ptr::from_ref(e).cast::<()>()),
                _ => return,
            };
            let names = match v {
                Visit::Query(q) => count(clauses(&q.filters, &q.groups, &q.order)),
                Visit::Expr(E::Query { filters, order, .. }) => count(clauses(filters, &[], order)),
                Visit::Expr(e) if others_field(e, name) == Some(column) => 1,
                _ => stamps(v).map_or(0, count),
            };
            if names > 0 && places.insert(place) {
                own += names;
            }
        });
        let all: usize = self.bodies.iter().map(|b| count(format!("{b:?}"))).sum();
        let mut services = false;
        self.each(&mut |v| {
            services |= matches!(v, Visit::Service(_));
        });
        all != own || services && count(format!("{:?}", self.app.services)) != 0
    }

    /// Whether the code names a relation whose rows are the model's.
    fn names_relation(&self, model: &Model) -> bool {
        let relations = self.app.models.iter().flat_map(|m| &m.relations);
        let mut to = relations.filter(|r| r.target == model.name || r.morph_field.is_some());
        let text = format!("{:?}", self.bodies);
        to.any(|r| {
            text.contains(&format!("{:?}", r.field)) || text.contains(&format!("{:?}", r.php_name))
        })
    }

    /// Whether a view, the app's error answers or its rules may read the column. What a view reads
    /// isn't followed: any of the app's views counts for a route that renders one.
    fn shown_or_checked(&self, model: &Model, column: &str) -> bool {
        let mut renders = false;
        self.each(&mut |v| {
            renders |= matches!(v, Visit::View(_) | Visit::ViewComputed { .. });
        });
        let mut names = vec![column];
        if format!("{:?}", self.app.error_render).contains(column) {
            return true;
        }
        let rules = |text: &str| text.contains(&model.table) && text.contains(column);
        if self.app.inputs.iter().any(|i| rules(&format!("{i:?}"))) {
            return true;
        }
        for m in &self.app.models {
            for r in &m.relations {
                if r.target == model.name || r.morph_field.is_some() {
                    names.extend([r.field.as_str(), r.php_name.as_str()]);
                }
            }
        }
        let views = &self.app.views;
        renders
            && views
                .iter()
                .any(|(_, t)| names.iter().any(|n| t.contains(n)))
    }

    /// Whether the code takes only parts of the model wherever it has one: a field, whether it is
    /// null, the row of another model it names. Anything else may show all of it.
    fn only_parts(&self, name: &str) -> bool {
        // By place: one part of the body may be visited twice.
        let mut all: BTreeSet<*const E> = BTreeSet::new();
        let mut parts: BTreeSet<*const E> = BTreeSet::new();
        self.each(&mut |v| match v {
            Visit::Expr(e) => {
                all.extend(is_model(e, name).then_some(std::ptr::from_ref(e)));
                let own = part_of(e).into_iter().flatten();
                parts.extend(own.map(std::ptr::from_ref));
            }
            Visit::Stmt(s) => parts.extend(
                match s {
                    S::Let { value, .. }
                    | S::Assign { value, .. }
                    | S::LetSome { value, .. }
                    | S::SetAttribute(_, value, _) => Some(value),
                    S::App(a) => match &**a {
                        AppS::LetCreated { value, .. } => Some(value),
                        _ => None,
                    },
                    _ => None,
                }
                .map(std::ptr::from_ref),
            ),
            _ => {}
        });
        all.is_subset(&parts)
    }
}

/// The columns a query's clauses name, not the values they are compared with.
fn clauses(
    filters: &[(String, &'static str, E)],
    groups: &[Vec<(String, &'static str, E)>],
    order: &[(String, bool)],
) -> String {
    let names = filters.iter().chain(groups.iter().flatten());
    let names = names.map(|(c, ..)| c).chain(order.iter().map(|(c, _)| c));
    names.fold(String::new(), |all, c| all + c + " ")
}

/// The text of the timestamps a write sets to the clock's time: their names and the times, nothing
/// the code computes, and the names of what a new row is given.
fn stamps(v: Visit<'_>) -> Option<String> {
    let mut out = String::new();
    let mut sent = Vec::new();
    let mut set = |column: &str, e: Option<&E>| {
        let time = match e {
            Some(E::Now) => true,
            Some(E::App(a)) => {
                matches!(&**a, AppE::Column { value, .. } if **value == E::Now)
            }
            _ => false,
        };
        if time {
            let _ = write!(out, "{column} {e:?} ");
        }
    };
    match v {
        Visit::Expr(E::App(a)) => match &**a {
            AppE::Create {
                model,
                fields,
                held,
                ..
            } => {
                fields.iter().for_each(|(c, e)| set(c, Some(e)));
                sent.extend(held.iter().filter(|h| h.model == *model));
            }
            AppE::Upsert(u) => {
                u.stamps.iter().for_each(|(c, e)| set(c, Some(e)));
                set("", u.touch.as_ref());
                sent.extend(u.held.iter().filter(|h| h.model == u.model));
            }
            _ => return None,
        },
        Visit::Stmt(S::App(a)) => match &**a {
            AppS::Fill { sets, touch, .. } => {
                sets.iter().for_each(|(c, e, _)| set(c, Some(e)));
                set("", touch.as_ref());
            }
            AppS::Save { touch, .. } => set("", touch.as_ref()),
            AppS::Write { sets, .. } => sets.iter().for_each(|(c, _, e)| set(c, Some(e))),
            AppS::DraftSave(d) => {
                d.stamps.iter().for_each(|(c, e)| set(c, Some(e)));
                set("", d.touch.as_ref());
            }
            _ => return None,
        },
        _ => return None,
    }
    for h in sent {
        let _ = write!(out, "{:?}", h.columns);
    }
    Some(out)
}

/// The field `e` reads of one row of another model than `name`.
fn others_field<'e>(e: &'e E, name: &str) -> Option<&'e str> {
    let (of, field) = match e {
        E::Field(of, field, _) => (of, field),
        E::App(a) => match &**a {
            AppE::OptField { of, field, .. } | AppE::MustField { of, field, .. } => (of, field),
            _ => return None,
        },
        _ => return None,
    };
    let of = match &**of {
        E::Some(of) => &**of,
        of => of,
    };
    let model = match of {
        E::Var(_, Ty::Model(model) | Ty::OptModel(model))
        | E::FindOrFail { model, .. }
        | E::Bind { model, .. } => model,
        E::App(a) => match &**a {
            AppE::Attribute {
                ty: Ty::Model(model) | Ty::OptModel(model),
                ..
            } => model,
            _ => return None,
        },
        _ => return None,
    };
    (model != name).then_some(field.as_str())
}

/// Whether `e` is a model of that name, or rows of it.
fn is_model(e: &E, name: &str) -> bool {
    let of = |ty: &Ty| format!("{ty:?}").contains(&format!("{name:?}"));
    match e {
        E::Var(_, ty) => of(ty),
        E::Some(x) | E::OnConnection(_, x) => is_model(x, name),
        E::FindOrFail { model, .. }
        | E::Find { model, .. }
        | E::Bind { model, .. }
        | E::All { model }
        | E::Query { model, .. }
        | E::FindJson { model, .. }
        | E::Load { model, .. } => model == name,
        E::App(a) => match &**a {
            AppE::Attribute { ty, .. } | AppE::NoneOf(ty) => of(ty),
            AppE::Query(q) => q.model == name,
            AppE::Upsert(u) => u.model == name,
            AppE::Fresh { model, .. } | AppE::Create { model, .. } => model == name,
            AppE::RefMut { model, .. } => model == name,
            AppE::Related { target, .. } => target == name,
            _ => false,
        },
        _ => false,
    }
}

/// What `e` takes a part of, or hands on as it is.
fn part_of(e: &E) -> Option<Vec<&E>> {
    Some(match e {
        E::Field(of, ..) | E::IsNull(of, _) | E::Some(of) | E::OnConnection(_, of) => vec![of],
        E::FieldIsNull { object, .. } => vec![object],
        E::Load { value, .. } => vec![value],
        E::App(a) => match &**a {
            AppE::Call { args, .. } => args.iter().collect(),
            AppE::OptField { of, .. }
            | AppE::MustField { of, .. }
            | AppE::Related { of, .. }
            | AppE::Fresh { of, .. }
            | AppE::OptChain { of, .. }
            | AppE::OptThen { of, .. } => vec![of],
            _ => return None,
        },
        _ => return None,
    })
}
