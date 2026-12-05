//! A small Laravel Rust application that the kit sends requests to, so cookies and sessions go
//! through the framework's real `web` middleware (`EncryptCookies`, `StartSession`) and `file`
//! session driver, configured from the same environment variables an application reads.

use std::path::PathBuf;

use laravel::Application;
use laravel::config::Env;
use laravel::http::{IntoResponse, Json, Request, Response};
use laravel::routing::Router;
use laravel::session::Session;
use serde_json::{Map, Value, json};

use crate::fixtures::{KeyPair, SESSION_COOKIE};

/// The cookies `/cookies` reports and `/cookies/set` sets.
pub const COOKIE_NAMES: [&str; 2] = ["theme", "locale"];

/// The values `/cookies/set` gives the cookies in [`COOKIE_NAMES`].
pub const COOKIE_VALUES: [&str; 2] = ["dark", "tr-TR ğüşıöç İĞÜŞÖÇ"];

/// The ID of the user that `/session/write` stores as logged in.
pub const USER_ID: i64 = 42;

/// The environment of a test application: `APP_KEY`, `APP_PREVIOUS_KEYS`, `APP_CIPHER`, and the
/// session cookie name Laravel PHP uses for an app named "Laravel".
#[must_use]
pub fn env(keys: &KeyPair, cipher: &str) -> Vec<(String, String)> {
    vec![
        ("APP_NAME".into(), "Laravel".into()),
        ("APP_KEY".into(), keys.current.clone()),
        ("APP_PREVIOUS_KEYS".into(), keys.previous.clone()),
        ("APP_CIPHER".into(), cipher.into()),
        ("SESSION_COOKIE".into(), SESSION_COOKIE.into()),
    ]
}

/// Create the application with this environment. With `sessions`, the `file` session driver keeps
/// sessions in that directory.
#[must_use]
pub fn application(env: Vec<(String, String)>, sessions: Option<PathBuf>) -> Application {
    Application::configure()
        .replace_env(Env::from_iter(env))
        .with_config(move |config, _| {
            if let Some(directory) = sessions {
                config.session.files = directory;
            }
        })
        .with_routing(|routing, _| {
            routing.web(routes);
        })
        .create()
}

fn routes(route: &mut Router) {
    route.get("/cookies", read_cookies);
    route.get("/cookies/set", set_cookies);
    route.get("/session", read_session);
    route.get("/session/write", write_session);
}

/// The cookies in [`COOKIE_NAMES`] as the route sees them once `EncryptCookies` decrypted them.
async fn read_cookies(request: Request) -> Json<Value> {
    let cookies: Map<String, Value> = COOKIE_NAMES
        .iter()
        .map(|name| {
            (
                (*name).to_owned(),
                request.cookie(name).map_or(Value::Null, Value::String),
            )
        })
        .collect();

    Json(Value::Object(cookies))
}

/// Set the cookies in [`COOKIE_NAMES`]; `EncryptCookies` encrypts them on the way out.
async fn set_cookies() -> Response {
    COOKIE_NAMES.iter().zip(COOKIE_VALUES).fold(
        Json(json!({ "ok": true })).into_response(),
        |response, (name, value)| response.with_cookie((*name, value)),
    )
}

/// The session's ID and data as `StartSession` loaded them.
async fn read_session(session: Session) -> Json<Value> {
    Json(json!({ "id": session.id(), "attributes": session.all() }))
}

/// Store some data, a flash message, and a logged-in user, then report the session's ID.
///
/// A real login needs a database-backed user model, so the user is stored the way Laravel Rust's
/// session guard stores it (`laravel-rust-http` 0.1.4, `auth/guard.rs`, `start_session`): an
/// object under `_auth.web` with the user's `id` and a `fingerprint` of the password hash. The
/// fingerprint here is a placeholder; only the layout matters to the kit.
async fn write_session(session: Session) -> Json<Value> {
    session.put("theme", "dark");
    session.put("cart", json!({ "items": [1, 2, 3] }));
    session.put(
        "_auth.web",
        json!({ "id": USER_ID, "fingerprint": "placeholder" }),
    );
    session.flash("status", "Saved!");

    Json(json!({ "id": session.id() }))
}
