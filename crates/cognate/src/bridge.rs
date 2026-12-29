//! The [`PhpBridge`] trait: what the Rust side calls, whatever the transport.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::download::Download;
use crate::error::BridgeError;
use crate::forward::{ForwardContexts, ForwardRequest, ForwardResponse};
use crate::queue::{DispatchOptions, Dispatched};

/// The future a [`PhpBridge`] method returns. Boxed, so `dyn PhpBridge` works and the container
/// can hand out `Inject<dyn PhpBridge>`.
pub type BridgeFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, BridgeError>> + Send + 'a>>;

/// Calls `#[Expose]` methods of the PHP app.
///
/// [`HttpBridge`](crate::HttpBridge) is the implementation that talks to the PHP app; tests can
/// register their own double with `singleton_as` / `instance_as`. Generated clients take a
/// `&dyn PhpBridge`, so they work with either.
///
/// ```no_run
/// use laravel::container::Inject;
/// use cognate::PhpBridge;
/// use serde_json::json;
///
/// async fn attach(bridge: Inject<dyn PhpBridge>) -> laravel::Result<String> {
///     let media = bridge
///         .call("media", "add", json!({ "post": { "type": "post", "id": 1 }, "path": "notes.txt" }))
///         .await?;
///
///     Ok(media["uuid"].as_str().unwrap_or_default().to_owned())
/// }
/// ```
pub trait PhpBridge: Send + Sync {
    /// Calls `service.method` with named arguments (a JSON object), and returns its result.
    fn call_with<'a>(
        &'a self,
        service: &'a str,
        method: &'a str,
        args: Value,
        options: CallOptions,
    ) -> BridgeFuture<'a, Value>;

    /// Calls `service.method` with named arguments and the default options: not idempotent, so
    /// never repeated.
    fn call<'a>(
        &'a self,
        service: &'a str,
        method: &'a str,
        args: Value,
    ) -> BridgeFuture<'a, Value> {
        self.call_with(service, method, args, CallOptions::default())
    }

    /// The user logged in to the PHP app, for the `Cookie` header a browser sent to the Rust app,
    /// or `None` for a guest. [`PhpUser`](crate::PhpUser) calls this once per request.
    fn user<'a>(&'a self, cookie_header: &'a str) -> BridgeFuture<'a, Option<PhpUserData>> {
        let _ = cookie_header;
        Box::pin(async { Err(BridgeError::Unsupported("user")) })
    }

    /// The user a named PHP session guard has for the browser's `Cookie` header, or `None` for
    /// a guest: [`user`](Self::user) for another guard than `COGNATE_BRIDGE_GUARD`. The guard
    /// must be one of `cognate-bridge.auth.guards` (`403 guard_not_allowed` otherwise). For an app
    /// with several session guards (an admin guard next to the users'), when the Rust app reads
    /// one that only PHP logs users in to.
    fn user_on_guard<'a>(
        &'a self,
        cookie_header: &'a str,
        guard: &'a str,
    ) -> BridgeFuture<'a, Option<PhpUserData>> {
        let _ = (cookie_header, guard);
        Box::pin(async { Err(BridgeError::Unsupported("user_on_guard")) })
    }

    /// [`user_on_guard`](Self::user_on_guard) in a differential-test replay (`cargo cognate diff`):
    /// the user the recorded test acted as on `guard`, which PHP's replay shim alone may answer.
    /// The act-as travels in the signed body; PHP refuses it (`403 replay_not_allowed`) unless it
    /// runs as a replay copy with the same token. A production request never carries one: only
    /// the generated replay shim makes a [`ReplayActAs`], after its own checks.
    fn user_on_guard_replayed<'a>(
        &'a self,
        cookie_header: &'a str,
        guard: &'a str,
        replay: &'a ReplayActAs,
    ) -> BridgeFuture<'a, Option<PhpUserData>> {
        let _ = (cookie_header, guard, replay);
        Box::pin(async { Err(BridgeError::Unsupported("user_on_guard_replayed")) })
    }

    /// Writes the PHP app's session for the browser's `Cookie` header (`POST
    /// /_cognate-bridge/session/write`): `ops`, a JSON list of `{"op": "put", "key", "value"}`,
    /// `{"op": "forget", "keys": [..]}`, `{"op": "regenerate", "destroy"}` and
    /// `{"op": "migrate", "destroy"}`, in order, saved once. PHP writes only keys
    /// `cognate-bridge.session.keys` lists (`403 session_key_not_allowed` otherwise, and nothing is
    /// written). The session is the one the browser's PHP session cookie names, never one the
    /// caller picks. The answer has PHP's session cookie when its ID changed (or a new session
    /// was started to hold a `put`): the response must carry it.
    fn session_write<'a>(
        &'a self,
        cookie_header: &'a str,
        ops: Value,
    ) -> BridgeFuture<'a, SessionWritten> {
        let _ = (cookie_header, ops);
        Box::pin(async { Err(BridgeError::Unsupported("session_write")) })
    }

    /// As [`Self::session_write`], with the browser metadata for Laravel's database session row.
    fn session_write_from<'a>(
        &'a self,
        cookie_header: &'a str,
        ops: Value,
        client: Option<SessionVisitor>,
    ) -> BridgeFuture<'a, SessionWritten> {
        let _ = client;
        self.session_write(cookie_header, ops)
    }

    /// What Laravel's `StartSession` does to the PHP session on every `web` request, for a
    /// request the Rust app answers (`POST /_cognate-bridge/session/touch`, php-session-csrf): PHP starts the session
    /// the browser's PHP session cookie names (or a new one), keeps `previous` as the previous
    /// URL and route when given (`storeCurrentUrl`), and saves it again. The answer has its ID,
    /// its CSRF token, whether it is new, the session cookie's settings, and whether PHP adds
    /// `XSRF-TOKEN`; nothing else of the session. With `peek_flash` (a request behind the
    /// connector that it can send to PHP instead, docs/connector.md), a session holding a flash
    /// for this request is left as it is and the answer says `flash_pending`.
    fn session_touch<'a>(
        &'a self,
        cookie_header: &'a str,
        previous: Option<PreviousUrl>,
        peek_flash: bool,
    ) -> BridgeFuture<'a, SessionTouched> {
        let _ = (cookie_header, previous, peek_flash);
        Box::pin(async { Err(BridgeError::Unsupported("session_touch")) })
    }

    /// As [`Self::session_touch`], with the browser metadata for Laravel's database session row.
    fn session_touch_from<'a>(
        &'a self,
        cookie_header: &'a str,
        previous: Option<PreviousUrl>,
        peek_flash: bool,
        client: Option<SessionVisitor>,
    ) -> BridgeFuture<'a, SessionTouched> {
        let _ = client;
        self.session_touch(cookie_header, previous, peek_flash)
    }

    /// [`session_touch_from`](Self::session_touch_from) that also asks what the session says about
    /// the logged-in user of a guard ([`SessionTouched::user`]): one call for a page that shows its
    /// user, instead of a touch and `auth/user`.
    fn session_touch_user<'a>(
        &'a self,
        cookie_header: &'a str,
        previous: Option<PreviousUrl>,
        peek_flash: bool,
        client: SessionVisitor,
        ask: SessionAsk<'a>,
    ) -> BridgeFuture<'a, SessionTouched> {
        let _ = (cookie_header, previous, peek_flash, client, ask);
        Box::pin(async { Err(BridgeError::Unsupported("session_touch_user")) })
    }

    /// The one save at the end of a request whose touch held the session ([`SessionAsk::hold`]):
    /// `ops` as for [`Self::session_write`] (they may be none) and `{"op": "flash", "values"}`,
    /// `{"op": "input", "values"}`, `{"op": "errors", "bag", "values"}`, then `previous` as
    /// `storeCurrentUrl` keeps it. `flash_seen` is the touch's ([`SessionTouched::flash_seen`]): what
    /// another request flashed in between stays for the page it was meant for. The answer has the
    /// session's ID and token after it.
    fn session_close<'a>(
        &'a self,
        cookie_header: &'a str,
        ops: Vec<Value>,
        previous: Option<PreviousUrl>,
        client: SessionVisitor,
        flash_seen: Option<Vec<String>>,
    ) -> BridgeFuture<'a, SessionWritten> {
        let _ = (cookie_header, ops, previous, client, flash_seen);
        Box::pin(async { Err(BridgeError::Unsupported("session_close")) })
    }

    /// The PHP side's protocol, schema digest and limits. The service provider checks them when
    /// the app boots.
    fn health(&self) -> BridgeFuture<'_, Health> {
        Box::pin(async { Err(BridgeError::Unsupported("health")) })
    }

    /// Finds a PHP context, such as a tenant, by one of its keys: `resolve_context("tenant",
    /// "domain", "acme.example.com")`. PHP's context initializer (`cognate-bridge.contexts`)
    /// decides which keys it knows (`id`, `domain`, an API key, ...). `None` when nothing
    /// matches.
    ///
    /// Run later calls in it with [`InContext`]: PHP enters the context around each of them (for
    /// stancl/tenancy, `tenancy()->initialize()` ... `end()`).
    fn resolve_context<'a>(
        &'a self,
        name: &'a str,
        by: &'a str,
        value: &'a str,
    ) -> BridgeFuture<'a, Option<PhpContext>> {
        let _ = (name, by, value);
        Box::pin(async { Err(BridgeError::Unsupported("resolve_context")) })
    }

    /// Sends a whole browser request to the PHP app's own routes and returns its streamed answer
    /// (`http_forward`). The route handler is `cognate::forward_to_php`.
    fn forward(&self, request: ForwardRequest) -> BridgeFuture<'_, ForwardResponse> {
        let _ = request;
        Box::pin(async { Err(BridgeError::Unsupported("forward")) })
    }

    /// Calls a method whose result is a file (a PHP `Cognate\Bridge\Download`: an Excel export, a
    /// PDF, a resized image) and returns its bytes as a verified stream. Generated clients use it
    /// for such methods; [`call_with`](Self::call_with) refuses them.
    fn download_with<'a>(
        &'a self,
        service: &'a str,
        method: &'a str,
        args: Value,
        options: CallOptions,
    ) -> BridgeFuture<'a, Download> {
        let _ = (service, method, args, options);
        Box::pin(async { Err(BridgeError::Unsupported("download")) })
    }

    /// Runs several calls in one request (`POST /_cognate-bridge/batch`), one after the other on the PHP
    /// side, and returns each one's outcome in order: one call failing doesn't stop the others,
    /// and nothing is rolled back. Saves the per-call overhead (a round trip, a signature, a
    /// nonce) when a handler makes many small calls. `options` applies to the batch: its timeout,
    /// its schema digest, and contexts and a user for the calls that name none; `idempotent`
    /// says every call in it is safe to repeat.
    fn call_batch<'a>(
        &'a self,
        calls: Vec<BatchCall>,
        options: CallOptions,
    ) -> BridgeFuture<'a, Vec<Result<Value, BridgeError>>> {
        let _ = (calls, options);
        Box::pin(async { Err(BridgeError::Unsupported("call_batch")) })
    }

    /// Puts a call on the PHP app's queue (`POST /_cognate-bridge/queue/dispatch`) instead of running it
    /// now: a `BridgeJob` the PHP workers (Horizon included) run later, with retries. The outcome
    /// comes back as the `cognate.job` callback ([`Callbacks::on_job`](crate::Callbacks)). A second
    /// dispatch with the same idempotency key pushes nothing and answers the first job.
    fn dispatch<'a>(
        &'a self,
        service: &'a str,
        method: &'a str,
        args: Value,
        options: DispatchOptions,
    ) -> BridgeFuture<'a, Dispatched> {
        let _ = (service, method, args, options);
        Box::pin(async { Err(BridgeError::Unsupported("dispatch")) })
    }
}

impl dyn PhpBridge + '_ {
    /// This bridge, with every call and forwarded request running in `context` on the PHP side.
    #[must_use]
    pub fn in_context<'a>(&'a self, context: &PhpContext) -> InContext<'a> {
        InContext::new(self, context)
    }
}

tokio::task_local! {
    static CURRENT: BTreeMap<String, PhpContext>;
}

/// Runs `future` in `context`: [`current_context`] returns it inside, and every call, dispatch
/// and forwarded request [`HttpBridge`](crate::HttpBridge) makes inside runs in it on the PHP side
/// (a context the call names itself wins). A middleware that resolved a tenant wraps the rest of
/// the request in it, so handlers know the tenant (`tenant()->getTenantKey()` is
/// `current_context("tenant")`'s `id`) and their bridge calls run in it without passing it on.
///
/// Scopes nest: an inner context of the same name replaces the outer one for the inner future.
pub async fn with_context<F: Future>(context: PhpContext, future: F) -> F::Output {
    let mut contexts = CURRENT.try_with(Clone::clone).unwrap_or_default();
    contexts.insert(context.name.clone(), context);
    CURRENT.scope(contexts, future).await
}

/// Runs `future` without the context named `name` (stancl/tenancy's `tenancy()->central()`:
/// the callback runs outside the tenant); the contexts around it are back afterwards.
pub async fn without_context<F: Future>(name: &str, future: F) -> F::Output {
    let mut contexts = CURRENT.try_with(Clone::clone).unwrap_or_default();
    contexts.remove(name);
    CURRENT.scope(contexts, future).await
}

/// The context named `name` that [`with_context`] put around the running code, if any:
/// `current_context("tenant").is_some()` is stancl's `tenancy()->initialized`.
#[must_use]
pub fn current_context(name: &str) -> Option<PhpContext> {
    CURRENT
        .try_with(|contexts| contexts.get(name).cloned())
        .ok()
        .flatten()
}

/// The contexts around the running code, by name and ID, added to what a call names.
pub(crate) fn add_current_contexts(target: &mut BTreeMap<String, String>) {
    let _ = CURRENT.try_with(|contexts| {
        for (name, context) in contexts {
            target
                .entry(name.clone())
                .or_insert_with(|| context.id.clone());
        }
    });
}

/// A PHP context, such as a tenant, as [`PhpBridge::resolve_context`] returns it.
///
/// `data` is what the PHP side's initializer chooses to tell (for stancl/tenancy: the tenant's
/// database or PostgreSQL schema name, its driver, its template connection's name). It never
/// holds a password or a connection URL.
#[derive(Debug, Clone, PartialEq, Deserialize, serde::Serialize)]
pub struct PhpContext {
    /// The context's name, such as `tenant`.
    pub name: String,
    /// The context's ID on the PHP side, such as the tenant's key.
    pub id: String,
    /// What PHP tells about it.
    #[serde(default)]
    pub data: Map<String, Value>,
}

impl PhpContext {
    /// The PostgreSQL schema the context's data lives in, when PHP gave one and it is a plain
    /// lowercase identifier (letters, digits and `_`, not starting with a digit, at most 63
    /// bytes).
    #[must_use]
    pub fn schema(&self) -> Option<&str> {
        self.data
            .get("schema")
            .and_then(Value::as_str)
            .filter(|schema| is_identifier(schema))
    }

    /// The MySQL database the context's data lives in, when PHP gave one and its name needs no
    /// escaping (ASCII letters, digits, `_`, `-` and `$`, at most 64).
    #[must_use]
    pub fn database(&self) -> Option<&str> {
        self.data
            .get("database")
            .and_then(Value::as_str)
            .filter(|name| is_database(name))
    }

    /// An item of `data`, decoded into `T`.
    #[must_use]
    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        self.data
            .get(key)
            .and_then(|value| T::deserialize(value).ok())
    }
}

pub(crate) fn is_identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    name.len() <= 63
        && bytes
            .next()
            .is_some_and(|first| first.is_ascii_lowercase() || first == b'_')
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

fn is_database(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'$'))
}

/// A bridge whose calls and forwarded requests run in PHP contexts, such as a tenant. Generated
/// clients take it like any bridge:
///
/// ```no_run
/// # use cognate::PhpBridge as _;
/// # async fn example(bridge: &dyn cognate::PhpBridge) -> Result<(), cognate::BridgeError> {
/// let Some(tenant) = bridge.resolve_context("tenant", "domain", "acme.example.com").await? else {
///     return Ok(());
/// };
/// let tenant_bridge = bridge.in_context(&tenant);
/// let total = tenant_bridge.call("invoices", "total", serde_json::json!({})).await?;
/// # Ok(()) }
/// ```
pub struct InContext<'a> {
    bridge: &'a dyn PhpBridge,
    contexts: BTreeMap<String, String>,
}

impl<'a> InContext<'a> {
    /// `bridge`, in `context`.
    #[must_use]
    pub fn new(bridge: &'a dyn PhpBridge, context: &PhpContext) -> Self {
        Self {
            bridge,
            contexts: BTreeMap::from([(context.name.clone(), context.id.clone())]),
        }
    }

    /// Adds another context, such as a locale next to a tenant.
    #[must_use]
    pub fn and(mut self, context: &PhpContext) -> Self {
        self.contexts
            .insert(context.name.clone(), context.id.clone());
        self
    }

    /// The contexts this bridge runs in, by name.
    #[must_use]
    pub const fn contexts(&self) -> &BTreeMap<String, String> {
        &self.contexts
    }

    fn add_contexts(&self, target: &mut BTreeMap<String, String>) {
        for (name, id) in &self.contexts {
            target.entry(name.clone()).or_insert_with(|| id.clone());
        }
    }
}

impl std::fmt::Debug for InContext<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InContext")
            .field("contexts", &self.contexts)
            .finish_non_exhaustive()
    }
}

impl PhpBridge for InContext<'_> {
    fn call_with<'a>(
        &'a self,
        service: &'a str,
        method: &'a str,
        args: Value,
        mut options: CallOptions,
    ) -> BridgeFuture<'a, Value> {
        self.add_contexts(&mut options.context);
        self.bridge.call_with(service, method, args, options)
    }

    fn user<'a>(&'a self, cookie_header: &'a str) -> BridgeFuture<'a, Option<PhpUserData>> {
        self.bridge.user(cookie_header)
    }

    fn user_on_guard<'a>(
        &'a self,
        cookie_header: &'a str,
        guard: &'a str,
    ) -> BridgeFuture<'a, Option<PhpUserData>> {
        self.bridge.user_on_guard(cookie_header, guard)
    }

    fn user_on_guard_replayed<'a>(
        &'a self,
        cookie_header: &'a str,
        guard: &'a str,
        replay: &'a ReplayActAs,
    ) -> BridgeFuture<'a, Option<PhpUserData>> {
        self.bridge
            .user_on_guard_replayed(cookie_header, guard, replay)
    }

    // A session write names no context: PHP's session store doesn't follow a tenant (its
    // handler is resolved before the tenant starts).
    fn session_write<'a>(
        &'a self,
        cookie_header: &'a str,
        ops: Value,
    ) -> BridgeFuture<'a, SessionWritten> {
        self.bridge.session_write(cookie_header, ops)
    }

    fn session_write_from<'a>(
        &'a self,
        cookie_header: &'a str,
        ops: Value,
        client: Option<SessionVisitor>,
    ) -> BridgeFuture<'a, SessionWritten> {
        self.bridge.session_write_from(cookie_header, ops, client)
    }

    // Like a session write, a touch names no context.
    fn session_touch<'a>(
        &'a self,
        cookie_header: &'a str,
        previous: Option<PreviousUrl>,
        peek_flash: bool,
    ) -> BridgeFuture<'a, SessionTouched> {
        self.bridge
            .session_touch(cookie_header, previous, peek_flash)
    }

    fn session_touch_from<'a>(
        &'a self,
        cookie_header: &'a str,
        previous: Option<PreviousUrl>,
        peek_flash: bool,
        client: Option<SessionVisitor>,
    ) -> BridgeFuture<'a, SessionTouched> {
        self.bridge
            .session_touch_from(cookie_header, previous, peek_flash, client)
    }

    fn session_touch_user<'a>(
        &'a self,
        cookie_header: &'a str,
        previous: Option<PreviousUrl>,
        peek_flash: bool,
        client: SessionVisitor,
        ask: SessionAsk<'a>,
    ) -> BridgeFuture<'a, SessionTouched> {
        self.bridge
            .session_touch_user(cookie_header, previous, peek_flash, client, ask)
    }

    fn session_close<'a>(
        &'a self,
        cookie_header: &'a str,
        ops: Vec<Value>,
        previous: Option<PreviousUrl>,
        client: SessionVisitor,
        flash_seen: Option<Vec<String>>,
    ) -> BridgeFuture<'a, SessionWritten> {
        self.bridge
            .session_close(cookie_header, ops, previous, client, flash_seen)
    }

    fn health(&self) -> BridgeFuture<'_, Health> {
        self.bridge.health()
    }

    fn resolve_context<'a>(
        &'a self,
        name: &'a str,
        by: &'a str,
        value: &'a str,
    ) -> BridgeFuture<'a, Option<PhpContext>> {
        self.bridge.resolve_context(name, by, value)
    }

    fn download_with<'a>(
        &'a self,
        service: &'a str,
        method: &'a str,
        args: Value,
        mut options: CallOptions,
    ) -> BridgeFuture<'a, Download> {
        self.add_contexts(&mut options.context);
        self.bridge.download_with(service, method, args, options)
    }

    fn dispatch<'a>(
        &'a self,
        service: &'a str,
        method: &'a str,
        args: Value,
        mut options: DispatchOptions,
    ) -> BridgeFuture<'a, Dispatched> {
        self.add_contexts(&mut options.call.context);
        self.bridge.dispatch(service, method, args, options)
    }

    fn call_batch<'a>(
        &'a self,
        mut calls: Vec<BatchCall>,
        options: CallOptions,
    ) -> BridgeFuture<'a, Vec<Result<Value, BridgeError>>> {
        for call in &mut calls {
            self.add_contexts(&mut call.context);
        }
        self.bridge.call_batch(calls, options)
    }

    fn forward(&self, mut request: ForwardRequest) -> BridgeFuture<'_, ForwardResponse> {
        let mut contexts = request
            .extensions_mut()
            .remove::<ForwardContexts>()
            .unwrap_or_default();
        for (name, id) in &self.contexts {
            contexts.0.entry(name.clone()).or_insert_with(|| id.clone());
        }
        request.extensions_mut().insert(contexts);
        self.bridge.forward(request)
    }
}

/// How to make one call.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct CallOptions {
    /// The method is safe to repeat (`#[Expose(idempotent: true)]`), so the client may retry it
    /// after a transport error or a timeout.
    pub idempotent: bool,
    /// Sent as `Idempotency-Key`: PHP runs the call once per key and answers repeats with the
    /// first outcome, so the client may retry it too.
    pub idempotency_key: Option<String>,
    /// The schema digest the caller was generated from, sent as `X-Cognate-Bridge-Schema`. PHP answers
    /// `409 schema_mismatch` when its schema differs.
    pub schema: Option<String>,
    /// Overrides the client's timeout for this call.
    pub timeout: Option<Duration>,
    /// The PHP contexts the call runs in, by name: `{"tenant": "acme"}`. Sent in the signed body.
    pub context: BTreeMap<String, String>,
    /// The PHP user the call runs as (`Auth::setUser` for the call only), from the signed body.
    /// `None`: a guest.
    pub acting_as: Option<ActingAs>,
    /// Files sent with the call (multipart), referenced from the arguments by
    /// [`attach`](Self::attach).
    pub uploads: Vec<Upload>,
    /// The acting user's attributes, which a call to a Go or Rust package host carries with
    /// `acting_as` (a PHP host loads the user itself). Set by [`acting_as`](Self::acting_as).
    pub user_attributes: Option<Map<String, Value>>,
    /// The method touches the host's database (`db: read` or `write`): the client refuses to
    /// send it from inside an open transaction ([`BridgeError::TransactionOpen`]).
    pub touches_database: bool,
    /// The method runs in the caller's tenant (`context: tenant`): the client refuses to send it
    /// outside one.
    pub needs_tenant: bool,
}

impl CallOptions {
    /// Default options.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks the call as safe to repeat.
    #[must_use]
    pub const fn idempotent(mut self, idempotent: bool) -> Self {
        self.idempotent = idempotent;
        self
    }

    /// Sends an `Idempotency-Key`.
    #[must_use]
    pub fn idempotency_key(mut self, key: impl Into<String>) -> Self {
        self.idempotency_key = Some(key.into());
        self
    }

    /// Sends the schema digest the caller was generated from.
    #[must_use]
    pub fn schema(mut self, digest: impl Into<String>) -> Self {
        self.schema = Some(digest.into());
        self
    }

    /// Overrides the timeout.
    #[must_use]
    pub const fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// The timeout, unless the options already have one: a generated client's method budget
    /// (`timeout_ms`), which the caller's own timeout overrides.
    #[must_use]
    pub const fn timeout_or(mut self, timeout: Duration) -> Self {
        if self.timeout.is_none() {
            self.timeout = Some(timeout);
        }
        self
    }

    /// Marks a call that touches the host's database: never sent from inside a transaction.
    #[must_use]
    pub const fn touches_database(mut self, touches: bool) -> Self {
        self.touches_database = touches;
        self
    }

    /// Marks a call that runs in the caller's tenant: never sent outside one.
    #[must_use]
    pub const fn needs_tenant(mut self, needs: bool) -> Self {
        self.needs_tenant = needs;
        self
    }

    /// Runs the call in a PHP context, such as a tenant.
    #[must_use]
    pub fn context(mut self, context: &PhpContext) -> Self {
        self.context
            .insert(context.name.clone(), context.id.clone());
        self
    }

    /// Runs the call as this PHP user: the one [`PhpUser`](crate::PhpUser) found for the
    /// browser's session. PHP sets it on the guard for the call only, so `auth()->user()`, gates
    /// and policies see it.
    #[must_use]
    pub fn acting_as(mut self, user: &PhpUserData) -> Self {
        self.acting_as = Some(ActingAs {
            guard: None,
            id: user.id.clone(),
        });
        self.user_attributes = Some(user.attributes.clone());
        self
    }

    /// Runs the call as the user with this key, on `guard` (PHP's first allowed guard when
    /// `None`). Prefer [`acting_as`](Self::acting_as) with the [`PhpUser`](crate::PhpUser) of the
    /// request: the ID then comes from the PHP app's own session, never from the client.
    #[must_use]
    pub fn acting_as_id(mut self, guard: Option<&str>, id: impl Into<Value>) -> Self {
        self.acting_as = Some(ActingAs {
            guard: guard.map(str::to_owned),
            id: id.into(),
        });
        self
    }

    /// Adds a file to send with the call and returns the argument value that names it:
    /// `{"upload": {"part", "name", "type", "size", "sha256"}}`. PHP hands the method an
    /// `UploadedFile` with exactly these bytes.
    pub fn attach(&mut self, upload: Upload) -> Value {
        let part = format!("upload{}", self.uploads.len());
        let reference = serde_json::json!({ "upload": {
            "part": part,
            "name": upload.name,
            "type": upload.content_type,
            "size": upload.bytes.len(),
            "sha256": crate::protocol::sha256_hex(&upload.bytes),
        } });
        self.uploads.push(upload);
        reference
    }

    /// Whether the client may repeat the call.
    #[must_use]
    pub const fn retryable(&self) -> bool {
        self.idempotent || self.idempotency_key.is_some()
    }
}

/// One call of a batch ([`PhpBridge::call_batch`]).
#[derive(Debug, Clone, PartialEq)]
pub struct BatchCall {
    /// The service.
    pub service: String,
    /// The exposed method.
    pub method: String,
    /// Named arguments, a JSON object.
    pub args: Value,
    /// The PHP contexts the call runs in.
    pub context: BTreeMap<String, String>,
    /// The PHP user the call runs as.
    pub acting_as: Option<ActingAs>,
}

impl BatchCall {
    /// A call of `service.method` with named arguments.
    #[must_use]
    pub fn new(service: impl Into<String>, method: impl Into<String>, args: Value) -> Self {
        Self {
            service: service.into(),
            method: method.into(),
            args,
            context: BTreeMap::new(),
            acting_as: None,
        }
    }

    /// Runs this call as the PHP user.
    #[must_use]
    pub fn acting_as(mut self, user: &PhpUserData) -> Self {
        self.acting_as = Some(ActingAs {
            guard: None,
            id: user.id.clone(),
        });
        self
    }

    /// Runs this call in a PHP context.
    #[must_use]
    pub fn context(mut self, context: &PhpContext) -> Self {
        self.context
            .insert(context.name.clone(), context.id.clone());
        self
    }
}

/// The PHP user a call runs as: `{"guard"?, "id"}` in the call's signed body.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ActingAs {
    /// The guard, one of `cognate-bridge.auth.guards`; PHP's first when `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guard: Option<String>,
    /// The user's key.
    pub id: Value,
}

/// A file sent with a call: the PHP method gets it as an `UploadedFile` (multipart on the wire,
/// its size and SHA-256 in the signed body).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upload {
    /// The client file name PHP reports (`getClientOriginalName()`).
    pub name: String,
    /// The type PHP reports (`getClientMimeType()`).
    pub content_type: String,
    /// The bytes.
    pub bytes: bytes::Bytes,
}

impl Upload {
    /// A file with these bytes.
    #[must_use]
    pub fn new(
        name: impl Into<String>,
        content_type: impl Into<String>,
        bytes: impl Into<bytes::Bytes>,
    ) -> Self {
        Self {
            name: name.into(),
            content_type: content_type.into(),
            bytes: bytes.into(),
        }
    }
}

/// A differential-test replay's act-as on one of PHP's session guards (`<guard>:<id>`), with
/// the replay copy's token: [`PhpBridge::user_on_guard_replayed`]. Only the generated replay shim
/// makes one, after the checks PHP's shim makes (replay mode, loopback peer, no forwarding
/// header, the token); PHP checks the token again and answers only in a replay copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayActAs {
    /// `<guard>:<id>`, as `X-Cognate-Replay-Act-As` carried it.
    pub act_as: String,
    /// The replay copy's token (`X-Cognate-Replay-Token`).
    pub token: String,
}

impl ReplayActAs {
    /// The guard it names.
    #[must_use]
    pub fn guard(&self) -> &str {
        self.act_as.split_once(':').map_or("", |(guard, _)| guard)
    }
}

/// What `POST /_cognate-bridge/session/write` answered: PHP's session cookie when the write changed the
/// session's ID or started one.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct SessionWritten {
    #[serde(default)]
    pub cookie: Option<SessionCookie>,
    /// The session's ID after [`PhpBridge::session_close`].
    #[serde(default)]
    pub id: Option<String>,
    /// Its CSRF token then.
    #[serde(default)]
    pub token: Option<String>,
}

/// Browser metadata for session storage. Identity stays in PHP.
#[derive(Clone, serde::Serialize)]
pub struct SessionVisitor {
    pub ip: std::net::IpAddr,
    pub user_agent: String,
}

#[cfg(feature = "laravel")]
impl SessionVisitor {
    /// Use the same trusted proxy rules as the request handler.
    #[must_use]
    pub fn from_request(request: &laravel::http::Request) -> Self {
        Self {
            ip: request.ip(),
            user_agent: request
                .headers()
                .get(http::header::USER_AGENT)
                .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned())
                .unwrap_or_default(),
        }
    }
}

/// The previous URL and route name a `web` request leaves in the PHP session when Laravel's
/// `StartSession::storeCurrentUrl` would keep them (a `GET` on a route, not AJAX, not a prefetch,
/// not precognitive): sent with `session/touch`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PreviousUrl {
    pub url: String,
    pub route: Option<String>,
}

/// What `POST /_cognate-bridge/session/touch` answered. `id`, `token` and `config` are `None` when
/// the PHP app has no session driver: then PHP sets no session cookie.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct SessionTouched {
    /// The session's ID (40 ASCII letters and digits).
    pub id: Option<String>,
    /// Its CSRF token (`_token`).
    pub token: Option<String>,
    /// The browser's cookie named no valid session: this one is new.
    #[serde(default)]
    pub started: bool,
    pub config: Option<SessionSettings>,
    /// The `web` group's CSRF middleware adds the `XSRF-TOKEN` cookie
    /// (`shouldAddXsrfTokenCookie()`).
    #[serde(default)]
    pub xsrf: bool,
    /// The session held a flash for this request (`_flash.old` not empty), which the touch aged
    /// as PHP's own save does: a page that may show it can't, and fails closed.
    #[serde(default)]
    pub flash_consumed: bool,
    /// A peek (`peek_flash`) found a flash for this request and left the session as it was:
    /// PHP must answer the request. `id`, `token` and `config` are `None`.
    #[serde(default)]
    pub flash_pending: bool,
    /// What the session says about the logged-in user, when the touch asked
    /// ([`PhpBridge::session_touch_user`]). `None` says nothing: ask `auth/user`.
    #[serde(default)]
    pub user: Option<SessionUser>,
    /// What this request was flashed of the keys the touch asked for ([`SessionAsk::flash`]).
    /// `None` when it didn't ask or a value can't leave PHP: then [`Self::flash_consumed`] decides.
    #[serde(default)]
    pub flash: Option<serde_json::Map<String, Value>>,
    /// The names of what a held session was flashed for this request, for
    /// [`PhpBridge::session_close`]: another request may flash something before it.
    #[serde(default)]
    pub flash_seen: Option<Vec<String>>,
    /// The last page the session saw before this request, when the touch asked
    /// ([`SessionAsk::read_previous`]); empty for none.
    #[serde(default)]
    pub previous_url: Option<String>,
    /// The page a guest was sent to the login from (`url.intended`), when the touch asked
    /// ([`SessionAsk::read_intended`]); empty for none.
    #[serde(default)]
    pub intended_url: Option<String>,
    /// [`SessionAsk::intended`] is in the session.
    #[serde(default)]
    pub intended_kept: bool,
    /// The remember-me cookie logs [`Self::user`] in once the page asks who is logged in
    /// ([`SessionLogin::Later`]): nothing was saved, and [`PhpBridge::session_close`] must, with
    /// `{"op": "remembered", "kept", "login"}` first; `login` says the page asked.
    #[serde(default)]
    pub held: bool,
    /// The session had nothing of [`SessionAsk::hold_for`] and was saved as without
    /// [`SessionAsk::hold`]: no close follows. An older bridge package never says so, and holds it.
    #[serde(default)]
    pub released: bool,
    /// The session's CSRF token after that login, for what the page prints from then on.
    #[serde(default)]
    pub next_token: Option<String>,
    /// That token and the session as the touch saw it, encrypted: the close takes it back.
    #[serde(default)]
    pub kept: Option<String>,
}

/// When a remember-me cookie logs its user in ([`SessionAsk::login`]): in PHP that is the first time
/// a request asks who is logged in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionLogin {
    /// In the touch: the page certainly asks, and doesn't write the session.
    Now,
    /// In the close, when the page asked: the session is held ([`SessionTouched::held`]).
    Later,
}

/// What a touch asks of the session ([`PhpBridge::session_touch_user`]).
#[derive(Debug, Clone, Default)]
pub struct SessionAsk<'a> {
    /// The guard whose user it names: one of `cognate-bridge.auth.guards`.
    pub guard: Option<&'a str>,
    /// The session is opened and not saved: [`PhpBridge::session_close`] saves it once at the end.
    pub hold: bool,
    /// Only with `hold`, for a page that writes nothing and may still leave the request to PHP: the
    /// session is held only when it has one of these, and saved at once otherwise
    /// ([`SessionTouched::released`]). `"flash"`: what it was flashed. `"previous"`: the page before
    /// this one, for `url()->previous()` without a `Referer`. Empty: held whatever it has.
    pub hold_for: &'a [&'a str],
    /// The flash keys the page reads.
    pub flash: &'a [&'a str],
    /// The keys the request may put or forget, and flash: PHP refuses one that isn't listed
    /// (`cognate-bridge.session.keys`, `.flash`) here, before the action, and not at the close.
    pub writes: &'a [&'a str],
    pub flashes: &'a [&'a str],
    /// The page asked for, which a visitor that is certainly a guest, or whose session is ended
    /// here, comes back to after the login (`url.intended`).
    pub intended: Option<String>,
    /// Whether a redirect may go to the session's previous page, or to the intended one.
    pub read_previous: bool,
    pub read_intended: bool,
    /// What to do about a remember-me cookie of a session without a user. `None`: `auth/user` answers,
    /// and nobody is logged in.
    pub login: Option<SessionLogin>,
    /// The user's password isn't the one the session was made with: PHP looks for itself and ends
    /// the session ([`SessionUser::ended`]) as `AuthenticateSession` does.
    pub end: bool,
}

/// The user a PHP session names, without the user's row (`php/src/Bridge/SessionLogin.php`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SessionUser {
    /// The user's key; `None` when the session has no user. An answer without the field is refused:
    /// that isn't a guest.
    #[serde(deserialize_with = "Option::deserialize")]
    pub id: Option<Value>,
    /// The session alone doesn't decide: ask `auth/user`. Never a guest by assumption.
    pub ask: bool,
    /// The password hash the session keeps, when PHP's `AuthenticateSession` compares it.
    pub password: Option<SessionPassword>,
    /// PHP ended the session as asked ([`SessionAsk::end`]): the page answers PHP's
    /// `AuthenticationException`.
    #[serde(default)]
    pub ended: bool,
    /// The remember-me cookie PHP deletes with the session it ended.
    #[serde(default)]
    pub forget: Option<String>,
}

/// The session's `password_hash_<guard>`. Its `Debug` shows nothing of it.
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct SessionPassword {
    hash: String,
    mac: bool,
}

impl std::fmt::Debug for SessionPassword {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SessionPassword(..)")
    }
}

impl SessionPassword {
    /// `AuthenticateSession::validatePasswordHash()`: the session's value is the HMAC-SHA256 of
    /// the user's password hash, keyed with `app.key` as configured, or that hash itself (the
    /// older form). Compared in constant time.
    #[must_use]
    pub fn matches(&self, app_key: &str, password_hash: &str) -> bool {
        use hmac::{Hmac, KeyInit, Mac};
        let mac = |key: &[u8], text: &str| {
            Hmac::<sha2::Sha256>::new_from_slice(key)
                .expect("HMAC accepts keys of any length")
                .chain_update(text.as_bytes())
        };
        // Two texts are equal when their MACs under one key are.
        let same = |a: &str, b: &str| {
            mac(app_key.as_bytes(), a)
                .verify(&mac(app_key.as_bytes(), b).finalize().into_bytes())
                .is_ok()
        };
        !password_hash.is_empty()
            && ((self.mac
                && same(
                    &hex(&mac(app_key.as_bytes(), password_hash)
                        .finalize()
                        .into_bytes()),
                    &self.hash,
                ))
                || same(password_hash, &self.hash))
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// The PHP app's `config('session')` as the session cookie uses it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SessionSettings {
    /// `session.cookie`.
    pub cookie: String,
    /// `session.lifetime`, in minutes.
    pub lifetime: i64,
    pub expire_on_close: bool,
    pub path: Option<String>,
    pub domain: Option<String>,
    pub secure: Option<bool>,
    pub http_only: bool,
    pub same_site: Option<String>,
    pub partitioned: bool,
}

impl SessionTouched {
    /// Checks the answer: an ID and a token are 40 ASCII letters and digits, and the cookie is
    /// the PHP session cookie `session_cookie` names. A pending flash comes with nothing else, and
    /// only a session PHP just ended ([`SessionUser::ended`]) has no token.
    pub fn check(&self, session_cookie: &str) -> Result<(), BridgeError> {
        let id_like = |v: &str| v.len() == 40 && v.bytes().all(|b| b.is_ascii_alphanumeric());
        if self.flash_pending {
            return match (&self.id, &self.token, &self.config) {
                (None, None, None) if !self.started && !self.xsrf && !self.flash_consumed => Ok(()),
                _ => Err(BridgeError::invalid(
                    "the session touch's answer has a pending flash and a session",
                )),
            };
        }
        match (&self.id, &self.token, &self.config) {
            (None, None, None) => Ok(()),
            (Some(id), None, Some(config))
                if self.user.as_ref().is_some_and(|user| user.ended)
                    && id_like(id)
                    && config.cookie == session_cookie =>
            {
                Ok(())
            }
            (Some(id), Some(token), Some(config))
                if id_like(id) && id_like(token) && config.cookie == session_cookie =>
            {
                Ok(())
            }
            _ => Err(BridgeError::invalid(
                "the session touch's answer isn't a session ID, a token and the PHP session cookie's settings",
            )),
        }
    }
}

/// PHP's session cookie, as its `StartSession` would set it (Symfony's `Cookie`, with the plain
/// session ID: the Rust app's `EncryptCookies` encrypts it on the way out, as PHP's does).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SessionCookie {
    /// `session.cookie`.
    pub name: String,
    /// The whole `Set-Cookie` value.
    pub header: String,
}

impl SessionCookie {
    /// The `Set-Cookie` value, checked: it sets the session cookie it names, to a session ID
    /// (40 ASCII letters and digits), and is a valid header.
    pub fn header_value(&self) -> Result<http::HeaderValue, BridgeError> {
        let (pair, _) = self.header.split_once(';').unwrap_or((&self.header, ""));
        let valid = pair.split_once('=').is_some_and(|(name, value)| {
            name.trim() == self.name
                && value.trim().len() == 40
                && value.trim().bytes().all(|b| b.is_ascii_alphanumeric())
        });
        if !valid {
            return Err(BridgeError::invalid(
                "the session cookie in the session write's answer isn't a session ID cookie",
            ));
        }
        http::HeaderValue::from_str(&self.header).map_err(|_| {
            BridgeError::invalid(
                "the session cookie in the session write's answer isn't a valid header",
            )
        })
    }
}

/// The PHP app's logged-in user, as `POST /_cognate-bridge/auth/user` returns it.
#[derive(Debug, Clone, PartialEq, Deserialize, serde::Serialize)]
pub struct PhpUserData {
    /// The model's morph alias, such as `user`.
    #[serde(rename = "type")]
    pub model_type: String,
    /// The model's key: a number or a string.
    pub id: Value,
    /// The attributes listed in `cognate-bridge.auth.attributes`, minus the model's `$hidden`.
    #[serde(default)]
    pub attributes: Map<String, Value>,
    /// How PHP found the user: `session`, or `remember` (the remember-me cookie, read without
    /// logging the user in).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
}

impl PhpUserData {
    /// The key as an integer, when it is one.
    #[must_use]
    pub fn id_i64(&self) -> Option<i64> {
        self.id.as_i64()
    }

    /// The key as a string: a string key, or an integer key's digits.
    #[must_use]
    pub fn id_string(&self) -> String {
        match &self.id {
            Value::String(id) => id.clone(),
            other => other.to_string(),
        }
    }

    /// An attribute decoded into `T`, or `None` when it is missing or doesn't fit.
    #[must_use]
    pub fn attribute<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        self.attributes
            .get(name)
            .and_then(|value| T::deserialize(value).ok())
    }
}

/// What `GET /_cognate-bridge/health` reports.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Health {
    /// The protocol, `cognate.bridge/1`.
    pub protocol: String,
    /// The version of the `brf-tech/cognate-laravel` Composer package.
    #[serde(default)]
    pub package: String,
    /// The PHP version.
    #[serde(default)]
    pub php: String,
    /// The Laravel version.
    #[serde(default)]
    pub laravel: String,
    /// The PHP SAPI, such as `frankenphp`, `cli-server` or `fpm-fcgi`.
    #[serde(default)]
    pub sapi: String,
    /// The digest of the PHP app's bridge schema.
    pub schema_digest: String,
    /// PHP's `max_execution_time` in seconds; 0 means unlimited.
    #[serde(default)]
    pub max_execution_time: i64,
    /// The PHP app's session cookie name.
    #[serde(default)]
    pub session_cookie: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn contexts_scope_the_code_inside() {
        let tenant = |id: &str| PhpContext {
            name: "tenant".to_owned(),
            id: id.to_owned(),
            data: Map::new(),
        };
        assert_eq!(current_context("tenant"), None);
        let seen = with_context(tenant("acme"), async {
            let outer = current_context("tenant").map(|context| context.id);
            let inner = with_context(tenant("globex"), async {
                current_context("tenant").map(|context| context.id)
            })
            .await;
            let mut named = BTreeMap::from([("tenant".to_owned(), "explicit".to_owned())]);
            add_current_contexts(&mut named);
            let mut empty = BTreeMap::new();
            add_current_contexts(&mut empty);
            (outer, inner, named, empty)
        })
        .await;
        assert_eq!(seen.0.as_deref(), Some("acme"));
        assert_eq!(seen.1.as_deref(), Some("globex"));
        assert_eq!(
            seen.2["tenant"], "explicit",
            "a context the call names wins"
        );
        assert_eq!(seen.3["tenant"], "acme");
        assert_eq!(current_context("tenant"), None);
    }

    #[test]
    fn options_say_when_a_call_may_be_repeated() {
        assert!(!CallOptions::new().retryable());
        assert!(CallOptions::new().idempotent(true).retryable());
        assert!(CallOptions::new().idempotency_key("k").retryable());
    }

    #[test]
    fn contexts_tell_only_plain_schema_names() {
        let tenant: PhpContext = serde_json::from_value(json!({
            "name": "tenant",
            "id": "acme",
            "data": { "schema": "tenant_acme", "driver": "pgsql" }
        }))
        .unwrap();
        assert_eq!(tenant.schema(), Some("tenant_acme"));
        assert_eq!(tenant.get::<String>("driver").as_deref(), Some("pgsql"));

        for schema in ["Tenant", "tenant-acme", "a\"; DROP", "", "9x"] {
            let other = PhpContext {
                data: Map::from_iter([("schema".to_owned(), json!(schema))]),
                ..tenant.clone()
            };
            assert_eq!(other.schema(), None, "{schema}");
        }
        for (database, known) in [
            ("tenantdemo", true),
            ("tenant9b1f-4C_$", true),
            ("a`; DROP", false),
            ("a.b", false),
            ("", false),
        ] {
            let other = PhpContext {
                data: Map::from_iter([("database".to_owned(), json!(database))]),
                ..tenant.clone()
            };
            assert_eq!(other.database(), known.then_some(database), "{database}");
        }
        assert!(is_database(&"a".repeat(64)) && !is_database(&"a".repeat(65)));
        assert!(is_identifier(&"a".repeat(63)));
        assert!(!is_identifier(&"a".repeat(64)));
    }

    #[test]
    fn users_decode_from_the_php_answer() {
        let user: PhpUserData = serde_json::from_value(json!({
            "type": "user",
            "id": 7,
            "attributes": { "name": "Ada", "email": "ada@example.com" }
        }))
        .unwrap();

        assert_eq!(user.model_type, "user");
        assert_eq!(user.id_i64(), Some(7));
        assert_eq!(user.id_string(), "7");
        assert_eq!(user.attribute::<String>("name").as_deref(), Some("Ada"));
        assert_eq!(user.attribute::<i64>("name"), None);
    }

    #[test]
    fn a_session_write_answer_sets_only_a_session_id_cookie() {
        let id = "a".repeat(40);
        let written: SessionWritten = serde_json::from_value(json!({
            "cookie": {
                "name": "app_php_session",
                "header": format!("app_php_session={id}; expires=Fri, 04 Dec 2026 12:00:00 GMT; Max-Age=7200; path=/; httponly; samesite=lax")
            }
        }))
        .unwrap();
        let cookie = written.cookie.unwrap();
        assert!(cookie.header_value().is_ok());

        let none: SessionWritten = serde_json::from_value(json!({ "cookie": null })).unwrap();
        assert!(none.cookie.is_none());

        for header in [
            format!("other={id}; path=/"),
            "app_php_session=short; path=/".to_owned(),
            format!("app_php_session={}; path=/", "a".repeat(41)),
            format!("app_php_session={}!; path=/", "a".repeat(39)),
            format!("app_php_session={id}; path=/\r\nX-Injected: 1"),
        ] {
            let cookie = SessionCookie {
                name: "app_php_session".to_owned(),
                header: header.clone(),
            };
            assert!(cookie.header_value().is_err(), "{header}");
        }
    }

    #[test]
    fn a_sessions_password_hash_is_compared_as_authenticate_session_does() {
        let password = |hash: &str, mac: bool| SessionPassword {
            hash: hash.to_owned(),
            mac,
        };
        // hash_hmac('sha256', 'stored-hash', 'base64:a2V5')
        let mac = "c04bd81b2865c1508cf54419e1803e95887228ecece9c0e8c538ba4e210aa834";
        assert!(password(mac, true).matches("base64:a2V5", "stored-hash"));
        assert!(password("stored-hash", true).matches("base64:a2V5", "stored-hash"));
        assert!(password("stored-hash", false).matches("base64:a2V5", "stored-hash"));
        assert!(!password(mac, false).matches("base64:a2V5", "stored-hash"));
        assert!(!password(mac, true).matches("base64:a2V5", "another-hash"));
        assert!(!password(mac, true).matches("key", "stored-hash"));
        assert!(!password("", true).matches("base64:a2V5", ""));
        assert!(!format!("{:?}", password(mac, true)).contains(mac));
    }

    #[test]
    fn only_a_session_php_just_ended_has_no_token() {
        let answer = |ended: bool| -> SessionTouched {
            serde_json::from_value(json!({
                "user": {"id": null, "ask": false, "password": null, "ended": ended},
                "id": "a".repeat(40), "token": null, "started": false, "xsrf": true,
                "config": {"cookie": "app_php_session", "lifetime": 120, "expire_on_close": false,
                    "path": "/", "domain": null, "secure": null, "http_only": true,
                    "same_site": "lax", "partitioned": false},
                "flash_consumed": false, "flash_pending": false
            }))
            .unwrap()
        };
        assert!(answer(true).check("app_php_session").is_ok());
        assert!(answer(true).check("another").is_err());
        assert!(answer(false).check("app_php_session").is_err());
    }

    #[test]
    fn a_pending_flash_comes_alone() {
        let pending: SessionTouched = serde_json::from_value(json!({
            "id": null, "token": null, "started": false, "config": null, "xsrf": false,
            "flash_consumed": false, "flash_pending": true
        }))
        .unwrap();
        assert!(pending.flash_pending);
        assert!(pending.check("app_php_session").is_ok());

        // An answer from before the field: no pending flash.
        let older: SessionTouched = serde_json::from_value(json!({
            "id": null, "token": null, "started": false, "config": null, "xsrf": false,
            "flash_consumed": false
        }))
        .unwrap();
        assert!(!older.flash_pending);

        let id = "a".repeat(40);
        for answer in [
            json!({"id": id, "token": id, "config": null, "flash_pending": true}),
            json!({"id": null, "token": null, "config": null, "started": true, "flash_pending": true}),
            json!({"id": null, "token": null, "config": null, "flash_consumed": true, "flash_pending": true}),
        ] {
            let touched: SessionTouched = serde_json::from_value(answer.clone()).unwrap();
            assert!(touched.check("app_php_session").is_err(), "{answer}");
        }
    }

    #[test]
    fn a_replay_act_as_names_its_guard() {
        let replay = ReplayActAs {
            act_as: "staff:7".to_owned(),
            token: "t".repeat(64),
        };
        assert_eq!(replay.guard(), "staff");
    }
}
