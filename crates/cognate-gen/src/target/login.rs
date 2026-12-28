//! The app's own login in a Laravel Rust handler (`body_login.rs`), over `laravel::auth::Auth`.

use super::{HEADER, expr};
use crate::body::login::{GUARD_VAR, LoginE, Via};
use crate::body::{Body, HParam};
use crate::ir::{self, App};

pub(super) fn expr_of(l: &LoginE) -> String {
    match l {
        LoginE::User {
            via: Via::Session,
            model,
            asks: true,
        } => format!("crate::php::asks(request.user::<crate::models::{model}>()).await?"),
        LoginE::User { model, .. } => format!("request.user::<crate::models::{model}>().await?"),
        LoginE::IssueToken { user, name } => format!(
            "crate::http::tokens::issue(&({}), {}).await?",
            expr(user),
            expr(name)
        ),
        LoginE::ForgetToken => "crate::http::tokens::forget(&request).await?".to_owned(),
        LoginE::Attempt {
            model: _,
            login,
            password,
            remember,
        } => format!(
            "crate::http::login::attempt(&{GUARD_VAR}, &({}), &({}), {}).await?",
            expr(login),
            expr(password),
            expr(remember)
        ),
        LoginE::Login {
            model: _,
            user,
            remember,
        } => format!(
            "crate::http::login::login(&{GUARD_VAR}, &({}), {}).await?",
            expr(user),
            expr(remember)
        ),
        LoginE::May { user, var, allowed } => format!(
            "match {} {{ Some({var}) => {}, None => false }}",
            expr(user),
            expr(allowed)
        ),
        LoginE::Logout { model: _ } => {
            format!("crate::http::login::logout(&{GUARD_VAR}).await?")
        }
        LoginE::Session(op) => format!(
            "request.session()?.{}()?",
            match *op {
                "regenerateToken" => "regenerate_token",
                op => op,
            }
        ),
    }
}

/// `src/http/login.rs`, for an app with a handler that logs in or out.
pub(super) fn module(app: &App) -> Option<String> {
    let name = model(app)?;
    let user = app.models.iter().find(|m| m.name == *name)?;
    let key = user
        .fields
        .iter()
        .find(|f| f.key || f.name == "id")
        .map_or("id", |f| f.name.as_str());
    let nullable = user
        .fields
        .iter()
        .any(|f| f.name == "remember_token" && f.nullable);
    let stamp = if user.stamps("updated_at") {
        stamp(user, &crate::names::ident(key))
    } else {
        String::new()
    };
    let template = if app.bridge.leaves_routes {
        let known = "!(hash.starts_with(\"$2y$\") && hash.len() == 60)";
        assert!(
            TEMPLATE.contains(GAP) && TEMPLATE.contains(known),
            "attempt() changed"
        );
        TEMPLATE
            .replace(GAP, "        return Err(crate::php::no_bcrypt());\n")
            .replace(known, "!crate::php::is_bcrypt(hash)")
    } else {
        TEMPLATE.to_owned()
    };
    let text = template
        .replace("{stamp}", &stamp)
        .replace("{model}", name)
        .replace("{key}", &crate::names::ident(key))
        .replace(
            "{token}",
            if nullable {
                "Some(laravel::auth::RememberToken::from(token.clone()))"
            } else {
                "laravel::auth::RememberToken::from(token.clone())"
            },
        );
    Some(format!("{HEADER}{text}"))
}

/// The model of the handlers that log in or out, when the app has one.
pub(super) fn model(app: &App) -> Option<&String> {
    app.handlers
        .iter()
        .flat_map(|m| &m.handlers)
        .find_map(|h| match &h.body {
            Body::Translated(t) => t.params.iter().find_map(|p| match p {
                HParam::Guard { model } => Some(model),
                _ => None,
            }),
            Body::Stub(_) => None,
        })
}

/// `src/http/tokens.rs`, for an app that issues or reads Sanctum's tokens.
pub(super) fn tokens(app: &App) -> Option<String> {
    let t = app.tokens.as_ref()?;
    let text = include_str!("../../templates/laravel-rust/tokens.rs")
        .replace("PhpUser", &t.model)
        .replace("php_key", &t.key.0)
        .replace("\"PHP_MORPH\"", &super::lit(&t.morph));
    Some(format!("{HEADER}\n{text}"))
}

/// `updated_at` of a user whose password the login hashed again: the framework stores the new hash
/// alone.
fn stamp(user: &ir::Model, key: &str) -> String {
    let now = "crate::clock::db_time(crate::clock::now())";
    let now = match user.fields.iter().find(|f| f.name == "updated_at") {
        Some(f) if f.nullable => format!("Some({now})"),
        _ => now.to_owned(),
    };
    format!(
        "    // PHP stores the new hash of a password with `save()`, which sets `updated_at`.
    if user.auth_password().map(|hash| hash.as_str()) != stored.as_deref() {{
        laravel::model::update!({{model}}::query().filter({{model}}::{key}.eq(user.{key}.clone())) {{ updated_at: {now} }}).await?;
    }}
"
    )
}

/// Where [`TEMPLATE`] stops at a stored hash. With PHP behind the app it is PHP's error: no look at
/// the request finds what the database holds.
const GAP: &str = r#"        return Err(crate::php::not_translated(
            "a password hash that isn't bcrypt's isn't checked here",
        ));
"#;

const TEMPLATE: &str = r#"
//! `Auth::attempt()`, `Auth::login()` and `Auth::logout()` of the app's session guard, and its
//! remember cookie: PHP's name and value, so that either app takes the other's. The framework's own
//! has another name and another value, and this app never sends it.

use std::cell::RefCell;

use hmac::{Hmac, KeyInit, Mac};
use laravel::auth::{Auth, Authenticatable};
use laravel::cookie::Cookie;
use laravel::hash::Password;
use laravel::http::{IntoResponse, Next, Request, Response, middleware};
use serde_json::Value;

use crate::models::{model};

/// A login form's value as the text PHP compares.
fn text(value: &Value) -> laravel::Result<String> {
    match value {
        Value::String(s) => Ok(s.clone()),
        Value::Number(n) if n.is_i64() => Ok(n.to_string()),
        _ => Err(crate::php::not_translated(
            "a login with an email or a password that isn't text isn't translated here",
        )),
    }
}

/// `Auth::attempt(['email' => .., 'password' => ..], $remember)`: whether it logged the user in. A
/// wrong password and an unknown email give the same `false`, after the same work.
pub async fn attempt(
    auth: &Auth<{model}>,
    email: &Value,
    password: &Value,
    remember: bool,
) -> laravel::Result<bool> {
    let (email, password) = (text(email)?, text(password)?);
    // PHP refuses to compare a hash that isn't bcrypt's `$2y$`, with an exception; the framework
    // would take the older prefixes, or answer as for a wrong password.
    let stored = {model}::query()
        .filter({model}::email.eq(email.clone()))
        .first()
        .await?
        .and_then(|user| user.auth_password().map(|hash| hash.as_str().to_owned()));
    if let Some(hash) = &stored
        && !hash.is_empty()
        && !(hash.starts_with("$2y$") && hash.len() == 60)
    {
        return Err(crate::php::not_translated(
            "a password hash that isn't bcrypt's isn't checked here",
        ));
    }
    let Some(user) = auth.validate(&email, &Password::from(password)).await? else {
        return Ok(false);
    };
{stamp}    login(auth, &user, remember).await?;
    Ok(true)
}

/// `Auth::login($user, $remember)`. The session gets a new ID, so that one an attacker planted is
/// worth nothing.
pub async fn login(auth: &Auth<{model}>, user: &{model}, remember: bool) -> laravel::Result<()> {
    let mut user = user.clone();
    if remember && !user.remember_token().is_some_and(truthy) {
        let token = random_token()?;
        {model}::query()
            .filter({model}::{key}.eq(user.{key}.clone()))
            .update()
            .remember_token({token})
            .await?;
        user.remember_token = {token};
    }
    auth.login(&user).await?;
    if remember {
        let value = format!(
            "{}|{}|{}",
            user.{key},
            user.remember_token().unwrap_or_default(),
            password_mac(password(&user))?
        );
        // `SessionGuard::$rememberDuration`: 576000 minutes.
        let cookie =
            Cookie::new(RECALLER, value).max_age(std::time::Duration::from_secs(576_000 * 60));
        send(|_| Some(cookie))?;
    }
    Ok(())
}

/// `Auth::logout()`, then `$request->session()->invalidate()`: the session ends here. PHP gives
/// the user a new remember token only when there is one.
pub async fn logout(auth: &Auth<{model}>) -> laravel::Result<()> {
    let had_token = auth
        .user()
        .await?
        .is_some_and(|user| user.remember_token().is_some_and(truthy));
    // `CookieJar::forget()` dates a cookie five years back.
    let past = crate::clock::now().as_second() - 2_628_000 * 60;
    let past = laravel::time::Timestamp::from_second(past).unwrap_or_default();
    send(|sent| {
        sent.then(|| {
            Cookie::new(RECALLER, "")
                .max_age(std::time::Duration::ZERO)
                .expires(past)
        })
    })?;
    if had_token {
        auth.logout().await
    } else {
        auth.logout_current_device().await
    }
}

/// `SessionGuard::getRecallerName()` of the `web` guard: the hash is of the guard's class name.
const RECALLER: &str = "remember_web_59ba36addc2b2f9401580f014c7f58ea4e30989d";

/// The request's remember cookie: whether it sent one, and the one its answer sets.
#[derive(Default)]
struct Recaller {
    sent: bool,
    answer: Option<Cookie>,
}

tokio::task_local! {
    static CURRENT: RefCell<Recaller>;
}

/// Gives the answer the cookie `cookie` makes of whether the request sent one, or none.
fn send(cookie: impl FnOnce(bool) -> Option<Cookie>) -> laravel::Result<()> {
    CURRENT
        .try_with(|current| {
            let mut current = current.borrow_mut();
            current.answer = cookie(current.sent);
        })
        .map_err(|_| crate::php::not_translated("a login outside the `web` group"))
}

/// The user a request's remember cookie names is logged in where the session has none, as
/// `SessionGuard::user()` does; and the cookie a login or a logout leaves goes with the answer.
#[middleware]
pub async fn remembered(
    auth: Auth<{model}>,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    let sent = request.cookie(RECALLER).filter(|value| truthy(value));
    if let Some(value) = &sent
        && auth.user().await?.is_none()
        && let Some(user) = recalled(value).await?
    {
        auth.login(&user).await?;
    }
    let current = Recaller {
        sent: sent.is_some(),
        answer: None,
    };
    let (response, answer) = CURRENT
        .scope(RefCell::new(current), async {
            let response = next.run(request).await;
            (response, CURRENT.with(|current| current.borrow_mut().answer.take()))
        })
        .await;
    Ok(match answer {
        Some(cookie) => IntoResponse::with_cookie(response, cookie),
        None => response,
    })
}

/// `SessionGuard::userFromRecaller()`: the user of `id|token|password hash's MAC`, while the token
/// is the one stored and the password hasn't changed.
async fn recalled(value: &str) -> laravel::Result<Option<{model}>> {
    let mut segments = value.split('|');
    let (Some(id), Some(token), Some(mac)) = (segments.next(), segments.next(), segments.next())
    else {
        return Ok(None);
    };
    if id.trim().is_empty() || token.trim().is_empty() {
        return Ok(None);
    }
    let Ok(id) = id.parse::<<{model} as Authenticatable>::Id>() else {
        return Ok(None);
    };
    let Some(user) = {model}::query().filter({model}::{key}.eq(id)).first().await? else {
        return Ok(None);
    };
    let stored = user.remember_token().unwrap_or_default();
    if !truthy(stored) || !equal(stored, token) || password(&user).is_empty() {
        return Ok(None);
    }
    // Before Laravel 12 the cookie held the password's hash itself, which PHP still takes.
    let known = equal(&password_mac(password(&user))?, mac) | equal(password(&user), mac);
    Ok(known.then_some(user))
}

fn password(user: &{model}) -> &str {
    user.auth_password().map_or("", |hash| hash.as_str())
}

/// `SessionGuard::hashPasswordForCookie()`: keyed with `app.key` as it is written.
fn password_mac(hash: &str) -> laravel::Result<String> {
    let config = laravel::config();
    let key = config.app.key.as_deref().unwrap_or_default();
    let mut mac = <Hmac<sha2::Sha256> as KeyInit>::new_from_slice(key.as_bytes())
        .map_err(|_| crate::php::not_translated("a remember cookie without an app key"))?;
    mac.update(hash.as_bytes());
    Ok(hex::encode(mac.finalize().into_bytes()))
}

/// PHP takes "" and "0" for nothing.
fn truthy(text: &str) -> bool {
    !text.is_empty() && text != "0"
}

/// `hash_equals()`: as long for a text that differs early as for one that differs late.
fn equal(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |all, (a, b)| all | (a ^ b)) == 0
}

/// `Str::random(60)`: letters and digits, each as likely.
fn random_token() -> laravel::Result<String> {
    const LETTERS: &[u8; 62] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut out = String::with_capacity(60);
    while out.len() < 60 {
        for byte in crate::php::random_bytes::<96>()? {
            // 248 is the last multiple of 62 a byte reaches: the rest would favour some letters.
            if byte < 248 && out.len() < 60 {
                out.push(char::from(LETTERS[usize::from(byte % 62)]));
            }
        }
    }
    Ok(out)
}
"#;
