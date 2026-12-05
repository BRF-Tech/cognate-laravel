//! The request a translated function runs in: what PHP's code reads from `request()` and the
//! session anywhere, not only in a controller. The app's translated functions (`src/app_code.rs`)
//! don't take the request, so a global middleware keeps the parts they read in a Tokio task-local
//! value scoped to the request's future: the browser's cookies (`Auth::guard('x')->user()` asks
//! the PHP app through the bridge with them) and the client's IP. Outside a request (a queued job,
//! a command) there is none: no cookies and no IP, as PHP's console has no session and no client.

#![allow(dead_code)]

use std::net::SocketAddr;

use laravel::axum::extract::ConnectInfo;
use laravel::http::{Next, Request, Response, middleware};

#[derive(Debug, Clone, Default)]
struct Context {
    cookies: String,
    ip: Option<String>,
}

tokio::task_local! {
    static CURRENT: Context;
}

/// Keeps the request's cookies and client IP for the functions it runs; appended to the global
/// middleware in `src/app.rs`.
#[middleware]
pub async fn scope(request: Request, next: Next) -> laravel::Result<Response> {
    let http = request.into_http();
    let cookies = http
        .headers()
        .get_all(laravel::axum::http::header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect::<Vec<_>>()
        .join("; ");
    let ip = http
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|info| info.0.ip().to_string());
    let context = Context { cookies, ip };
    Ok(CURRENT
        .scope(context, next.run(Request::from_http(http)))
        .await)
}

/// The request's `Cookie` header (all of them, joined); empty outside a request.
pub fn cookies() -> String {
    CURRENT
        .try_with(|c| c.cookies.clone())
        .unwrap_or_default()
}

/// The client's IP as the connection reports it; `None` outside a request.
pub fn ip() -> Option<String> {
    CURRENT.try_with(|c| c.ip.clone()).ok().flatten()
}
