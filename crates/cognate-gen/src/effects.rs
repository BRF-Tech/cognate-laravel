//! What a request may have done outside itself when its code answers 501, for the routes PHP can't
//! take over any more: a request that did nothing yet is PHP's from the start.
//!
//! A row written inside a transaction is undone with it, so it counts from the outermost commit
//! on. What PHP's session is given (a value, another ID) is kept with the response only, where the
//! `web` group holds that session; elsewhere it is sent. All else counts where it happens: a row outside a transaction or of another connection, a job, a request sent, a file,
//! the cache, a new session ID that drops the old one.

use std::collections::{BTreeMap, BTreeSet};

use crate::body::app::{AppE, AppS, QEnd};
use crate::body::console::ConsoleE;
use crate::body::login::LoginE;
use crate::body::session::SessionOp;
use crate::body::walk::{Visit, each_call, each_call_in_stmts};
use crate::body::worker::{WorkerE, WorkerS};
use crate::body::{E, S};
use crate::ir::{App, MiddlewareRef};
use crate::late::{self, Look, Step};
use crate::open_stops::Open;
use crate::reach::Reach;
use crate::sifted::Sift;

/// How far a request has come.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
struct State {
    /// Something outside it may be done.
    done: bool,
    /// Rows may be written that the open transaction still undoes.
    pending: bool,
    /// A transaction is open, and rows are written on its connection.
    open: bool,
}

impl State {
    fn or(self, other: Self) -> Self {
        Self {
            done: self.done || other.done,
            pending: self.pending || other.pending,
            open: self.open,
        }
    }

    fn after(&mut self, effect: Effect) {
        match effect {
            Effect::Row if self.open => self.pending = true,
            Effect::Row | Effect::Now => self.done = true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Effect {
    /// A row of the current connection is written.
    Row,
    Now,
}

/// What `e` itself does, not what it is made of.
fn of_expr(e: &E) -> Option<Effect> {
    let row = |connection: &Option<String>| match connection {
        Some(_) => Effect::Now,
        None => Effect::Row,
    };
    match e {
        E::Http(_) => Some(Effect::Now),
        E::Worker(w) => matches!(**w, WorkerE::Fs { .. }).then_some(Effect::Now),
        E::Console(c) => match &**c {
            ConsoleE::PackageWrite { .. }
            | ConsoleE::CacheRemember { .. }
            | ConsoleE::CacheForget(_) => Some(Effect::Now),
            _ => None,
        },
        E::OnConnection(_, x) => of_expr(x).map(|_| Effect::Now),
        E::App(a) => match &**a {
            AppE::Create { .. } => Some(Effect::Row),
            AppE::Upsert(u) => Some(row(&u.connection)),
            AppE::Query(q) => match q.end {
                QEnd::Delete | QEnd::Update(_) | QEnd::MySqlUpsert(_) => Some(row(&q.connection)),
                _ => None,
            },
            AppE::Login(l) => match l {
                LoginE::User { .. } | LoginE::May { .. } => None,
                LoginE::Session(what) => (*what != "regenerateToken").then_some(Effect::Now),
                LoginE::IssueToken { .. }
                | LoginE::ForgetToken
                | LoginE::Attempt { .. }
                | LoginE::Login { .. }
                | LoginE::Logout { .. } => Some(Effect::Now),
            },
            // The rows between two models.
            AppE::Php { op, .. } if op.starts_with("pivot_") => Some(Effect::Row),
            AppE::Upload(_) => Some(Effect::Now),
            _ => None,
        },
        _ => None,
    }
}

/// The same of a statement.
fn of_stmt(s: &S) -> Option<Effect> {
    match s {
        S::Update { .. } => Some(Effect::Row),
        S::Worker(w) if jumps(w) => None,
        S::PackageCall { .. } | S::Worker(_) => Some(Effect::Now),
        S::SessionWrite(w) => w
            .ops
            .iter()
            .any(|op| {
                matches!(
                    op,
                    SessionOp::Regenerate { destroy: true } | SessionOp::Migrate { destroy: true }
                )
            })
            .then_some(Effect::Now),
        S::App(a) => match &**a {
            AppS::Write { .. } | AppS::Save { .. } | AppS::Fill { .. } => Some(Effect::Row),
            AppS::DraftSave(d) => Some(match d.connection {
                Some(_) => Effect::Now,
                None => Effect::Row,
            }),
            AppS::Dispatch { .. } => Some(Effect::Now),
            _ => None,
        },
        _ => None,
    }
}

/// Whether it leaves the round of the loop around it.
fn jumps(w: &WorkerS) -> bool {
    matches!(w, WorkerS::Continue | WorkerS::Break)
}

/// A body of a route, by the place it is written at.
type Written<'a> = (&'a str, &'a [S]);

/// Runs what it is given on each part of a body.
type Each<'e> = dyn Fn(&mut dyn FnMut(Visit<'_>)) + 'e;

struct Walk<'l, 'a> {
    look: &'l Look<'a>,
    /// The route saves PHP's session once, after its code, unless PHP answers instead.
    holds_session: bool,
    /// The route's middleware, then its handler.
    chain: Vec<Written<'a>>,
    /// What the look at the request settles in the handler, and the handler's place.
    sift: Sift<'a>,
    handler: &'a str,
    /// All of its code.
    reach: Option<&'a Reach<'a>>,
    /// After an effect it reads a stored date it never looks at.
    untaken: bool,
    /// The columns of stored JSON it looks at and reads before any effect (`Open::json`), and whether it
    /// has one.
    json: BTreeSet<String>,
    acts: bool,
    reasons: Vec<String>,
    /// The functions and jobs that are looked at now.
    open: BTreeSet<(String, State)>,
    /// What the ones looked at leave.
    left: BTreeMap<(String, State), State>,
}

/// Where a statement list goes on: the state after it, `None` where every path leaves it, the
/// state of those that leave the code, of those that go to the loop's next round, and of those that
/// leave the loop.
#[derive(Default)]
struct Ends {
    on: Option<State>,
    out: Option<State>,
    jump: Option<State>,
    broke: Option<State>,
}

impl Ends {
    fn or(self, other: Self) -> Self {
        Self {
            on: either(self.on, other.on),
            out: either(self.out, other.out),
            jump: either(self.jump, other.jump),
            broke: either(self.broke, other.broke),
        }
    }
}

fn either(a: Option<State>, b: Option<State>) -> Option<State> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.or(b)),
        (a, b) => a.or(b),
    }
}

impl<'a> Walk<'_, 'a> {
    fn add(&mut self, source: &str, why: &str) {
        let text = format!("{source}: {why}");
        if !self.reasons.contains(&text) {
            self.reasons.push(text);
        }
    }

    /// The body `at` of the chain and what it passes the request to. The state after it.
    fn link(&mut self, at: usize, state: State) -> State {
        let Some(&(source, body)) = self.chain.get(at) else {
            return state;
        };
        let ends = self.list(source, body, state, at);
        either(ends.on, ends.out).unwrap_or(state)
    }

    fn list(&mut self, source: &str, body: &[S], mut state: State, at: usize) -> Ends {
        let mut left = Ends::default();
        for s in body {
            let ends = self.stmt(source, s, state, at);
            let on = ends.on;
            left = left.or(Ends { on: None, ..ends });
            match on {
                Some(next) => state = next,
                None => return left,
            }
        }
        Ends {
            on: Some(state),
            ..left
        }
    }

    /// A body that runs any number of times, and the condition PHP asks before each.
    fn again(
        &mut self,
        source: &str,
        test: Option<&E>,
        body: &[S],
        mut state: State,
        at: usize,
    ) -> Ends {
        let (mut out, mut broke) = (None, None);
        // What one round leaves is all another adds, so the second meets every state there is.
        for _ in 0..2 {
            state = test.map_or(state, |t| self.expr(source, t, state));
            let ends = self.list(source, body, state, at);
            out = either(out, ends.out);
            broke = either(broke, ends.broke);
            let next = either(ends.on, ends.jump);
            state = next.map_or(state, |s| s.or(state));
        }
        // PHP doesn't ask the condition again after a `break`.
        let asked = test.map_or(state, |t| self.expr(source, t, state));
        Ends {
            on: either(Some(asked), broke),
            out,
            ..Ends::default()
        }
    }

    fn stmt(&mut self, source: &str, s: &S, state: State, at: usize) -> Ends {
        let on = |state| Ends {
            on: Some(state),
            ..Ends::default()
        };
        let out = |state| Ends {
            out: Some(state),
            ..Ends::default()
        };
        match s {
            S::If {
                branches,
                otherwise,
            } => {
                let mut state = state;
                let mut ends = Ends::default();
                for (test, body) in branches {
                    state = self.expr(source, test, state);
                    ends = ends.or(self.list(source, body, state, at));
                }
                let last = otherwise.as_deref().unwrap_or_default();
                ends.or(self.list(source, last, state, at))
            }
            S::ForEach { iter, body, .. } => {
                let state = self.expr(source, iter, state);
                self.again(source, None, body, state, at)
            }
            S::Worker(w) if matches!(**w, WorkerS::Break) => Ends {
                broke: Some(state),
                ..Ends::default()
            },
            S::Worker(w) if jumps(w) => Ends {
                jump: Some(state),
                ..Ends::default()
            },
            S::LetSome {
                value, otherwise, ..
            } => {
                let state = self.expr(source, value, state);
                on(state).or(self.list(source, otherwise, state, at))
            }
            S::InTenant { tenant, body } => self.elsewhere(source, Some(tenant), body, state, at),
            S::Next => out(self.link(at + 1, state)),
            S::NextInto { .. } => on(self.link(at + 1, state)),
            S::NotTranslated(_) => {
                if state.done {
                    self.add(source, "the rest of the body, which isn't translated");
                }
                Ends::default()
            }
            S::Return(_)
            | S::Abort(_)
            | S::AbortWith(..)
            | S::ReturnUnit
            | S::ReturnValue(_)
            | S::ReturnCode(_)
            | S::ReturnNextResponse(_) => out(self.leaf(source, s, state)),
            S::App(a) => match &**a {
                AppS::Return(_) | AppS::ReturnResponse(_) | AppS::ReturnVoid | AppS::Throw(_) => {
                    out(self.leaf(source, s, state))
                }
                AppS::InTenant { tenant, body } => {
                    self.elsewhere(source, Some(tenant), body, state, at)
                }
                // The cache is written once the block has its value.
                AppS::Transaction {
                    body,
                    tenant: Some(cache @ E::Console(c)),
                    ..
                } if matches!(**c, ConsoleE::CacheRemember { .. }) => {
                    let ends = self.list(source, body, state, at);
                    on(self.expr(source, cache, either(ends.on, ends.out).unwrap_or(state)))
                }
                AppS::Transaction {
                    body,
                    tenant: Some(tenant),
                    ..
                } => {
                    let ends = self.elsewhere(source, Some(tenant), body, state, at);
                    on(either(ends.on, ends.out).unwrap_or(state))
                }
                AppS::Transaction {
                    body, tenant: None, ..
                } => {
                    let inside = State {
                        open: true,
                        ..state
                    };
                    let ends = self.list(source, body, inside, at);
                    let mut left = either(ends.on, ends.out).unwrap_or(inside);
                    left.open = state.open;
                    if !left.open {
                        left.done |= left.pending;
                        left.pending = false;
                    }
                    on(left)
                }
                AppS::Try(t) => {
                    let body = self.list(source, &t.body, state, at);
                    let jumped = either(body.jump, body.broke);
                    let left = either(either(body.on, body.out), jumped);
                    let caught = left.map_or(state, |s| s.or(state));
                    if caught.done && t.catches.iter().any(|c| c.foreign_fails_closed) {
                        self.add(source, crate::open_stops::CATCH);
                    }
                    let mut ends = body;
                    for c in &t.catches {
                        ends = ends.or(self.list(source, &c.body, caught, at));
                    }
                    ends
                }
                AppS::ForEachJson(l) => {
                    let state = self.expr(source, &l.iter, state);
                    self.again(source, None, &l.body, state, at)
                }
                AppS::While { cond, body } => self.again(source, Some(cond), body, state, at),
                AppS::MustSome { body, .. } => self.list(source, body, state, at),
                _ => on(self.leaf(source, s, state)),
            },
            _ => on(self.leaf(source, s, state)),
        }
    }

    /// A block on another connection than the open transaction's.
    fn elsewhere(
        &mut self,
        source: &str,
        tenant: Option<&E>,
        body: &[S],
        state: State,
        at: usize,
    ) -> Ends {
        let state = tenant.map_or(state, |t| self.expr(source, t, state));
        let inside = State {
            open: false,
            ..state
        };
        let back = |s: Option<State>| {
            s.map(|s| State {
                open: state.open,
                ..s
            })
        };
        let ends = self.list(source, body, inside, at);
        Ends {
            on: back(ends.on),
            out: back(ends.out),
            jump: back(ends.jump),
            broke: back(ends.broke),
        }
    }

    fn expr(&mut self, source: &str, e: &E, state: State) -> State {
        self.visits(source, state, &|f| each_call(e, f))
    }

    /// A statement without one inside.
    fn leaf(&mut self, source: &str, s: &S, state: State) -> State {
        self.visits(source, state, &|f| {
            each_call_in_stmts(std::slice::from_ref(s), f);
        })
    }

    fn visits(&mut self, source: &str, mut state: State, each: &Each<'_>) -> State {
        let sends = !self.holds_session;
        let mut n = 0_usize;
        // What an expression does comes after the parts it is made of: (the first visit after
        // them, the effect).
        let mut due: Vec<(usize, Effect)> = Vec::new();
        let mut others = Open::of_route(self.look.app(), self.reach);
        each(&mut |v| {
            due.retain(|&(at, effect)| {
                if at <= n {
                    state.after(effect);
                }
                at > n
            });
            let own = match v {
                Visit::Expr(e) => of_expr(e).map(|effect| {
                    let mut parts = 0;
                    each_call(e, &mut |_| parts += 1);
                    (n + parts, effect)
                }),
                Visit::Stmt(S::SessionWrite(_)) if sends => Some((n, Effect::Now)),
                Visit::Stmt(s) => of_stmt(s).map(|effect| {
                    let mut parts = 0;
                    each_call_in_stmts(std::slice::from_ref(s), &mut |_| parts += 1);
                    (n + parts, effect)
                }),
                _ => None,
            };
            due.extend(own);
            n += 1;
            (others.untaken, others.json) = Default::default();
            let more = others.why(v);
            if state.done {
                self.untaken |= others.untaken;
                for why in more {
                    self.add(source, &why);
                }
            } else {
                self.json.append(&mut others.json);
            }
            let settled = source == self.handler && self.sift.probe(v).is_some();
            let Some(step) = crate::body::step_of(v).filter(|_| !settled) else {
                return;
            };
            match step {
                Step::Call(name) => {
                    // An observer runs after the row is written.
                    for (_, effect) in due.drain(..) {
                        state.after(effect);
                    }
                    state = self.call(&name, state);
                }
                Step::Job(name) => {
                    self.job(&name, state);
                    state.done = true;
                }
                step if state.done => {
                    for why in self.look.reasons(&step) {
                        self.add(source, &why);
                    }
                }
                _ => {}
            }
        });
        for (_, effect) in due {
            state.after(effect);
        }
        self.acts |= state.done;
        state
    }

    fn call(&mut self, name: &str, state: State) -> State {
        let Some(f) = self.look.function(name) else {
            return state;
        };
        if state.done && f.cut.is_some() {
            let why = format!("a call of `{}`, which isn't translated in full", f.key);
            self.add(&f.source, &why);
        }
        let key = (name.to_owned(), state);
        if let Some(left) = self.left.get(&key) {
            return *left;
        }
        if !self.open.insert(key.clone()) {
            return state;
        }
        let body = f.body.as_deref().unwrap_or_default();
        let ends = self.list(&f.source, body, state, usize::MAX - 1);
        let left = either(ends.on, ends.out).unwrap_or(state);
        self.open.remove(&key);
        self.left.insert(key, left);
        left
    }

    /// On the `sync` queue the job runs in the request.
    fn job(&mut self, name: &str, state: State) {
        let Some(j) = self.look.app().jobs.iter().find(|j| j.name == name) else {
            return;
        };
        let key = (format!("job {name}"), state);
        if !self.open.insert(key.clone()) {
            return;
        }
        let last = usize::MAX - 1;
        let mut after = state;
        if let Some(body) = &j.body {
            let ends = self.list(&j.source, body, state, last);
            after = either(ends.on, ends.out).unwrap_or(state);
        }
        if let Some((_, body)) = &j.failed {
            self.list(&j.source, body, after, last);
        }
        self.open.remove(&key);
    }
}

/// Why a route's translated code may answer 501 once the request has done something outside itself,
/// by `connector::route_id`. `http`: as [`late::anywhere`] takes it.
pub fn stops(app: &App, http: Option<&str>) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    each_route(app, http, |id, walk| {
        if !walk.reasons.is_empty() {
            out.insert(id.to_owned(), walk.reasons);
        }
    });
    out
}

/// The routes, by `connector::route_id`, whose stops at a stored value depend on whether the request
/// did something yet (`php_touched.rs`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stored {
    /// They read a date after an effect and never look at one: there a date the app can't hold isn't
    /// a stop.
    pub dates_untaken: BTreeSet<String>,
    /// The JSON columns (`table.column`) they read before one and may use after it: what the app can't
    /// use of them is looked for as they are read, while PHP can still take the request over.
    pub json_first: BTreeMap<String, BTreeSet<String>>,
}

impl Stored {
    pub fn has(&self, id: &str) -> bool {
        self.dates_untaken.contains(id) || self.json_first.contains_key(id)
    }
}

pub fn stored(app: &App) -> Stored {
    let mut out = Stored::default();
    let mut taken = BTreeSet::new();
    each_route(app, None, |id, walk| {
        let far = |w: &String| w.ends_with(crate::open_stops::FAR);
        if walk.reasons.iter().any(far) {
            taken.insert(id.to_owned());
        } else if walk.untaken {
            out.dates_untaken.insert(id.to_owned());
        }
        if walk.acts && !walk.json.is_empty() {
            let columns = out.json_first.entry(id.to_owned()).or_default();
            columns.extend(walk.json);
        }
    });
    out.dates_untaken.retain(|id| !taken.contains(id));
    out
}

/// Walks every translated route.
fn each_route(app: &App, http: Option<&str>, mut found: impl FnMut(&str, Walk<'_, '_>)) {
    let look = Look::new(app, http);
    late::visit_routes(app, |id, module, function, r, _| {
        let Some((h, t)) = late::translated_handler(app, module, function) else {
            return;
        };
        let handler = h.source.as_deref().unwrap_or(&h.php);
        let mut chain: Vec<Written<'_>> = late::translated_middleware(app, r)
            .map(|m| {
                let source = m.source.as_deref().unwrap_or(&m.php_class);
                (source, m.body.as_deref().unwrap_or_default())
            })
            .collect();
        chain.push((handler, &t.stmts));
        let sift = Sift::new(app.driver, &id, &t.params, &t.stmts);
        let reach = t.cut.is_none().then(|| Reach::route(app, r, &t.stmts));
        let web = app.routes.web.iter().any(|w| std::ptr::eq(w, r));
        let mut walk = Walk {
            look: &look,
            holds_session: web && app.bridge.shares_session(),
            chain,
            sift,
            handler,
            reach: reach.as_ref(),
            untaken: false,
            json: BTreeSet::new(),
            acts: false,
            reasons: Vec::new(),
            open: BTreeSet::new(),
            left: BTreeMap::new(),
        };
        // Sanctum's guard has dated the token's row (`last_used_at`).
        let dated = r.middleware.contains(&MiddlewareRef::AuthenticateToken);
        let first = State {
            done: dated,
            ..State::default()
        };
        walk.link(0, first);
        walk.acts |= dated;
        found(&id, walk);
    });
}

/// The key of [`stops`] in a route's `details`.
pub const DETAIL: &str = "stops_after_effect";

/// Writes what [`stops`] gives into the report.
pub fn note(report: &mut crate::report::Report, found: &BTreeMap<String, Vec<String>>) {
    for unit in &mut report.units {
        let id = unit.id.strip_prefix("route:");
        if let Some(reasons) = id.and_then(|id| found.get(id)) {
            unit.details
                .insert(DETAIL.to_owned(), serde_json::json!(reasons));
        }
    }
}

/// What the walk itself says of each operation of `ops` and of one sample of every other stop,
/// after an effect. What a column's type may hold is `open_stops::column`'s.
#[cfg(test)]
pub(crate) fn counted(ops: &[String]) -> Vec<String> {
    use crate::body::Ty;
    use crate::body::coll::CollOp;
    use crate::body::try_::{CatchS, ExcE, TryS};
    use crate::body::upload::Upload;

    let int = || Box::new(E::Int(1));
    let text = || E::Var("text".into(), Ty::Str);
    let app = |e| S::Expr(E::App(Box::new(e)));
    let attempt = LoginE::Attempt {
        model: "User".into(),
        login: Box::new(text()),
        password: Box::new(text()),
        remember: Box::new(E::Bool(false)),
    };
    let samples = vec![
        S::Expr(E::Func("trim".into(), vec![text()])),
        app(AppE::Login(attempt)),
        app(AppE::Clock {
            op: "add_days",
            args: vec![text(), E::Var("days".into(), Ty::Int)],
        }),
        app(AppE::ModelColl(Box::new(CollOp::JsonUnique(text())))),
        app(AppE::PageState {
            total: int(),
            per_page: int(),
            sides: 3,
            query: false,
            previous: int(),
            next: int(),
        }),
        app(AppE::Upload(Upload {
            of: int(),
            key: "file".into(),
            store: None,
        })),
        app(AppE::Exc(Box::new(ExcE::Message(E::Null)))),
        S::Expr(E::Console(Box::new(ConsoleE::CacheForget(text())))),
        S::Expr(E::ToJson(Box::new(E::Var("rate".into(), Ty::Float)))),
        S::EndTenant(String::new()),
        S::App(Box::new(AppS::Try(Box::new(TryS {
            declared: Vec::new(),
            body: Vec::new(),
            catches: vec![CatchS {
                classes: Vec::new(),
                var: None,
                body: Vec::new(),
                foreign_fails_closed: true,
            }],
            error: String::new(),
            models: Vec::new(),
        })))),
    ];
    let app = App::default();
    let look = Look::new(&app, Some("the HTTP client"));
    let mut walk = Walk {
        look: &look,
        holds_session: true,
        chain: Vec::new(),
        sift: Sift::new(app.driver, "GET samples", &[], &[]),
        handler: "",
        reach: None,
        untaken: false,
        json: BTreeSet::new(),
        acts: false,
        reasons: Vec::new(),
        open: BTreeSet::new(),
        left: BTreeMap::new(),
    };
    let done = State {
        done: true,
        ..State::default()
    };
    walk.list("samples", &samples, done, 0);
    walk.visits("samples", done, &|f| {
        for op in ops {
            f(Visit::Op { op, args: &[] });
        }
        f(Visit::View("a.view"));
        f(Visit::Http);
    });
    walk.reasons
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::body::Ty;
    use crate::body::http::HttpE;
    use crate::body::session::SessionWrite;
    use crate::body::upload::Upload;

    /// What of a body comes to a place the runtime marks.
    enum Done {
        By(Vec<S>),
        /// No code of a route's before or after it: why.
        Apart(&'static str),
    }

    fn sends(op: SessionOp) -> S {
        S::SessionWrite(SessionWrite {
            ops: vec![op],
            location: String::new(),
            construct: String::new(),
            keys: Vec::new(),
        })
    }

    /// Every place both runtimes mark (`target::marks`, `laravel_go::MARKS`), by its file and the
    /// start of its line, and every reason the runtime's own watch gives.
    fn places() -> Vec<(&'static str, Done)> {
        let null = || Box::new(E::Null);
        let app = |e| S::Expr(E::App(Box::new(e)));
        let http = || {
            Done::By(vec![S::Expr(E::Http(Box::new(HttpE::Send {
                method: "get",
                url: E::Null,
                options: Vec::new(),
                data: None,
                query: None,
            })))])
        };
        let upload = || {
            Done::By(vec![app(AppE::Upload(Upload {
                of: null(),
                key: "file".into(),
                store: None,
            }))])
        };
        let fs = || {
            Done::By(vec![S::Expr(E::Worker(Box::new(WorkerE::Fs {
                op: "make_directory",
                args: Vec::new(),
                fallible: true,
            })))])
        };
        let job = || {
            Done::By(vec![S::App(Box::new(AppS::Dispatch {
                path: "Job".into(),
                fields: Vec::new(),
                after_commit: None,
                connection: None,
                queue: None,
                site: String::new(),
                tenant: false,
            }))])
        };
        let session = || {
            Done::By(vec![
                sends(SessionOp::Put {
                    key: "a".into(),
                    value: E::Null,
                }),
                sends(SessionOp::Forget(vec!["a".into()])),
                sends(SessionOp::Regenerate { destroy: false }),
                sends(SessionOp::Regenerate { destroy: true }),
                sends(SessionOp::Migrate { destroy: false }),
                sends(SessionOp::Migrate { destroy: true }),
            ])
        };
        let php = || {
            Done::By(vec![
                S::PackageCall {
                    service: "a".into(),
                    method: "b".into(),
                    args: E::Null,
                },
                S::Expr(E::Console(Box::new(ConsoleE::PackageWrite {
                    service: "a".into(),
                    method: "b".into(),
                    args: E::Null,
                    model: "Note".into(),
                    key_field: "id".into(),
                    int_key: true,
                }))),
            ])
        };
        let write = || {
            Done::By(vec![
                S::Update {
                    var: "note".into(),
                    fields: Vec::new(),
                    quietly: false,
                    model: None,
                },
                app(AppE::Create {
                    model: "Note".into(),
                    fields: Vec::new(),
                    held: None,
                    sent: Default::default(),
                }),
                app(AppE::Login(LoginE::Session("regenerate"))),
                app(AppE::Login(LoginE::Session("invalidate"))),
                app(AppE::Login(LoginE::ForgetToken)),
                app(AppE::Login(LoginE::Logout {
                    model: "User".into(),
                })),
                app(AppE::Login(LoginE::Login {
                    model: "User".into(),
                    user: null(),
                    remember: null(),
                })),
                app(AppE::Login(LoginE::Attempt {
                    model: "User".into(),
                    login: null(),
                    password: null(),
                    remember: null(),
                })),
                app(AppE::Login(LoginE::IssueToken {
                    user: null(),
                    name: null(),
                })),
            ])
        };
        let saved =
            "the one save of a held session: PHP was asked first whether it answers instead";
        let ended = "PHP ended the session: the visitor is sent away";
        let used = "a page known to stop holds the session where it has something to hold (`php_routes.rs`)";
        vec![
            ("src/http_client.rs let url = self.target();", http()),
            (
                "src/http/rules.rs let mut directories = std::fs::DirBuilder::new();",
                upload(),
            ),
            (
                "src/http/handlers/storage.rs if let Some(parent) = location.parent() {",
                Done::Apart("a route of Laravel's own, without the app's code"),
            ),
            (
                "src/console_php.rs let mut builder = std::fs::DirBuilder::new();",
                fs(),
            ),
            (
                "src/console_php.rs let mut target = std::fs::File::create(to)",
                fs(),
            ),
            (
                "src/queueing.rs let mut pending = laravel::queue::dispatch(job)",
                job(),
            ),
            ("src/bridge.rs let written = bridge", session()),
            (
                "src/bridge.rs Ok(bridge.call(service, method, args).await?)",
                php(),
            ),
            ("src/php_session.rs let saved = bridge", Done::Apart(saved)),
            ("src/php_session.rs match bridge", Done::Apart(saved)),
            ("src/php_session.rs let again = bridge", Done::Apart(saved)),
            (
                "src/php_session.rs let touched = bridge",
                Done::Apart(ended),
            ),
            (
                "src/php_session.rs let mut unread = None;",
                Done::Apart(used),
            ),
            (
                "php/http_client.go target, err := requestURL(p.url)",
                http(),
            ),
            (
                "php/storage.go _ = os.MkdirAll(filepath.Dir(location), 0o755)",
                Done::Apart("as in storage.rs"),
            ),
            ("php/validate_files.go if err := file.write(", upload()),
            ("php/queueing.go _, err := q.Dispatch(on, job)", job()),
            (
                "bridgeapp/session.go written, err := Client.SessionWriteFrom(",
                session(),
            ),
            (
                "bridgeapp/websession.go saved, err := Client.SessionClose(",
                Done::Apart(saved),
            ),
            (
                "bridgeapp/websession.go after, err := Client.SessionTouchFrom(",
                Done::Apart(saved),
            ),
            (
                "bridgeapp/sessionuser.go after, err := Client.SessionTouchUser(",
                Done::Apart(ended),
            ),
            (
                "bridgeapp/websession.go // PHP holds the session of a remembered visitor too.",
                Done::Apart(used),
            ),
            ("watch: a statement", write()),
            ("watch: a transaction", write()),
            (
                "watch: a table a rollback doesn't reach",
                Done::Apart("only the database tells it"),
            ),
        ]
    }

    /// The marks of both targets and of the runtimes' watch, read from their sources.
    fn marked() -> BTreeSet<String> {
        let place = |path: &str, at: &str| {
            let first = at.lines().find(|l| !l.trim().is_empty()).unwrap();
            format!("{path} {}", first.trim())
        };
        let mut out = BTreeSet::new();
        for m in crate::target::marks::RUST {
            assert!(m.mark.contains("crate::php::touch("), "{}", m.mark);
            assert!(out.insert(place(m.path, m.at)), "{}", m.at);
        }
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let read = |file: &str| std::fs::read_to_string(crates.join("..").join(file)).unwrap();
        let go = read("cognate-go-gen/src/target/laravel_go.rs").replace("\r\n", "\n");
        let list = go.split("pub const MARKS: &[Mark] = &[\n").nth(1).unwrap();
        let field = regex::Regex::new(r#"(?m)^        (path|at|mark): "(.*)",$"#).unwrap();
        for one in list
            .split("\n];")
            .next()
            .unwrap()
            .split("    Mark {\n")
            .skip(1)
        {
            let of = |name: &str| {
                let found = field.captures_iter(one).find(|c| &c[1] == name);
                let text = found.unwrap_or_else(|| panic!("{name} of {one}"))[2].to_owned();
                text.replace("\\n", "\n")
                    .replace("\\t", "\t")
                    .replace("\\\"", "\"")
            };
            if of("mark").contains("Touch(") {
                out.insert(place(&of("path"), &of("at")));
            }
        }
        let own = regex::Regex::new(
            r#"(?:\btouch|touched\.get_or_insert)\("([^"]+)"\)|touched = "([^"]+)""#,
        )
        .unwrap();
        for file in [
            "cognate-gen/templates/laravel-rust/php_touched.rs",
            "cognate-go-gen/templates/laravel-go/php/touched.go",
        ] {
            let text = read(file);
            for c in own.captures_iter(text.split("#[cfg(test)]").next().unwrap()) {
                let what = c.get(1).or(c.get(2)).unwrap().as_str();
                out.insert(format!("watch: {what}"));
            }
        }
        out
    }

    /// What marks a request as done at run time has to be an effect of the analysis: a stop after
    /// one it doesn't know of leaves the route to the app, which then answers 501.
    #[test]
    fn whatever_the_runtime_marks_is_an_effect_here() {
        let places = places();
        let listed: BTreeSet<String> = places.iter().map(|(at, _)| (*at).to_owned()).collect();
        assert_eq!(
            marked(),
            listed,
            "left: the runtimes' marks, right: this list"
        );
        let app = App::default();
        let look = Look::new(&app, None);
        let stop = S::Expr(E::Func("trim".into(), vec![E::Var("a".into(), Ty::Str)]));
        let stops = |held: bool, body: &[S]| {
            let mut walk = Walk {
                look: &look,
                holds_session: held,
                chain: Vec::new(),
                sift: Sift::new(app.driver, "GET a", &[], &[]),
                handler: "",
                reach: None,
                untaken: false,
                json: BTreeSet::new(),
                acts: false,
                reasons: Vec::new(),
                open: BTreeSet::new(),
                left: BTreeMap::new(),
            };
            walk.list("a", body, State::default(), 0);
            !walk.reasons.is_empty()
        };
        assert!(!stops(false, std::slice::from_ref(&stop)));
        // What a held session is given waits for the answer.
        let renewed = sends(SessionOp::Regenerate { destroy: false });
        assert!(!stops(true, &[renewed, stop.clone()]));
        for (at, done) in places {
            let bodies = match done {
                Done::By(bodies) => bodies,
                Done::Apart(why) => {
                    assert!(!why.is_empty());
                    continue;
                }
            };
            for s in bodies {
                assert!(
                    stops(false, &[s.clone(), stop.clone()]),
                    "{at}: no effect: {s:?}"
                );
            }
        }
    }
}
