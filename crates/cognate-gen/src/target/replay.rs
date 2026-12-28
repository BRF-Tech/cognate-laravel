//! `src/replay.rs` of a generated laravel-rust 0.1.4 app: the Rust side of the differential
//! test's replay shim (docs/diff.md, "The contract a candidate meets"). It mirrors the PHP shim
//! (`php/src/Diff/ActAs.php`, `ReplayGuard.php`): the same switch, marker, request checks and
//! headers, so `cargo cognate diff` can replay a recorded request as the user the test acted as.

use std::fmt::Write as _;

use crate::ir::{App, FieldType};

use super::laravel_rust::HEADER;

/// The guards a recording may name that the Rust app's session guard stands for.
const GUARDS: &[&str] = &["web"];

pub fn module(app: &App) -> String {
    let mut s = format!("{HEADER}\n");
    let shim = include_str!("../../templates/laravel-rust/replay.rs");
    if app.bridge.routes.is_empty() {
        s.push_str(shim);
    } else {
        const PATH: &str = "    if forwarded(http.uri().path()) {\n";
        assert_eq!(shim.matches(PATH).count(), 1, "src/replay.rs");
        s.push_str(&shim.replace(
            PATH,
            "    let left = http.extensions().get::<cognate::ForwardRoute>().is_some();\n    if left || forwarded(http.uri().path()) {\n",
        ));
    }
    let user = app.models.iter().find(|m| m.authenticatable);
    let key = user.and_then(|m| {
        m.fields
            .iter()
            .find(|f| f.name == "id" || f.key)
            .map(|f| f.ty.clone())
    });
    let _ = write!(
        s,
        "\n/// The guards a recording may name for the Rust app's own routes (PHP's `config/auth.php`\n/// guards that log in the same users as the session guard).\nconst GUARDS: &[&str] = &[{}];\n",
        GUARDS
            .iter()
            .map(|g| format!("{g:?}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    s.push_str("\n/// Logs the act-as user in for this request only, as the test client's `acting_as` does: the\n/// user isn't stored in the session.\n");
    let parse = match key {
        Some(FieldType::I64) => Some((
            "id",
            "let id: i64 = id.parse().map_err(|_| format!(\"act-as id {id} isn't an integer key\"))?;\n    ",
        )),
        Some(FieldType::I32) => Some((
            "id",
            "let id: i32 = id.parse().map_err(|_| format!(\"act-as id {id} isn't an integer key\"))?;\n    ",
        )),
        Some(FieldType::I16) => Some((
            "id",
            "let id: i16 = id.parse().map_err(|_| format!(\"act-as id {id} isn't an integer key\"))?;\n    ",
        )),
        Some(FieldType::Text) => Some(("id.clone()", "let id = id.to_owned();\n    ")),
        _ => None,
    };
    match (user, parse) {
        (Some(m), Some((arg, parse))) => {
            let _ = write!(
                s,
                "async fn act_as(extensions: &mut laravel::axum::http::Extensions, id: &str) -> Result<(), String> {{\n    {parse}match crate::models::{name}::find({arg}).await {{\n        Ok(Some(user)) => {{\n            {verified}laravel_http::auth::RequestUser::acting_as(extensions, user);\n            Ok(())\n        }}\n        Ok(None) => Err(format!(\"act-as user {{id}} not found in the database\")),\n        Err(error) => Err(format!(\"act-as user {{id}} couldn't be loaded: {{error}}\")),\n    }}\n}}\n",
                name = m.name,
                verified = if app.bridge.session_user.is_some() {
                    "extensions.insert(crate::php_session::is_verified(&user));\n            "
                } else {
                    ""
                }
            );
        }
        _ => {
            s.push_str("async fn act_as(_extensions: &mut laravel::axum::http::Extensions, id: &str) -> Result<(), String> {\n    Err(format!(\"act-as user {id}: the app has no generated user model to load it from\"))\n}\n");
        }
    }
    s.push_str("\n/// Whether the PHP app answers this path (bridge `http_forward`): the replay goes on to PHP in\n/// the signed envelope, and PHP's own shim applies it.\nfn forwarded(path: &str) -> bool {\n");
    if app.bridge.is_used() {
        s.push_str("    crate::bridge::FORWARD.iter().any(|prefix| match prefix.strip_suffix('$') {\n        Some(exact) => path == exact,\n        None => path == *prefix || path.strip_prefix(prefix).is_some_and(|rest| rest.starts_with('/')),\n    })\n}\n");
    } else {
        s.push_str("    let _ = path;\n    false\n}\n");
    }
    s.push_str("\n/// The answers the recording faked for the request's outgoing HTTP client calls\n/// (`src/http_client.rs`); a request without them gets none.\n");
    if app.http_client {
        s.push_str("async fn replay_http<F: std::future::Future>(fakes: Option<serde_json::Value>, run: F) -> F::Output {\n    crate::http_client::replayed(fakes.unwrap_or_else(|| serde_json::Value::Array(Vec::new())), run).await\n}\n");
    } else {
        s.push_str("async fn replay_http<F: std::future::Future>(fakes: Option<serde_json::Value>, run: F) -> F::Output {\n    // The app sends no HTTP client request.\n    let _ = fakes;\n    run.await\n}\n");
    }
    s.push_str("\n/// An act-as on a session guard only the PHP app logs users in to (`Auth::guard('x')`,\n/// src/bridge.rs `php_user_on`): it goes to PHP in the bridge's signed body, where PHP's replay\n/// shim answers it. `false` for any other guard.\n");
    if app.bridge.guards.is_empty() {
        s.push_str("fn bridged_act_as(\n    _extensions: &mut laravel::axum::http::Extensions,\n    _guard: &str,\n    _act_as: &str,\n    _token: &str,\n) -> bool {\n    false\n}\n");
    } else {
        let _ = write!(
            s,
            "fn bridged_act_as(\n    extensions: &mut laravel::axum::http::Extensions,\n    guard: &str,\n    act_as: &str,\n    token: &str,\n) -> bool {{\n    const BRIDGED: &[&str] = &[{}];\n    if !BRIDGED.contains(&guard) {{\n        return false;\n    }}\n    extensions.insert(cognate::ReplayActAs {{\n        act_as: act_as.to_owned(),\n        token: token.to_owned(),\n    }});\n    true\n}}\n",
            app.bridge
                .guards
                .iter()
                .filter(|g| !GUARDS.contains(&g.as_str()))
                .map(|g| format!("{g:?}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    s.push_str("\n/// The replay data a forwarded request carries to PHP.\n");
    if app.bridge.is_used() {
        s.push_str("fn forward_replay(\n    extensions: &mut laravel::axum::http::Extensions,\n    act_as: Option<String>,\n    now: Option<String>,\n    token: String,\n    http_fakes: Option<String>,\n    config: Option<String>,\n) {\n    extensions.insert(cognate::ForwardReplay {\n        act_as,\n        now,\n        token,\n        http_fakes,\n        config,\n    });\n}\n");
    } else {
        s.push_str("fn forward_replay(\n    _extensions: &mut laravel::axum::http::Extensions,\n    _act_as: Option<String>,\n    _now: Option<String>,\n    _token: String,\n    _http_fakes: Option<String>,\n    _config: Option<String>,\n) {\n}\n");
    }
    s
}
