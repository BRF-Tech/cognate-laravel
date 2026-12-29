//! A typed walk over the body tree: every call of one of the app's functions
//! (`AppE::Call`) a statement or an expression holds, at any depth: arguments, arrays and
//! objects, closures' bodies, `match` and `?:` arms, chains, blocks, `try` and its catches,
//! loops, callbacks, queries, writes and the console, HTTP and worker nodes. It reports the views
//! the body renders too (`E::View`, `E::ViewComputed`), for the routes that may show PHP's flash
//! (php-session-csrf, `flash.rs`), and the members of the app's services it runs, for a target
//! that can't print them all.
//!
//! Every `match` names each variant and every pattern names each field, without `_` arms or
//! `..`: a new variant or field doesn't compile until someone decides whether it holds a body
//! expression. A `php_ir` tree (an island's code) can't hold one: its type is the services'.

use super::app::{AppE, AppQuery, AppS, DispatchArm, QEnd};
use super::coll::CollOp;
use super::console::ConsoleE;
use super::http::{HttpE, HttpOpt, RetryOpt};
use super::login::LoginE;
use super::loops::{CollE, ForEachJson};
use super::session::{SessionOp, SessionWrite};
use super::try_::{CatchS, ExcE, TryS};
use super::upsert::{DraftNew, DraftSave, Upsert};
use super::views::ViewCallE;
use super::worker::{WorkerE, WorkerS};
use super::{E, IslandBind, QueryEnd, S, ServiceArg, Ty};
use crate::php::BinOp;
use crate::php_ir::{BOOTED, CONSTRUCTOR, ClassRef, member_key};

/// What the walk meets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Visit<'a> {
    /// An expression, before what it holds.
    Expr(&'a E),
    /// A statement, before what it holds.
    Stmt(&'a S),
    /// A query, before what it holds.
    Query(&'a AppQuery),
    /// A call of one of the app's functions, and whether it may leave a tenant initialized for
    /// its caller (`AppE::Call::tenant`).
    Call { function: &'a str, tenant: bool },
    /// A view rendered by name (`E::View`).
    View(&'a str),
    /// A view whose name is computed at run time (`E::ViewComputed`): the converted views the
    /// name may be, and those of its candidates that didn't convert.
    ViewComputed {
        views: &'a [String],
        untranslated: &'a [String],
    },
    /// A member of the app's services the body itself runs, by `php_ir::member_key`: what it
    /// runs in turn is `ir::App::service_calls`.
    Service(&'a str),
    /// A read of a model's rows that has no condition on the ones PHP soft-deleted.
    Reads(&'a str),
    /// The relations of a model an expression loads (`a.b`), without that condition either.
    Loads { model: &'a str, path: &'a str },
    /// A read of a model's rows that has the condition, or reads one again (`fresh()`).
    Rows(&'a str),
    /// The relations of a model an expression loads (`a.b`), with the condition.
    RowsOf { model: &'a str, path: &'a str },
    /// A read or a write of a model's rows that names no connection: it uses the current one.
    /// Everything here that holds a model says it, or names the field for why it doesn't
    /// (`every_model_has_a_connection`).
    OwnConnection(&'a str),
    /// Inside a query that names its connection (`on_named`), what reads or writes rows of its
    /// own: a model, or a service member, which may.
    Moved(&'a str),
    /// The same of a call of one of the app's functions: its body tells.
    MovedCall(&'a str),
    /// An observer of a write of a model that names its connection (`hooks`), which runs on the
    /// current one.
    HookCall { model: &'a str, function: &'a str },
    /// A variable read as a whole, not for one column of it.
    Var(&'a Ty),
    /// The body logs in or out of the app's own guard (`body_login.rs`).
    Login,
    /// A read of a validated input's field (`E::InputField`).
    Read(&'a E),
    /// A runtime operation (`AppE::Php`), and text hashed for a column (`hashed_fits`).
    Op { op: &'a str, args: &'a [E] },
    /// A queued job sent (`AppS::Dispatch`), after what its arguments read.
    Dispatch(&'a AppS),
    /// A request sent with Laravel's HTTP client, after what its URL, options and data read.
    Http,
    /// Something left in the session: what a redirect flashes, a write of PHP's session (nothing
    /// named), or what a refused validation flashes (nothing named).
    Leaves(&'a [super::redirect::Flash]),
}

/// `+=` or `-=` of an integer column. A `+`, `-` or `*` of integers has itself as its argument.
const INT_ARITHMETIC: Visit<'static> = Visit::Op {
    op: "int_arithmetic",
    args: &[],
};

/// A visitor of what the walk meets.
pub type OnCall<'f> = dyn FnMut(Visit<'_>) + 'f;

/// How many calls of functions that may start a tenant `stmts` hold, at any depth.
pub fn tenant_calls(stmts: &[S]) -> usize {
    let mut n = 0;
    each_call_in_stmts(stmts, &mut |v| {
        if let Visit::Call { tenant: true, .. } = v {
            n += 1;
        }
    });
    n
}

/// The views `stmts` render (by name, and the candidates of computed names), the candidates
/// that didn't convert, and the app's functions they call: at any depth.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Renders {
    pub views: std::collections::BTreeSet<String>,
    pub untranslated: std::collections::BTreeSet<String>,
    pub calls: std::collections::BTreeSet<String>,
}

pub fn renders(stmts: &[S]) -> Renders {
    let mut r = Renders::default();
    each_call_in_stmts(stmts, &mut |v| match v {
        Visit::Call { function, .. } => {
            r.calls.insert(function.to_owned());
        }
        Visit::View(name) => {
            r.views.insert(name.to_owned());
        }
        Visit::ViewComputed {
            views,
            untranslated,
        } => {
            r.views.extend(views.iter().cloned());
            r.untranslated.extend(untranslated.iter().cloned());
        }
        Visit::Expr(_)
        | Visit::Stmt(_)
        | Visit::Query(_)
        | Visit::Service(_)
        | Visit::Login
        | Visit::Reads(_)
        | Visit::Loads { .. }
        | Visit::Rows(_)
        | Visit::RowsOf { .. }
        | Visit::OwnConnection(_)
        | Visit::Moved(_)
        | Visit::MovedCall(_)
        | Visit::HookCall { .. }
        | Visit::Var(_)
        | Visit::Read(_)
        | Visit::Op { .. }
        | Visit::Dispatch(_)
        | Visit::Http
        | Visit::Leaves(_) => {}
    });
    r
}

/// What running a body may run: the app's functions, by their generated names, and the members of
/// the services, by `php_ir::member_key`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reached {
    pub functions: std::collections::BTreeSet<String>,
    pub members: std::collections::BTreeSet<String>,
}

/// What `body` reaches through the app's functions and the services' own calls, at any depth. A
/// member `stops` names is reached, and nothing after it: a stub, which fails closed.
pub fn reached(app: &crate::ir::App, body: &[S], stops: &dyn Fn(&str) -> bool) -> Reached {
    let mut out = Reached::default();
    let mut bodies = vec![body];
    while let Some(body) = bodies.pop() {
        each_call_in_stmts(body, &mut |v| match v {
            Visit::Call { function, .. } => {
                if out.functions.insert(function.to_owned())
                    && let Some(f) = app.app_fns.iter().find(|f| f.rust == function)
                {
                    bodies.extend(f.body.as_deref().ok());
                }
            }
            Visit::Service(member) => {
                out.members.insert(member.to_owned());
            }
            Visit::Expr(_)
            | Visit::Stmt(_)
            | Visit::Query(_)
            | Visit::View(_)
            | Visit::ViewComputed { .. }
            | Visit::Login
            | Visit::Reads(_)
            | Visit::Loads { .. }
            | Visit::Rows(_)
            | Visit::RowsOf { .. }
            | Visit::OwnConnection(_)
            | Visit::Moved(_)
            | Visit::MovedCall(_)
            | Visit::HookCall { .. }
            | Visit::Var(_)
            | Visit::Read(_)
            | Visit::Op { .. }
            | Visit::Dispatch(_)
            | Visit::Http
            | Visit::Leaves(_) => {}
        });
    }
    let mut next: Vec<String> = out.members.iter().cloned().collect();
    while let Some(member) = next.pop() {
        if stops(&member) {
            continue;
        }
        for m in app.service_calls.get(&member).into_iter().flatten() {
            if out.members.insert(m.clone()) {
                next.push(m.clone());
            }
        }
    }
    out
}

/// Every `AppE::Call` in `stmts`, at any depth, in the order they appear.
pub fn each_call_in_stmts(stmts: &[S], f: &mut OnCall<'_>) {
    for s in stmts {
        each_call_in_stmt(s, f);
    }
}

/// Every `AppE::Call` in `s`, at any depth.
pub fn each_call_in_stmt(s: &S, f: &mut OnCall<'_>) {
    f(Visit::Stmt(s));
    match s {
        S::Let {
            name: _,
            value,
            mutable: _,
        } => each_call(value, f),
        // `$n++`: a counter doesn't come to the end of the integers.
        S::Assign {
            name,
            value: E::Binary(BinOp::Add | BinOp::Sub, l, r, Ty::Int),
        } if matches!((&**l, &**r), (E::Var(v, _), E::Int(1)) if v.trim_start_matches("r#") == name.trim_start_matches("r#")) =>
            {}
        S::Assign { name: _, value } => each_call(value, f),
        S::If {
            branches,
            otherwise,
        } => {
            for (cond, body) in branches {
                each_call(cond, f);
                each_call_in_stmts(body, f);
            }
            if let Some(body) = otherwise {
                each_call_in_stmts(body, f);
            }
        }
        S::ForEach { var: _, iter, body } => {
            each_call(iter, f);
            each_call_in_stmts(body, f);
        }
        S::Return(x) => each_call(x, f),
        S::Abort(_) => {}
        S::Expr(x) => each_call(x, f),
        S::ReturnUnit => {}
        S::ReturnValue(x) => each_call(x, f),
        S::ReturnCode(_) => {}
        S::ConsoleLine(x) => each_call(x, f),
        S::SetLocale(x) => each_call(x, f),
        S::AbortWith(_, x) => each_call(x, f),
        S::LetSome {
            name: _,
            value,
            truthy_text: _,
            otherwise,
            mutable: _,
        } => {
            each_call(value, f);
            each_call_in_stmts(otherwise, f);
        }
        S::Next => {}
        S::NextInto {
            var: _,
            mutable: _,
            kept: _,
        } => {}
        S::SetHeader {
            var: _,
            name: _,
            value,
            replace: _,
        } => each_call(value, f),
        S::RemoveHeader { var: _, name: _ } => {}
        S::ReturnNextResponse(_) => {}
        S::InTenant { tenant, body } => {
            each_call(tenant, f);
            each_call_in_stmts(body, f);
        }
        S::SetAttribute(_, x, _) => each_call(x, f),
        S::App(a) => each_call_in_app_stmt(a, f),
        S::Worker(w) => each_call_in_worker_stmt(w, f),
        S::Island {
            binds,
            muts: _,
            block,
        } => {
            each_call_in_binds(binds, f);
            for member in block.callees() {
                f(Visit::Service(&member));
            }
        }
        S::Update {
            var: _,
            fields,
            quietly: _,
            model,
        } => {
            if let Some(model) = model {
                f(Visit::OwnConnection(model));
            }
            each_call_in_pairs(fields, f);
        }
        S::NotTranslated(_) => {}
        S::SessionWrite(w) => {
            let SessionWrite {
                ops,
                location: _,
                construct: _,
                keys: _,
            } = w;
            for op in ops {
                match op {
                    SessionOp::Put { key: _, value } => each_call(value, f),
                    SessionOp::Forget(_) => {}
                    SessionOp::Regenerate { destroy: _ } => {}
                    SessionOp::Migrate { destroy: _ } => {}
                }
            }
            f(Visit::Leaves(&[]));
        }
        S::EndTenant(_) => {}
        S::PackageCall {
            service: _,
            method: _,
            args,
        } => each_call(args, f),
    }
}

/// A read of a model's rows, `soft` when it leaves out the ones PHP soft-deleted itself.
fn rows(model: &str, soft: bool) -> Visit<'_> {
    if soft {
        Visit::Rows(model)
    } else {
        Visit::Reads(model)
    }
}

/// [`rows`] of a relation.
fn rows_of<'a>(model: &'a str, path: &'a str, soft: bool) -> Visit<'a> {
    if soft {
        Visit::RowsOf { model, path }
    } else {
        Visit::Loads { model, path }
    }
}

/// [`each_call`] in the value a column is read of: a variable there isn't read as a whole.
fn each_call_in_held(of: &E, f: &mut OnCall<'_>) {
    if !matches!(of, E::Var(..)) {
        each_call(of, f);
    }
}

/// Every `AppE::Call` in `e`, at any depth (its own included, after its arguments).
pub fn each_call(e: &E, f: &mut OnCall<'_>) {
    f(Visit::Expr(e));
    match e {
        E::Str(_) => {}
        E::Int(_) => {}
        E::Float(_) => {}
        E::Bool(_) => {}
        E::Null => {}
        E::Var(_, ty) => f(Visit::Var(ty)),
        E::JsonObject(items) => each_call_in_pairs(items, f),
        E::JsonArray(items) => each_call_in_list(items, f),
        E::ToJson(x) => each_call(x, f),
        E::Format(parts) => each_call_in_list(parts, f),
        E::Binary(op, l, r, ty) => {
            each_call(l, f);
            each_call(r, f);
            if matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul) && *ty == Ty::Int {
                f(Visit::Op {
                    op: "int_arithmetic",
                    args: std::slice::from_ref(e),
                });
            }
        }
        E::Not(x) => each_call(x, f),
        E::Field(of, _, _) => each_call_in_held(of, f),
        E::InputField(of, ..) => {
            each_call(of, f);
            f(Visit::Read(e));
        }
        E::FindOrFail {
            model,
            class: _,
            key,
        } => {
            f(Visit::Reads(model));
            f(Visit::OwnConnection(model));
            each_call(key, f);
        }
        E::Find { model, key } => {
            f(Visit::Reads(model));
            f(Visit::OwnConnection(model));
            each_call(key, f);
        }
        E::Bind {
            model,
            class: _,
            key,
            column: _,
            bits: _,
            mysql_text: _,
            soft,
        } => {
            f(rows(model, *soft));
            f(Visit::OwnConnection(model));
            each_call(key, f);
        }
        E::All { model } => {
            f(Visit::Reads(model));
            f(Visit::OwnConnection(model));
        }
        E::Query {
            model,
            class: _,
            filters,
            order: _,
            limit: _,
            terminal,
        } => {
            f(Visit::Reads(model));
            f(Visit::OwnConnection(model));
            each_call_in_filters(filters, f);
            match terminal {
                QueryEnd::Get => {}
                QueryEnd::GetFields(_) => {}
                QueryEnd::First => {}
                QueryEnd::FirstOrFail => {}
                QueryEnd::Count => {}
                QueryEnd::Exists => {}
            }
        }
        E::Load {
            model,
            value,
            relations,
            paths: _,
            soft,
        } => {
            f(Visit::OwnConnection(model));
            for path in relations {
                f(rows_of(model, path, soft.is_some()));
            }
            each_call(value, f);
        }
        E::Uuid => {}
        E::ToText(x) => each_call(x, f),
        E::IfElse(c, a, b) => {
            each_call(c, f);
            each_call(a, f);
            each_call(b, f);
        }
        E::UnwrapOr(v, d) => {
            each_call(v, f);
            each_call(d, f);
        }
        E::Func(_, args) => each_call_in_list(args, f),
        E::JsonResponse {
            value,
            status: _,
            content: _,
        } => each_call(value, f),
        E::Text { value, status: _ } => each_call(value, f),
        E::Redirect {
            to,
            status: _,
            flash,
        } => {
            each_call(to, f);
            for value in flash.iter().flat_map(super::redirect::Flash::values) {
                each_call(value, f);
            }
            // `intended()` takes the page out of the session.
            let pulls = matches!(&**to, E::Func(name, _) if name == super::redirect::INTENDED);
            if pulls || !flash.is_empty() {
                f(Visit::Leaves(flash));
            }
        }
        E::NoContent => {}
        E::Some(x) => each_call(x, f),
        E::View {
            name,
            data,
            calls,
            vite: _,
        } => {
            each_call_in_pairs(data, f);
            each_call_in_view_calls(calls, f);
            f(Visit::View(name));
        }
        E::ViewComputed {
            name,
            views,
            untranslated,
            namespaces: _,
            data,
            calls,
            why: _,
        } => {
            f(Visit::ViewComputed {
                views,
                untranslated,
            });
            each_call(name, f);
            each_call_in_pairs(data, f);
            for (_, list) in calls {
                each_call_in_view_calls(list, f);
            }
        }
        E::Random(x) => each_call(x, f),
        E::SelfField(_, _) => {}
        E::Trans {
            key,
            replace,
            locale,
            json: _,
        } => {
            each_call(key, f);
            each_call_in_pairs(replace, f);
            if let Some(l) = locale {
                each_call(l, f);
            }
        }
        E::TransChoice {
            key,
            number,
            countable: _,
            refuses: _,
            replace,
            locale,
        } => {
            each_call(key, f);
            each_call(number, f);
            each_call_in_pairs(replace, f);
            if let Some(l) = locale {
                each_call(l, f);
            }
        }
        E::Locale => {}
        E::DefaultLocale => {}
        E::Header(_) => {}
        E::BearerToken => {}
        E::Elvis(a, b, _) => {
            each_call(a, f);
            each_call(b, f);
        }
        E::IsNull(x, _) => each_call(x, f),
        E::FieldIsNull {
            object,
            field: _,
            is_null: _,
        } => each_call(object, f),
        E::Sha256(x) => each_call(x, f),
        E::Now => {}
        E::OnConnection(_, x) => {
            // The query's own visit comes before those of its key and its conditions.
            let mut own = match &**x {
                E::Find { .. } | E::FindJson { .. } | E::Query { .. } => true,
                E::App(a) => matches!(**a, AppE::Related { .. }),
                _ => false,
            };
            on_named(true, f, |f| {
                each_call(x, &mut |v| {
                    if !(matches!(v, Visit::OwnConnection(_)) && std::mem::take(&mut own)) {
                        f(v);
                    }
                });
            });
        }
        E::Input(_) => {}
        E::JsonTruthy(x) => each_call(x, f),
        E::JsonGet {
            value,
            key: _,
            strict: _,
        } => each_call(value, f),
        E::FindJson { model, key, int: _ } => {
            f(Visit::Reads(model));
            f(Visit::OwnConnection(model));
            each_call(key, f);
        }
        E::Service {
            class,
            ctor,
            method,
            args,
            returns: _,
        } => {
            for a in args {
                match a {
                    ServiceArg::Value(x, _) => each_call(x, f),
                    ServiceArg::Default(_) => {}
                }
            }
            made(class, *ctor == BOOTED, f);
            f(Visit::Service(&member_key(&class.fqn, &method.php)));
        }
        E::App(a) => each_call_in_app(a, f),
        E::Worker(w) => each_call_in_worker(w, f),
        E::Http(h) => each_call_in_http(h, f),
        E::Island {
            binds,
            value,
            back: _,
        } => {
            each_call_in_binds(binds, f);
            for member in value.callees() {
                f(Visit::Service(&member));
            }
        }
        E::Console(c) => each_call_in_console(c, f),
    }
}

/// An object of `class` the container makes: with its constructor, or as the providers left the
/// singleton (`booted`).
fn made(class: &ClassRef, booted: bool, f: &mut OnCall<'_>) {
    let member = if booted { BOOTED } else { CONSTRUCTOR };
    f(Visit::Service(&member_key(&class.fqn, member)));
}

fn each_call_in_list(list: &[E], f: &mut OnCall<'_>) {
    for x in list {
        each_call(x, f);
    }
}

fn each_call_in_pairs(pairs: &[(String, E)], f: &mut OnCall<'_>) {
    for (_, x) in pairs {
        each_call(x, f);
    }
}

fn each_call_in_filters(filters: &[(String, &'static str, E)], f: &mut OnCall<'_>) {
    for (_, _, x) in filters {
        each_call(x, f);
    }
}

fn each_call_in_opt(x: &Option<E>, f: &mut OnCall<'_>) {
    if let Some(x) = x {
        each_call(x, f);
    }
}

fn each_call_in_binds(binds: &[IslandBind], f: &mut OnCall<'_>) {
    for b in binds {
        let IslandBind {
            name: _,
            value,
            conv: _,
            mutable: _,
        } = b;
        each_call(value, f);
    }
}

fn each_call_in_view_calls(calls: &[ViewCallE], f: &mut OnCall<'_>) {
    for c in calls {
        let ViewCallE {
            n: _,
            files: _,
            value,
        } = c;
        each_call(value, f);
    }
}

fn each_call_in_app(a: &AppE, f: &mut OnCall<'_>) {
    match a {
        AppE::PhpGuard { guard: _, ask: _ } => {}
        AppE::Login(l) => match l {
            LoginE::User {
                via: _,
                model,
                asks: _,
            } => f(Visit::OwnConnection(model)),
            LoginE::Session(_) | LoginE::ForgetToken => {}
            LoginE::IssueToken { user, name } => {
                // The token is written where the user is.
                if let E::Var(_, Ty::Model(model)) = &**user {
                    f(Visit::OwnConnection(model));
                }
                each_call(user, f);
                each_call(name, f);
            }
            LoginE::Attempt {
                model,
                login,
                password,
                remember,
            } => {
                f(Visit::OwnConnection(model));
                f(Visit::Login);
                each_call(login, f);
                each_call(password, f);
                each_call(remember, f);
            }
            LoginE::Login {
                model,
                user,
                remember,
            } => {
                f(Visit::OwnConnection(model));
                f(Visit::Login);
                each_call(user, f);
                each_call(remember, f);
            }
            LoginE::May {
                user,
                var: _,
                allowed,
            } => {
                each_call(user, f);
                each_call(allowed, f);
            }
            LoginE::Logout { model } => {
                f(Visit::OwnConnection(model));
                f(Visit::Login);
            }
        },
        AppE::ModelColl(op) => each_call_in_coll(op, f),
        AppE::GuardUser {
            guard: _,
            class: _asked_in_php,
            in_request: _,
        } => {}
        AppE::RawAttributes {
            var: _,
            attrs: _,
            when: _,
        } => {}
        AppE::MatchSome {
            var: _,
            some,
            none,
            truthy_text: _,
        } => {
            each_call(some, f);
            each_call(none, f);
        }
        AppE::GuardUserGet {
            of,
            what: _,
            name: _,
        } => each_call(of, f),
        AppE::Call {
            function,
            args,
            request: _,
            locale: _,
            tenant,
        } => {
            each_call_in_list(args, f);
            f(Visit::Call {
                function,
                tenant: *tenant,
            });
        }
        AppE::Attribute { name: _, ty: _ } => {}
        AppE::HasAttribute(_) => {}
        AppE::Validated { path: _, ignored } => {
            each_call_in_list(ignored, f);
            f(Visit::Leaves(&[]));
        }
        AppE::QueryParam(_) => {}
        AppE::RouteParam(_) | AppE::RouteKey(_) => {}
        AppE::ClientIp => {}
        AppE::Url(x) => each_call(x, f),
        AppE::ValidatedJson {
            path: _,
            keys: _,
            ignored,
        } => {
            each_call_in_list(ignored, f);
            f(Visit::Leaves(&[]));
        }
        AppE::ValidatedPick { of, keys: _ } => each_call(of, f),
        AppE::Upload(u) => {
            each_call(&u.of, f);
            if let Some((directory, _)) = &u.store {
                each_call(directory, f);
            }
        }
        AppE::NoneOf(_) => {}
        AppE::Booted { class, booted } => made(class, *booted, f),
        AppE::ClassDispatch {
            class,
            iface: _,
            arms,
        } => {
            each_call(class, f);
            for (_, arm) in arms {
                match arm {
                    DispatchArm::Build(class) => made(class, false, f),
                    DispatchArm::Fail(_, _) => {}
                }
            }
        }
        AppE::InputValue(_) => {}
        AppE::PageState {
            total,
            per_page,
            sides: _,
            query: _,
            previous,
            next,
        } => {
            for x in [total, per_page, previous, next] {
                each_call(x, f);
            }
        }
        AppE::RecordNew { ty: _, fields } => each_call_in_pairs(fields, f),
        AppE::RecordField { base, field: _ } => each_call(base, f),
        // `new X(..)` of literals (`exceptions::ExcLit`): no body expression.
        AppE::Exception(_) => {}
        AppE::Rethrow(_) => {}
        AppE::Php { op, args } => {
            each_call_in_list(args, f);
            f(Visit::Op { op, args });
        }
        AppE::Related {
            of,
            of_optional: _,
            target,
            kind: _,
            fk: _,
            fk_nullable: _,
            other: _,
            soft,
        } => {
            f(rows(target, *soft));
            f(Visit::OwnConnection(target));
            each_call(of, f);
        }
        AppE::OptField {
            of,
            field: _,
            nullable: _,
            widen: _,
            time: _,
            json: _,
        } => each_call_in_held(of, f),
        AppE::MustField {
            of,
            field: _,
            widen: _,
            copy: _,
            nullable: _,
            time: _,
            json: _,
        } => each_call_in_held(of, f),
        AppE::Widen(x, _) => each_call(x, f),
        AppE::Query(q) => each_call_in_query(q, f),
        AppE::Loaded {
            of,
            of_optional: _,
            field: _,
            many: _,
            wrap: _,
        } => each_call(of, f),
        AppE::Create {
            model,
            fields,
            held: _,
            sent,
        } => {
            f(Visit::OwnConnection(model));
            each_call_in_pairs(fields, f);
            each_call_in_pairs(sent, f);
        }
        AppE::Held {
            of,
            columns: _,
            left: _,
            when,
            sent,
            moved,
        } => {
            each_call_in_pairs(sent, f);
            for (_, _, c) in moved {
                each_call(c, f);
            }
            each_call(of, f);
            if let Some(w) = when {
                each_call(w, f);
            }
        }
        // A target PHP soft-deletes has its condition among the clauses.
        AppE::ViewLoad {
            value,
            many: _,
            paths,
            clauses,
        } => {
            for path in paths {
                for (n, (model, field)) in path.iter().enumerate() {
                    let soft = clauses.iter().any(|(p, _)| p == &path[..=n]);
                    f(rows_of(model, field, soft));
                    f(Visit::OwnConnection(model));
                }
            }
            each_call(value, f);
            for (_, q) in clauses {
                each_call_in_query(q, f);
            }
        }
        AppE::RefMut {
            var: _,
            model: _passed,
        } => {}
        AppE::Upsert(u) => each_call_in_upsert(u, f),
        AppE::Column { value, col } => {
            each_call(value, f);
            if col.ty == crate::ir::FieldType::PasswordHash {
                f(Visit::Op {
                    op: if col.from_opt {
                        "opt_hashed_fits"
                    } else {
                        "hashed_fits"
                    },
                    args: std::slice::from_ref(value),
                });
            }
        }
        AppE::MapModels { list, var: _, body } => {
            each_call(list, f);
            each_call(body, f);
        }
        AppE::Fresh { model, of } => {
            each_call(of, f);
            f(Visit::Rows(model));
            f(Visit::OwnConnection(model));
        }
        AppE::PreferredLanguage(x) => each_call(x, f),
        AppE::OptChain { of, body } => {
            each_call(of, f);
            each_call(body, f);
        }
        AppE::OptThen { of, body } => {
            each_call(of, f);
            each_call(body, f);
        }
        AppE::Clock { op: _, args } => each_call_in_list(args, f),
        AppE::Exc(x) => each_call_in_exc(x, f),
        AppE::Coll(c) => match &**c {
            CollE::IsEmpty(x) => each_call(x, f),
            CollE::IsNotEmpty(x) => each_call(x, f),
            CollE::Count(x) => each_call(x, f),
        },
    }
}

/// Walks what a query holds. Both targets run it where the query is: with a connection of its own
/// (`named`), each other read or write in it is there too.
fn on_named(named: bool, f: &mut OnCall<'_>, held: impl FnOnce(&mut OnCall<'_>)) {
    if !named {
        return held(f);
    }
    held(&mut |v| {
        if let Visit::OwnConnection(what)
        | Visit::Loads { model: what, .. }
        | Visit::RowsOf { model: what, .. }
        | Visit::Service(what) = v
        {
            f(Visit::Moved(what));
        }
        if let Visit::Call { function, .. } = v {
            f(Visit::MovedCall(function));
        }
        f(v);
    });
}

/// Walks the observers of a write of `model`. With a connection of its own (`named`) both targets go
/// back to the one that was current for them, as PHP does.
fn hooks(named: bool, model: &str, f: &mut OnCall<'_>, calls: &[E]) {
    each_call_in_list(calls, &mut |v| {
        if let Visit::Call { function, .. } = v
            && named
        {
            f(Visit::HookCall { model, function });
        }
        f(v);
    });
}

fn each_call_in_query(q: &AppQuery, f: &mut OnCall<'_>) {
    f(Visit::Query(q));
    let AppQuery {
        model,
        class: _,
        connection,
        filters,
        groups,
        whens,
        order: _,
        limit: _,
        lock: _,
        with,
        with_rust: _,
        soft,
        soft_with,
        counts: _,
        end,
        guards,
        find_key,
    } = q;
    f(rows(model, *soft));
    if connection.is_none() {
        f(Visit::OwnConnection(model));
    }
    for path in with {
        f(rows_of(model, path, soft_with.is_some()));
    }
    on_named(connection.is_some(), f, |f| {
        each_call_in_filters(filters, f);
        for group in groups {
            each_call_in_filters(group, f);
        }
        for when in whens {
            each_call(&when.test, f);
            for (_, x, _) in &when.guards {
                each_call(x, f);
            }
            each_call_in_filters(&when.any, f);
        }
        match end {
            QEnd::Get => {}
            QEnd::Page(x, _) => each_call(x, f),
            QEnd::First => {}
            QEnd::FirstOrFail => {}
            QEnd::Count => {}
            QEnd::Exists => {}
            QEnd::Find(x, _) => each_call(x, f),
            QEnd::Pluck(_) | QEnd::PluckCast(..) => {}
            QEnd::GetFields(..) => {}
            QEnd::Delete | QEnd::MySqlUpsert(_) => {}
            QEnd::Update(sets) => each_call_in_pairs(sets, f),
            QEnd::PluckList(_) => {}
        }
        for (_, x, _) in guards {
            each_call(x, f);
        }
        if let Some((x, _)) = find_key {
            each_call(x, f);
        }
    });
}

fn each_call_in_upsert(u: &Upsert, f: &mut OnCall<'_>) {
    let Upsert {
        update: _,
        live_only,
        model,
        connection,
        find,
        values,
        compare: _,
        stamps,
        touch,
        on_created,
        on_updated,
        on_saved,
        with_created: _,
        mutable: _,
        created_raw: _,
        held: _,
        changes,
        before,
        draft_defaults: _,
    } = u;
    f(rows(model, *live_only));
    if connection.is_none() {
        f(Visit::OwnConnection(model));
    }
    on_named(connection.is_some(), f, |f| {
        each_call_in_pairs(find, f);
        each_call_in_pairs(values, f);
        each_call_in_pairs(stamps, f);
        each_call_in_opt(touch, f);
    });
    for calls in [on_created, on_updated, on_saved] {
        hooks(connection.is_some(), model, f, calls);
    }
    on_named(connection.is_some(), f, |f| each_call_in_opt(changes, f));
    hooks(connection.is_some(), model, f, before);
}

fn each_call_in_coll(op: &CollOp, f: &mut OnCall<'_>) {
    match op {
        CollOp::Filter {
            list,
            keyed: _,
            var: _,
            key_var: _,
            cond,
        } => {
            each_call(list, f);
            each_call_in_opt(cond, f);
        }
        CollOp::Values { list } => each_call(list, f),
        CollOp::Map {
            list,
            keyed: _,
            var: _,
            key_var: _,
            body,
        } => {
            each_call(list, f);
            each_call(body, f);
        }
        CollOp::MapBlock {
            list,
            keyed: _,
            var: _,
            key_var: _,
            body,
            ret: _,
            falls_through: _,
            value,
        } => {
            each_call(list, f);
            each_call_in_stmts(body, f);
            each_call(value, f);
        }
        CollOp::KeyBy {
            list,
            keyed: _,
            var: _,
            key,
        } => {
            each_call(list, f);
            each_call(key, f);
        }
        CollOp::Get { list, key } => {
            each_call(list, f);
            each_call(key, f);
        }
        CollOp::First { list, keyed: _ } => each_call(list, f),
        CollOp::Take {
            list,
            keyed: _,
            n: _,
        } => each_call(list, f),
        CollOp::JsonFilter(x) => each_call(x, f),
        CollOp::JsonTake(x, _) => each_call(x, f),
        CollOp::JsonValues(x) => each_call(x, f),
        CollOp::JsonCount(x) => each_call(x, f),
        CollOp::FlatMap {
            list,
            keyed: _,
            var: _,
            key_var: _,
            body,
        } => {
            each_call(list, f);
            each_call(body, f);
        }
        CollOp::JsonMap {
            list,
            var: _,
            key_var: _,
            item: _,
            body,
        } => {
            each_call(list, f);
            each_call(body, f);
        }
        CollOp::JsonUnique(x) => each_call(x, f),
    }
}

fn each_call_in_console(c: &ConsoleE, f: &mut OnCall<'_>) {
    match c {
        ConsoleE::PhpJson(x) => each_call(x, f),
        ConsoleE::ObjEntries {
            value,
            iface: _,
            key: _,
        } => each_call(value, f),
        ConsoleE::EntryPart(_, _) => {}
        ConsoleE::Random { list, keyed: _ } => each_call(list, f),
        ConsoleE::GroupBy {
            list,
            field: _,
            kind: _,
        } => each_call(list, f),
        ConsoleE::GroupGet { groups, key } => {
            each_call(groups, f);
            each_call(key, f);
        }
        ConsoleE::SortBy {
            list,
            keyed: _,
            field: _,
        } => each_call(list, f),
        ConsoleE::Central => {}
        ConsoleE::CacheRemember {
            key,
            ttl,
            function: _,
            returns: _,
            strict: _,
        } => {
            each_call(key, f);
            each_call_in_opt(ttl, f);
        }
        ConsoleE::CacheForget(x) => each_call(x, f),
        ConsoleE::EnumValue { model, .. } => each_call(model, f),
        ConsoleE::PackageWrite {
            service: _,
            method: _,
            args,
            model: _php_writes,
            key_field: _,
            int_key: _,
        } => each_call(args, f),
    }
}

fn each_call_in_http(h: &HttpE, f: &mut OnCall<'_>) {
    match h {
        HttpE::Send {
            method: _,
            url,
            options,
            data,
            query,
        } => {
            each_call(url, f);
            for o in options {
                each_call_in_http_opt(o, f);
            }
            each_call_in_opt(data, f);
            if let Some(q) = query {
                let (x, _) = &**q;
                each_call(x, f);
            }
            f(Visit::Http);
        }
        HttpE::JsonHeader(x) => each_call(x, f),
        HttpE::Response {
            response: _,
            method: _,
            arg,
        } => each_call_in_opt(arg, f),
        HttpE::Pool(items) => {
            for (_, inner) in items {
                each_call_in_http(inner, f);
            }
        }
        HttpE::Pooled {
            pool: _,
            key: _,
            method: _,
            arg,
        } => each_call_in_opt(arg, f),
    }
}

fn each_call_in_http_opt(o: &HttpOpt, f: &mut OnCall<'_>) {
    match o {
        HttpOpt::Headers {
            headers,
            filtered: _,
        } => {
            for (_, x, _) in headers {
                each_call(x, f);
            }
        }
        HttpOpt::Body {
            content,
            content_type,
        } => {
            each_call(content, f);
            each_call(content_type, f);
        }
        HttpOpt::Token(x) => each_call(x, f),
        HttpOpt::AcceptJson => {}
        HttpOpt::AsJson => {}
        HttpOpt::AsForm => {}
        HttpOpt::Timeout(x, _) => each_call(x, f),
        HttpOpt::Retry(r) => {
            let RetryOpt {
                times,
                waits,
                sleep,
                when,
                throw: _,
            } = &**r;
            each_call(times, f);
            if let Some(list) = waits {
                each_call_in_list(list, f);
            }
            each_call(sleep, f);
            if let Some((_, x)) = when {
                each_call(x, f);
            }
        }
    }
}

fn each_call_in_worker(w: &WorkerE, f: &mut OnCall<'_>) {
    match w {
        WorkerE::Path(_, x) => each_call_in_opt(x, f),
        WorkerE::Fs {
            op: _,
            args,
            fallible: _,
        } => each_call_in_list(args, f),
        WorkerE::FileInfo(x, _) => each_call(x, f),
        WorkerE::Count(x) => each_call(x, f),
        WorkerE::Attempts => {}
        WorkerE::TextToInt(x) => each_call(x, f),
        WorkerE::HashHmac { data, key } => {
            each_call(data, f);
            each_call(key, f);
        }
        WorkerE::TimeShift {
            at,
            seconds,
            factor: _,
        } => {
            each_call(at, f);
            each_call(seconds, f);
        }
        WorkerE::IntListAt {
            list: _,
            index,
            default,
        } => {
            each_call(index, f);
            if let Some(d) = default {
                each_call(d, f);
            }
        }
    }
}

fn each_call_in_worker_stmt(w: &WorkerS, f: &mut OnCall<'_>) {
    match w {
        WorkerS::Line { style: _, text } => each_call(text, f),
        WorkerS::NewLine(x) => each_call(x, f),
        WorkerS::Table { headers, rows } => {
            each_call_in_list(headers, f);
            each_call(rows, f);
        }
        WorkerS::ProgressNew { var: _, max } => each_call(max, f),
        WorkerS::ProgressAdvance { var: _, step } => each_call(step, f),
        WorkerS::ProgressStart { var: _, max } => each_call_in_opt(max, f),
        WorkerS::ProgressFinish { var: _ } => {}
        WorkerS::Fs { op: _, args } => each_call_in_list(args, f),
        WorkerS::Continue => {}
        WorkerS::Break => {}
        WorkerS::CallCommand {
            name: _,
            args,
            silent: _,
            line: _,
            target,
        } => {
            each_call_in_pairs(args, f);
            if let Some((_, list)) = target {
                each_call_in_list(list, f);
            }
        }
    }
}

fn each_call_in_exc(x: &ExcE, f: &mut OnCall<'_>) {
    match x {
        ExcE::New {
            classes: _,
            message,
            props,
            raise: _,
        } => {
            each_call(message, f);
            each_call_in_pairs(props, f);
        }
        ExcE::Raise(x) => each_call(x, f),
        ExcE::Message(x) => each_call(x, f),
        ExcE::Prop {
            of,
            name: _,
            int: _,
        } => each_call(of, f),
        ExcE::Is { of, class: _ } => each_call(of, f),
    }
}

fn each_call_in_try(t: &TryS, f: &mut OnCall<'_>) {
    let TryS {
        declared: _,
        body,
        catches,
        error: _,
        models: _,
    } = t;
    each_call_in_stmts(body, f);
    for c in catches {
        let CatchS {
            classes: _,
            var: _,
            body,
            foreign_fails_closed: _,
        } = c;
        each_call_in_stmts(body, f);
    }
}

fn each_call_in_app_stmt(a: &AppS, f: &mut OnCall<'_>) {
    match a {
        AppS::Throw(x) => each_call(x, f),
        AppS::Return(x) => each_call(x, f),
        AppS::ReturnResponse(x) => each_call(x, f),
        AppS::MergeInput(x) | AppS::SetRequestLocale(x) => each_call(x, f),
        AppS::ReturnVoid => {}
        AppS::Effect(x) => each_call(x, f),
        AppS::Declare {
            name: _,
            ty: _,
            mutable: _,
        } => {}
        AppS::Write {
            var: _,
            model,
            sets,
        } => {
            f(Visit::OwnConnection(model));
            each_call_in_filters(sets, f);
            // The model's own sum may leave the integers even where the row's didn't: another
            // request may have written the row since the model was read.
            if sets.iter().any(|(_, op, _)| op.starts_with(['+', '-'])) {
                f(INT_ARITHMETIC);
            }
        }
        AppS::InTenant { tenant, body } => {
            each_call(tenant, f);
            each_call_in_stmts(body, f);
        }
        AppS::Transaction {
            bind: _,
            assign: _,
            mutable: _,
            ret: _,
            body,
            falls_through: _,
            tenant,
        } => {
            each_call_in_stmts(body, f);
            each_call_in_opt(tenant, f);
        }
        AppS::SetField {
            var: _,
            field: _,
            op,
            value,
        } => {
            each_call(value, f);
            if op.starts_with(['+', '-']) && !op.ends_with('!') {
                f(INT_ARITHMETIC);
            }
        }
        AppS::Snapshot { var: _, field: _ } => {}
        AppS::Save {
            var: _,
            model,
            fields: _,
            touch,
            on_updated,
            changes,
        } => {
            f(Visit::OwnConnection(model));
            each_call_in_opt(touch, f);
            each_call_in_list(on_updated, f);
            each_call_in_opt(changes, f);
        }
        AppS::Refresh {
            var: _,
            model,
            class: _,
        } => {
            f(Visit::OwnConnection(model));
            f(Visit::Rows(model));
        }
        AppS::LetCreated {
            name: _,
            value,
            mutable: _,
        } => each_call(value, f),
        AppS::Dispatch {
            path: _,
            fields,
            after_commit: _,
            connection: _,
            queue: _,
            site: _,
            tenant: _,
        } => {
            each_call_in_pairs(fields, f);
            f(Visit::Dispatch(a));
        }
        AppS::Try(t) => each_call_in_try(t, f),
        AppS::ForEachJson(l) => {
            let ForEachJson {
                key: _,
                value: _,
                iter,
                body,
            } = &**l;
            each_call(iter, f);
            each_call_in_stmts(body, f);
        }
        AppS::JsonSet {
            var: _,
            keys,
            value,
        } => {
            for k in keys {
                each_call_in_opt(k, f);
            }
            each_call(value, f);
        }
        AppS::While { cond, body } => {
            each_call(cond, f);
            each_call_in_stmts(body, f);
        }
        AppS::MustSome {
            var: _,
            method: _,
            body,
        } => each_call_in_stmts(body, f),
        AppS::DraftNew(d) => {
            let DraftNew {
                var: _,
                model: _in_the_query,
                query,
                given,
                defaults: _,
                snapshots: _,
            } = &**d;
            each_call(query, f);
            each_call_in_pairs(given, f);
        }
        AppS::DraftSave(d) => {
            let DraftSave {
                var: _,
                model,
                connection,
                given: _,
                flagged: _,
                json: _,
                compare: _,
                stamps,
                touch,
                on_created,
                on_updated,
                on_saved,
                created_raw,
                changes,
            } = &**d;
            if connection.is_none() {
                f(Visit::OwnConnection(model));
            }
            on_named(connection.is_some(), f, |f| {
                each_call_in_pairs(stamps, f);
                each_call_in_opt(touch, f);
            });
            for calls in [on_created, on_updated, on_saved] {
                hooks(connection.is_some(), model, f, calls);
            }
            on_named(connection.is_some(), f, |f| {
                each_call_in_opt(created_raw, f);
                each_call_in_opt(changes, f);
            });
        }
        AppS::Fill {
            var: _,
            model,
            sets,
            touch,
            on_updated,
            changes,
            sent,
            quiet: _,
        } => {
            f(Visit::OwnConnection(model));
            each_call_in_pairs(sent, f);
            for (_, x, _) in sets {
                each_call(x, f);
            }
            each_call_in_opt(touch, f);
            each_call_in_list(on_updated, f);
            each_call_in_opt(changes, f);
        }
    }
}

#[cfg(test)]
mod tests {
    /// A write that keeps silent about its model would go to a tenant's rows for a model that is
    /// on the central connection.
    #[test]
    fn every_model_has_a_connection() {
        let ignored = concat!("model: ", "_");
        let source = include_str!("body_walk.rs");
        for (n, line) in source.lines().enumerate() {
            let silent = line
                .split_once(ignored)
                .is_some_and(|(_, rest)| !rest.starts_with(|c: char| c.is_ascii_lowercase()));
            assert!(!silent, "line {}: {line}", n + 1);
        }
    }
}
