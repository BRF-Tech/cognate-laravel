//! What runs after an error left the callback of `$tenant->run()` or `tenancy()->central()`.
//!
//! stancl/tenancy gives the tenant before the callback back once it returned, not when it throws:
//! PHP then goes on in the tenant of `run()`, or in none after `central()`. The generated scope ends
//! either way, so the code after it is in the tenant before. Nobody sees that unless the error is
//! caught and something that depends on the tenant runs then: in the `catch`, in what the caller
//! does after it returned, in a middleware around the request, in a job's `failed()`. Those are
//! gaps. Whatever isn't known to be the same in every tenant ([`quiet`]) counts as one that
//! isn't.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use super::app::{AppCtx, AppE, AppS};
use super::console::ConsoleE;
use super::try_::TryS;
use super::walk::{OnCall, Visit, each_call, each_call_in_stmt, each_call_in_stmts};
use super::worker::WorkerS;
use super::{E, S, T};
use crate::php_ir::{ExprKind, RtFn};
use crate::report::{Gap, GapClass};

pub(crate) const GAP: &str =
    "code after a caught error of $tenant->run() or tenancy()->central() that may read the tenant";

/// The connection stancl/tenancy makes for the tenant that is current.
const TENANT: &str = "tenant";

/// The functions already asked: what each finds and whether it returns astray, by its name and by
/// whether it starts astray. One being asked finds nothing itself.
type Asked = RefCell<BTreeMap<(String, bool), (Option<String>, bool)>>;

/// What was found, and the line of the `try` it is after.
type Found = Option<(String, Option<u32>)>;

/// A walk in the order PHP runs the statements. "Astray" is after such an error: PHP may be in
/// another tenant than the generated code.
struct Scan<'a, 'b> {
    app: &'a AppCtx<'b>,
    asked: &'a Asked,
    /// Whether a middleware's `$next` comes back astray.
    next: bool,
    /// The first thing that runs astray and may depend on the tenant.
    found: Found,
    /// A `return` was reached astray.
    returns: bool,
    line: Option<u32>,
}

/// What `stmts` find, where they start astray or a middleware's `$next` comes back so, and whether
/// they return astray.
fn scan(app: &AppCtx<'_>, asked: &Asked, stmts: &[S], astray: bool, next: bool) -> (Found, bool) {
    let mut scan = Scan {
        app,
        asked,
        next,
        found: None,
        returns: false,
        line: None,
    };
    let end = scan.stmts(stmts, astray);
    (scan.found, scan.returns || end)
}

/// What a middleware does after `$next` came back from a request whose error left the tenant.
pub(crate) fn after_next(app: &AppCtx<'_>, stmts: &[S]) -> Option<String> {
    let (found, _) = scan(app, &Asked::default(), stmts, false, true);
    found.map(|(what, _)| what)
}

/// What a job's `failed()` does when `handle()` left the tenant.
pub(crate) fn after_failure(app: &AppCtx<'_>, handle: &[S], failed: &[S]) -> Option<String> {
    if !throws(app, handle) {
        return None;
    }
    let (found, _) = scan(app, &Asked::default(), failed, true, false);
    found.map(|(what, _)| what)
}

/// Whether an error may leave `stmts` from inside such a callback: one of theirs, or of what they
/// call. Any callback may throw, whatever it holds: a query can fail. Where the app has a tenancy a
/// job may run in place, and another command's code isn't asked.
pub(crate) fn throws(app: &AppCtx<'_>, stmts: &[S]) -> bool {
    let tenancy = crate::cache_store::tenancy(app.facts).is_some();
    let mut seen = BTreeSet::new();
    let mut found = false;
    let mut next = Vec::new();
    let mut ask = |stmts: &[S], next: &mut Vec<String>| {
        each_call_in_stmts(stmts, &mut |v| match v {
            Visit::Stmt(S::App(a)) => {
                found |= match &**a {
                    AppS::Transaction {
                        tenant: Some(t), ..
                    } => changes_tenant(t),
                    AppS::Dispatch { .. } => tenancy,
                    _ => false,
                };
            }
            Visit::Stmt(S::Worker(w)) => {
                found |= tenancy && matches!(**w, WorkerS::CallCommand { .. });
            }
            Visit::Call { function, .. } if seen.insert(function.to_owned()) => {
                next.push(function.to_owned());
            }
            _ => {}
        });
    };
    ask(stmts, &mut next);
    while let Some(name) = next.pop() {
        if let Some(body) = app.body_of(&name) {
            ask(&body, &mut next);
        }
    }
    found
}

/// Whether a block's runner is `$tenant->run()` or `tenancy()->central()`; the other one,
/// `Cache::remember()`, stays where it is.
fn changes_tenant(runner: &E) -> bool {
    !matches!(runner, E::Console(c) if !matches!(**c, ConsoleE::Central))
}

impl Scan<'_, '_> {
    fn find(&mut self, what: String) {
        if self.found.is_none() {
            self.found = Some((what, self.line));
        }
    }

    /// What a function finds and whether it returns astray.
    fn callee(&self, name: &str, astray: bool) -> (Option<String>, bool) {
        let key = (name.to_owned(), astray);
        if let Some(known) = self.asked.borrow().get(&key) {
            return known.clone();
        }
        let Some(body) = self.app.body_of(name) else {
            return (Some(format!("`{name}`")), false);
        };
        self.asked.borrow_mut().insert(key.clone(), (None, false));
        let (found, returns) = scan(self.app, self.asked, &body, astray, false);
        let out = (
            found.map(|(what, _)| format!("{what} in `{name}`")),
            returns,
        );
        self.asked.borrow_mut().insert(key, out.clone());
        out
    }

    /// Something without statements of its own to follow: whether it ends astray.
    fn flat(&mut self, astray: bool, visit: impl FnOnce(&mut OnCall<'_>)) -> bool {
        let mut loud = None;
        let mut calls: Vec<String> = Vec::new();
        let mut tries = false;
        let app = self.app;
        visit(&mut |v| {
            if let Visit::Call { function, .. } = v {
                calls.push(function.to_owned());
            }
            if !quiet(v) {
                loud.get_or_insert_with(|| named(v));
            }
            // A `try` in a closure of an expression: what comes after it there isn't followed.
            if let Visit::Stmt(S::App(a)) = v
                && let AppS::Try(t) = &**a
            {
                tries |= throws(app, &t.body);
            }
        });
        if tries {
            self.find("a `try` inside a collection's callback".to_owned());
        }
        let returns: Vec<bool> = calls.iter().map(|c| self.callee(c, false).1).collect();
        let after = returns.contains(&true);
        if astray || after {
            if let Some(what) = loud {
                self.find(what);
            }
            for (n, call) in calls.iter().enumerate() {
                let others = returns.iter().enumerate().any(|(m, r)| *r && m != n);
                if (astray || others)
                    && let Some(what) = self.callee(call, true).0
                {
                    self.find(what);
                }
            }
        }
        astray || after
    }

    fn expr(&mut self, e: &E, astray: bool) -> bool {
        self.flat(astray, |f| each_call(e, f))
    }

    fn stmts(&mut self, stmts: &[S], mut astray: bool) -> bool {
        for s in stmts {
            astray = self.stmt(s, astray);
        }
        astray
    }

    /// A loop's body, which may start as an earlier round ended.
    fn rounds(&mut self, body: &[S], astray: bool) -> bool {
        let end = self.stmts(body, astray);
        if end && !astray {
            self.stmts(body, true);
        }
        astray || end
    }

    /// A callback's statements: its `return` goes on after it. Whether it may have ended astray.
    fn callback(&mut self, body: &[S], astray: bool) -> bool {
        let returns = std::mem::take(&mut self.returns);
        let end = self.stmts(body, astray);
        std::mem::replace(&mut self.returns, returns) || end
    }

    fn stmt(&mut self, s: &S, astray: bool) -> bool {
        match s {
            S::If {
                branches,
                otherwise,
            } => {
                let mut asked = astray;
                let mut end = false;
                for (cond, body) in branches {
                    asked = self.expr(cond, asked);
                    end |= self.stmts(body, asked);
                }
                match otherwise {
                    Some(body) => end | self.stmts(body, asked),
                    None => end | asked,
                }
            }
            S::ForEach { iter, body, .. } => {
                let astray = self.expr(iter, astray);
                self.rounds(body, astray)
            }
            S::LetSome {
                value, otherwise, ..
            } => {
                let astray = self.expr(value, astray);
                self.stmts(otherwise, astray);
                astray
            }
            S::NextInto { .. } => astray || self.next,
            S::InTenant { tenant, body } => {
                self.expr(tenant, astray);
                self.stmts(body, false)
            }
            S::App(a) => match &**a {
                AppS::InTenant { tenant, body } => {
                    self.expr(tenant, astray);
                    self.stmts(body, false)
                }
                AppS::Try(t) => self.tried(t, astray),
                AppS::Transaction { body, tenant, .. } => match tenant {
                    // stancl gives back the tenant it found, astray or not. `central()` gives back
                    // only one it found, and without one keeps what its callback leaves.
                    Some(run) if changes_tenant(run) => {
                        let central = matches!(run, E::Console(_));
                        let astray = if central {
                            astray
                        } else {
                            self.expr(run, astray)
                        };
                        let end = self.callback(body, false);
                        astray || (central && end)
                    }
                    other => {
                        if astray {
                            let what = if other.is_none() {
                                "`DB::transaction()`"
                            } else {
                                "`Cache::remember()`"
                            };
                            self.find(what.to_owned());
                        }
                        self.callback(body, astray) || astray
                    }
                },
                AppS::ForEachJson(l) => {
                    let astray = self.expr(&l.iter, astray);
                    self.rounds(&l.body, astray)
                }
                AppS::While { cond, body } => {
                    let astray = self.expr(cond, astray);
                    let end = self.rounds(body, astray);
                    self.expr(cond, end)
                }
                AppS::MustSome { body, .. } => self.stmts(body, astray),
                _ => self.leaf(s, astray),
            },
            _ => self.leaf(s, astray),
        }
    }

    fn leaf(&mut self, s: &S, astray: bool) -> bool {
        let astray = self.flat(astray, |f| each_call_in_stmt(s, f));
        let returns = match s {
            S::Return(_)
            | S::ReturnUnit
            | S::ReturnValue(_)
            | S::ReturnCode(_)
            | S::ReturnNextResponse(_) => true,
            S::App(a) => matches!(
                **a,
                AppS::Return(_) | AppS::ReturnResponse(_) | AppS::ReturnVoid
            ),
            _ => false,
        };
        self.returns |= returns && astray;
        astray
    }

    /// A `try` whose catches all leave: what follows it runs only when nothing was caught.
    fn tried(&mut self, t: &TryS, astray: bool) -> bool {
        let end = self.stmts(&t.body, astray);
        let thrown = astray || end || throws(self.app, &t.body);
        // `cognate_error_<line>`
        let line = t.error.rsplit('_').next().and_then(|n| n.parse().ok());
        let before = std::mem::replace(&mut self.line, line);
        for c in &t.catches {
            self.stmts(&c.body, thrown);
        }
        self.line = before;
        end
    }
}

impl T<'_, '_> {
    /// Adds the gap of a whole translated body that does something else after such an error than
    /// PHP; whether it has one.
    pub(super) fn astray(&mut self, line: u32, stmts: &[S]) -> bool {
        let Some(app) = self.ctx.app else {
            return false;
        };
        let Some((what, at)) = scan(app, &Asked::default(), stmts, false, false).0 else {
            return false;
        };
        if self.gaps.iter().all(|g| g.construct != GAP) {
            self.gap(at.unwrap_or(line), GapClass::NotYet, GAP, evidence(&what));
        }
        true
    }
}

pub(crate) fn evidence(what: &str) -> String {
    format!(
        "{what}: PHP doesn't go back to the tenant before the callback when it throws, and the generated code does"
    )
}

/// The gap of a job whose `failed()` runs after such an error.
pub(crate) fn failed_gap(what: &str, location: String) -> Gap {
    Gap {
        class: GapClass::NotYet,
        construct: GAP.to_owned(),
        location: Some(location),
        evidence: evidence(what),
        bridge: None,
    }
}

fn named(v: Visit<'_>) -> String {
    match v {
        Visit::OwnConnection(model) | Visit::Moved(model) => format!("`{model}`"),
        Visit::Loads { model, path } | Visit::RowsOf { model, path } => {
            format!("`{path}` of `{model}`")
        }
        Visit::HookCall { function, .. }
        | Visit::MovedCall(function)
        | Visit::Call { function, .. } => format!("`{function}`"),
        Visit::Service(member) => format!("`{member}`"),
        Visit::View(name) => format!("the view `{name}`"),
        Visit::Stmt(S::App(a)) if matches!(**a, AppS::Dispatch { .. }) => "a job".to_owned(),
        Visit::Op { .. } => "`tenancy()`".to_owned(),
        _ => "something that isn't known to be the same in every tenant".to_owned(),
    }
}

/// Whether `v` is known to be the same whatever the tenant. A model's rows say it themselves when
/// they are read on the current connection (`Visit::OwnConnection`), so an expression that reads
/// them is listed here; one that isn't listed may differ.
fn quiet(v: Visit<'_>) -> bool {
    match v {
        Visit::Stmt(s) => match s {
            S::App(a) => !matches!(
                **a,
                AppS::Transaction { .. } | AppS::Dispatch { .. } | AppS::InTenant { .. }
            ),
            S::Worker(w) => !matches!(**w, WorkerS::CallCommand { .. } | WorkerS::Fs { .. }),
            S::Next
            | S::InTenant { .. }
            | S::EndTenant(_)
            | S::Island { .. }
            | S::SessionWrite(_)
            | S::PackageCall { .. } => false,
            _ => true,
        },
        Visit::Expr(e) => match e {
            E::Str(_)
            | E::Int(_)
            | E::Float(_)
            | E::Bool(_)
            | E::Null
            | E::Var(..)
            | E::JsonObject(_)
            | E::JsonArray(_)
            | E::ToJson(_)
            | E::Format(_)
            | E::Binary(..)
            | E::Not(_)
            | E::Field(..)
            | E::InputField(..)
            | E::FindOrFail { .. }
            | E::Find { .. }
            | E::FindJson { .. }
            | E::All { .. }
            | E::Query { .. }
            | E::Uuid
            | E::ToText(_)
            | E::IfElse(..)
            | E::UnwrapOr(..)
            | E::Func(..)
            | E::JsonResponse { .. }
            | E::Text { .. }
            | E::Redirect { .. }
            | E::NoContent
            | E::Some(_)
            | E::Random(_)
            | E::SelfField(..)
            | E::Trans { .. }
            | E::TransChoice { .. }
            | E::Locale
            | E::DefaultLocale
            | E::Header(_)
            | E::BearerToken
            | E::Elvis(..)
            | E::IsNull(..)
            | E::FieldIsNull { .. }
            | E::Sha256(_)
            | E::Now
            | E::Input(_)
            | E::JsonTruthy(_)
            | E::JsonGet { .. } => true,
            E::OnConnection(name, _) => one_for_all(name),
            // What its parts bind is asked by itself, and so is a member of the app's it runs.
            E::Island { value, .. } => value.every(&only_computes),
            E::App(a) if let AppE::Upsert(u) = &**a => {
                u.connection.as_deref().is_none_or(one_for_all)
            }
            E::App(a) => matches!(
                **a,
                AppE::Call { .. }
                    | AppE::Php { .. }
                    | AppE::Query(_)
                    | AppE::Create { .. }
                    | AppE::Held { .. }
                    | AppE::Fresh { .. }
                    | AppE::Related { .. }
                    | AppE::Column { .. }
                    | AppE::ModelColl(_)
                    | AppE::Coll(_)
                    | AppE::MapModels { .. }
                    | AppE::QueryParam(_)
                    | AppE::RouteParam(_)
                    | AppE::RouteKey(_)
                    | AppE::ClientIp
                    | AppE::Url(_)
                    | AppE::OptField { .. }
                    | AppE::MustField { .. }
                    | AppE::Widen(..)
                    | AppE::OptChain { .. }
                    | AppE::OptThen { .. }
                    | AppE::MatchSome { .. }
                    | AppE::Clock { .. }
                    | AppE::NoneOf(_)
                    | AppE::InputValue(_)
                    | AppE::Attribute { .. }
                    | AppE::HasAttribute(_)
                    | AppE::RecordNew { .. }
                    | AppE::RecordField { .. }
                    | AppE::Exception(_)
                    | AppE::Exc(_)
                    | AppE::Rethrow(_)
            ),
            _ => false,
        },
        Visit::Op { op, .. } => !matches!(op, "tenancy_initialized" | "current_tenant_key"),
        // Its body is asked too.
        Visit::Call { tenant, .. } => !tenant,
        Visit::Query(q) => q.connection.as_deref().is_none_or(one_for_all),
        Visit::Reads(_)
        | Visit::Rows(_)
        | Visit::Var(_)
        | Visit::Read(_)
        | Visit::Http
        | Visit::Leaves(_) => true,
        Visit::OwnConnection(_)
        | Visit::Moved(_)
        | Visit::MovedCall(_)
        | Visit::HookCall { .. }
        | Visit::Loads { .. }
        | Visit::RowsOf { .. }
        | Visit::Service(_)
        | Visit::View(_)
        | Visit::ViewComputed { .. }
        | Visit::Login
        | Visit::Dispatch(_) => false,
    }
}

/// Whether a connection a query names is the same one in every tenant: not the tenant's own, nor one
/// a setting names, which a tenant may have its own value of. The central connection's is the
/// package's, and it is central.
fn one_for_all(name: &str) -> bool {
    match name.strip_prefix("config:") {
        Some(key) => key == crate::models::CENTRAL_KEY,
        None => name != TENANT,
    }
}

/// Whether a part of an expression over PHP's values only computes from the ones it is given: a
/// literal, a variable, an operator, a `match`, a built-in function. `config()` isn't one, since
/// a tenant may have settings of its own; nor is a call of the app's code.
fn only_computes(kind: &ExprKind) -> bool {
    match kind {
        ExprKind::Str(_)
        | ExprKind::Int(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::Null
        | ExprKind::RawInt(_)
        | ExprKind::Const(_)
        | ExprKind::Var(_)
        | ExprKind::Prop { .. }
        | ExprKind::NonNull(_)
        | ExprKind::EnumCase { .. }
        | ExprKind::EnumValue(_)
        | ExprKind::EnumFrom { .. }
        | ExprKind::ClassConst { .. }
        | ExprKind::Owned(_)
        | ExprKind::Cloned(_)
        | ExprKind::Widen(_)
        | ExprKind::SomeOf(_)
        | ExprKind::Upcast(_)
        | ExprKind::ToValue { .. }
        | ExprKind::FromValue { .. }
        | ExprKind::Truthy(_)
        | ExprKind::ToStr(_)
        | ExprKind::IntValue(_)
        | ExprKind::Not(_)
        | ExprKind::Logic { .. }
        | ExprKind::FloatArith { .. }
        | ExprKind::Cmp { .. }
        | ExprKind::Bit { .. }
        | ExprKind::FloatNeg(_)
        | ExprKind::BitNot(_)
        | ExprKind::IntFrom(_)
        | ExprKind::FloatMath { .. }
        | ExprKind::IsNone(_)
        | ExprKind::ValueIsNull(_)
        | ExprKind::IsInstance { .. }
        | ExprKind::ArrayLit(_)
        | ExprKind::Closure(_)
        | ExprKind::Ternary { .. }
        | ExprKind::Elvis { .. }
        | ExprKind::Bound
        | ExprKind::Match(_)
        | ExprKind::Coalesce { .. }
        | ExprKind::Isset(_)
        | ExprKind::Empty(_)
        | ExprKind::Throw(_)
        | ExprKind::ArrExcept { .. } => true,
        ExprKind::Rt { f, .. } => computes(*f),
        ExprKind::This
        | ExprKind::Ref { .. }
        | ExprKind::DerefRef(_)
        | ExprKind::OptRef(_)
        | ExprKind::New { .. }
        | ExprKind::StaticCall { .. }
        | ExprKind::MethodCall { .. }
        | ExprKind::NullsafeCall { .. }
        | ExprKind::IncDec { .. }
        | ExprKind::ContainerBuild(_)
        | ExprKind::Scoped { .. }
        | ExprKind::Hole => false,
    }
}

/// Whether a runtime function only computes from its arguments, or gives a random number or the
/// time.
fn computes(f: RtFn) -> bool {
    match f {
        RtFn::Strlen
        | RtFn::Substr
        | RtFn::Strtoupper
        | RtFn::Strtolower
        | RtFn::Ucfirst
        | RtFn::Bin2hex
        | RtFn::Base64Encode
        | RtFn::Base64Decode
        | RtFn::Trim
        | RtFn::Rtrim
        | RtFn::Ltrim
        | RtFn::Strtr
        | RtFn::StrReplace
        | RtFn::StrContains
        | RtFn::StrStartsWith
        | RtFn::StrEndsWith
        | RtFn::StrPad
        | RtFn::StrRepeat
        | RtFn::Implode
        | RtFn::Explode
        | RtFn::Sprintf
        | RtFn::NumberFormat
        | RtFn::NumberFormatLong
        | RtFn::NumberFormatValue
        | RtFn::Hexdec
        | RtFn::Dechex
        | RtFn::Hash
        | RtFn::HashHmac
        | RtFn::HashEquals
        | RtFn::JsonEncode
        | RtFn::JsonDecodeAssoc
        | RtFn::Concat
        | RtFn::IntToStr
        | RtFn::FloatToStr
        | RtFn::BoolToStr
        | RtFn::ToStr
        | RtFn::Count
        | RtFn::ArrayRand
        | RtFn::ArrayValues
        | RtFn::ArrayKeys
        | RtFn::ArraySum
        | RtFn::ArrayFlip
        | RtFn::ArrayDiffKey
        | RtFn::ArrayFill
        | RtFn::InArray
        | RtFn::ArrayKeyExists
        | RtFn::ArrayIsList
        | RtFn::ArrayMerge
        | RtFn::ArrayMap
        | RtFn::ArrayFilter
        | RtFn::ArrayFilterTruthy
        | RtFn::IsArray
        | RtFn::IsInt
        | RtFn::IsString
        | RtFn::IsNumeric
        | RtFn::Get
        | RtFn::ToArray
        | RtFn::IntAdd
        | RtFn::IntSub
        | RtFn::IntMul
        | RtFn::IntMod
        | RtFn::Intdiv
        | RtFn::Add
        | RtFn::Sub
        | RtFn::Mul
        | RtFn::Div
        | RtFn::Fdiv
        | RtFn::Modulo
        | RtFn::Pow
        | RtFn::Neg
        | RtFn::Shl
        | RtFn::Shr
        | RtFn::Round
        | RtFn::RoundValue
        | RtFn::Abs
        | RtFn::Min
        | RtFn::Max
        | RtFn::FloatToInt
        | RtFn::ToInt
        | RtFn::ToFloat
        | RtFn::Compare
        | RtFn::Lt
        | RtFn::Le
        | RtFn::Gt
        | RtFn::Ge
        | RtFn::Identical
        | RtFn::LooseEq
        | RtFn::MtSrand
        | RtFn::MtRand
        | RtFn::MtRandRange
        | RtFn::MtGetrandmax
        | RtFn::RandomInt
        | RtFn::RandomBytes
        | RtFn::Time
        | RtFn::NowTimestamp => true,
        RtFn::Config => false,
    }
}
