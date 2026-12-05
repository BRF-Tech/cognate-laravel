//! The bridge wiring of a generated laravel-rust 0.1.4 app (docs/bridge.md): the `phrust`
//! dependency, `src/bridge.rs` (the provider and the forwarded routes), the `.env.example`
//! lines and the PHP side's config keys.

use std::fmt::Write as _;

use crate::ir::{App, PhrustDep};
use crate::names::string_literal as lit;

use super::laravel_rust_0_1::HEADER;

/// The `phrust` dependency line, when the app reaches PHP through the bridge.
pub fn dependency(app: &App) -> String {
    if !app.bridge.is_used() {
        return String::new();
    }
    let source = match &app.phrust {
        PhrustDep::Git(url) => format!("git = {}", lit(url)),
        PhrustDep::Path(path) => format!("path = {}", lit(path)),
    };
    // `context_connection` (a tenant's PostgreSQL schema) is behind the `postgres` feature.
    let features = if app.bridge.tenant {
        "\"laravel\", \"postgres\""
    } else {
        "\"laravel\""
    };
    format!(
        "# The bridge to the PHP app (docs/bridge.md): forwarded routes, calls, contexts.\nphrust = {{ {source}, features = [{features}] }}\n"
    )
}

/// `.env.example`, with the bridge's variables when it is used.
pub fn env_example(app: &App) -> String {
    let mut s = include_str!("../../templates/laravel-rust-0.1/env.example").to_owned();
    if app.bridge.is_used() {
        let prefixes: Vec<String> = app
            .bridge
            .forward
            .iter()
            .map(crate::bridge_php::written_prefix)
            .collect();
        s.push_str("# The PHP app, for the bridge: a Unix socket (unix:///run/php/app.sock) or loopback HTTP.\n");
        s.push_str("PHRUST_BRIDGE_URL=http://127.0.0.1:8000\n");
        s.push_str("# The routes a package owns (http_forward). src/bridge.rs already forwards these; the PHP\n");
        s.push_str("# app's phrust-bridge.forward.prefixes must list them too (phrust/php/phrust-bridge.php).\n");
        let _ = writeln!(s, "PHRUST_BRIDGE_FORWARD={}", prefixes.join(","));
        if app.bridge.tenant {
            s.push_str("# tenant_context: a tenant's queries run on the connection the PHP app's tenancy uses as its\n# template (`pgsql` for stancl/tenancy's PostgreSQL schemas), with the tenant's schema. Name\n# the Rust app's default connection the same way.\nDB_CONNECTION=pgsql\n");
        }
    }
    s
}

/// `src/bridge.rs`: the bridge provider and the forwarded routes.
pub fn module(app: &App) -> String {
    let mut s = format!(
        "{HEADER}\n//! The bridge to the PHP app (docs/bridge.md). The packages below have no Rust counterpart:\n//! they keep running in the PHP app, and their routes are forwarded to it whole (`http_forward`).\n\n"
    );
    s.push_str(
        "/// The path prefixes forwarded to PHP, from `route:list`: each holds only package routes.\n",
    );
    s.push_str("pub const FORWARD: &[&str] = &[\n");
    for f in &app.bridge.forward {
        let packages: Vec<String> = f.packages.iter().map(|p| format!("`{p}`")).collect();
        let _ = writeln!(
            s,
            "    // {} route{} of {}",
            f.routes,
            if f.routes == 1 { "" } else { "s" },
            packages.join(", ")
        );
        let _ = writeln!(s, "    {},", lit(&crate::bridge_php::written_prefix(f)));
    }
    s.push_str("];\n\n");
    s.push_str("/// The bridge's service provider (`Inject<dyn PhpBridge>`, `PhpUser`, the boot check of the PHP\n/// side), with the forwarded prefixes allowed on top of `PHRUST_BRIDGE_FORWARD`.\npub fn provider() -> phrust::PhpBridgeServiceProvider {\n    phrust::PhpBridgeServiceProvider::new().forwarding(FORWARD)\n}\n\n/// [`FORWARD`] as the running app has it: `{livewire}` is Livewire's endpoint prefix for this\n/// app's `APP_KEY` (`phrust::forward_prefix`; the provider's allow list expands it the same way).\npub fn forward() -> Vec<String> {\n    FORWARD.iter().map(|p| phrust::forward_prefix(p)).collect()\n}\n\n");
    s.push_str("/// The forwarded routes: each prefix and every path below it, outside any middleware group,\n/// so the browser's cookies and body reach PHP as they are.\npub fn routes(route: &mut laravel::routing::Router) {\n    phrust::forward_routes(route, &forward());\n}\n");
    if app.bridge.tenant {
        s.push_str(TENANT);
    }
    if app.bridge.queue_tenant {
        s.push_str(QUEUE_TENANT);
    }
    if !app.bridge.adapters.is_empty() {
        s.push_str(ADAPTER_CALL);
    }
    if !app.bridge.session_keys.is_empty() {
        s.push_str(SESSION_WRITE);
    }
    if app.bridge.end_tenant {
        s.push_str(END_TENANT);
    }
    if !app.bridge.guards.is_empty() {
        s.push_str(PHP_GUARD);
        s.push_str(GUARD_USER);
        if app.request_context {
            s.push_str(GUARD_USER_IN_FUNCTION);
        }
    }
    s
}

/// `session_write` (docs/bridge.md): a handler's writes to the PHP app's session.
const SESSION_WRITE: &str = r#"
/// A handler's writes to the PHP app's session (`session_write`, docs/bridge.md), queued in PHP's
/// order while the handler runs and sent once with its outcome (`POST /_phrust/session/write`),
/// as PHP's `StartSession` saves the session once after the action, whatever the action returned
/// or threw. The browser's cookies name the session (never an ID of the Rust app's choosing);
/// the PHP side writes only the keys `phrust-bridge.session.keys` lists.
pub struct SessionWrites {
    cookies: String,
    ops: std::sync::Mutex<Vec<serde_json::Value>>,
}

impl SessionWrites {
    pub fn new(request: &laravel::http::Request) -> Self {
        let cookies = request
            .headers()
            .get_all(laravel::axum::http::header::COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .collect::<Vec<_>>()
            .join("; ");
        Self {
            cookies,
            ops: std::sync::Mutex::new(Vec::new()),
        }
    }

    /// One write (`put`, `forget`, `regenerate`, `migrate`), in PHP's order.
    pub fn push(&self, op: serde_json::Value) {
        self.ops
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(op);
    }

    /// Sends the writes, then gives the handler's outcome. When PHP's session got another ID
    /// (`regenerate()`, `migrate()`, or a new session to hold a `put`), its cookie goes onto the
    /// response, where the `web` group's `EncryptCookies` encrypts it as PHP's would (the same
    /// `APP_KEY`, docs/compat.md). An outcome that is an error can't carry it: the session is
    /// written, and the browser keeps the cookie it had.
    pub async fn finish(
        self,
        outcome: laravel::Result<laravel::http::Response>,
    ) -> laravel::Result<laravel::http::Response> {
        let ops = self
            .ops
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if ops.is_empty() {
            return outcome;
        }
        let bridge = laravel::container::resolve::<dyn phrust::PhpBridge>().await?;
        let written = bridge
            .session_write(&self.cookies, serde_json::Value::Array(ops))
            .await?;
        let mut response = outcome?;
        if let Some(cookie) = written.cookie {
            response
                .headers_mut()
                .append(laravel::axum::http::header::SET_COOKIE, cookie.header_value()?);
        }
        Ok(response)
    }
}

/// A handler's body, run before its session writes are sent ([`SessionWrites::finish`]).
pub async fn session_scope<F>(future: F) -> laravel::Result<laravel::http::Response>
where
    F: std::future::Future<Output = laravel::Result<laravel::http::Response>>,
{
    future.await
}
"#;

/// stancl's `tenancy()->end()`.
const END_TENANT: &str = r#"
/// stancl/tenancy's `tenancy()->end()`: stancl returns at once when no tenant is initialized
/// (after its `EndingTenancy` event, which the app doesn't listen to). Inside a tenant, the rest
/// of the request would have to leave the tenant's connection, which the scopes that hold it
/// can't: the request fails closed there (501).
pub fn end_tenant(location: &str) -> laravel::Result<()> {
    if phrust::current_context("tenant").is_some() {
        return Err(laravel::abort_with(
            501,
            format!("tenancy()->end() inside a tenant isn't translated ({location})"),
        ));
    }
    Ok(())
}
"#;

/// `Auth::guard('name')->user()`: the user, with its provider model's class.
const GUARD_USER: &str = r#"
/// A user of one of the PHP app's session guards (`Auth::guard($guard)->user()`): the class of
/// the guard's provider model and what the bridge reports (`POST /_phrust/auth/user`: the key and
/// the attributes `phrust-bridge.auth.attributes` lists, never the model's `$hidden` ones).
#[derive(Debug, Clone)]
pub struct GuardUser {
    pub class: &'static str,
    pub data: phrust::PhpUserData,
}

impl GuardUser {
    /// `$user->getAttribute($name)`: `null` when the model has no such attribute.
    pub fn attribute(&self, name: &str) -> serde_json::Value {
        self.data
            .attributes
            .get(name)
            .cloned()
            .unwrap_or(serde_json::Value::Null)
    }
}
"#;

/// `Auth::guard('name')->user()` in a translated function: the cookies of the request it runs in.
const GUARD_USER_IN_FUNCTION: &str = r#"
/// `Auth::guard($guard)->user()` in one of the app's translated functions: the browser's cookies
/// come from the request the function runs in (`crate::request_context`); outside a request (a
/// queued job, a command) there are none, and no user, as PHP's console has no session.
pub async fn guard_user(
    guard: &str,
    class: &'static str,
) -> laravel::Result<Option<GuardUser>> {
    let cookies = crate::request_context::cookies();
    if cookies.is_empty() {
        return Ok(None);
    }
    let bridge = laravel::container::resolve::<dyn phrust::PhpBridge>().await?;
    Ok(bridge
        .user_on_guard(&cookies, guard)
        .await?
        .map(|data| GuardUser { class, data }))
}
"#;

/// `Auth::guard('name')` on a session guard only the PHP app logs users in to.
const PHP_GUARD: &str = r#"
/// `Auth::guard($guard)`'s user, for a session guard only the PHP app logs users in to
/// (laravel-rust has one session guard per app): the bridge asks the PHP app with the browser's
/// cookies, as `phrust::PhpUser` does for the default guard (`POST /_phrust/auth/user` with the
/// guard, which `phrust-bridge.auth.guards` must list). `None` for a guest; no call is made
/// without a session or remember-me cookie. In a differential-test replay that acts as a user on
/// this guard (`src/replay.rs` put a `phrust::ReplayActAs` on the request), PHP's replay shim
/// answers with that user instead.
pub async fn php_user_on(
    request: &laravel::http::Request,
    guard: &str,
) -> laravel::Result<Option<phrust::PhpUserData>> {
    let cookies = request
        .headers()
        .get_all(laravel::axum::http::header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect::<Vec<_>>()
        .join("; ");
    if let Some(replay) = request
        .extension::<phrust::ReplayActAs>()
        .filter(|replay| replay.guard() == guard)
    {
        let bridge = laravel::container::resolve::<dyn phrust::PhpBridge>().await?;
        return Ok(bridge
            .user_on_guard_replayed(&cookies, guard, replay)
            .await?);
    }
    if cookies.is_empty() {
        return Ok(None);
    }
    let bridge = laravel::container::resolve::<dyn phrust::PhpBridge>().await?;
    Ok(bridge.user_on_guard(&cookies, guard).await?)
}
"#;

/// `adapter_call` (docs/bridge.md): a package call in a handler goes to a generated adapter.
const ADAPTER_CALL: &str = r#"
/// `adapter_call`: calls `service.method` of an adapter the PHP app exposes, generated from
/// `phrust/bridge-adapters.json` (`cargo phrust bridge adapters`), with named arguments. Inside a
/// tenant (`in_tenant`) the call runs in it. It runs as a guest: the generator wires only calls
/// from handlers whose routes have no session.
pub async fn call(
    service: &str,
    method: &str,
    args: serde_json::Value,
) -> laravel::Result<serde_json::Value> {
    let bridge = laravel::container::resolve::<dyn phrust::PhpBridge>().await?;
    Ok(bridge.call(service, method, args).await?)
}
"#;

/// `phrust/bridge-adapters.json` (`phrust.bridge-adapters/1`): the package calls the handlers
/// make, for `cargo phrust bridge adapters`.
pub fn adapter_manifest(app: &App) -> Option<String> {
    if app.bridge.adapters.is_empty() {
        return None;
    }
    let manifest = crate::body::adapters::manifest(&app.bridge.adapters);
    Some(serde_json::to_string_pretty(&manifest).unwrap_or_default() + "\n")
}

/// `tenant_context` (docs/bridge.md): what `tenancy()->initialize($tenant)` becomes.
const TENANT: &str = r#"
/// `tenancy()->initialize($tenant)` (stancl/tenancy): the PHP app resolves the tenant by its key
/// (`phrust-bridge.contexts.tenant`, the `StanclTenancy` initializer) and says where its data is;
/// the Rust app's own queries for it run on `<template connection>@<schema>`, which
/// `phrust::context_connection` registers once (`SET search_path TO "<schema>", public`).
///
/// Returns the context (later bridge calls run in it with `bridge.in_context(..)`) and the
/// connection's name.
pub async fn tenant(key: &str) -> laravel::Result<(phrust::PhpContext, String)> {
    let bridge = laravel::container::resolve::<dyn phrust::PhpBridge>().await?;
    let Some(context) = bridge.resolve_context("tenant", "id", key).await? else {
        return Err(laravel::abort_with(
            500,
            format!("the PHP app doesn't know the tenant `{key}`"),
        ));
    };
    let Some(base) = context.get::<String>("connection") else {
        return Err(laravel::abort_with(
            500,
            "the PHP app's tenant context names no connection",
        ));
    };
    let connection = phrust::context_connection(&context, &base)?;
    Ok((context, connection))
}

/// `$tenant->run(fn)` (stancl/tenancy's `TenantRun::run`): `future` runs in the tenant `key`, its
/// queries on the tenant's connection and later bridge calls in its context, and its value comes
/// back; afterwards the tenant before it (or none) is current again, as `run()` restores it. A
/// tenant the callback initializes ends with it too: `keep_tenant` holds it here, so neither a
/// caller nor a middleware around `$next` goes on in it.
pub async fn run_in<T, F>(key: &str, future: F) -> laravel::Result<T>
where
    F: std::future::Future<Output = laravel::Result<T>>,
{
    let (context, connection) = tenant(key).await?;
    run_scope(context, connection, future).await
}

/// `run_in` once the tenant is resolved. The callback's future is boxed before the scope holds
/// it, so the scope's own future stays small. Unboxed, each `run_in` inside a `run_in` (a queued
/// job, run synchronously, that dispatches another) held the whole callback once more, and a
/// debug build overflowed tokio's 2 MiB worker stack.
fn run_scope<T, F>(
    context: phrust::PhpContext,
    connection: String,
    future: F,
) -> impl std::future::Future<Output = laravel::Result<T>>
where
    F: std::future::Future<Output = laravel::Result<T>>,
{
    let scoped = Box::pin(phrust::with_context(
        context,
        laravel::db::using_connection(connection, future),
    ));
    async move {
        let (out, _) = keep_tenant(scoped).await;
        out
    }
}

#[cfg(test)]
mod run_scope_tests {
    /// `run_in`'s scope doesn't grow with the callback: a callback that holds 64 KiB across an
    /// await (a large job's future is that size) stays behind a box.
    #[test]
    fn the_scope_does_not_hold_the_callback() {
        let callback = async {
            let buffer = [7u8; 64 * 1024];
            std::future::ready(()).await;
            Ok::<usize, laravel::Error>(buffer.iter().map(|b| usize::from(*b)).sum())
        };
        assert!(std::mem::size_of_val(&callback) >= 64 * 1024);
        let tenant = phrust::PhpContext {
            name: "tenant".to_owned(),
            id: "north".to_owned(),
            data: Default::default(),
        };
        let scope = super::run_scope(tenant, "tenant".to_owned(), callback);
        let size = std::mem::size_of_val(&scope);
        assert!(size < 4 * 1024, "run_in's scope is {size} bytes");
    }
}

/// `tenancy()->central(fn)` (stancl/tenancy 3 `Tenancy::central`): `future` runs outside the
/// tenant, its queries on the app's default (central) connection and with no tenant context, and
/// its value comes back; the tenant around it (if any) is current again afterwards. PHP doesn't
/// initialize the tenant again when the callback throws; here the scope ends either way.
pub async fn central<T, F>(future: F) -> laravel::Result<T>
where
    F: std::future::Future<Output = laravel::Result<T>>,
{
    let connection = laravel::config().database.default.clone();
    phrust::without_context("tenant", laravel::db::using_connection(connection, future)).await
}

/// Runs the rest of a request in a tenant: every query in `future` (the handler's included) uses
/// its connection unless it names another, and `phrust::current_context("tenant")` is the tenant
/// (stancl's `tenant()`; `tenancy()->initialized` is `is_some()`), which later bridge calls run
/// in too (`phrust::with_context`).
pub async fn in_tenant<F>(
    context: phrust::PhpContext,
    connection: String,
    future: F,
) -> laravel::Result<laravel::http::Response>
where
    F: std::future::Future<Output = laravel::Result<laravel::http::Response>>,
{
    // stancl's `tenancy()->initialize()` keeps the tenant for the rest of PHP's request: a
    // middleware that reads it after `$next` (`keep_tenant`) sees it there.
    let _ = PHRUST_KEPT_TENANT.try_with(|kept| {
        *kept.borrow_mut() = Some((context.clone(), connection.clone()));
    });
    phrust::with_context(context, laravel::db::using_connection(connection, future)).await
}

tokio::task_local! {
    /// The tenant the request initialized (`in_tenant`), for the middleware around `$next`.
    static PHRUST_KEPT_TENANT: std::cell::RefCell<Option<(phrust::PhpContext, String)>>;
}

/// A middleware's `$next` (v0.11), or a call of one of the app's functions that may initialize
/// a tenant (F7): runs `future` and gives its output with the tenant it initialized, if any:
/// stancl keeps a tenant initialized for the rest of PHP's request, so the middleware after
/// `$next`, and the caller after the call, go on in it (`resume_tenant`).
pub async fn keep_tenant<T, F>(future: F) -> (T, Option<(phrust::PhpContext, String)>)
where
    F: std::future::Future<Output = T>,
{
    PHRUST_KEPT_TENANT
        .scope(std::cell::RefCell::new(None), async move {
            let out = future.await;
            let kept = PHRUST_KEPT_TENANT
                .try_with(|kept| kept.borrow_mut().take())
                .ok()
                .flatten();
            (out, kept)
        })
        .await
}

/// The rest of a middleware after `$next` (v0.11), or of a caller after the call (F7): in the
/// tenant the request initialized (`keep_tenant`), its queries on the tenant's connection and
/// `tenancy()->initialized` true, or as it is without one. The tenant stays initialized for the
/// rest of the request around this one too (a middleware around `$next`, the caller's caller):
/// it is kept there as `in_tenant` keeps it.
pub async fn resume_tenant<T, F>(
    kept: Option<(phrust::PhpContext, String)>,
    future: F,
) -> laravel::Result<T>
where
    F: std::future::Future<Output = laravel::Result<T>>,
{
    match kept {
        Some((context, connection)) => {
            let _ = PHRUST_KEPT_TENANT.try_with(|outer| {
                *outer.borrow_mut() = Some((context.clone(), connection.clone()));
            });
            phrust::with_context(context, laravel::db::using_connection(connection, future)).await
        }
        None => future.await,
    }
}
"#;

/// stancl/tenancy's `QueueTenancyBootstrapper`: the tenant a dispatched job carries.
const QUEUE_TENANT: &str = r#"
/// The key of the tenant the running code is in (stancl's `tenant()?->getTenantKey()`), `None`
/// outside one: what stancl's `QueueTenancyBootstrapper` puts into a job queued here
/// (`tenant_id`), so the job runs in that tenant (`run_in`), and centrally without one.
pub fn current_tenant() -> Option<String> {
    phrust::current_context("tenant").map(|tenant| tenant.id)
}
"#;
