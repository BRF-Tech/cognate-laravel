//! The user of the app's own session guard in a handler, and logging in and out of it.
//!
//! `$request->user()`, `auth()->user()`, `Auth::user()`, `id()`, `check()` and `guest()` ask PHP's
//! guard, which finds the user once and gives the same object to every caller: `open` reads it
//! once, into one variable, right before the first statement that needs it. `Auth::attempt()`,
//! `login()` and `logout()` are the target framework's own, with the session calls beside them
//! (`regenerate()`, `invalidate()`, `regenerateToken()`).
//!
//! All of it only where the generated app keeps the session itself. An app that still needs the PHP
//! app shares PHP's session (docs/bridge.md); a login here would start a second one, so there each
//! of these is a gap ([`Guard::why`]).

use std::collections::BTreeSet;

use super::{AppE, AppS, E, GapClass, HParam, Mode, S, T, Ty};
use crate::facts::Facts;
use crate::hooks;
use crate::names;
use crate::php::{self, Arg, AssignOp, BinOp, Expr, FunctionLike, Stmt, UnOp};

/// The variable that holds the framework's login guard in a handler.
pub const GUARD_VAR: &str = "cognate_login";
/// The call `open` puts where the user is read. No PHP function has a space in its name.
const READ: &str = "auth user";

/// `Gate::authorize()` and `Gate::allows()` where `open` read their user (`body_gate.rs`).
pub(super) const AUTHORIZE: &str = "gate authorize";
pub(super) const ALLOWS: &str = "gate allows";

/// How a guard finds the user of a request. Only a session logs in and out.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Via {
    #[default]
    Session,
    /// Sanctum's guard: the personal access token of the `Authorization` header.
    Token,
}

/// The session guard as a handler sees it.
#[derive(Debug, Clone, Default)]
pub struct Guard {
    pub via: Via,
    /// The generated user model, or why this handler can't ask the guard.
    pub model: Option<String>,
    pub why: String,
    /// Every route of the handler runs `auth`: there is a user.
    pub required: bool,
    /// The handler logs in or out, so the session calls beside that are the app's own session's.
    pub changes: bool,
    /// The controller has an `authorize()` of its own.
    pub own_authorize: bool,
    /// The variable `open` reads the user into.
    pub user: Option<String>,
    /// The handler calls other methods of its class, which may load relations on the user PHP
    /// keeps for the request.
    pub helped: bool,
    /// Why a call that logs in or out isn't translated, though reading the user may be.
    pub refused: Option<String>,
    /// Why the app's API tokens aren't issued or read here.
    pub no_tokens: Option<String>,
}

/// A change of the app's own login or session.
#[derive(Debug, Clone, PartialEq)]
pub enum LoginE {
    /// `$request->user()`: `Option<User>`. Not `asks`: read for a view, which asks for itself
    /// when it gets there (`php_user()`).
    User { via: Via, model: String, asks: bool },
    /// `$user->createToken($name)->plainTextToken` of a user of Sanctum's.
    IssueToken { user: Box<E>, name: Box<E> },
    /// `$request->user()->currentAccessToken()->delete()`.
    ForgetToken,
    /// `Auth::attempt(['email' => .., 'password' => ..], $remember)`: whether it logged in.
    Attempt {
        model: String,
        login: Box<E>,
        password: Box<E>,
        remember: Box<E>,
    },
    /// `Auth::login($user, $remember)`.
    Login {
        model: String,
        user: Box<E>,
        remember: Box<E>,
    },
    /// `Auth::logout()`.
    Logout { model: String },
    /// Whether the user, if there is one, may do something: `var` holds it in `allowed`.
    May {
        user: Box<E>,
        var: String,
        allowed: Box<E>,
    },
    /// `$request->session()->regenerate()`, `invalidate()` or `regenerateToken()`.
    Session(&'static str),
}

/// What a handler asks the guard.
#[derive(Clone, Copy, PartialEq)]
enum Ask {
    User,
    Id,
    Check,
    Guest,
    /// `Gate::authorize()` or `$this->authorize()`.
    Authorize,
    /// `Gate::allows()` or `check()`.
    Allows,
    Denies,
}

/// `Auth::method(..)` or `auth()->method(..)` on the default guard.
fn on_guard(e: &Expr) -> Option<(&str, &[Arg])> {
    match e {
        Expr::StaticCall {
            class,
            method,
            args,
        } if matches!(
            class.trim_start_matches('\\'),
            "Auth" | "Illuminate\\Support\\Facades\\Auth"
        ) =>
        {
            Some((method, args))
        }
        Expr::MethodCall {
            object,
            method,
            args,
            ..
        } if matches!(&**object, Expr::Call(n, a) if n == "auth" && a.is_empty()) => {
            Some((method, args))
        }
        _ => None,
    }
}

/// What a handler calls the guard by.
struct Names {
    /// Its variables that hold the request.
    requests: BTreeSet<String>,
    /// `$this->authorize()` is Laravel's, not a method of the app's own.
    authorizes: bool,
}

fn ask(e: &Expr, by: &Names) -> Option<Ask> {
    if let Some((method, args)) = on_guard(e) {
        return match method {
            _ if !args.is_empty() => None,
            "user" => Some(Ask::User),
            "id" => Some(Ask::Id),
            "check" => Some(Ask::Check),
            "guest" => Some(Ask::Guest),
            _ => None,
        };
    }
    match e {
        Expr::StaticCall { class, method, .. }
            if matches!(
                class.trim_start_matches('\\'),
                "Gate" | "Illuminate\\Support\\Facades\\Gate"
            ) =>
        {
            match method.as_str() {
                "authorize" => Some(Ask::Authorize),
                "allows" | "check" => Some(Ask::Allows),
                "denies" => Some(Ask::Denies),
                _ => None,
            }
        }
        Expr::MethodCall { object, method, .. }
            if by.authorizes
                && method == "authorize"
                && matches!(&**object, Expr::Var(v) if v == "this") =>
        {
            Some(Ask::Authorize)
        }
        Expr::MethodCall {
            object,
            method,
            args,
            ..
        } if method == "user"
            && args.is_empty()
            && (crate::inputs::is_request(object)
                || matches!(&**object, Expr::Var(v) if by.requests.contains(v))) =>
        {
            Some(Ask::User)
        }
        _ => None,
    }
}

/// A call that changes who is logged in.
fn changes(e: &Expr) -> bool {
    on_guard(e).is_some_and(|(m, _)| {
        !matches!(
            m,
            "user" | "id" | "check" | "guest" | "guard" | "hasUser" | "validate" | "viaRemember"
        )
    })
}

/// The gate's question `e` under the name its translation knows.
fn asks(name: &str, e: &Expr) -> Expr {
    match e {
        Expr::StaticCall { args, .. } | Expr::MethodCall { args, .. } => {
            Expr::Call(name.to_owned(), args.clone())
        }
        e => e.clone(),
    }
}

/// `e`, a question to the guard, asked of the variable that holds its user.
fn of_user(asked: Ask, e: &Expr, user: &str, key: &str, required: bool) -> Expr {
    let user = || Box::new(Expr::Var(user.to_owned()));
    match asked {
        Ask::User => *user(),
        Ask::Id => Expr::Prop {
            object: user(),
            name: key.to_owned(),
            nullsafe: !required,
        },
        Ask::Check if required => Expr::Bool(true),
        Ask::Guest if required => Expr::Bool(false),
        Ask::Check => Expr::Binary(BinOp::NotIdentical, user(), Box::new(Expr::Null)),
        Ask::Guest => Expr::Binary(BinOp::Identical, user(), Box::new(Expr::Null)),
        Ask::Authorize => asks(AUTHORIZE, e),
        Ask::Allows => asks(ALLOWS, e),
        Ask::Denies => Expr::Unary(UnOp::Not, Box::new(asks(ALLOWS, e))),
    }
}

/// The read [`open`] puts in a handler: the logged-in user, a row the database has.
pub(super) fn reads_user(e: &Expr) -> bool {
    matches!(e, Expr::Call(f, _) if f == READ)
}

fn any(s: &Stmt, f: impl Fn(&Expr) -> bool) -> bool {
    let mut hit = false;
    php::visit_stmt(s, &mut |e| hit |= f(e));
    hit
}

/// A call of a method of the handler's own class.
fn own_method(e: &Expr) -> bool {
    match e {
        Expr::MethodCall { object, .. } => matches!(&**object, Expr::Var(v) if v == "this"),
        Expr::StaticCall { class, .. } => matches!(class.as_str(), "self" | "static" | "parent"),
        _ => false,
    }
}

/// The session method `e` calls, on the request's session.
fn session_method(e: &Expr) -> Option<&str> {
    super::session::session_write(e)?;
    match e {
        Expr::MethodCall { method, args, .. } | Expr::StaticCall { method, args, .. }
            if args.is_empty() =>
        {
            Some(method)
        }
        _ => None,
    }
}

/// Reads the guard's user once: the handler with that read in place of its questions to the guard.
/// The error is why it stays as PHP wrote it.
pub fn open(f: &mut FunctionLike, guard: &mut Guard, key: &str) {
    name_user(f, guard, key);
    if guard.model.is_none() {
        // A `current_password` rule needs the user just as well: without one, the read it is
        // given names the reason.
        let read = Expr::Call(READ.to_owned(), Vec::new());
        for s in &mut f.body {
            php::rewrite_stmt(s, &mut |e| crate::inputs::give_password(e, &read));
        }
    }
}

fn name_user(f: &mut FunctionLike, guard: &mut Guard, key: &str) {
    let first_change = f.body.iter().position(|s| any(s, changes));
    guard.changes = first_change.is_some();
    if guard.changes
        && let Some(at) = f
            .body
            .iter()
            .position(|s| any(s, |e| on_guard(e).is_some_and(|(m, _)| m == "logout")))
        && !f.body[at + 1..]
            .iter()
            .any(|s| matches!(s, Stmt::Expr(_, e) if session_method(e) == Some("invalidate")))
    {
        guard.refused = Some(
            "`logout()` without `$request->session()->invalidate()` after it keeps the rest of the session in PHP; the framework's logout ends the session".to_owned(),
        );
    }
    let requests: BTreeSet<String> = f
        .params
        .iter()
        .filter(|p| {
            p.hint
                .as_deref()
                .is_some_and(|h| names::basename(h) == "Request")
        })
        .map(|p| p.name.clone())
        .collect();
    let by = Names {
        requests,
        authorizes: !guard.own_authorize,
    };
    // `current_password` compares with the user's own hash.
    let password = guard.model.is_some();
    let reads = |e: &Expr| ask(e, &by).is_some() || password && crate::inputs::asks_password(e);
    let Some(first) = f.body.iter().position(|s| any(s, reads)) else {
        return;
    };
    if let Some(change) = first_change
        && f.body[change..].iter().any(|s| any(s, reads))
    {
        guard.model = None;
        guard.why =
            "the handler asks for the logged-in user where it also changes who that is".to_owned();
    }
    // `$user = $request->user();` gives the guard's user that name.
    let alias = |s: &Stmt| match s {
        Stmt::Expr(
            _,
            Expr::Assign {
                op: AssignOp::Assign,
                target,
                value,
            },
        ) if ask(value, &by) == Some(Ask::User) => match &**target {
            Expr::Var(v) => Some(v.clone()),
            _ => None,
        },
        _ => None,
    };
    let aliases: BTreeSet<String> = f.body.iter().filter_map(alias).collect();
    let mut used: BTreeSet<String> = f.params.iter().map(|p| p.name.clone()).collect();
    let mut assigned = 0;
    for s in &f.body {
        php::visit_stmt(s, &mut |e| match e {
            Expr::Var(v) => {
                used.insert(v.clone());
            }
            Expr::Closure(c) => {
                used.extend(c.params.iter().map(|p| p.name.clone()));
                assigned += c
                    .params
                    .iter()
                    .filter(|p| aliases.contains(&p.name))
                    .count();
            }
            Expr::Assign { target, .. } => {
                if matches!(&**target, Expr::Var(v) if aliases.contains(v)) {
                    assigned += 1;
                }
            }
            _ => {}
        });
    }
    let name = match aliases.len() {
        0 if used.contains("auth_user") => None,
        0 => Some("auth_user".to_owned()),
        1 if assigned == 1 => aliases.first().cloned(),
        _ => None,
    };
    let Some(name) = name else {
        guard.model = None;
        guard.why = "the handler keeps the logged-in user under more than one name".to_owned();
        return;
    };
    guard.user = Some(name.clone());
    guard.helped = f.body.iter().any(|s| any(s, own_method));
    let line = f.body[first].line();
    f.body.retain(|s| alias(s).is_none());
    let hash = {
        let of = |nullsafe| Expr::Prop {
            object: Box::new(Expr::Var(name.clone())),
            name: "password".to_owned(),
            nullsafe,
        };
        if guard.required {
            of(false)
        } else {
            Expr::Binary(
                BinOp::Coalesce,
                Box::new(of(true)),
                Box::new(Expr::Str(String::new())),
            )
        }
    };
    let put = |e: &mut Expr| {
        if password {
            crate::inputs::give_password(e, &hash);
        }
        if let Some(asked) = ask(e, &by) {
            *e = of_user(asked, e, &name, key, guard.required);
        }
    };
    let captured = |c: &FunctionLike| {
        c.body.iter().any(|s| any(s, reads)) && !c.arrow && !c.uses.contains(&name)
    };
    for s in &mut f.body {
        // A closure that asks the guard takes the variable from the handler.
        php::rewrite_stmt(s, &mut |e| {
            if let Expr::Closure(c) = e
                && captured(c)
            {
                c.uses.push(name.clone());
            }
            put(e);
        });
    }
    f.body.insert(
        first.min(f.body.len()),
        Stmt::Expr(
            line,
            Expr::Assign {
                op: AssignOp::Assign,
                target: Box::new(Expr::Var(name)),
                value: Box::new(Expr::Call(READ.to_owned(), Vec::new())),
            },
        ),
    );
}

/// What stops the framework's login from answering as PHP's does: settings of config/hashing.php
/// and listeners of Laravel's auth events.
pub fn unlike_php(facts: &Facts) -> Option<String> {
    if let Some(why) = unlike_hashing(facts) {
        return Some(why);
    }
    const EVENTS: &str = "Illuminate\\Auth\\Events\\";
    const OF_LOGIN: [&str; 6] = [
        "Attempting",
        "Authenticated",
        "Failed",
        "Login",
        "Logout",
        "Validated",
    ];
    listened(facts, |e| {
        e.strip_prefix(EVENTS)
            .is_some_and(|e| OF_LOGIN.contains(&e))
    })
    .map(|e| format!("a listener of `{e}` runs when someone logs in or out"))
}

/// The first event `of` names that the app listens to, or its wildcard that may match one.
fn listened(facts: &Facts, of: impl Fn(&str) -> bool) -> Option<String> {
    let events = facts.events.as_ref()?;
    events
        .listeners
        .keys()
        .find(|e| of(e))
        .or_else(|| {
            events
                .wildcards
                .iter()
                .find(|w| w.starts_with('*') || w.starts_with("Illuminate"))
        })
        .cloned()
}

/// A setting of config/hashing.php that makes PHP's hasher another one than the framework's.
fn unlike_hashing(facts: &Facts) -> Option<String> {
    if let Some(file) = facts.parse("config/hashing.php") {
        let config = file.returned();
        let read = |path: &[&str]| {
            path.iter()
                .try_fold(config?, |at, key| super::adapters::item(at, key))
        };
        // `env('NAME', default)` without the variable: what a new installation has.
        let plain = |e: &Expr, want: &Expr| match e {
            Expr::Call(n, args) if n == "env" => Expr::positional(args, 1) == Some(want),
            e => e == want,
        };
        for (path, want) in [
            (&["driver"][..], Expr::Str("bcrypt".to_owned())),
            (&["bcrypt", "verify"], Expr::Bool(true)),
            (&["bcrypt", "limit"], Expr::Null),
            (&["rehash_on_login"], Expr::Bool(true)),
        ] {
            if read(path).is_some_and(|e| !plain(e, &want)) {
                return Some(format!(
                    "config/hashing.php sets `{}` to something else than Laravel's default",
                    path.join(".")
                ));
            }
        }
    }
    None
}

/// Laravel Sanctum's personal access tokens of an app: the user model that has them.
#[derive(Debug, Clone, PartialEq)]
pub struct Tokens {
    pub model: String,
    /// What `tokenable_type` holds for it.
    pub morph: String,
    /// The field and the column of its key.
    pub key: (String, String),
}

/// The app's tokens, or why the generated app can't issue and read them as Sanctum does.
pub fn tokens(
    facts: &Facts,
    models: &[crate::ir::Model],
    db: &crate::schema::DbSchema,
) -> Result<Tokens, String> {
    use crate::ir::FieldType;
    const SANCTUM: &str = "Laravel\\Sanctum\\";
    const TRAIT: &str = "Laravel\\Sanctum\\HasApiTokens";
    let user = models
        .iter()
        .find(|m| m.authenticatable)
        .ok_or("the app's user model isn't generated")?;
    let has = |class: &str| {
        std::iter::once(class.to_owned())
            .chain(facts.ancestors(class))
            .any(|c| {
                facts.class(&c).is_some_and(|(_, f)| {
                    f.class(&c).is_some_and(|c| {
                        c.traits.iter().any(|t| t.trim_start_matches('\\') == TRAIT)
                    })
                })
            })
    };
    if !has(&user.class) {
        return Err(format!("`{}` doesn't use `{TRAIT}` itself", user.class));
    }
    if let Some(other) = models
        .iter()
        .find(|m| m.class != user.class && has(&m.class))
    {
        return Err(format!("`{}` has API tokens too", other.class));
    }
    if user.soft {
        return Err(format!("`{}` is soft-deleted", user.class));
    }
    for name in [
        "tokens",
        "createToken",
        "generateTokenString",
        "currentAccessToken",
        "withAccessToken",
        "getMorphClass",
    ] {
        let method = hooks::Member::Method(name);
        let found = hooks::find(facts, &user.class, method, hooks::MODEL);
        if let hooks::Found::Own(_) = found {
            return Err(format!("`{}` has its own `{name}()`", user.class));
        }
        if let Some(why) = found.elsewhere(method) {
            return Err(why);
        }
    }
    let key = user
        .fields
        .iter()
        .find(|f| (f.key || f.name == "id") && f.ty == FieldType::I64)
        .ok_or_else(|| format!("the key of `{}` isn't an integer", user.class))?;
    // The table as Sanctum's migration makes it.
    let table = db
        .table("personal_access_tokens")
        .ok_or("the database has no `personal_access_tokens` table")?;
    for column in [
        "id",
        "tokenable_type",
        "tokenable_id",
        "name",
        "token",
        "abilities",
        "last_used_at",
        "expires_at",
        "created_at",
        "updated_at",
    ] {
        let Some(c) = table.columns.iter().find(|c| c.name == column) else {
            return Err(format!("`personal_access_tokens` has no `{column}`"));
        };
        if matches!(column, "id" | "tokenable_id") && !c.ty.to_ascii_lowercase().contains("int") {
            return Err(format!(
                "`personal_access_tokens.{column}` is `{}`, not an integer",
                c.ty
            ));
        }
    }
    if let Some(file) = facts.parse("config/sanctum.php") {
        let config = file.returned();
        let read = |key: &str| super::adapters::item(config?, key);
        let default = |e: &Expr, want: &[Expr]| {
            let e = match e {
                Expr::Call(n, args) if n == "env" => {
                    Expr::positional(args, 1).unwrap_or(&Expr::Null)
                }
                e => e,
            };
            want.contains(e)
        };
        let web = Expr::Array(vec![crate::php::ArrayItem {
            key: None,
            value: Expr::Str("web".to_owned()),
            spread: false,
        }]);
        for (key, want) in [
            ("guard", vec![web]),
            ("expiration", vec![Expr::Null]),
            ("token_prefix", vec![Expr::Str(String::new()), Expr::Null]),
            ("last_used_at", vec![Expr::Bool(true)]),
        ] {
            if read(key).is_some_and(|e| !default(e, &want)) {
                return Err(format!(
                    "config/sanctum.php sets `{key}` to something else than Sanctum's default"
                ));
            }
        }
    }
    if let Some(guards) = facts.parse("config/auth.php").and_then(|f| {
        super::adapters::item(f.returned()?, "guards")
            .and_then(|g| super::adapters::item(g, "sanctum"))
            .map(|_| "config/auth.php sets the `sanctum` guard itself".to_owned())
    }) {
        return Err(guards);
    }
    if let Some(call) = crate::view_files::app_calls(
        facts,
        "Sanctum",
        &[
            "usePersonalAccessTokenModel",
            "authenticateAccessTokensUsing",
            "getAccessTokenFromRequestUsing",
        ],
    ) {
        return Err(format!("{call}: the app changes Sanctum's guard"));
    }
    // Every write of a token fires Eloquent's events, and the guard Sanctum's own.
    let models = facts.events.as_ref().and_then(|e| {
        e.wildcards
            .iter()
            .find(|w| w.starts_with("eloquent") || w.starts_with("Laravel"))
            .cloned()
    });
    if let Some(e) = models.or_else(|| {
        listened(facts, |e| {
            e.starts_with(SANCTUM) || e.contains("PersonalAccessToken")
        })
    }) {
        return Err(format!("the app listens to `{e}`"));
    }
    Ok(Tokens {
        model: user.name.clone(),
        morph: user.morph_name.clone(),
        key: (
            key.name.clone(),
            key.column.clone().unwrap_or_else(|| key.name.clone()),
        ),
    })
}

/// `Hash::method(..)`.
fn on_hash(e: &Expr) -> Option<(&str, &[Arg])> {
    match e {
        Expr::StaticCall {
            class,
            method,
            args,
        } if matches!(
            class.trim_start_matches('\\'),
            "Hash" | "Illuminate\\Support\\Facades\\Hash"
        ) =>
        {
            Some((method, args))
        }
        _ => None,
    }
}

/// Whether `stmts` log in or out of the app's own guard.
pub(crate) fn changes_login(stmts: &[S]) -> bool {
    let mut hit = false;
    super::walk::each_call_in_stmts(stmts, &mut |v| hit |= v == super::walk::Visit::Login);
    hit
}

/// Adds the framework's guard to the handler's arguments, before the one that reads the body.
pub(super) fn guard_param(params: &mut Vec<HParam>, stmts: &[S], app: Option<&super::AppCtx<'_>>) {
    if !changes_login(stmts) {
        return;
    }
    let Some(model) = app.and_then(|a| a.guard.borrow().model.clone()) else {
        return;
    };
    let at = params
        .iter()
        .position(|p| matches!(p, HParam::Valid { .. } | HParam::Request { .. }))
        .unwrap_or(params.len());
    params.insert(at, HParam::Guard { model });
}

impl T<'_, '_> {
    fn login_gap(&mut self, line: u32, construct: &str, why: String) -> Option<(E, Ty)> {
        self.gap(line, GapClass::NotYet, construct, why);
        None
    }

    /// The guard's user model, or the gap that says why the handler has none.
    fn guard_model(&mut self, line: u32, construct: &str) -> Option<String> {
        let guard = self.ctx.app.map(|a| a.guard.borrow().clone());
        match guard {
            Some(g) if self.ctx.mode == Mode::Handler => {
                if g.model.is_none() {
                    self.gap(line, GapClass::NotYet, construct, g.why);
                }
                g.model
            }
            _ => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    construct,
                    "outside a route handler".to_owned(),
                );
                None
            }
        }
    }

    /// The read `open` put in the handler, and `Auth::attempt()`.
    pub(super) fn login_expr(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        if let Some((method @ ("make" | "check"), args)) = on_hash(e) {
            return Some(self.hashing(line, method, args));
        }
        if let Expr::Prop { object, name, .. } = e
            && name == "plainTextToken"
            && let Expr::MethodCall {
                object: user,
                method,
                args,
                nullsafe: false,
            } = &**object
            && method == "createToken"
        {
            return Some(self.issue_token(line, user, args));
        }
        if matches!(e, Expr::Call(n, _) if n == READ) {
            return Some(self.read_user(line));
        }
        if let Expr::Call(n, args) = e
            && n == ALLOWS
        {
            return Some(self.gate_expr(line, args));
        }
        // `$user->can('update', $post)` of the user the guard gave.
        if let Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } = e
            && matches!(method.as_str(), "can" | "cannot" | "cant")
            && let Expr::Var(v) = &**object
            && self.ctx.app?.guard.borrow().user.as_ref() == Some(v)
        {
            let allowed = self.gate_expr(line, args);
            return Some(allowed.map(|(e, ty)| match method.as_str() {
                "can" => (e, ty),
                _ => (E::Not(Box::new(e)), ty),
            }));
        }
        // A question `open` didn't see: one a view the handler gives asks.
        if self.ctx.mode == Mode::Handler
            && let Some(asked) = ask(
                e,
                &Names {
                    requests: self.request_var.iter().cloned().collect(),
                    authorizes: false,
                },
            )
        {
            return Some(self.later(line, e, asked));
        }
        let (method, args) = on_guard(e)?;
        (method == "attempt" && self.ctx.mode == Mode::Handler).then(|| self.attempt(line, args))
    }

    /// `Hash::make($password)` and `Hash::check($password, $hash)` with Laravel's bcrypt hasher.
    fn hashing(&mut self, line: u32, method: &str, args: &[Arg]) -> Option<(E, Ty)> {
        let (op, what, count, ty) = match method {
            "make" => ("hash_make", "Hash::make()", 1, Ty::Str),
            _ => ("hash_check", "Hash::check()", 2, Ty::Bool),
        };
        if args.len() != count {
            return self.login_gap(
                line,
                what,
                "with options, which set another cost".to_owned(),
            );
        }
        if let Some(why) = self.ctx.app.and_then(|a| unlike_hashing(a.facts)) {
            return self.login_gap(line, what, why);
        }
        let (password, of) = self.expr(line, Expr::positional(args, 0)?)?;
        if !matches!(of, Ty::Str | Ty::Json) {
            return self.login_gap(line, what, format!("the password is {of:?}, not text"));
        }
        let mut given = vec![self.json(password, &of)];
        if count == 2 {
            let (hash, of) = self.expr(line, Expr::positional(args, 1)?)?;
            if of != Ty::Str {
                return self.login_gap(line, what, format!("the hash is {of:?}, not text"));
            }
            given.push(hash);
        }
        Some((E::App(Box::new(AppE::Php { op, args: given })), ty))
    }

    /// Whether the app's API tokens are the generated app's: the gap that says why not.
    fn tokens_here(&mut self, line: u32, construct: &str) -> Option<()> {
        let app = self.ctx.app?;
        let why = match self.ctx.mode {
            Mode::Handler => app.guard.borrow().no_tokens.clone(),
            _ => Some("outside a route handler".to_owned()),
        };
        if let Some(why) = why {
            self.gap(line, GapClass::NotYet, construct, why);
            return None;
        }
        app.own_tokens.set(true);
        Some(())
    }

    fn issue_token(&mut self, line: u32, user: &Expr, args: &[Arg]) -> Option<(E, Ty)> {
        const WHAT: &str = "->createToken()";
        self.tokens_here(line, WHAT)?;
        let ([_], Some(name)) = (args, Expr::positional(args, 0)) else {
            return self.login_gap(line, WHAT, "with abilities or an expiry".to_owned());
        };
        let (user, ty) = self.expr(line, user)?;
        let of = self
            .ctx
            .app?
            .models
            .values()
            .find(|m| m.authenticatable)
            .map(|m| m.name.clone());
        if !matches!((&ty, &of), (Ty::Model(m), Some(of)) if m == of) {
            return self.login_gap(line, WHAT, format!("of {ty:?}, not the app's user"));
        }
        let (name, ty) = self.expr(line, name)?;
        if ty != Ty::Str {
            return self.login_gap(line, WHAT, format!("a name that is {ty:?}, not text"));
        }
        Some((
            E::App(Box::new(AppE::Login(LoginE::IssueToken {
                user: Box::new(user),
                name: Box::new(name),
            }))),
            Ty::Str,
        ))
    }

    /// `$user->currentAccessToken()->delete()` of the user Sanctum's guard gave: ends the token
    /// the request came with.
    fn forget_token(&mut self, line: u32, e: &Expr) -> Option<Option<Vec<S>>> {
        let Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } = e
        else {
            return None;
        };
        let Expr::MethodCall {
            object: user,
            method: current,
            args: none,
            nullsafe: false,
        } = &**object
        else {
            return None;
        };
        if method != "delete" || current != "currentAccessToken" {
            return None;
        }
        let guard = self.ctx.app?.guard.borrow().clone();
        let of_guard = matches!(&**user, Expr::Var(v) if guard.user.as_ref() == Some(v));
        if guard.via != Via::Token
            || !guard.required
            || !of_guard
            || !args.is_empty()
            || !none.is_empty()
        {
            self.gap(
                line,
                GapClass::NotYet,
                "->currentAccessToken()",
                "only the token of a user that `auth:sanctum` let in is known".to_owned(),
            );
            return Some(None);
        }
        Some(self.tokens_here(line, "->currentAccessToken()").map(|()| {
            self.needs_request = true;
            effect(LoginE::ForgetToken)
        }))
    }

    fn read_user(&mut self, line: u32) -> Option<(E, Ty)> {
        let model = self.guard_model(line, "the logged-in user")?;
        let (required, via) = {
            let guard = self.ctx.app?.guard.borrow();
            (guard.required, guard.via)
        };
        self.needs_request = true;
        self.own(via);
        let user = E::App(Box::new(AppE::Login(LoginE::User {
            via,
            model: model.clone(),
            asks: true,
        })));
        Some(if required {
            (
                E::App(Box::new(AppE::Php {
                    op: "must_some",
                    args: vec![user, E::Str("user".to_owned())],
                })),
                Ty::Model(model),
            )
        } else {
            (user, Ty::OptModel(model))
        })
    }

    /// The guard's user: the variable `open` read it into, or read here.
    pub(super) fn current_user(&mut self, line: u32) -> Option<(E, Ty)> {
        let guard = self.ctx.app?.guard.borrow().clone();
        if let Some(name) = guard.user
            && let Some(ty) = self.vars.get(&name)
        {
            return Some((E::Var(name, ty.clone()), ty.clone()));
        }
        let model = self.guard_model(line, "the logged-in user")?;
        if guard.changes {
            self.gap(
                line,
                GapClass::NotYet,
                "the logged-in user",
                "asked where the handler also changes who that is".to_owned(),
            );
            return None;
        }
        self.needs_request = true;
        self.own(guard.via);
        let user = LoginE::User {
            via: guard.via,
            model: model.clone(),
            asks: true,
        };
        Some((E::App(Box::new(AppE::Login(user))), Ty::OptModel(model)))
    }

    fn later(&mut self, line: u32, e: &Expr, asked: Ask) -> Option<(E, Ty)> {
        match (asked, e) {
            (Ask::User, _) => self.current_user(line),
            (Ask::Check, _) | (Ask::Guest, _) => {
                let (user, ty) = self.current_user(line)?;
                Some(match ty {
                    Ty::Model(_) => (E::Bool(asked == Ask::Check), Ty::Bool),
                    _ => (E::IsNull(Box::new(user), asked == Ask::Guest), Ty::Bool),
                })
            }
            (Ask::Allows | Ask::Denies, Expr::StaticCall { args, .. }) => {
                let (e, ty) = self.gate_expr(line, args)?;
                Some(match asked {
                    Ask::Denies => (E::Not(Box::new(e)), ty),
                    _ => (e, ty),
                })
            }
            _ => self.login_gap(
                line,
                "the logged-in user",
                "a question asked outside the handler's own code".to_owned(),
            ),
        }
    }

    /// The generated app answers who is logged in: over its own session, or over a token, which
    /// needs none.
    fn own(&self, via: Via) {
        if let Some(app) = self.ctx.app {
            match via {
                Via::Session => app.own_login.set(true),
                Via::Token => app.own_tokens.set(true),
            }
        }
    }

    /// The model a call that logs in or out is for.
    fn changing(&mut self, line: u32, construct: &str) -> Option<String> {
        let model = self.guard_model(line, construct)?;
        if self.ctx.app?.guard.borrow().via != Via::Session {
            self.gap(
                line,
                GapClass::NotYet,
                construct,
                "on a route without a session".to_owned(),
            );
            return None;
        }
        if let Some(why) = self.ctx.app?.guard.borrow().refused.clone() {
            self.gap(line, GapClass::NotYet, construct, why);
            return None;
        }
        // PHP stores a remember token, and the new hash of a password, with the user's `save()`.
        let class = self.ctx.app?.model(&model)?.class.clone();
        let why = match self.observer_calls_split(&class, super::tx::WriteKind::Save) {
            Ok((before, after)) => before.into_iter().chain(after).next().map(|(o, event)| {
                format!(
                    "`{}::{event}()` runs when the login or the logout saves the user",
                    names::basename(&o)
                )
            }),
            Err(why) => Some(why),
        };
        if let Some(why) = why {
            self.gap(line, GapClass::NotYet, construct, why);
            return None;
        }
        self.needs_request = true;
        self.ctx.app?.own_login.set(true);
        Some(model)
    }

    fn remember(&mut self, line: u32, args: &[Arg], construct: &str) -> Option<E> {
        let e = self.remembers(line, args, construct)?;
        if !matches!(e, E::Bool(false))
            && let Some(why) = super::adapters::other_recaller(self.ctx.app?.facts)
        {
            self.login_gap(line, construct, why)?;
            return None;
        }
        Some(e)
    }

    fn remembers(&mut self, line: u32, args: &[Arg], construct: &str) -> Option<E> {
        match Expr::positional(args, 1) {
            None if args.len() < 2 => Some(E::Bool(false)),
            Some(e) if args.len() == 2 => match self.expr(line, e)? {
                (e, Ty::Bool) => Some(e),
                (_, ty) => {
                    self.login_gap(
                        line,
                        construct,
                        format!("whether to remember the user is {ty:?}, not a boolean"),
                    )?;
                    None
                }
            },
            _ => {
                self.login_gap(line, construct, "its arguments".to_owned())?;
                None
            }
        }
    }

    fn attempt(&mut self, line: u32, args: &[Arg]) -> Option<(E, Ty)> {
        const WHAT: &str = "Auth::attempt()";
        let model = self.changing(line, WHAT)?;
        // A login that hashes the password again saves the user.
        let user = self.ctx.app?.model(&model)?.clone();
        if self.write_rules_gap(line, &user, super::Write::Save) {
            return None;
        }
        if let Some(f) = user.fields.iter().find(|f| f.name == "updated_at")
            && !(user.stamps("updated_at") && f.ty == crate::ir::FieldType::Timestamp)
        {
            return self.login_gap(
                line,
                WHAT,
                format!("PHP doesn't set `{}.updated_at` as a timestamp", user.name),
            );
        }
        let credentials = Expr::positional(args, 0)?;
        // PHP looks the user up by every key but the password, so the keys have to be known.
        let fields: Vec<(String, Expr)> = match credentials {
            Expr::Array(items) => items
                .iter()
                .map(|i| match &i.key {
                    Some(Expr::Str(k)) => Some((k.clone(), i.value.clone())),
                    _ => None,
                })
                .collect::<Option<_>>()
                .unwrap_or_default(),
            Expr::Var(v) => match self.vars.get(v) {
                Some(Ty::Input(input)) => self
                    .ctx
                    .app?
                    .input_keys
                    .borrow()
                    .get(input)
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|k| {
                        let value = Expr::Index(
                            Box::new(credentials.clone()),
                            Some(Box::new(Expr::Str(k.clone()))),
                        );
                        (k, value)
                    })
                    .collect(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        let keys: Vec<&str> = fields.iter().map(|(k, _)| k.as_str()).collect();
        if !matches!(keys[..], ["email", "password"] | ["password", "email"]) {
            let found = if keys.is_empty() {
                "credentials whose keys the generator can't read".to_owned()
            } else {
                format!("credentials `{}`", keys.join("`, `"))
            };
            return self.login_gap(
                line,
                WHAT,
                format!("{found}: only an email and a password are translated"),
            );
        }
        let mut login = None;
        let mut password = None;
        for (key, value) in &fields {
            let (e, ty) = self.expr(line, value)?;
            if !matches!(ty, Ty::Str | Ty::Json) {
                return self.login_gap(line, WHAT, format!("`{key}` is {ty:?}, not text"));
            }
            let e = self.json(e, &ty);
            *(if key == "email" {
                &mut login
            } else {
                &mut password
            }) = Some(Box::new(e));
        }
        let remember = Box::new(self.remember(line, args, WHAT)?);
        Some((
            E::App(Box::new(AppE::Login(LoginE::Attempt {
                model,
                login: login?,
                password: password?,
                remember,
            }))),
            Ty::Bool,
        ))
    }

    /// `Auth::login()`, `Auth::logout()`, and the session calls beside them.
    pub(super) fn login_stmt(&mut self, line: u32, e: &Expr) -> Option<Option<Vec<S>>> {
        if self.ctx.mode != Mode::Handler {
            return None;
        }
        if let Some(out) = self.gate_stmt(line, e) {
            return Some(out);
        }
        if let Some(out) = self.forget_token(line, e) {
            return Some(out);
        }
        if self.ctx.app?.guard.borrow().changes
            && let Some(op) = session_method(e).and_then(|m| {
                ["regenerate", "invalidate", "regenerateToken"]
                    .into_iter()
                    .find(|o| *o == m)
            })
        {
            return Some(
                self.changing(line, &format!("session()->{op}()"))
                    .map(|_| effect(LoginE::Session(op))),
            );
        }
        let (method, args) = on_guard(e)?;
        match method {
            "logout" if args.is_empty() => Some(
                self.changing(line, "Auth::logout()")
                    .map(|model| effect(LoginE::Logout { model })),
            ),
            "login" => Some(self.log_in(line, args)),
            _ => None,
        }
    }

    fn log_in(&mut self, line: u32, args: &[Arg]) -> Option<Vec<S>> {
        const WHAT: &str = "Auth::login()";
        let model = self.changing(line, WHAT)?;
        let (user, ty) = self.expr(line, Expr::positional(args, 0)?)?;
        if ty != Ty::Model(model.clone()) {
            self.gap(
                line,
                GapClass::NotYet,
                WHAT,
                format!("it logs in {ty:?}, not the guard's `{model}`"),
            );
            return None;
        }
        let remember = Box::new(self.remember(line, args, WHAT)?);
        Some(effect(LoginE::Login {
            model,
            user: Box::new(user),
            remember,
        }))
    }
}

fn effect(e: LoginE) -> Vec<S> {
    vec![S::App(Box::new(AppS::Effect(E::App(Box::new(
        AppE::Login(e),
    )))))]
}
