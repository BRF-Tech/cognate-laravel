//! The writes a request may make and still be PHP's from the start (`effects.rs`): one `UPDATE`
//! without events that sets nothing but the clock's time on a row the request read, such as
//! `$key->forceFill(['last_used_at' => now()])->saveQuietly()`. PHP makes the same one again.
//!
//! PHP must not see that it was made: no code of a route that makes it may read those columns, by
//! name or with the whole model. A route whose code isn't known to the end may. The columns are
//! looked for in the code's text, so one of the same name on another model keeps the write too.

use std::collections::BTreeSet;

use crate::body::app::{AppE, AppS};
use crate::body::walk::{Visit, each_call_in_stmts};
use crate::body::{E, S, Ty};
use crate::ir::{App, Model};
use crate::late::{self, Step};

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

/// The writes of the app that leave nothing PHP would see.
pub fn found(app: &App) -> BTreeSet<Write> {
    let mut proven = BTreeSet::new();
    let mut seen_by_php = BTreeSet::new();
    late::visit_routes(app, |_, module, function, r, _| {
        let Some((_, t)) = late::translated_handler(app, module, function) else {
            return;
        };
        let mut reach = Reach::of(app);
        for m in late::translated_middleware(app, r) {
            reach.add(m.body.as_deref().unwrap_or_default());
        }
        reach.add(&t.stmts);
        for write in reach.writes() {
            if reach.keeps(&write) {
                proven.insert(write);
            } else {
                seen_by_php.insert(write);
            }
        }
    });
    proven.difference(&seen_by_php).cloned().collect()
}

/// The code a route may run.
struct Reach<'a> {
    app: &'a App,
    bodies: Vec<&'a [S]>,
    names: BTreeSet<String>,
    /// All of it is known.
    whole: bool,
}

impl<'a> Reach<'a> {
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
    fn keeps(&self, write: &Write) -> bool {
        let (name, columns) = write;
        let Some(model) = self.app.models.iter().find(|m| m.name == *name) else {
            return false;
        };
        self.whole
            && !model.pinned
            && !model.central
            && !model.authenticatable
            && !columns.iter().any(|c| self.names_column(write, c))
            && !self.names_relation(model)
            && self.only_parts(name)
    }

    /// Whether the code names the column anywhere but where it is written.
    fn names_column(&self, write: &Write, column: &str) -> bool {
        let count = |text: String| text.matches(column).count();
        let mut own = 0;
        self.each(&mut |v| {
            if let Visit::Stmt(s) = v
                && clock_write(s).as_ref() == Some(write)
            {
                own += count(format!("{s:?}"));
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

    /// Whether the code takes only parts of the model wherever it has one: a field, whether it is
    /// null, the row of another model it names. Anything else may show all of it.
    fn only_parts(&self, name: &str) -> bool {
        let is = |e: &E| usize::from(is_model(e, name));
        let (mut all, mut parts) = (0, 0);
        self.each(&mut |v| match v {
            Visit::Expr(e) => {
                all += is(e);
                parts += part_of(e).map_or(0, |x| x.iter().map(|x| is(x)).sum());
            }
            Visit::Stmt(s) => {
                parts += match s {
                    S::Let { value, .. }
                    | S::Assign { value, .. }
                    | S::LetSome { value, .. }
                    | S::SetAttribute(_, value, _) => is(value),
                    S::App(a) => match &**a {
                        AppS::LetCreated { value, .. } => is(value),
                        _ => 0,
                    },
                    _ => 0,
                };
            }
            _ => {}
        });
        all == parts
    }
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
