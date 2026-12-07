//! [`PhpUser`]: the user logged in to the PHP app, in a Laravel Rust route.

use std::ops::Deref;

use laravel::axum::extract::{FromRequestParts, OptionalFromRequestParts};
use laravel::axum::http::header::COOKIE;
use laravel::axum::http::request::Parts;
use laravel::container::Inject;

use crate::bridge::{PhpBridge, PhpUserData};

/// The user logged in to the PHP app, found from the browser's cookies through
/// `POST /_cognate-bridge/auth/user`.
///
/// The two apps keep separate sessions (the session stores aren't shared, and the cookie names
/// differ), so a user who logged in on a PHP page is a guest to the Rust app's own `Auth`.
/// `PhpUser` asks the PHP app instead: once per request, however many extractors ask.
///
/// As an argument, `PhpUser` answers `401` for a guest; `Option<PhpUser>` is `None` for one.
/// When the bridge fails, the request fails (`502`), rather than treating the user as a guest.
///
/// ```no_run
/// use cognate::PhpUser;
///
/// async fn me(user: PhpUser) -> String {
///     format!("{} #{}", user.attribute::<String>("name").unwrap_or_default(), user.id_string())
/// }
///
/// async fn greeting(user: Option<PhpUser>) -> &'static str {
///     if user.is_some() { "Welcome back" } else { "Hello" }
/// }
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct PhpUser(pub PhpUserData);

impl Deref for PhpUser {
    type Target = PhpUserData;

    fn deref(&self) -> &PhpUserData {
        &self.0
    }
}

/// The answer for this request, so a second extractor doesn't ask again.
#[derive(Clone)]
struct Resolved(Option<PhpUserData>);

async fn resolve<S: Send + Sync>(
    parts: &mut Parts,
    state: &S,
) -> laravel::Result<Option<PhpUserData>> {
    if let Some(Resolved(user)) = parts.extensions.get::<Resolved>() {
        return Ok(user.clone());
    }

    let header = parts
        .headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect::<Vec<_>>()
        .join("; ");
    let user = if header.is_empty() {
        None
    } else {
        let bridge = Inject::<dyn PhpBridge>::from_request_parts(parts, state).await?;
        bridge.user(&header).await?
    };
    parts.extensions.insert(Resolved(user.clone()));

    Ok(user)
}

impl<S: Send + Sync> FromRequestParts<S> for PhpUser {
    type Rejection = laravel::Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> laravel::Result<Self> {
        resolve(parts, state)
            .await?
            .map(Self)
            .ok_or_else(|| laravel::abort(401))
    }
}

impl<S: Send + Sync> OptionalFromRequestParts<S> for PhpUser {
    type Rejection = laravel::Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> laravel::Result<Option<Self>> {
        Ok(resolve(parts, state).await?.map(Self))
    }
}
