//! The writes a request may make and still be PHP's from the start (`effects.rs`): one `UPDATE`
//! without events that sets nothing but the clock's time on a row the request read, such as
//! `$key->forceFill(['last_used_at' => now()])->saveQuietly()`. PHP makes the same one again.
//!
//! PHP must not see that it was made: no code of the route PHP takes over may read those columns, by
//! name or with the whole model, in a middleware, the handler, a view, an observer or a job. A route
//! whose code isn't known to the end may. The columns are looked for in the code's text, so one of
//! the same name on another model counts as read too, unless it is only written there.
//!
//! Each route is judged alone, and each of its writes. Another route that only shows the time finds
//! the one of the first write or of the second, as with two requests PHP answers. The target marks
//! the route's requests with these writes, so any other write counts, whatever the route's code
//! turns out to do.
//!
//! What compares or sorts by the time is another matter, wherever it runs: `update keys set active
//! = 0 where last_used_at > $since`, between the two writes, turns off a key that PHP alone would
//! have used before or after. No route keeps such a write when any PHP code of the app may ask so
//! (`asked_columns.rs`). A client of the database that isn't the app isn't seen.
//!
//! A trigger would run twice. The database is asked for one when the write was made and PHP is about
//! to get the request (`php_touched.rs`); a schema that has one keeps the route here already.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::asked_columns::Source;
use crate::body::app::{AppE, AppS};
use crate::body::walk::{Visit, each_call_in_stmts};
use crate::body::{E, S, Ty};
use crate::facts::Facts;
use crate::ir::{App, MiddlewareRef, Model, Route};
use crate::late::{self, Step};
use crate::schema::DbSchema;

/// The model and the columns of such a write, `updated_at` among them.
pub type Write = (String, Vec<String>);

/// The write `s` is, if only the clock's time is written, without events.
pub fn clock_write(s: &S) -> Option<Write> {
    let S::App(a) = s else {
        return None;
    };
    let AppS::Fill {
        model,
        sets,
        touch,
        on_updated,
        changes: None,
        sent,
        quiet: true,
        ..
    } = &**a
    else {
        return None;
    };
    let clock = |e: &E| match e {
        E::Now => true,
        E::App(a) => matches!(&**a, AppE::Column { value, .. } if **value == E::Now),
        _ => false,
    };
    let only = on_updated.is_empty()
        && sent.is_empty()
        && sets.iter().all(|(_, e, _)| clock(e))
        && touch.as_ref().is_none_or(clock);
    let mut columns: Vec<String> = sets.iter().map(|(c, _, _)| c.clone()).collect();
    columns.extend(touch.iter().map(|_| "updated_at".to_owned()));
    columns.sort();
    only.then(|| (model.clone(), columns))
}

/// The writes PHP may make again, by the route that makes them (`connector::route_id`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Untraced(pub BTreeMap<String, BTreeSet<Write>>);

impl Untraced {
    /// Every write some route may leave to PHP to make again.
    pub fn writes(&self) -> BTreeSet<Write> {
        self.0.values().flatten().cloned().collect()
    }

    /// Whether PHP may make `write` again on the route `id`.
    pub fn may(&self, id: &str, write: &Write) -> bool {
        self.0.get(id).is_some_and(|writes| writes.contains(write))
    }
}

/// Sanctum's guard dates the token's row on every request it lets in.
pub fn token_use() -> Write {
    let columns = ["last_used_at", "updated_at"];
    let model = "PersonalAccessToken".to_owned();
    (model, columns.map(str::to_owned).to_vec())
}

/// Whether a route has that guard.
pub fn reads_token(r: &Route) -> bool {
    r.middleware.contains(&MiddlewareRef::AuthenticateToken)
}

/// How the generated code names a write.
pub fn named((model, columns): &Write) -> String {
    format!("{model}: {}", columns.join(", "))
}

/// The routes of the app that make such writes, with those that nothing of the route reads.
pub fn found(app: &App, db: &DbSchema, facts: &Facts) -> Untraced {
    let mut writes: BTreeMap<String, BTreeSet<Write>> = BTreeMap::new();
    let mut seen_by_php = BTreeSet::new();
    let mut source = None;
    let mut asked: BTreeMap<String, bool> = BTreeMap::new();
    late::visit_routes(app, |id, module, function, r, _| {
        let Some((_, t)) = late::translated_handler(app, module, function) else {
            return;
        };
        let mut reach = Reach::route(app, r, &t.stmts);
        reach.whole &= t.cut.is_none();
        let mut made = reach.writes();
        made.extend(reads_token(r).then(token_use));
        for write in made {
            let mut asks = |c: &String| {
                *asked
                    .entry(c.clone())
                    .or_insert_with(|| source.get_or_insert_with(|| Source::of(facts)).asks(c))
            };
            // A route registered twice is one the app takes for the other.
            let kept = if write == token_use() {
                reach.keeps_token(&write, db)
            } else {
                reach.keeps(&write, db)
            };
            if kept && !write.1.iter().any(&mut asks) {
                writes.entry(id.clone()).or_default().insert(write);
            } else {
                seen_by_php.insert((id.clone(), write));
            }
        }
    });
    for (id, write) in seen_by_php {
        if let Some(kept) = writes.get_mut(&id) {
            kept.remove(&write);
        }
    }
    writes.retain(|_, kept| !kept.is_empty());
    Untraced(writes)
}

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

    fn writes(&self) -> BTreeSet<Write> {
        let mut out = BTreeSet::new();
        self.each(&mut |v| {
            if let Visit::Stmt(s) = v {
                out.extend(clock_write(s));
            }
        });
        out
    }

    /// Whether nothing of the route reads what `write` writes.
    fn keeps(&self, write: &Write, db: &DbSchema) -> bool {
        let (name, columns) = write;
        let Some(model) = self.app.models.iter().find(|m| m.name == *name) else {
            return false;
        };
        self.whole
            && !model.pinned
            && !model.central
            && !model.authenticatable
            && !db.has_triggers(&model.table)
            && !columns.iter().any(|c| self.names_column(write, c))
            && !self.names_relation(model)
            && !self.shown_or_checked(model, columns)
            && self.only_parts(name)
    }

    /// The same for the row of Sanctum's token, which only a model of the app's own could read.
    fn keeps_token(&self, write: &Write, db: &DbSchema) -> bool {
        let table = "personal_access_tokens";
        self.whole
            && !db.has_triggers(table)
            && !self.app.models.iter().any(|m| m.table == table)
            && !self.names_column(write, "last_used_at")
    }

    /// Whether the code may look at what a row read from the database holds in `column`. The
    /// column's name in a query's conditions and order, and a time written there, don't.
    pub(crate) fn takes(&self, model: &Model, column: &str) -> bool {
        let column = column.to_owned();
        !self.whole
            || self.names(None, &model.name, &column)
            || self.names_relation(model)
            || self.shown_or_checked(model, std::slice::from_ref(&column))
            || !self.only_parts(&model.name)
    }

    /// Whether the code names the column anywhere but where it is written, on this model or on
    /// another one.
    fn names_column(&self, write: &Write, column: &str) -> bool {
        self.names(Some(write), &write.0, column)
    }

    /// The same for the model `name`. `None`: where any clock's time is written, or a query compares
    /// or sorts by it.
    fn names(&self, write: Option<&Write>, name: &str, column: &str) -> bool {
        let count = |text: String| text.matches(column).count();
        let mut own = 0;
        // Each place once: what is counted twice would hide a read.
        let mut places = BTreeSet::new();
        self.each(&mut |v| {
            let place = match v {
                Visit::Stmt(s) => std::ptr::from_ref(s).cast::<()>(),
                Visit::Expr(e) => std::ptr::from_ref(e).cast::<()>(),
                Visit::Query(q) if write.is_none() => std::ptr::from_ref(q).cast::<()>(),
                _ => return,
            };
            let names = match v {
                Visit::Stmt(s)
                    if clock_write(s).is_some_and(|w| write.is_none_or(|own| w == *own)) =>
                {
                    count(format!("{s:?}"))
                }
                Visit::Query(q) => count(clauses(&q.filters, &q.groups, &q.order)),
                Visit::Expr(E::Query { filters, order, .. }) if write.is_none() => {
                    count(clauses(filters, &[], order))
                }
                Visit::Expr(e) if others_field(e, name) == Some(column) => 1,
                _ => stamps(v, write.map(|w| w.0.as_str())).map_or(0, count),
            };
            let kind = match v {
                Visit::Stmt(_) => 0,
                Visit::Query(_) => 1,
                _ => 2,
            };
            if names > 0 && places.insert((place, kind)) {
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

    /// Whether a view, the app's error answers or its rules may read the columns. What a view reads
    /// isn't followed: any of the app's views counts for a route that renders one.
    fn shown_or_checked(&self, model: &Model, columns: &[String]) -> bool {
        let mut renders = false;
        self.each(&mut |v| {
            renders |= matches!(v, Visit::View(_) | Visit::ViewComputed { .. });
        });
        let mut names: Vec<&str> = columns.iter().map(String::as_str).collect();
        let errors = format!("{:?}", self.app.error_render);
        if names.iter().any(|n| errors.contains(n)) {
            return true;
        }
        let rules = |text: &str| {
            text.contains(&model.table) && columns.iter().any(|c| text.contains(c.as_str()))
        };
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

/// The text of the timestamps a write of another model than `name` sets to the clock's time: their
/// names and the times, nothing the code computes, and the names of what a new row is given.
/// `None`: a write of any model.
fn stamps(v: Visit<'_>, name: Option<&str>) -> Option<String> {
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
    let model = match v {
        Visit::Expr(E::App(a)) => match &**a {
            AppE::Create {
                model,
                fields,
                held,
                ..
            } => {
                fields.iter().for_each(|(c, e)| set(c, Some(e)));
                sent.extend(held.iter().filter(|h| h.model == *model));
                model
            }
            AppE::Upsert(u) => {
                u.stamps.iter().for_each(|(c, e)| set(c, Some(e)));
                set("", u.touch.as_ref());
                sent.extend(u.held.iter().filter(|h| h.model == u.model));
                &u.model
            }
            _ => return None,
        },
        Visit::Stmt(S::App(a)) => match &**a {
            AppS::Fill { model, touch, .. } | AppS::Save { model, touch, .. } => {
                set("", touch.as_ref());
                model
            }
            AppS::Write { model, sets, .. } => {
                sets.iter().for_each(|(c, _, e)| set(c, Some(e)));
                model
            }
            AppS::DraftSave(d) => {
                d.stamps.iter().for_each(|(c, e)| set(c, Some(e)));
                set("", d.touch.as_ref());
                &d.model
            }
            _ => return None,
        },
        _ => return None,
    };
    for h in sent {
        let _ = write!(out, "{:?}", h.columns);
    }
    (Some(model.as_str()) != name).then_some(out)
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
