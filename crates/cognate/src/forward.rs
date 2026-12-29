//! `http_forward`: a browser request that belongs to a PHP package's route (Filament, Livewire,
//! Horizon's dashboard, ...) goes to the PHP app whole, through the PHP app's own kernel, and the
//! answer streams back.
//!
//! The request travels to `/{prefix}/forward{target}` on the PHP server, signed with the
//! `cognate-bridge/v1/forward` context. PHP checks the signature, the nonce and its own list of
//! forwarded prefixes, restores the original path, client address, scheme and host from the
//! signed envelope, and runs the request through its full middleware stack: sessions, auth and
//! CSRF stay PHP's. The response carries PHP's signature over its status; its body isn't signed,
//! because it is streamed as PHP writes it.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use bytes::Bytes;
use http::header::{self, HeaderMap, HeaderName, HeaderValue};
use http::{Request, Response};
use http_body::{Body, Frame, SizeHint};
use http_body_util::{BodyExt, Full};
use serde_json::json;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::error::BridgeError;
use crate::http::{HttpBridge, unix_time};
use crate::protocol::{self, HEADER_FORWARD, HEADER_NONCE, HEADER_SIGNATURE, HEADER_TIMESTAMP};
use crate::transport::{self, BoxError, BridgeBody};

/// A browser request to forward: method, URI (path and query as the browser sent them), headers
/// and a streamed body. Put a [`ForwardClient`] in its extensions, and a [`ForwardContexts`] when
/// it runs in a PHP context (such as a tenant).
pub type ForwardRequest = Request<BridgeBody>;

/// PHP's answer, with a streamed body.
pub type ForwardResponse = Response<BridgeBody>;

/// Who sent the request, as the Rust app sees it. PHP takes the client's address, scheme and
/// host from here (signed), never from headers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForwardClient {
    /// The client's address.
    pub ip: IpAddr,
    /// Whether the client used HTTPS.
    pub secure: bool,
    /// The host the client asked for, with a port when it isn't the scheme's default.
    pub host: String,
}

/// The PHP contexts a forwarded request runs in, by name: `{"tenant": "acme"}`. PHP enters them
/// before its kernel handles the request and leaves them after the response is sent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ForwardContexts(pub BTreeMap<String, String>);

/// The PHP route a request is forwarded to. In a [`ForwardRequest`]'s extensions it replaces the
/// prefix list. PHP's router must match the request to a route `cognate-bridge.forward.routes`
/// lists, before any of the route's code runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForwardRoute {
    /// This very route, by its ID: as `route:list` shows its methods and URI (`POST posts`), with
    /// `//domain/` before the URI of a domain route. [`BridgeConfig::forward_routes`] must list
    /// it.
    ///
    /// [`BridgeConfig::forward_routes`]: crate::BridgeConfig::forward_routes
    Named(String),
    /// The one PHP's router finds, for a request whose route the app can't tell. The value says
    /// why: `approx` (PHP may read the request in another way), or `unmatched` (the path is a
    /// forwarded route's and the method isn't: PHP answers `405`, or `OPTIONS`).
    Router(&'static str),
}

impl ForwardRoute {
    /// What the log calls it.
    fn described(&self) -> String {
        match self {
            Self::Named(id) => format!("the route `{id}`"),
            Self::Router(why) => format!("one of the forwarded routes ({why})"),
        }
    }
}

/// A differential-test replay (`cargo cognate diff`, docs/diff.md) that the Rust app checked and
/// passes on to the PHP app: the user the recorded test acted as, the clock it ran at, the
/// answers of the request's HTTP client calls, the config keys its test changed, and the replay
/// token. It travels in the signed envelope, never as a header; the PHP side's own replay shim
/// (`Cognate\Diff\ActAs`, only in a replay copy) checks it again. Set it only after the same
/// checks the PHP shim makes (replay mode on, loopback peer, no forwarding header, the token).
/// It exists only for replays: a production request never carries one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ForwardReplay {
    /// `X-Cognate-Replay-Act-As`: `<guard>:<id>`.
    pub act_as: Option<String>,
    /// `X-Cognate-Replay-Now`: an ISO 8601 time.
    pub now: Option<String>,
    /// `X-Cognate-Replay-Token`.
    pub token: String,
    /// `X-Cognate-Replay-Http-Fakes`, as the replay shim received it: base64 of the JSON list of answers
    /// the recording holds for the request's HTTP client calls.
    pub http_fakes: Option<String>,
    /// `X-Cognate-Replay-Config`, as the replay shim received it: the JSON object of config keys the
    /// recorded test changed (kept as text: the keys' order is the order PHP applies them in).
    pub config: Option<String>,
}

/// Turns any body into the bridge's body type.
pub fn body<B>(body: B) -> BridgeBody
where
    B: Body<Data = Bytes> + Send + 'static,
    B::Error: Into<BoxError>,
{
    body.map_err(Into::into).boxed_unsync()
}

/// Headers that belong to one connection, never forwarded (RFC 9110, 7.6.1).
const HOP_BY_HOP: &[&str] = &[
    "connection",
    "keep-alive",
    "proxy-connection",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

/// Headers that claim to know the client: PHP must learn the client only from the signed
/// envelope, so they never reach it (the PHP side refuses bridge requests that carry them).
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

/// Whether a header is dropped on the way to PHP: hop-by-hop headers, client claims, anything
/// that looks like the bridge's own headers, and the host (it travels in the envelope).
fn dropped_on_request(name: &HeaderName, connection: &[String]) -> bool {
    let name = name.as_str();
    HOP_BY_HOP.contains(&name)
        || CLIENT_CLAIMS.contains(&name)
        || name.starts_with("x-cognate-")
        || name == "host"
        || name == "content-length"
        || connection.iter().any(|listed| listed == name)
}

/// The header names a `Connection` header lists: hop-by-hop too.
fn connection_listed(headers: &HeaderMap) -> Vec<String> {
    headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(|name| name.trim().to_ascii_lowercase())
        .filter(|name| !name.is_empty())
        .collect()
}

/// Whether the request line has a whole address (`GET http://app.example.com/ HTTP/1.1`) that the
/// one Host header doesn't repeat, but for the scheme's own port. HTTP/2 has just the one host. Laravel Rust's own test requests
/// have a whole address, with the Host header of the same host.
pub(crate) fn names_another_host(parts: &http::request::Parts) -> bool {
    let Some(authority) = parts.uri.authority() else {
        return false;
    };
    let port: &[u8] = if parts.uri.scheme() == Some(&http::uri::Scheme::HTTPS) {
        b":443"
    } else {
        b":80"
    };
    let bare = |host: &[u8]| host.strip_suffix(port).unwrap_or(host).to_ascii_lowercase();
    let mut hosts = parts.headers.get_all(header::HOST).iter();
    let same = hosts
        .next()
        .is_some_and(|host| bare(host.as_bytes()) == bare(authority.as_str().as_bytes()))
        && hosts.next().is_none();
    parts.version < http::Version::HTTP_2 && !same
}

/// Whether the request line says `https://`, or a scheme that isn't HTTP's, where the request came
/// on plain HTTP: the client writes that line, and PHP must not take its word.
fn names_another_scheme(parts: &http::request::Parts, secure: bool) -> bool {
    parts.version < http::Version::HTTP_2
        && parts
            .uri
            .scheme_str()
            .is_some_and(|scheme| scheme != "http" && !(secure && scheme == "https"))
}

/// Sends a browser request to the PHP app and returns its streamed answer.
pub(crate) async fn send(
    bridge: &HttpBridge,
    request: ForwardRequest,
) -> Result<ForwardResponse, BridgeError> {
    let config = &bridge.config;
    let (parts, body) = request.into_parts();
    let path = parts.uri.path();
    let target = parts
        .uri
        .path_and_query()
        .map_or_else(|| path.to_owned(), |target| target.as_str().to_owned());
    let route = parts.extensions.get::<ForwardRoute>().cloned();
    let listed = match &route {
        None => true,
        Some(ForwardRoute::Named(id)) => config.forward_routes.contains(id),
        Some(ForwardRoute::Router(_)) => !config.forward_routes.is_empty(),
    };
    if let Some(route) = route.as_ref().filter(|_| !listed) {
        return Err(BridgeError::config(format!(
            "{} isn't one of the routes forwarded to PHP",
            route.described()
        )));
    }
    if !target.starts_with('/') || (route.is_none() && !config.forwards(path)) {
        return Err(BridgeError::refused(
            404,
            format!("`{path}` isn't under a forwarded prefix (COGNATE_BRIDGE_FORWARD)"),
        ));
    }
    let report = |rule: &str| {
        let named = match &route {
            Some(ForwardRoute::Named(id)) => id.clone(),
            Some(ForwardRoute::Router(why)) => format!("{} {why}", parts.method),
            None => {
                let prefix = config.forward_prefix_for(path).unwrap_or("forward");
                format!("{} {prefix}", parts.method)
            }
        };
        eprintln!("PHP forward refused route={named} rule={rule}");
    };
    if let Err(error) = config.forward_guard.check_method(parts.method.as_str()) {
        report("method");
        return Err(error);
    }
    let client = parts
        .extensions
        .get::<ForwardClient>()
        .cloned()
        .ok_or_else(|| {
            BridgeError::config("a forwarded request needs a ForwardClient in its extensions")
        })?;
    if !config.forward_guard.disabled
        && (names_another_host(&parts) || names_another_scheme(&parts, client.secure))
    {
        report("target");
        return Err(BridgeError::refused(400, "target"));
    }
    if has_dot_segment(path) {
        report("path");
        return Err(BridgeError::refused(
            400,
            "the path has a `.` or `..` segment",
        ));
    }

    let mut contexts = parts
        .extensions
        .get::<ForwardContexts>()
        .cloned()
        .unwrap_or_default();
    crate::bridge::add_current_contexts(&mut contexts.0);
    let replay = parts.extensions.get::<ForwardReplay>().cloned();

    // Hold a permit from the first byte of a spool to the end of the response.
    let mut permit = Some(acquire(&bridge.forward_permits, config.queue_timeout).await?);
    let guard = &config.forward_guard;
    let connection = connection_listed(&parts.headers);
    if !guard.disabled
        && connection.iter().any(|n| {
            matches!(
                n.as_str(),
                "content-type" | "content-length" | "content-encoding"
            )
        })
    {
        report("connection_framing");
        return Err(BridgeError::refused(400, "connection_framing"));
    }
    let max = config.forward_max_body;
    let declared = parts
        .headers
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok());
    let chunked = parts.headers.contains_key(header::TRANSFER_ENCODING);
    let too_large = || {
        BridgeError::refused(
            413,
            format!(
                "the request body is larger than {max} bytes (COGNATE_BRIDGE_FORWARD_MAX_BODY)"
            ),
        )
    };
    let (body, length) = if guard.disabled {
        match declared {
            Some(length) if length > max as u64 => return Err(too_large()),
            Some(length) => (body, Some(length)),
            None if chunked => {
                let bytes = read_up_to(body, max).await?.ok_or_else(too_large)?;
                let length = bytes.len() as u64;
                (full(bytes), Some(length))
            }
            None => (full(Bytes::new()), None),
        }
    } else {
        let matched = match &route {
            Some(ForwardRoute::Named(id)) => Some(id.as_str()),
            _ => None,
        };
        let result = async {
            guard.check_headers(&parts.headers, &client.host)?;
            guard
                .check_body(&parts, &client, matched, (body, declared), max, &mut permit)
                .await
        }
        .await;
        if let Err(BridgeError::Refused { reason, .. }) = &result {
            report(reason);
        }
        result?
    };

    // Keys in sorted order, so the text is the same with or without serde_json's
    // `preserve_order`.
    let mut envelope = json!({
        "context": contexts.0,
        "for": client.ip.to_canonical().to_string(),
        "host": client.host,
        "length": length,
        "proto": if client.secure { "https" } else { "http" },
    });
    // Only a replay adds the key, so the envelope of every other request stays as it was.
    if let Some(replay) = replay {
        // In sorted order too; `config` and `http_fakes` only when set, so a replay without them
        // sends the envelope it always sent.
        let mut block = serde_json::Map::new();
        block.insert("act_as".to_owned(), json!(replay.act_as));
        if let Some(config) = replay.config {
            block.insert("config".to_owned(), json!(config));
        }
        if let Some(fakes) = replay.http_fakes {
            block.insert("http_fakes".to_owned(), json!(fakes));
        }
        block.insert("now".to_owned(), json!(replay.now));
        block.insert("token".to_owned(), json!(replay.token));
        envelope["replay"] = serde_json::Value::Object(block);
    }
    match &route {
        Some(ForwardRoute::Named(id)) => envelope["route"] = json!(id),
        Some(ForwardRoute::Router(why)) => envelope["fallback"] = json!(why),
        None => {}
    }
    let envelope = protocol::encode_envelope(&envelope);
    let timestamp = unix_time();
    let nonce = protocol::nonce()?;
    let signature = bridge.key.sign(&protocol::forward_payload(
        parts.method.as_str(),
        &target,
        &timestamp,
        &nonce,
        &envelope,
    ));

    let mut outgoing = Request::builder()
        .method(parts.method.clone())
        .uri(bridge.uri(&format!("/{}/forward{target}", config.prefix)))
        .body(body)
        .map_err(|error| BridgeError::config(format!("couldn't build the request: {error}")))?;
    let headers = outgoing.headers_mut();
    for (name, value) in &parts.headers {
        if !dropped_on_request(name, &connection) && guard.keep(name.as_str()) {
            headers.append(name.clone(), value.clone());
        }
    }
    if !guard.disabled {
        // Lists, which a web server in front of PHP may take in one field only.
        for name in [header::IF_MATCH, header::IF_NONE_MATCH] {
            let values: Vec<_> = headers
                .get_all(&name)
                .iter()
                .map(|v| v.as_bytes())
                .collect();
            if values.len() > 1
                && let Ok(joined) = HeaderValue::from_bytes(&values.join(&b", "[..]))
            {
                headers.insert(name, joined);
            }
        }
    }
    let header = |value: &str| {
        HeaderValue::try_from(value)
            .map_err(|_| BridgeError::config("a forward header value isn't valid"))
    };
    headers.insert(header::HOST, header(&bridge.host())?);
    if let Some(length) = length {
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    }
    headers.insert(HEADER_FORWARD, header(&envelope)?);
    headers.insert(HEADER_TIMESTAMP, header(&timestamp)?);
    headers.insert(HEADER_NONCE, header(&nonce)?);
    headers.insert(HEADER_SIGNATURE, header(&signature)?);

    let response = match tokio::time::timeout(config.timeout, bridge.client.request(outgoing)).await
    {
        Ok(Ok(response)) => response,
        Ok(Err(error)) => return Err(BridgeError::Transport(transport::describe(&error))),
        Err(_) => {
            return Err(BridgeError::Timeout {
                after: config.timeout,
                queued: false,
            });
        }
    };

    let (mut parts, body) = response.into_parts();
    let signed = parts
        .headers
        .get(HEADER_SIGNATURE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|signature| {
            bridge.key.verify(
                &protocol::forward_response_payload(&nonce, parts.status.as_u16()),
                signature,
            )
        });
    if !signed {
        return Err(BridgeError::invalid(format!(
            "the forwarded request's {} answer isn't signed by the PHP app: is the bridge enabled there, \
             with the same APP_KEY, and `{path}` under cognate-bridge.forward.prefixes?",
            parts.status
        )));
    }
    // PHP's refusal of the named route (docs/bridge.md, `http_forward`): nothing of it ran.
    if let Some(route) = &route
        && parts.status == http::StatusCode::CONFLICT
        && parts
            .headers
            .contains_key(protocol::HEADER_COGNATE_DIRECTIVE)
    {
        return Err(BridgeError::invalid(format!(
            "PHP didn't take `{target}` for {}: does cognate-bridge.forward.routes list it, \
             and does the PHP app still have the routes this app was generated from?",
            route.described()
        )));
    }

    let connection = connection_listed(&parts.headers);
    let headers = std::mem::take(&mut parts.headers);
    for (name, value) in headers.iter() {
        // The bridge's own and the replay's headers never reach the browser; the connector's
        // directives (x-cognate-directive, ...) stay, the connector reads them.
        let drop = HOP_BY_HOP.contains(&name.as_str())
            || matches!(name.as_str(), "x-powered-by" | "x-php-version")
            || (name == header::SERVER
                && value
                    .as_bytes()
                    .windows(3)
                    .any(|v| v.eq_ignore_ascii_case(b"php")))
            || name.as_str().starts_with("x-cognate-bridge-")
            || name.as_str().starts_with("x-cognate-replay-")
            || connection.iter().any(|listed| listed == name.as_str());
        if !drop {
            parts.headers.append(name.clone(), value.clone());
        }
    }

    Ok(Response::from_parts(
        parts,
        PermitBody {
            inner: body,
            _permit: permit,
        }
        .map_err(BoxError::from)
        .boxed_unsync(),
    ))
}

async fn acquire(
    permits: &Arc<Semaphore>,
    queue_timeout: std::time::Duration,
) -> Result<OwnedSemaphorePermit, BridgeError> {
    match tokio::time::timeout(queue_timeout, Arc::clone(permits).acquire_owned()).await {
        Ok(Ok(permit)) => Ok(permit),
        Ok(Err(_)) => Err(BridgeError::config("the bridge is closed")),
        Err(_) => Err(BridgeError::Timeout {
            after: queue_timeout,
            queued: true,
        }),
    }
}

/// Reads a body of unknown length, or `None` once it passes `max` bytes.
async fn read_up_to(mut body: BridgeBody, max: usize) -> Result<Option<Bytes>, BridgeError> {
    let mut bytes = bytes::BytesMut::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|error| {
            BridgeError::Transport(format!(
                "reading the request body: {}",
                transport::describe(error.as_ref())
            ))
        })?;
        if let Ok(data) = frame.into_data() {
            if bytes.len() + data.len() > max {
                return Ok(None);
            }
            bytes.extend_from_slice(&data);
        }
    }
    Ok(Some(bytes.freeze()))
}

/// Whether a path has a `.` or `..` segment, plain or percent-encoded.
fn has_dot_segment(path: &str) -> bool {
    path.split('/').any(|segment| {
        let decoded = segment.replace("%2e", ".").replace("%2E", ".");
        decoded == "." || decoded == ".."
    })
}

pub(crate) fn full(bytes: Bytes) -> BridgeBody {
    Full::new(bytes)
        .map_err(|never| match never {})
        .boxed_unsync()
}

/// The response body, holding its concurrency slot until the body ends or is dropped: PHP is
/// busy while it streams.
struct PermitBody<B> {
    inner: B,
    _permit: Option<OwnedSemaphorePermit>,
}

impl<B: Body + Unpin> Body for PermitBody<B> {
    type Data = B::Data;
    type Error = B::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Self::Data>, Self::Error>>> {
        Pin::new(&mut self.inner).poll_frame(cx)
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.inner.size_hint()
    }
}

/// The client of a Laravel Rust request: its address (behind trusted proxies, the one they
/// report), scheme and host.
///
/// The scheme is `https` only when a trusted proxy's `X-Forwarded-Proto` says so. Laravel Rust serves
/// plain HTTP, and its own `is_secure` also believes an `https://` in the request line or in HTTP/2's
/// `:scheme`, which any client can write.
#[cfg(feature = "laravel")]
#[must_use]
pub fn client_of(request: &laravel::http::Request) -> ForwardClient {
    let origin = request.origin();
    let host = match origin.split_once("://") {
        Some((_, host)) => host.to_owned(),
        None => origin,
    };
    // The kernel has removed the header of a proxy that isn't trusted.
    let secure = request
        .headers()
        .get("x-forwarded-proto")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').map(str::trim).next())
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https"));

    ForwardClient {
        ip: request.ip(),
        secure,
        host,
    }
}

/// A [`ForwardRequest`] from the raw request a Laravel Rust handler receives
/// (`laravel::axum::extract::Request`), with its [`ForwardClient`] and the URI the browser sent
/// (a nested router strips its prefix from the request's own).
///
/// Take the raw request, not `laravel::http::Request`: that extractor reads the body to load its
/// input (a multipart body is consumed into files and can't be sent on), and buffers it.
#[cfg(feature = "laravel")]
#[must_use]
pub fn from_laravel(request: laravel::axum::extract::Request) -> ForwardRequest {
    let (parts, streamed) = request.into_parts();
    // A body-less view of the request, to read the client the way Laravel Rust sees it (trusted
    // proxies included) without touching the body.
    let probe = laravel::http::Request::from_http(Request::from_parts(
        parts,
        laravel::axum::body::Body::empty(),
    ));
    let mut client = client_of(&probe);
    // Laravel Rust answers a request without a host, or with one it can't read, as `localhost`. PHP
    // must not: the check before it refuses an empty host.
    if !probe.headers().contains_key(header::HOST) && probe.uri().authority().is_none() {
        client.host.clear();
    }
    let original = probe.uri().clone();
    let (mut parts, _) = probe.into_http().into_parts();
    parts.uri = original;
    parts.extensions.insert(client);

    Request::from_parts(parts, body(streamed))
}

/// A Laravel Rust route handler that forwards the request to the PHP app: register it on the
/// routes the PHP side owns, outside the `web` group, so the browser's cookies reach PHP as
/// they are.
///
/// ```no_run
/// fn routes(route: &mut laravel::routing::Router) {
///     route.any("/admin", cognate::forward_to_php);
///     route.any("/admin/{*path}", cognate::forward_to_php);
/// }
/// ```
///
/// A route registered like that keeps the framework's own limits (2 MiB of a body, 30 seconds).
/// [`forward_routes`] takes them off.
///
/// The path must be under one of `COGNATE_BRIDGE_FORWARD`'s prefixes (else `404`), and under one
/// of `cognate-bridge.forward.prefixes` on the PHP side. A [`ForwardContexts`] in the request's
/// extensions (set by a middleware that resolved a tenant) makes PHP run it in that context.
/// When PHP can't be reached or its answer isn't signed, the route answers `502`.
#[cfg(feature = "laravel")]
pub async fn forward_to_php(
    bridge: laravel::container::Inject<dyn crate::PhpBridge>,
    request: laravel::axum::extract::Request,
) -> laravel::Result<laravel::axum::response::Response> {
    answer(bridge.forward(from_laravel(request)).await)
}

/// Forwards a raw request to the PHP route the app leaves it to ([`ForwardRoute`]), such as the one
/// [`FrontRoutes::choose`](crate::FrontRoutes::choose) found. Call it before anything reads the
/// body. The errors are [`forward_to_php`]'s.
///
/// # Errors
///
/// `400`, `405`, `413`, `415` or `501` when the request can't be forwarded, `502` when PHP can't be reached, doesn't
/// sign its answer or doesn't take the request for that route.
#[cfg(feature = "laravel")]
pub async fn forward_route_to_php(
    bridge: &dyn crate::PhpBridge,
    route: ForwardRoute,
    request: laravel::axum::extract::Request,
) -> laravel::Result<laravel::axum::response::Response> {
    let mut request = from_laravel(request);
    request.extensions_mut().insert(route);
    answer(bridge.forward(request).await)
}

#[cfg(feature = "laravel")]
fn answer(
    answer: Result<ForwardResponse, BridgeError>,
) -> laravel::Result<laravel::axum::response::Response> {
    match answer {
        Ok(response) => Ok(response.map(laravel::axum::body::Body::new)),
        Err(BridgeError::Refused { status, .. })
            if matches!(status, 400 | 405 | 413 | 415 | 501) =>
        {
            let mut response = Response::new(laravel::axum::body::Body::empty());
            *response.status_mut() = http::StatusCode::from_u16(status).expect("fixed status");
            Ok(response)
        }
        Err(BridgeError::Refused { status, .. }) => Err(laravel::abort(status)),
        Err(error) => Err(error.into()),
    }
}

/// A forwarded prefix Livewire computes from the app key: its endpoints live under
/// `/livewire-` and the first 8 hex digits of `sha256(APP_KEY . 'livewire-endpoint')`
/// (Livewire's `EndpointResolver::prefix()`), so `route:list` shows the prefix of whatever key the
/// app had when it ran. The generated app lists this token instead, and both sides of the bridge
/// expand it with the running app's key.
pub const LIVEWIRE_PREFIX: &str = "{livewire}";

#[cfg(test)]
mod livewire_prefix_tests {
    #[test]
    fn the_prefix_is_livewire_s_for_the_key() {
        // PHP: '/livewire-'.substr(hash('sha256', $key.'livewire-endpoint'), 0, 8)
        assert_eq!(
            super::livewire_prefix("base64:c3ludGhldGljLWtleS1mb3ItdGhlLXRlc3QtMDAwMDA="),
            "/livewire-b457d691"
        );
        assert_eq!(super::forward_prefix("/admin"), "/admin");
        assert_eq!(
            super::keyed(
                "^/livewire-@livewire_key@/update$",
                "base64:c3ludGhldGljLWtleS1mb3ItdGhlLXRlc3QtMDAwMDA="
            ),
            "^/livewire-b457d691/update$"
        );
    }
}

/// Livewire's endpoint prefix for an app key (`EndpointResolver::prefix()`).
pub fn livewire_prefix(app_key: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(format!("{app_key}livewire-endpoint").as_bytes());
    format!("/livewire-{}", &hex::encode(digest)[..8])
}

/// Stands in a generated route's regex for the 8 hex digits Livewire computes from `APP_KEY`.
const LIVEWIRE_KEY: &str = "@livewire_key@";

/// A route's regex as the running app has it, for a path computed from `APP_KEY`.
pub(crate) fn keyed<'a>(regex: &'a str, app_key: &str) -> std::borrow::Cow<'a, str> {
    if regex.contains(LIVEWIRE_KEY) {
        let prefix = livewire_prefix(app_key);
        let key = prefix.trim_start_matches("/livewire-");
        regex.replace(LIVEWIRE_KEY, key).into()
    } else {
        regex.into()
    }
}

/// A forwarded prefix as the running app has it: [`LIVEWIRE_PREFIX`] becomes Livewire's prefix
/// for `APP_KEY` (read from the environment, as both apps read it); any other prefix is itself.
pub fn forward_prefix(prefix: &str) -> String {
    if prefix == LIVEWIRE_PREFIX {
        livewire_prefix(&std::env::var("APP_KEY").unwrap_or_default())
    } else {
        prefix.to_owned()
    }
}

/// Takes the framework's own limits off a route PHP answers: 2 MiB of a body, 16 MiB of a multipart
/// one, and 30 seconds. `COGNATE_BRIDGE_FORWARD_MAX_BODY` and `COGNATE_BRIDGE_TIMEOUT` apply instead,
/// as they do to the routes that leave before the router.
#[cfg(feature = "laravel")]
fn unlimited() -> impl laravel::http::IntoMiddleware {
    use laravel::http::middleware::{LimitBody, LimitUploads, Timeout};
    (LimitBody::none(), LimitUploads::none(), Timeout::none())
}

// A regular catch-all route would compete with the app's own root and
// wildcard routes. It would also take wrong-method requests before the
// router can answer 405 or OPTIONS. Keep this in the fallback table instead.
//
// Laravel Rust registers a fallback for GET and HEAD only. Its router
// returns a mutable route for both registrations. Build the seven-method
// route in an empty group with the same prefix, domain and middleware,
// then put it in the fallback slot. The temporary router is never mounted.
#[cfg(feature = "laravel")]
fn forward_fallback(route: &mut laravel::routing::Router) {
    let mut scoped = laravel::routing::Router::default();
    route.group(|group| scoped = std::mem::take(group));
    std::mem::swap(
        route.fallback(forward_to_php),
        scoped
            .any("{fallback}", forward_to_php)
            .middleware(unlimited()),
    );
}

/// Register the PHP prefixes for an application using the default `/api` prefix.
/// See [`forward_routes_with_api_prefix`] for registration order and exact paths.
#[cfg(feature = "laravel")]
pub fn forward_routes(route: &mut laravel::routing::Router, prefixes: &[String]) {
    forward_routes_with_api_prefix(route, prefixes, "/api");
}

/// Register [`forward_to_php`] outside the web and API middleware groups. Pass
/// the same prefix as `routing.api_prefix`. Register the entire list in one
/// `routing.routes` call **before** the application's own route files. The
/// framework installs its API fallback first. A later application fallback
/// for the same prefix replaces the bridge's fallback.
///
/// The root prefix `/` covers every unmatched path, including the API root.
/// It makes other prefixes redundant. Native routes still own their paths,
/// including responses for an unsupported method. Without `/`, each prefix
/// covers itself and its descendants. A trailing `$` selects the exact path
/// alone, so `/$` selects the home page.
///
/// ```no_run
/// use cognate::forward::forward_routes_with_api_prefix;
///
/// let _app = laravel::Application::configure().with_routing(|routing, _| {
///     let prefixes = vec!["/".to_owned()];
///     routing.api_prefix("/v2");
///     routing.routes(move |route| forward_routes_with_api_prefix(route, &prefixes, "/v2"));
///     routing.api(|route| {
///         route.get("/version", || async { "v2" });
///     });
/// });
/// ```
#[cfg(feature = "laravel")]
pub fn forward_routes_with_api_prefix(
    route: &mut laravel::routing::Router,
    prefixes: &[String],
    api_prefix: &str,
) {
    if prefixes.iter().any(|prefix| prefix == "/") {
        forward_fallback(route);
        if !api_prefix.trim_matches('/').is_empty() {
            route.prefix(api_prefix).group(forward_fallback);
        }
        return;
    }

    // An exact prefix and a subtree may share their first route.
    let mut registered = std::collections::BTreeSet::new();
    let mut add = |path: &str| {
        if registered.insert(path.to_owned()) {
            route.any(path, forward_to_php).middleware(unlimited());
        }
    };
    for prefix in prefixes {
        if let Some(exact) = prefix.strip_suffix('$') {
            add(exact);
        } else {
            add(prefix);
            add(&format!("{prefix}/{{*path}}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hop_by_hop_and_client_claims_stay_behind() {
        let listed = vec!["x-custom-hop".to_owned()];
        for name in [
            "connection",
            "transfer-encoding",
            "x-forwarded-for",
            "forwarded",
            "x-real-ip",
            "x-cognate-bridge-signature",
            "x-cognate-anything",
            "host",
            "x-custom-hop",
        ] {
            assert!(
                dropped_on_request(&HeaderName::from_static(name), &listed),
                "{name}"
            );
        }
        for name in [
            "cookie",
            "content-type",
            "accept",
            "x-csrf-token",
            "x-livewire",
        ] {
            assert!(
                !dropped_on_request(&HeaderName::from_static(name), &listed),
                "{name}"
            );
        }
    }

    #[test]
    fn dot_segments_are_found() {
        assert!(has_dot_segment("/admin/../_cognate-bridge/call"));
        assert!(has_dot_segment("/admin/%2e%2E/x"));
        assert!(has_dot_segment("/admin/./x"));
        assert!(!has_dot_segment("/admin/file.js"));
        assert!(!has_dot_segment("/admin/.well-known"));
    }
}
