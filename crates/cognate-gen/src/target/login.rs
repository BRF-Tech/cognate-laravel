//! The app's own login in a Laravel Rust handler (`body_login.rs`), over `laravel::auth::Auth`.

use super::{HEADER, expr};
use crate::body::login::{GUARD_VAR, LoginE, Via};
use crate::body::{Body, HParam};
use crate::ir::App;

pub(super) fn expr_of(l: &LoginE) -> String {
    match l {
        LoginE::User {
            via: Via::Session,
            model,
        } => format!("request.user::<crate::models::{model}>().await?"),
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
            "{GUARD_VAR}.login(&({})).remember({}).await?",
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
    let model = app
        .handlers
        .iter()
        .flat_map(|m| &m.handlers)
        .find_map(|h| match &h.body {
            Body::Translated(t) => t.params.iter().find_map(|p| match p {
                HParam::Guard { model } => Some(model),
                _ => None,
            }),
            Body::Stub(_) => None,
        })?;
    Some(format!(
        "{}{}",
        HEADER,
        TEMPLATE.replace("{model}", model)
    ))
}

const TEMPLATE: &str = r#"
//! `Auth::attempt()` and `Auth::logout()` of the app's session guard.

use laravel::auth::{Auth, Authenticatable};
use laravel::hash::Password;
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
    let found = {model}::query()
        .filter({model}::email.eq(email.clone()))
        .first()
        .await?;
    if let Some(user) = found
        && let Some(hash) = user.auth_password()
        && !hash.as_str().is_empty()
        && !(hash.as_str().starts_with("$2y$") && hash.as_str().len() == 60)
    {
        return Err(crate::php::not_translated(
            "a password hash that isn't bcrypt's isn't checked here",
        ));
    }
    let Some(user) = auth.validate(&email, &Password::from(password)).await? else {
        return Ok(false);
    };
    // A new session ID, so that one an attacker planted is worth nothing.
    auth.login(&user).remember(remember).await?;
    Ok(true)
}

/// `Auth::logout()`, then `$request->session()->invalidate()`: the session ends here. PHP gives
/// the user a new remember token only when there is one.
pub async fn logout(auth: &Auth<{model}>) -> laravel::Result<()> {
    let remembered = auth
        .user()
        .await?
        .is_some_and(|user| user.remember_token().is_some_and(|token| !token.is_empty()));
    if remembered {
        auth.logout().await
    } else {
        auth.logout_current_device().await
    }
}
"#;
