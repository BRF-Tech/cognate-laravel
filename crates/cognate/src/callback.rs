//! Signed PHP -> Rust callbacks: the PHP app calls back into the Rust app, for example when a
//! medialibrary conversion finished or a queued call ran.
//!
//! PHP's `RustCallback::send('media.converted', [...])` sends
//! `POST /{prefix}/callback/media.converted` to the Rust app (`COGNATE_BRIDGE_CALLBACK_URL` on the
//! PHP side), signed like a bridge request under its own context
//! ([`callback_payload`](crate::protocol::callback_payload)). The Rust app answers only the names
//! it registered with [`Callbacks::on`], and signs its answer
//! ([`callback_response_payload`](crate::protocol::callback_response_payload)) so PHP knows the
//! right app took it.
//!
//! What the route refuses, before any handler runs:
//!
//! - a name that isn't registered, a request without the signature headers, a request that came
//!   through a proxy (`X-Forwarded-*`, `Forwarded`, ...), and a peer outside
//!   `COGNATE_BRIDGE_CALLBACK_ALLOW` (default `loopback`): `404`, like a route the app doesn't
//!   have;
//! - a body over `COGNATE_BRIDGE_CALLBACK_MAX_BODY`: `413`;
//! - a timestamp more than 30 seconds away, a bad signature, a nonce seen before: `401`.
//!
//! The proxy check sees what Laravel Rust's kernel leaves: it removes `Forwarded` and
//! `X-Forwarded-*` from every peer that isn't a trusted proxy before any route runs, so a proxy
//! the app doesn't trust can't be recognized by those headers (`X-Real-IP` and the like stay and
//! are refused). Don't route the callback path through a proxy; the signature and the nonce
//! still hold if one relays it.
//!
//! Nonces are kept in the app's default cache store (`laravel::cache::add`) for twice the window.
//! With the `memory` store (Laravel Rust's default) each process keeps its own, so a callback
//! replayed to another process of the same app within the window is accepted there too: use a
//! shared store (database, redis) when the app runs more than one process, and drop repeats in
//! the handler by the callback's [`id`](Callback::id), which PHP keeps when it sends the same
//! callback again.
//!
//! Re-entry isn't supported: PHP refuses to send a callback while it handles a request from
//! this app (a call or a forwarded request), because this app is waiting for that request.
//! Package events and queued calls send theirs from a queue worker.

use std::collections::BTreeMap;
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use http_body_util::BodyExt;
use laravel::axum::extract::ConnectInfo;
use laravel::axum::http::StatusCode;
use laravel::axum::response::{IntoResponse, Response};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::config::BridgeConfig;
use crate::error::BridgeError;
use crate::protocol::{
    self, HEADER_CALLBACK_ID, HEADER_NONCE, HEADER_SIGNATURE, HEADER_TIMESTAMP, SigningKey,
};
use crate::queue::JobOutcome;

/// The reserved name of queued calls' outcomes.
pub const JOB_CALLBACK: &str = "cognate.job";

/// How far a callback's timestamp may be from this server's clock.
const MAX_SKEW: u64 = 30;

/// One callback from the PHP app, verified.
#[derive(Debug, Clone, PartialEq)]
pub struct Callback {
    /// The name it was sent to, such as `media.converted`.
    pub name: String,
    /// Its ID: the same each time PHP sends the same callback again (a retry from the queue), so
    /// a handler can drop repeats.
    pub id: String,
    /// What PHP sent: plain data.
    pub data: Value,
    /// The request's nonce, unique per delivery.
    pub nonce: String,
    /// When PHP sent it, Unix seconds.
    pub sent_at: Option<i64>,
}

impl Callback {
    /// The data, decoded into `T`.
    ///
    /// # Errors
    ///
    /// Fails when the data doesn't fit `T`.
    pub fn data<T: DeserializeOwned>(&self) -> Result<T, BridgeError> {
        T::deserialize(&self.data).map_err(|error| BridgeError::Decode(error.to_string()))
    }
}

type Handler = Arc<
    dyn Fn(Callback) -> Pin<Box<dyn Future<Output = laravel::Result<Value>> + Send>> + Send + Sync,
>;

/// The callbacks the Rust app accepts, by name. Nothing else is accepted.
///
/// ```no_run
/// use cognate::{Callback, Callbacks};
///
/// let callbacks = Callbacks::new()
///     .on("media.converted", |callback: Callback| async move {
///         let media: serde_json::Value = callback.data()?;
///         // ...
///         Ok(serde_json::Value::Null)
///     })
///     .on_job(|outcome, _callback| async move {
///         println!("job {} {}", outcome.job, outcome.status);
///         Ok(serde_json::Value::Null)
///     });
///
/// let app = laravel::Application::configure().with_routing(move |routing, config| {
///     // Outside the `web` group: PHP sends no session and no CSRF token.
///     routing.routes(cognate::callback_routes(config, callbacks));
/// });
/// ```
#[derive(Clone, Default)]
pub struct Callbacks {
    handlers: BTreeMap<String, Handler>,
}

impl std::fmt::Debug for Callbacks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Callbacks")
            .field("names", &self.handlers.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl Callbacks {
    /// No callbacks.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Accepts the callback `name` (lowercase words joined by `.` or `-`) and runs `handler` for
    /// it. Its result is the answer PHP gets.
    ///
    /// # Panics
    ///
    /// When `name` isn't a callback name.
    #[must_use]
    pub fn on<F, Fut>(mut self, name: &str, handler: F) -> Self
    where
        F: Fn(Callback) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Value>> + Send + 'static,
    {
        assert!(is_name(name), "`{name}` isn't a callback name");
        self.handlers.insert(
            name.to_owned(),
            Arc::new(move |callback| Box::pin(handler(callback))),
        );
        self
    }

    /// Accepts the outcomes of queued calls (the `cognate.job` callback,
    /// [`PhpBridge::dispatch`](crate::PhpBridge::dispatch)).
    #[must_use]
    pub fn on_job<F, Fut>(self, handler: F) -> Self
    where
        F: Fn(JobOutcome, Callback) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = laravel::Result<Value>> + Send + 'static,
    {
        let handler = Arc::new(handler);
        self.on(JOB_CALLBACK, move |callback: Callback| {
            let handler = Arc::clone(&handler);
            async move {
                let outcome: JobOutcome = callback.data()?;
                handler(outcome, callback).await
            }
        })
    }

    /// The accepted names.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.handlers.keys().map(String::as_str)
    }
}

fn is_name(name: &str) -> bool {
    name.len() <= 100
        && name.split(['.', '-']).all(|word| {
            let mut bytes = word.bytes();
            bytes.next().is_some_and(|first| first.is_ascii_lowercase())
                && bytes
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
        })
}

/// What the callback route needs from the app's configuration.
#[derive(Clone)]
struct Settings {
    prefix: String,
    allow: Vec<Allow>,
    max_body: usize,
    keys: Vec<SigningKey>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Allow {
    /// A request with no peer address: a server on a Unix socket.
    Unix,
    Network(IpAddr, u8),
}

/// The routes of `callbacks`, for `routing.routes(...)`: `POST /{prefix}/callback/{name}`,
/// with the prefix, the allowed transports and the signing keys read from `config`. Register them
/// outside the `web` group: PHP sends no session and no CSRF token.
///
/// Logs a warning when the default cache store is `memory`: nonces then aren't shared between
/// processes.
pub fn callback_routes(
    config: &laravel::config::Config,
    callbacks: Callbacks,
) -> impl FnOnce(&mut laravel::routing::Router) + 'static {
    let bridge = config.section::<BridgeConfig>().clone();
    let mut keys = Vec::new();
    for key in std::iter::once(config.app.key.clone().unwrap_or_default())
        .chain(config.app.previous_keys.iter().cloned())
    {
        if let Ok(key) = SigningKey::from_app_key(&key) {
            keys.push(key);
        }
    }
    if keys.is_empty() {
        tracing::warn!("cognate: APP_KEY isn't set, so every callback will be refused");
    }
    let store = config
        .cache
        .stores
        .get(&config.cache.default)
        .map(|store| store.driver().to_owned())
        .unwrap_or_default();
    if store == "memory" || store == "discard" {
        tracing::warn!(
            "cognate: callback nonces live in the `{store}` cache store, which each process keeps for \
             itself: a callback replayed to another process within 60 seconds would be accepted. \
             Use a shared store (database, redis) when the app runs more than one process."
        );
    }
    let settings = Arc::new(Settings {
        allow: bridge
            .callback_allow
            .iter()
            .filter_map(|entry| parse_allow(entry))
            .collect(),
        prefix: bridge.prefix,
        max_body: bridge.callback_max_body,
        keys,
    });
    let callbacks = Arc::new(callbacks);
    let path = format!("/{}/callback/{{name}}", settings.prefix);
    move |route: &mut laravel::routing::Router| {
        route.post(
            &path,
            move |ConnectInfoOption(peer): ConnectInfoOption,
                  request: laravel::axum::extract::Request| {
                let settings = Arc::clone(&settings);
                let callbacks = Arc::clone(&callbacks);
                async move { handle(&settings, &callbacks, peer, request).await }
            },
        );
    }
}

/// The peer's address, when the server knows it.
struct ConnectInfoOption(Option<SocketAddr>);

impl<S: Send + Sync> laravel::axum::extract::FromRequestParts<S> for ConnectInfoOption {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut laravel::axum::http::request::Parts,
        _: &S,
    ) -> Result<Self, Self::Rejection> {
        Ok(Self(
            parts
                .extensions
                .get::<ConnectInfo<SocketAddr>>()
                .map(|info| info.0),
        ))
    }
}

const CLIENT_CLAIMS: &[&str] = &[
    "forwarded",
    "x-forwarded-for",
    "x-forwarded-host",
    "x-forwarded-proto",
    "x-forwarded-port",
    "x-forwarded-prefix",
    "x-real-ip",
    "x-client-ip",
    "true-client-ip",
    "cf-connecting-ip",
];

async fn handle(
    settings: &Settings,
    callbacks: &Callbacks,
    peer: Option<SocketAddr>,
    request: laravel::axum::extract::Request,
) -> Response {
    let (parts, body) = request.into_parts();
    let prefix = format!("/{}/callback/", settings.prefix);
    let name = parts
        .uri
        .path()
        .strip_prefix(&prefix)
        .unwrap_or_default()
        .to_owned();
    let Some(handler) = callbacks.handlers.get(&name) else {
        return not_found();
    };
    let headers = &parts.headers;
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
    let (Some(timestamp), Some(nonce), Some(signature)) = (
        header(HEADER_TIMESTAMP),
        header(HEADER_NONCE),
        header(HEADER_SIGNATURE),
    ) else {
        return not_found();
    };
    if CLIENT_CLAIMS
        .iter()
        .any(|claim| headers.contains_key(*claim))
        || !allowed(&settings.allow, peer)
    {
        return not_found();
    }

    let mut bytes = Vec::new();
    let mut body = body;
    while let Some(frame) = body.frame().await {
        let Ok(frame) = frame else {
            return error(
                StatusCode::BAD_REQUEST,
                "bad_request",
                "The body could not be read.",
            );
        };
        if let Ok(data) = frame.into_data() {
            if bytes.len() + data.len() > settings.max_body {
                return error(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "body_too_large",
                    "The callback is too large.",
                );
            }
            bytes.extend_from_slice(&data);
        }
    }

    if let Err(response) = verify(settings, &name, timestamp, nonce, signature, &bytes).await {
        return response;
    }
    let nonce = nonce.to_owned();
    let signed = |status: StatusCode, payload: Value| {
        let body = payload.to_string();
        let signature = settings.keys.first().map(|key| {
            key.sign(&protocol::callback_response_payload(
                &nonce,
                status.as_u16(),
                body.as_bytes(),
            ))
        });
        let mut response = (
            status,
            [(
                laravel::axum::http::header::CONTENT_TYPE,
                "application/json",
            )],
            body,
        )
            .into_response();
        if let Some(signature) = signature
            && let Ok(value) = signature.parse()
        {
            response.headers_mut().insert(HEADER_SIGNATURE, value);
        }
        response
    };

    let Ok(input) = serde_json::from_slice::<Value>(&bytes) else {
        return signed(
            StatusCode::BAD_REQUEST,
            json!({ "ok": false, "error": { "code": "bad_request", "message": "The body is not JSON." } }),
        );
    };
    if input.get("name").and_then(Value::as_str) != Some(name.as_str()) {
        return signed(
            StatusCode::BAD_REQUEST,
            json!({ "ok": false, "error": { "code": "bad_request", "message": "The body names another callback." } }),
        );
    }
    let id = input
        .get("id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| header(HEADER_CALLBACK_ID).map(str::to_owned))
        .unwrap_or_default();
    let callback = Callback {
        name: name.clone(),
        id,
        data: input.get("data").cloned().unwrap_or(Value::Null),
        nonce: nonce.clone(),
        sent_at: input.get("sent_at").and_then(Value::as_i64),
    };

    match handler(callback).await {
        Ok(result) => signed(StatusCode::OK, json!({ "ok": true, "result": result })),
        Err(failure) => {
            tracing::error!("cognate: the `{name}` callback's handler failed: {failure}");
            signed(
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({ "ok": false, "error": { "code": "handler_failed", "message": "The callback's handler failed." } }),
            )
        }
    }
}

async fn verify(
    settings: &Settings,
    name: &str,
    timestamp: &str,
    nonce: &str,
    signature: &str,
    body: &[u8],
) -> Result<(), Response> {
    let valid_shape = timestamp.len() <= 12
        && timestamp.bytes().all(|byte| byte.is_ascii_digit())
        && (16..=128).contains(&nonce.len())
        && nonce
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
        && signature.len() == 64;
    if !valid_shape {
        return Err(error(
            StatusCode::UNAUTHORIZED,
            "signature_invalid",
            "The callback signature is malformed.",
        ));
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let sent = timestamp.parse::<u64>().unwrap_or(0);
    if now.abs_diff(sent) > MAX_SKEW {
        return Err(error(
            StatusCode::UNAUTHORIZED,
            "signature_expired",
            "The callback signature has expired.",
        ));
    }
    let payload = protocol::callback_payload(&format!("callback/{name}"), timestamp, nonce, body);
    if !settings
        .keys
        .iter()
        .any(|key| key.verify(&payload, &signature.to_ascii_lowercase()))
    {
        return Err(error(
            StatusCode::UNAUTHORIZED,
            "signature_invalid",
            "The callback signature is invalid.",
        ));
    }
    let key = format!("cognate-bridge:callback-nonce:{nonce}");
    match laravel::cache::add(&key, 1, Duration::from_secs(MAX_SKEW * 2 + 5)).await {
        Ok(true) => Ok(()),
        Ok(false) => Err(error(
            StatusCode::UNAUTHORIZED,
            "nonce_reused",
            "The callback nonce was already used.",
        )),
        Err(failure) => {
            tracing::error!("cognate: the callback nonce store failed: {failure}");
            Err(error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal_error",
                "The callback could not be checked.",
            ))
        }
    }
}

fn not_found() -> Response {
    error(
        StatusCode::NOT_FOUND,
        "not_found",
        "The app has no such route.",
    )
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        [(
            laravel::axum::http::header::CONTENT_TYPE,
            "application/json",
        )],
        json!({ "ok": false, "error": { "code": code, "message": message } }).to_string(),
    )
        .into_response()
}

fn parse_allow(entry: &str) -> Option<Allow> {
    match entry.trim() {
        "unix" => Some(Allow::Unix),
        "loopback" => None,
        cidr => {
            let (address, bits) = cidr.split_once('/').unwrap_or((cidr, ""));
            let address: IpAddr = address.parse().ok()?;
            let max = if address.is_ipv4() { 32 } else { 128 };
            let bits = if bits.is_empty() {
                max
            } else {
                bits.parse::<u8>().ok().filter(|bits| *bits <= max)?
            };
            Some(Allow::Network(address, bits))
        }
    }
}

fn allowed(allow: &[Allow], peer: Option<SocketAddr>) -> bool {
    let Some(peer) = peer else {
        return allow.contains(&Allow::Unix);
    };
    let ip = peer.ip().to_canonical();
    if ip.is_loopback() {
        return true;
    }
    allow.iter().any(|entry| match entry {
        Allow::Unix => false,
        Allow::Network(network, bits) => in_network(ip, *network, *bits),
    })
}

fn in_network(ip: IpAddr, network: IpAddr, bits: u8) -> bool {
    match (ip, network) {
        (IpAddr::V4(ip), IpAddr::V4(network)) => {
            let mask = u32::MAX.checked_shl(32 - u32::from(bits)).unwrap_or(0);
            u32::from(ip) & mask == u32::from(network) & mask
        }
        (IpAddr::V6(ip), IpAddr::V6(network)) => {
            let mask = u128::MAX.checked_shl(128 - u32::from(bits)).unwrap_or(0);
            u128::from(ip) & mask == u128::from(network) & mask
        }
        _ => false,
    }
}

/// Whether a request carries a header that claims to know the client (it came through a proxy).
#[cfg(test)]
fn has_claims(headers: &laravel::axum::http::HeaderMap) -> bool {
    CLIENT_CLAIMS
        .iter()
        .any(|claim| headers.contains_key(*claim))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for name in ["media.converted", "cognate.job", "invoice-paid", "a1_b.c"] {
            assert!(is_name(name), "{name}");
        }
        for name in [
            "",
            "Media",
            "media..x",
            ".x",
            "x.",
            "1x",
            "media/converted",
            "x y",
        ] {
            assert!(!is_name(name), "{name}");
        }
    }

    #[test]
    fn the_transport_is_loopback_unless_more_is_allowed() {
        let peer = |ip: &str| Some(SocketAddr::new(ip.parse().unwrap(), 4000));
        let loopback_only: Vec<Allow> =
            ["loopback"].iter().filter_map(|e| parse_allow(e)).collect();
        assert!(allowed(&loopback_only, peer("127.0.0.1")));
        assert!(allowed(&loopback_only, peer("::1")));
        assert!(allowed(&loopback_only, peer("::ffff:127.0.0.1")));
        assert!(!allowed(&loopback_only, peer("10.0.0.5")));
        assert!(!allowed(&loopback_only, None));

        let private: Vec<Allow> = ["unix", "10.0.0.0/8", "fd00::/8"]
            .iter()
            .filter_map(|e| parse_allow(e))
            .collect();
        assert!(allowed(&private, peer("10.1.2.3")));
        assert!(allowed(&private, peer("fd12::1")));
        assert!(!allowed(&private, peer("11.0.0.1")));
        assert!(allowed(&private, None));
        assert_eq!(parse_allow("10.0.0.0/33"), None);
        assert_eq!(parse_allow("not an address"), None);
    }

    #[test]
    fn proxies_are_spotted() {
        let mut headers = laravel::axum::http::HeaderMap::new();
        assert!(!has_claims(&headers));
        headers.insert("x-forwarded-for", "203.0.113.9".parse().unwrap());
        assert!(has_claims(&headers));
    }
}
