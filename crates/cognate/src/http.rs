//! [`HttpBridge`]: the bridge over HTTP/1.1, on a Unix socket or TCP.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::header::{ACCEPT, CONTENT_TYPE, HOST, HeaderMap, HeaderName, HeaderValue, USER_AGENT};
use hyper::{Method, Request, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::bridge::{
    BatchCall, BridgeFuture, CallOptions, Health, PhpBridge, PhpContext, PhpUserData, PreviousUrl,
    ReplayActAs, SessionAsk, SessionTouched, SessionVisitor, SessionWritten, Upload,
};
use crate::config::{BridgeConfig, Endpoint};
use crate::download::Download;
use crate::error::{BridgeError, PhpError};
use crate::forward::{self, ForwardRequest, ForwardResponse};
use crate::protocol::{
    self, HEADER_DOWNLOAD, HEADER_IDEMPOTENCY_KEY, HEADER_NONCE, HEADER_SCHEMA, HEADER_SIGNATURE,
    HEADER_TIMESTAMP, SigningKey,
};
use crate::queue::{DispatchOptions, Dispatched};
use crate::transport::{self, BoxError, BridgeBody, HttpClient};

/// The bridge to a PHP app over HTTP/1.1: a Unix socket (`unix:///path.sock`) or TCP
/// (`http://127.0.0.1:8000`, or a private network address the PHP side allows).
///
/// Every request is signed with a key derived from `APP_KEY`, and every success response must
/// carry PHP's signature for the request's nonce, or the call fails with
/// [`BridgeError::InvalidResponse`]. At most `max_concurrency` calls are in flight; the others
/// wait up to `queue_timeout`. Each call has `timeout` end to end. Idempotent calls, and calls
/// with an `Idempotency-Key`, are repeated up to `retries` times after a transient error.
///
/// Connections are kept open between calls (HTTP/1.1 keep-alive) and reused for up to
/// `pool_idle_timeout`; with `pool: false`, every call opens its own.
///
/// [`forward`](PhpBridge::forward) sends a whole browser request to the PHP app's own routes
/// (`http_forward`) and streams the answer back.
pub struct HttpBridge {
    /// Set for a bridge to a package host other than PHP (a Go or Rust app): calls carry the
    /// peer body (`tenant`, `acting_as` with attributes, `scope`).
    peer: Option<String>,
    pub(crate) config: BridgeConfig,
    pub(crate) endpoint: Endpoint,
    authority: String,
    pub(crate) key: SigningKey,
    pub(crate) client: HttpClient,
    permits: Arc<Semaphore>,
    pub(crate) forward_permits: Arc<Semaphore>,
    session_cookie: OnceLock<String>,
}

impl std::fmt::Debug for HttpBridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpBridge")
            .field("endpoint", &self.endpoint)
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

/// One request, signed again on each attempt. With uploads, the request is multipart: the signed
/// `body` is its `call` part, and each upload a file part after it.
struct Outgoing<'a> {
    method: Method,
    endpoint: &'a str,
    body: Bytes,
    headers: Vec<(HeaderName, String)>,
    uploads: Vec<Upload>,
}

/// A response's head and its unread body, with the nonce the request was signed with.
struct Answer {
    parts: hyper::http::response::Parts,
    body: hyper::body::Incoming,
    nonce: String,
}

#[derive(Deserialize)]
struct Envelope {
    ok: bool,
    #[serde(default)]
    result: Value,
    #[serde(default)]
    error: Option<PhpError>,
}

impl HttpBridge {
    /// A bridge with these settings, signing with a key derived from `app_key` (the `APP_KEY`
    /// both apps share).
    ///
    /// # Errors
    ///
    /// Fails when the URL is missing or invalid, or `app_key` is empty or invalid.
    pub fn new(mut config: BridgeConfig, app_key: &str) -> Result<Self, BridgeError> {
        config.forward_guard.load(app_key)?;
        if !config.forward.is_empty() || !config.forward_routes.is_empty() {
            config.forward_guard.warn_unlisted();
        }
        let prefix = crate::forward::livewire_prefix(app_key);
        config.forward_guard.uploads.extend([
            format!("POST {prefix}/upload-file"),
            "POST /livewire/upload-file".to_owned(),
        ]);
        Self::with_key(config, SigningKey::from_app_key(app_key)?, None)
    }

    /// A bridge to a package host other than PHP (`docs/bridge-peers.md`): a Laravel Go app's
    /// `bridge.Host` for `audience` [`AUDIENCE_GO`](crate::protocol::AUDIENCE_GO). Calls are
    /// signed with the audience's key, carry the caller's tenant and the acting user's attributes,
    /// and a signed `scope` (the deadline, and this app in the chain); a call that touches the
    /// host's database is refused inside an open transaction. Generated clients take it like any
    /// bridge.
    ///
    /// # Errors
    ///
    /// Fails when the URL is missing or invalid, `app_key` is empty or invalid, or the audience
    /// isn't a plain name.
    pub fn peer(config: BridgeConfig, app_key: &str, audience: &str) -> Result<Self, BridgeError> {
        Self::with_key(
            config,
            SigningKey::peer(app_key, audience)?,
            Some(PEER_NAME.to_owned()),
        )
    }

    fn with_key(
        config: BridgeConfig,
        key: SigningKey,
        peer: Option<String>,
    ) -> Result<Self, BridgeError> {
        let endpoint = config.endpoint()?;
        let permits = Arc::new(Semaphore::new(config.max_concurrency.max(1)));
        let forward_permits = Arc::new(Semaphore::new(config.forward_max_concurrency.max(1)));
        let client = transport::client(
            &endpoint,
            config.pool,
            config.pool_idle_timeout,
            config.max_concurrency + config.forward_max_concurrency,
        );

        Ok(Self {
            peer,
            authority: transport::authority(&endpoint),
            config,
            endpoint,
            key,
            client,
            permits,
            forward_permits,
            session_cookie: OnceLock::new(),
        })
    }

    /// The bridge's settings.
    #[must_use]
    pub const fn config(&self) -> &BridgeConfig {
        &self.config
    }

    /// Reads a package host's health and checks it speaks this protocol and serves the schema the
    /// clients were generated from: the boot check of a bridge to a Go or Rust host.
    ///
    /// # Errors
    ///
    /// Fails when the host can't be reached, speaks another protocol, or has another schema.
    pub async fn check_host(&self, expected_digest: &str) -> Result<Health, BridgeError> {
        let health = self.fetch_health().await?;
        if health.protocol != protocol::PROTOCOL {
            return Err(BridgeError::config(format!(
                "the host speaks `{}`, this client speaks `{}`",
                health.protocol,
                protocol::PROTOCOL
            )));
        }
        if health.schema_digest != expected_digest {
            return Err(BridgeError::SchemaMismatch {
                expected: expected_digest.to_owned(),
                actual: health.schema_digest,
            });
        }
        Ok(health)
    }

    /// The request of a call to a package host other than PHP: `{service, method, args,
    /// acting_as?, tenant?, scope}`. Such a host takes the caller's tenant, never PHP's other
    /// contexts, and no files yet.
    fn peer_request<'a>(
        &self,
        service: &str,
        method: &str,
        args: Value,
        options: &CallOptions,
        timeout: Duration,
    ) -> Result<Outgoing<'a>, BridgeError> {
        if !options.uploads.is_empty() {
            return Err(BridgeError::config(
                "files aren't carried to Go or Rust package hosts yet",
            ));
        }
        let mut body = json!({ "service": service, "method": method, "args": args });
        let mut context = options.context.clone();
        crate::bridge::add_current_contexts(&mut context);
        if let Some(name) = context.keys().find(|name| *name != "tenant") {
            return Err(BridgeError::config(format!(
                "a Go or Rust package host takes only the caller's tenant, not the PHP context `{name}`"
            )));
        }
        match context.get("tenant") {
            Some(id) => {
                let mut tenant = json!({ "id": id });
                if let Some(current) =
                    crate::bridge::current_context("tenant").filter(|current| &current.id == id)
                    && !current.data.is_empty()
                {
                    tenant["data"] = Value::Object(current.data);
                }
                body["tenant"] = tenant;
            }
            None if options.needs_tenant => {
                return Err(BridgeError::config(format!(
                    "`{service}.{method}` runs in the caller's tenant: call it inside one"
                )));
            }
            None => {}
        }
        if let Some(acting_as) = &options.acting_as {
            let mut user = json!(acting_as);
            if let Some(attributes) = &options.user_attributes {
                user["attributes"] = Value::Object(attributes.clone());
            }
            body["acting_as"] = user;
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        // The host's deadline comes a margin before this client gives up (a tenth of the
        // timeout, at most 250 ms), so the host stops first and its deadline_exceeded arrives.
        let margin = (timeout / 10).min(Duration::from_millis(250));
        let deadline = now.saturating_add(timeout - margin).as_millis();
        body["scope"] = json!({ "deadline": u64::try_from(deadline).unwrap_or(u64::MAX), "chain": [self.peer.as_deref().unwrap_or(PEER_NAME)] });
        let body = serde_json::to_vec(&body).map_err(|error| {
            BridgeError::config(format!("couldn't encode the arguments: {error}"))
        })?;
        let mut headers = Vec::new();
        if let Some(schema) = &options.schema {
            headers.push((HeaderName::from_static(HEADER_SCHEMA), schema.clone()));
        }
        if let Some(key) = &options.idempotency_key {
            headers.push((HeaderName::from_static(HEADER_IDEMPOTENCY_KEY), key.clone()));
        }

        Ok(Outgoing {
            method: Method::POST,
            endpoint: "call",
            body: Bytes::from(body),
            headers,
            uploads: Vec::new(),
        })
    }

    /// A call's request, to PHP or to a package host, after the refusals a client makes before
    /// sending: a call that touches the host's database inside an open transaction.
    async fn request_for<'a>(
        &self,
        service: &str,
        method: &str,
        args: Value,
        options: &CallOptions,
        timeout: Duration,
    ) -> Result<Outgoing<'a>, BridgeError> {
        if options.touches_database && in_transaction(service, method).await? {
            return Err(BridgeError::TransactionOpen(format!("{service}.{method}")));
        }
        if self.peer.is_some() {
            self.peer_request(service, method, args, options, timeout)
        } else {
            call_request("call", service, method, args, options, None)
        }
    }

    /// The PHP app's bridge schema (`GET /_cognate-bridge/schema`), for `cargo cognate bridge generate`.
    ///
    /// # Errors
    ///
    /// Fails like any call.
    pub async fn schema(&self) -> Result<Value, BridgeError> {
        self.exchange(&self.get("schema"), self.config.timeout, true)
            .await
    }

    fn get<'a>(&self, endpoint: &'a str) -> Outgoing<'a> {
        Outgoing {
            method: Method::GET,
            endpoint,
            body: Bytes::new(),
            headers: Vec::new(),
            uploads: Vec::new(),
        }
    }

    async fn acquire(&self) -> Result<OwnedSemaphorePermit, BridgeError> {
        let queue_timeout = self.config.queue_timeout;
        match tokio::time::timeout(queue_timeout, Arc::clone(&self.permits).acquire_owned()).await {
            Ok(Ok(permit)) => Ok(permit),
            Ok(Err(_)) => Err(BridgeError::config("the bridge is closed")),
            Err(_) => Err(BridgeError::Timeout {
                after: queue_timeout,
                queued: true,
            }),
        }
    }

    /// The PHP app's session cookie name: configured, or read once from `/health`.
    async fn session_cookie(&self) -> Result<String, BridgeError> {
        if let Some(name) = &self.config.session_cookie {
            return Ok(name.clone());
        }
        if let Some(name) = self.session_cookie.get() {
            return Ok(name.clone());
        }
        let health = self.fetch_health().await?;

        Ok(self
            .session_cookie
            .get_or_init(|| health.session_cookie)
            .clone())
    }

    /// `POST auth/user` on `guard` (PHP's first allowed guard when `None`): the user the browser's
    /// cookies log in, or `None` for a guest. No call without a session or remember-me cookie,
    /// except in a replay that acts as a user on this guard (`replay`, signed into the body).
    async fn user_with(
        &self,
        cookie_header: &str,
        guard: Option<&str>,
        replay: Option<&ReplayActAs>,
    ) -> Result<Option<PhpUserData>, BridgeError> {
        let session_cookie = self.session_cookie().await?;
        let cookies = forwarded_cookies(cookie_header, &session_cookie);
        if replay.is_none()
            && !cookies.contains_key(&session_cookie)
            && !cookies.keys().any(|name| is_recaller(name))
        {
            return Ok(None);
        }

        let mut body = json!({ "cookies": cookies });
        if let Some(guard) = guard {
            body["guard"] = Value::String(guard.to_owned());
        }
        if let Some(replay) = replay {
            body["replay"] = json!({ "act_as": replay.act_as, "token": replay.token });
        }
        let outgoing = Outgoing {
            method: Method::POST,
            endpoint: "auth/user",
            body: Bytes::from(body.to_string()),
            headers: Vec::new(),
            uploads: Vec::new(),
        };
        let result = self.exchange(&outgoing, self.config.timeout, true).await?;

        match result.get("user") {
            None | Some(Value::Null) => Ok(None),
            Some(user) => serde_json::from_value(user.clone())
                .map(Some)
                .map_err(|error| {
                    BridgeError::invalid(format!("the user answer isn't valid: {error}"))
                }),
        }
    }

    async fn fetch_health(&self) -> Result<Health, BridgeError> {
        let result = self
            .exchange(&self.get("health"), self.config.timeout, true)
            .await?;
        let health: Health = serde_json::from_value(result).map_err(|error| {
            BridgeError::invalid(format!("the health answer isn't valid: {error}"))
        })?;
        if !health.session_cookie.is_empty() {
            let _ = self.session_cookie.set(health.session_cookie.clone());
        }

        Ok(health)
    }

    /// Waits for a slot, then sends the request, repeating it after transient errors when
    /// `retryable`.
    async fn exchange(
        &self,
        outgoing: &Outgoing<'_>,
        timeout: Duration,
        retryable: bool,
    ) -> Result<Value, BridgeError> {
        self.exchange_replayed(outgoing, timeout, retryable)
            .await
            .map(|(value, _)| value)
    }

    /// [`exchange`](Self::exchange), also telling whether PHP replayed an Idempotency-Key's
    /// first outcome.
    async fn exchange_replayed(
        &self,
        outgoing: &Outgoing<'_>,
        timeout: Duration,
        retryable: bool,
    ) -> Result<(Value, bool), BridgeError> {
        let _permit = self.acquire().await?;

        let attempts = self.attempts(retryable);
        let mut attempt = 1;
        loop {
            let result = match tokio::time::timeout(timeout, self.once(outgoing)).await {
                Ok(result) => result,
                Err(_) => Err(BridgeError::Timeout {
                    after: timeout,
                    queued: false,
                }),
            };
            match result {
                Err(error) if attempt < attempts && error.is_transient() => {
                    tokio::time::sleep(backoff(attempt)).await;
                    attempt += 1;
                }
                result => return result,
            }
        }
    }

    const fn attempts(&self, retryable: bool) -> u32 {
        if retryable {
            self.config.retries.saturating_add(1)
        } else {
            1
        }
    }

    /// A call whose result is a file: retried like a call until the head of the answer arrives,
    /// then streamed, holding its concurrency slot until the body ends or is dropped.
    async fn exchange_download(
        &self,
        outgoing: &Outgoing<'_>,
        timeout: Duration,
        retryable: bool,
    ) -> Result<Download, BridgeError> {
        let mut permit = Some(self.acquire().await?);
        let attempts = self.attempts(retryable);
        let mut attempt = 1;
        loop {
            let result = match tokio::time::timeout(timeout, self.send(outgoing)).await {
                Ok(Ok(answer)) => self.read_download(answer, &mut permit).await,
                Ok(Err(error)) => Err(error),
                Err(_) => Err(BridgeError::Timeout {
                    after: timeout,
                    queued: false,
                }),
            };
            match result {
                Err(error) if attempt < attempts && error.is_transient() => {
                    tokio::time::sleep(backoff(attempt)).await;
                    attempt += 1;
                }
                result => return result,
            }
        }
    }

    async fn read_download(
        &self,
        answer: Answer,
        permit: &mut Option<OwnedSemaphorePermit>,
    ) -> Result<Download, BridgeError> {
        let Answer { parts, body, nonce } = answer;
        let meta = parts
            .headers
            .get(HEADER_DOWNLOAD)
            .and_then(|value| value.to_str().ok());
        if parts.status == StatusCode::OK
            && let Some(meta) = meta
        {
            let signature = parts
                .headers
                .get(HEADER_SIGNATURE)
                .and_then(|value| value.to_str().ok())
                .ok_or_else(|| BridgeError::invalid("the download isn't signed"))?;
            let body = body.map_err(BoxError::from).boxed_unsync();
            return Download::verified(
                meta,
                signature,
                &nonce,
                200,
                self.key.clone(),
                body,
                permit.take(),
            );
        }

        let bytes = self.read_body(body).await?;
        match self.read(parts.status, &parts.headers, &bytes, &nonce) {
            Ok(_) => Err(BridgeError::invalid(
                "PHP answered with JSON where a download was expected: is the method's result a Download?",
            )),
            Err(error) => Err(error),
        }
    }

    async fn read_body(&self, body: hyper::body::Incoming) -> Result<Bytes, BridgeError> {
        let max = self.config.max_response;
        let body = Limited::new(body, max).collect().await.map_err(|error| {
            if error.is::<http_body_util::LengthLimitError>() {
                BridgeError::invalid(format!(
                    "the response is larger than {max} bytes (COGNATE_BRIDGE_MAX_RESPONSE)"
                ))
            } else {
                BridgeError::Transport(transport::describe(&*error))
            }
        })?;
        Ok(body.to_bytes())
    }

    async fn once(&self, outgoing: &Outgoing<'_>) -> Result<(Value, bool), BridgeError> {
        let Answer { parts, body, nonce } = self.send(outgoing).await?;
        let replayed = parts
            .headers
            .get("idempotent-replayed")
            .is_some_and(|value| value.as_bytes() == b"true");
        let bytes = self.read_body(body).await?;

        self.read(parts.status, &parts.headers, &bytes, &nonce)
            .map(|value| (value, replayed))
    }

    /// Signs and sends a request, and returns the head of the answer.
    async fn send(&self, outgoing: &Outgoing<'_>) -> Result<Answer, BridgeError> {
        let timestamp = unix_time();
        let nonce = protocol::nonce()?;
        let signature = self.key.sign(&protocol::request_payload(
            outgoing.method.as_str(),
            outgoing.endpoint,
            &timestamp,
            &nonce,
            &outgoing.body,
        ));

        let mut request = Request::builder()
            .method(outgoing.method.clone())
            .uri(self.uri(&format!("/{}/{}", self.config.prefix, outgoing.endpoint)))
            .header(HOST, self.host())
            .header(ACCEPT, "application/json")
            .header(USER_AGENT, USER_AGENT_VALUE)
            .header(HEADER_TIMESTAMP, &timestamp)
            .header(HEADER_NONCE, &nonce)
            .header(HEADER_SIGNATURE, signature);
        let body = if outgoing.uploads.is_empty() {
            if !outgoing.body.is_empty() {
                request = request.header(CONTENT_TYPE, "application/json");
            }
            outgoing.body.clone()
        } else {
            let boundary = format!("cognate-{}", protocol::nonce()?);
            request = request.header(
                CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            );
            multipart(&boundary, &outgoing.body, &outgoing.uploads)
        };
        for (name, value) in &outgoing.headers {
            let value = HeaderValue::try_from(value.as_str()).map_err(|_| {
                BridgeError::config(format!("the `{name}` header value isn't valid"))
            })?;
            request = request.header(name, value);
        }
        let request = request
            .body(full(body))
            .map_err(|error| BridgeError::config(format!("couldn't build the request: {error}")))?;

        let response = self
            .client
            .request(request)
            .await
            .map_err(|error| BridgeError::Transport(transport::describe(&error)))?;
        let (parts, body) = response.into_parts();

        Ok(Answer { parts, body, nonce })
    }

    /// The absolute URI of a path on the PHP server: the pool's key, the base path, the path.
    pub(crate) fn uri(&self, path: &str) -> String {
        let base = match &self.endpoint {
            Endpoint::Unix(_) => "",
            Endpoint::Tcp { base, .. } => base.as_str(),
        };
        format!("{}{base}{path}", self.authority)
    }

    /// The `Host` header of requests to the PHP server.
    pub(crate) fn host(&self) -> String {
        match &self.endpoint {
            Endpoint::Unix(_) => self.config.host.clone(),
            Endpoint::Tcp { host, port, .. } => {
                let host = if host.contains(':') {
                    format!("[{host}]")
                } else {
                    host.clone()
                };
                if *port == 80 {
                    host
                } else {
                    format!("{host}:{port}")
                }
            }
        }
    }

    /// Checks the response's signature and unwraps `{"ok": true, "result": ...}`.
    fn read(
        &self,
        status: StatusCode,
        headers: &HeaderMap,
        body: &[u8],
        nonce: &str,
    ) -> Result<Value, BridgeError> {
        let signed = match headers.get(HEADER_SIGNATURE) {
            Some(signature) => {
                let valid = signature.to_str().is_ok_and(|signature| {
                    self.key.verify(
                        &protocol::response_payload(nonce, status.as_u16(), body),
                        signature,
                    )
                });
                if !valid {
                    return Err(BridgeError::invalid(format!(
                        "the {status} response's signature doesn't match: is this the PHP app, with the same APP_KEY?"
                    )));
                }
                true
            }
            None => false,
        };
        if status.is_success() && !signed {
            return Err(BridgeError::invalid(format!(
                "the {status} response isn't signed: is COGNATE_BRIDGE_URL the PHP app, with the bridge enabled?"
            )));
        }

        let Ok(envelope) = serde_json::from_slice::<Envelope>(body) else {
            if matches!(status.as_u16(), 502..=504) {
                return Err(BridgeError::Transport(format!(
                    "HTTP {status} from the PHP server"
                )));
            }
            return Err(BridgeError::invalid(format!(
                "HTTP {status} without a bridge body"
            )));
        };

        match envelope {
            Envelope {
                ok: true, result, ..
            } if status.is_success() => Ok(result),
            Envelope {
                ok: false,
                error: Some(mut error),
                ..
            } if !status.is_success() => {
                error.status = status.as_u16();
                Err(BridgeError::from_answer(error))
            }
            _ => Err(BridgeError::invalid(format!(
                "HTTP {status} with a mismatched bridge body"
            ))),
        }
    }
}

impl HttpBridge {
    async fn touch(
        &self,
        cookie_header: &str,
        previous: Option<PreviousUrl>,
        peek_flash: bool,
        client: Option<SessionVisitor>,
        ask: Option<SessionAsk<'_>>,
    ) -> Result<SessionTouched, BridgeError> {
        let session_cookie = self.session_cookie().await?;
        let cookies = forwarded_cookies(cookie_header, &session_cookie);
        // Each of these only when given: the body of a plain touch stays as it was.
        let mut body = json!({ "cookies": cookies, "previous": previous });
        if peek_flash {
            body["peek_flash"] = json!(true);
        }
        if let Some(visitor) = client {
            body["client"] = json!(visitor);
        }
        let mut asked = (false, false);
        if let Some(ask) = ask {
            if let Some(guard) = ask.guard {
                body["user"] = json!(guard);
            }
            asked = (ask.read_previous, ask.read_intended);
            for (name, set) in [
                ("end", ask.end),
                ("hold", ask.hold),
                ("read_previous", ask.read_previous),
                ("read_intended", ask.read_intended),
            ] {
                if set {
                    body[name] = json!(true);
                }
            }
            for (name, keys) in [
                ("hold_for", ask.hold_for),
                ("flash", ask.flash),
                ("writes", ask.writes),
                ("flashes", ask.flashes),
            ] {
                if !keys.is_empty() {
                    body[name] = json!(keys);
                }
            }
            if let Some(login) = ask.login {
                body["login"] = json!(match login {
                    crate::bridge::SessionLogin::Now => "now",
                    crate::bridge::SessionLogin::Later => "later",
                });
            }
            if let Some(url) = ask.intended {
                body["intended"] = json!(url);
            }
        }
        let outgoing = Outgoing {
            method: Method::POST,
            endpoint: "session/touch",
            body: Bytes::from(body.to_string()),
            headers: Vec::new(),
            uploads: Vec::new(),
        };
        // A touch saves the session: it isn't repeated on a timeout.
        let result = self.exchange(&outgoing, self.config.timeout, false).await?;
        let touched: SessionTouched = serde_json::from_value(result).map_err(|error| {
            BridgeError::invalid(format!("the session touch's answer isn't valid: {error}"))
        })?;
        touched.check(&session_cookie)?;
        if touched.config.is_some()
            && (asked.0 && touched.previous_url.is_none()
                || asked.1 && touched.intended_url.is_none())
        {
            return Err(BridgeError::invalid(
                "session/touch didn't answer for the session's pages: update brf-tech/cognate-laravel in the PHP app",
            ));
        }

        Ok(touched)
    }

    /// `POST session/write`: `body` with the browser's cookies.
    async fn write(
        &self,
        cookie_header: &str,
        mut body: Value,
        client: Option<SessionVisitor>,
    ) -> Result<SessionWritten, BridgeError> {
        let session_cookie = self.session_cookie().await?;
        body["cookies"] = json!(forwarded_cookies(cookie_header, &session_cookie));
        if let Some(visitor) = client {
            body["client"] = json!(visitor);
        }
        let outgoing = Outgoing {
            method: Method::POST,
            endpoint: "session/write",
            body: Bytes::from(body.to_string()),
            headers: Vec::new(),
            uploads: Vec::new(),
        };
        // A write is never repeated: a timeout may mean PHP saved it.
        let result = self.exchange(&outgoing, self.config.timeout, false).await?;
        let written: SessionWritten = serde_json::from_value(result).map_err(|error| {
            BridgeError::invalid(format!("the session write's answer isn't valid: {error}"))
        })?;
        if let Some(cookie) = &written.cookie {
            if cookie.name != session_cookie {
                return Err(BridgeError::invalid(
                    "the session write answered a cookie other than the PHP session cookie",
                ));
            }
            cookie.header_value()?;
        }

        Ok(written)
    }
}

impl PhpBridge for HttpBridge {
    fn call_with<'a>(
        &'a self,
        service: &'a str,
        method: &'a str,
        args: Value,
        options: CallOptions,
    ) -> BridgeFuture<'a, Value> {
        Box::pin(async move {
            let timeout = options.timeout.unwrap_or(self.config.timeout);
            let outgoing = self
                .request_for(service, method, args, &options, timeout)
                .await?;

            self.exchange(&outgoing, timeout, options.retryable()).await
        })
    }

    fn download_with<'a>(
        &'a self,
        service: &'a str,
        method: &'a str,
        args: Value,
        options: CallOptions,
    ) -> BridgeFuture<'a, Download> {
        Box::pin(async move {
            let timeout = options.timeout.unwrap_or(self.config.timeout);
            let outgoing = self
                .request_for(service, method, args, &options, timeout)
                .await?;

            self.exchange_download(&outgoing, timeout, options.idempotent)
                .await
        })
    }

    fn call_batch<'a>(
        &'a self,
        calls: Vec<BatchCall>,
        options: CallOptions,
    ) -> BridgeFuture<'a, Vec<Result<Value, BridgeError>>> {
        Box::pin(async move {
            if self.peer.is_some() {
                return Err(BridgeError::Unsupported("call_batch to a package host"));
            }
            let mut encoded = Vec::with_capacity(calls.len());
            for call in calls {
                let mut body =
                    json!({ "service": call.service, "method": call.method, "args": call.args });
                let mut context = options.context.clone();
                context.extend(call.context);
                crate::bridge::add_current_contexts(&mut context);
                if !context.is_empty() {
                    body["context"] = json!(context);
                }
                if let Some(acting_as) = call.acting_as.or_else(|| options.acting_as.clone()) {
                    body["acting_as"] = json!(acting_as);
                }
                encoded.push(body);
            }
            let body = serde_json::to_vec(&json!({ "calls": encoded })).map_err(|error| {
                BridgeError::config(format!("couldn't encode the batch: {error}"))
            })?;
            let mut headers = Vec::new();
            if let Some(schema) = &options.schema {
                headers.push((HeaderName::from_static(HEADER_SCHEMA), schema.clone()));
            }
            let outgoing = Outgoing {
                method: Method::POST,
                endpoint: "batch",
                body: Bytes::from(body),
                headers,
                uploads: Vec::new(),
            };
            let result = self
                .exchange(
                    &outgoing,
                    options.timeout.unwrap_or(self.config.timeout),
                    options.idempotent,
                )
                .await?;
            let Value::Array(outcomes) = result else {
                return Err(BridgeError::invalid("the batch answer isn't a list"));
            };

            Ok(outcomes.into_iter().map(batch_outcome).collect())
        })
    }

    fn dispatch<'a>(
        &'a self,
        service: &'a str,
        method: &'a str,
        args: Value,
        mut options: DispatchOptions,
    ) -> BridgeFuture<'a, Dispatched> {
        Box::pin(async move {
            if self.peer.is_some() {
                return Err(BridgeError::Unsupported("dispatch to a package host"));
            }
            if !options.call.uploads.is_empty() {
                return Err(BridgeError::config(
                    "a queued call can't carry files: the files are gone once the request ends",
                ));
            }
            let key = match options.call.idempotency_key.clone() {
                Some(key) => key,
                None => format!("cognate-{}", protocol::nonce()?),
            };
            options.call.idempotency_key = Some(key.clone());
            let job = options.job();
            let outgoing = call_request(
                "queue/dispatch",
                service,
                method,
                args,
                &options.call,
                Some(job),
            )?;
            // Always safe to repeat: PHP pushes one job per idempotency key.
            let (result, replayed) = self
                .exchange_replayed(
                    &outgoing,
                    options.call.timeout.unwrap_or(self.config.timeout),
                    true,
                )
                .await?;
            let mut dispatched: Dispatched = serde_json::from_value(result).map_err(|error| {
                BridgeError::invalid(format!("the dispatch answer isn't valid: {error}"))
            })?;
            dispatched.idempotency_key = key;
            dispatched.replayed = replayed;

            Ok(dispatched)
        })
    }

    fn user<'a>(&'a self, cookie_header: &'a str) -> BridgeFuture<'a, Option<PhpUserData>> {
        Box::pin(self.user_with(cookie_header, self.config.guard.as_deref(), None))
    }

    fn user_on_guard<'a>(
        &'a self,
        cookie_header: &'a str,
        guard: &'a str,
    ) -> BridgeFuture<'a, Option<PhpUserData>> {
        Box::pin(self.user_with(cookie_header, Some(guard), None))
    }

    fn user_on_guard_replayed<'a>(
        &'a self,
        cookie_header: &'a str,
        guard: &'a str,
        replay: &'a ReplayActAs,
    ) -> BridgeFuture<'a, Option<PhpUserData>> {
        Box::pin(self.user_with(cookie_header, Some(guard), Some(replay)))
    }

    fn session_write<'a>(
        &'a self,
        cookie_header: &'a str,
        ops: Value,
    ) -> BridgeFuture<'a, SessionWritten> {
        self.session_write_from(cookie_header, ops, None)
    }

    fn session_write_from<'a>(
        &'a self,
        cookie_header: &'a str,
        ops: Value,
        client: Option<SessionVisitor>,
    ) -> BridgeFuture<'a, SessionWritten> {
        Box::pin(self.write(cookie_header, json!({ "ops": ops }), client))
    }

    fn session_close<'a>(
        &'a self,
        cookie_header: &'a str,
        ops: Vec<Value>,
        previous: Option<PreviousUrl>,
        client: SessionVisitor,
        flash_seen: Option<Vec<String>>,
    ) -> BridgeFuture<'a, SessionWritten> {
        Box::pin(async move {
            let body = json!({ "ops": ops, "close": true, "previous": previous, "flash_seen": flash_seen });
            let written = self.write(cookie_header, body, Some(client)).await?;
            let named = |v: &Option<String>| {
                v.as_ref()
                    .is_some_and(|v| v.len() == 40 && v.bytes().all(|b| b.is_ascii_alphanumeric()))
            };
            if !named(&written.id) || !named(&written.token) {
                // An older package saved the session and dropped what it didn't know.
                return Err(BridgeError::invalid(
                    "the session write's answer has no session ID and token: update brf-tech/cognate-laravel in the PHP app",
                ));
            }
            Ok(written)
        })
    }

    fn session_touch<'a>(
        &'a self,
        cookie_header: &'a str,
        previous: Option<PreviousUrl>,
        peek_flash: bool,
    ) -> BridgeFuture<'a, SessionTouched> {
        self.session_touch_from(cookie_header, previous, peek_flash, None)
    }

    fn session_touch_from<'a>(
        &'a self,
        cookie_header: &'a str,
        previous: Option<PreviousUrl>,
        peek_flash: bool,
        client: Option<SessionVisitor>,
    ) -> BridgeFuture<'a, SessionTouched> {
        Box::pin(self.touch(cookie_header, previous, peek_flash, client, None))
    }

    fn session_touch_user<'a>(
        &'a self,
        cookie_header: &'a str,
        previous: Option<PreviousUrl>,
        peek_flash: bool,
        client: SessionVisitor,
        ask: SessionAsk<'a>,
    ) -> BridgeFuture<'a, SessionTouched> {
        Box::pin(self.touch(cookie_header, previous, peek_flash, Some(client), Some(ask)))
    }

    fn health(&self) -> BridgeFuture<'_, Health> {
        Box::pin(self.fetch_health())
    }

    fn resolve_context<'a>(
        &'a self,
        name: &'a str,
        by: &'a str,
        value: &'a str,
    ) -> BridgeFuture<'a, Option<PhpContext>> {
        Box::pin(async move {
            let body = json!({ "context": name, "by": by, "value": value });
            let outgoing = Outgoing {
                method: Method::POST,
                endpoint: "context/resolve",
                body: Bytes::from(body.to_string()),
                headers: Vec::new(),
                uploads: Vec::new(),
            };
            let result = self.exchange(&outgoing, self.config.timeout, true).await?;

            match result.get("context") {
                None | Some(Value::Null) => Ok(None),
                Some(context) => {
                    serde_json::from_value(context.clone())
                        .map(Some)
                        .map_err(|error| {
                            BridgeError::invalid(format!("the context answer isn't valid: {error}"))
                        })
                }
            }
        })
    }

    fn forward(&self, request: ForwardRequest) -> BridgeFuture<'_, ForwardResponse> {
        Box::pin(forward::send(self, request))
    }
}

const USER_AGENT_VALUE: &str = concat!("cognate/", env!("CARGO_PKG_VERSION"));

/// This app's name in a call's chain (`scope.chain`).
const PEER_NAME: &str = "rust";

/// Whether a database transaction is open around the running code: Laravel Rust runs an
/// `after_commit` callback right away only outside one (laravel-rust-core 0.1.4,
/// `src/db/callbacks.rs:417`), and inside one it waits for the commit.
#[cfg(feature = "database")]
#[allow(clippy::unnecessary_wraps)]
async fn in_transaction(_service: &str, _method: &str) -> Result<bool, BridgeError> {
    let ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = Arc::clone(&ran);
    let registered = laravel::db::after_commit(move || async move {
        seen.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    })
    .await;
    // A transaction that already rolled back refuses the callback: still inside one.
    Ok(registered.is_err() || !ran.load(std::sync::atomic::Ordering::SeqCst))
}

/// Without the `database` feature the client can't tell whether a transaction is open, so a call
/// that touches the host's database is refused rather than sent blind.
#[cfg(not(feature = "database"))]
#[allow(clippy::unused_async)]
async fn in_transaction(service: &str, method: &str) -> Result<bool, BridgeError> {
    Err(BridgeError::config(format!(
        "`{service}.{method}` touches the host's database: build cognate with its `database` feature, so the client can refuse it inside an open transaction"
    )))
}

/// The request of a call or a dispatch: `{service, method, args, context?, acting_as?, job?}`,
/// with the schema digest and the idempotency key as headers, and the uploads to send.
fn call_request<'a>(
    endpoint: &'a str,
    service: &str,
    method: &str,
    args: Value,
    options: &CallOptions,
    job: Option<Value>,
) -> Result<Outgoing<'a>, BridgeError> {
    let mut body = json!({ "service": service, "method": method, "args": args });
    let mut context = options.context.clone();
    crate::bridge::add_current_contexts(&mut context);
    if !context.is_empty() {
        body["context"] = json!(context);
    }
    if let Some(acting_as) = &options.acting_as {
        body["acting_as"] = json!(acting_as);
    }
    if let Some(job) = job {
        body["job"] = job;
    }
    let body = serde_json::to_vec(&body)
        .map_err(|error| BridgeError::config(format!("couldn't encode the arguments: {error}")))?;
    let mut headers = Vec::new();
    if let Some(schema) = &options.schema {
        headers.push((HeaderName::from_static(HEADER_SCHEMA), schema.clone()));
    }
    if let Some(key) = &options.idempotency_key {
        headers.push((HeaderName::from_static(HEADER_IDEMPOTENCY_KEY), key.clone()));
    }

    Ok(Outgoing {
        method: Method::POST,
        endpoint,
        body: Bytes::from(body),
        headers,
        uploads: options.uploads.clone(),
    })
}

/// One outcome of a batch: `{"status", "ok": true, "result"}` or `{"status", "ok": false, "error"}`.
fn batch_outcome(outcome: Value) -> Result<Value, BridgeError> {
    let status = outcome
        .get("status")
        .and_then(Value::as_u64)
        .and_then(|status| u16::try_from(status).ok())
        .unwrap_or(500);
    match outcome.get("ok") {
        Some(Value::Bool(true)) => Ok(outcome.get("result").cloned().unwrap_or(Value::Null)),
        _ => {
            let mut error: PhpError = outcome
                .get("error")
                .cloned()
                .and_then(|error| serde_json::from_value(error).ok())
                .ok_or_else(|| BridgeError::invalid("a batch outcome has no error"))?;
            error.status = status;
            Err(BridgeError::from_answer(error))
        }
    }
}

/// A multipart body: the signed JSON as the `call` part, then one file part per upload
/// (`upload0`, `upload1`, ..., the names [`CallOptions::attach`] gave them).
fn multipart(boundary: &str, call: &Bytes, uploads: &[Upload]) -> Bytes {
    let mut out = bytes::BytesMut::with_capacity(
        call.len()
            + uploads
                .iter()
                .map(|upload| upload.bytes.len() + 256)
                .sum::<usize>()
            + 256,
    );
    out.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"call\"\r\nContent-Type: application/json\r\n\r\n").as_bytes());
    out.extend_from_slice(call);
    for (index, upload) in uploads.iter().enumerate() {
        let file_name: String = upload
            .name
            .chars()
            .map(|c| {
                if c == '"' || c == '\\' || c.is_control() {
                    '_'
                } else {
                    c
                }
            })
            .collect();
        let content_type: String = upload
            .content_type
            .chars()
            .filter(|c| !c.is_control())
            .collect();
        out.extend_from_slice(format!("\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"upload{index}\"; filename=\"{file_name}\"\r\nContent-Type: {content_type}\r\n\r\n").as_bytes());
        out.extend_from_slice(&upload.bytes);
    }
    out.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    out.freeze()
}

pub(crate) fn unix_time() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
        .to_string()
}

fn full(bytes: Bytes) -> BridgeBody {
    Full::new(bytes)
        .map_err(|never| match never {})
        .boxed_unsync()
}

fn backoff(attempt: u32) -> Duration {
    Duration::from_millis(50u64.saturating_mul(1 << attempt.min(5)).min(1_000))
}

/// The cookies PHP needs to find its user: the session cookie, the cookies named like a session
/// ID (the `cookie` session driver keeps the session in one) and remember-me cookies
/// (`remember_<guard>_<sha1>`). The others, such as the Rust app's own session, stay on this side. Values are percent-decoded: Laravel Rust's
/// `EncryptCookies` re-encodes the values it decrypted.
#[must_use]
pub fn forwarded_cookies(cookie_header: &str, session_cookie: &str) -> BTreeMap<String, String> {
    let mut cookies = BTreeMap::new();
    for pair in cookie_header.split(';') {
        let Some((name, value)) = pair.split_once('=') else {
            continue;
        };
        let name = name.trim();
        if name != session_cookie && !is_session_id(name) && !is_recaller(name) {
            continue;
        }
        let value = value.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|value| value.strip_suffix('"'))
            .unwrap_or(value);
        let value = percent_encoding::percent_decode_str(value)
            .decode_utf8()
            .map_or_else(|_| value.to_owned(), |decoded| decoded.into_owned());
        cookies.entry(name.to_owned()).or_insert(value);
    }

    cookies
}

fn is_session_id(name: &str) -> bool {
    name.len() == 40 && name.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

/// A Laravel remember-me cookie: `remember_<guard>_<sha1 of the guard class>`.
fn is_recaller(name: &str) -> bool {
    name.strip_prefix("remember_")
        .and_then(|rest| rest.rsplit_once('_'))
        .is_some_and(|(guard, hash)| {
            !guard.is_empty()
                && hash.len() == 40
                && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_php_session_cookies_are_forwarded() {
        let id = "a".repeat(40);
        let header = format!(
            "rust_session=abc; php_session=eyJpdiI6%3D%3D; XSRF-TOKEN=x; {id}=%7B%22data%22%3A%22a%3Bb%22%7D; php_session=later"
        );
        let cookies = forwarded_cookies(&header, "php_session");

        assert_eq!(cookies.len(), 2);
        assert_eq!(cookies["php_session"], "eyJpdiI6==");
        assert_eq!(cookies[&id], r#"{"data":"a;b"}"#);

        let recaller = format!("remember_web_{}", "0a".repeat(20));
        let cookies = forwarded_cookies(
            &format!(
                "{recaller}=1%7Ctoken%7Chash; remember_me=1; remember__{}=x",
                "0a".repeat(20)
            ),
            "php_session",
        );
        assert_eq!(cookies.len(), 1);
        assert_eq!(cookies[&recaller], "1|token|hash");
    }

    #[test]
    fn multipart_bodies_carry_the_call_then_the_files() {
        let body = multipart(
            "b",
            &Bytes::from_static(br#"{"service":"files"}"#),
            &[Upload::new("a \"b\".txt", "text/plain", &b"hi"[..])],
        );
        assert_eq!(
            &body[..],
            &b"--b\r\nContent-Disposition: form-data; name=\"call\"\r\nContent-Type: application/json\r\n\r\n{\"service\":\"files\"}\r\n--b\r\nContent-Disposition: form-data; name=\"upload0\"; filename=\"a _b_.txt\"\r\nContent-Type: text/plain\r\n\r\nhi\r\n--b--\r\n"[..]
        );
    }

    #[test]
    fn backoff_grows_and_stops_at_a_second() {
        assert_eq!(backoff(1), Duration::from_millis(100));
        assert_eq!(backoff(2), Duration::from_millis(200));
        assert_eq!(backoff(10), Duration::from_millis(1_000));
    }

    #[test]
    fn https_and_missing_urls_are_refused() {
        assert!(HttpBridge::new(BridgeConfig::default(), "base64:AAAA").is_err());
        assert!(HttpBridge::new(BridgeConfig::new("https://php"), "base64:AAAA").is_err());
        assert!(HttpBridge::new(BridgeConfig::new("http://127.0.0.1:1"), "").is_err());
        assert!(HttpBridge::new(BridgeConfig::new("http://127.0.0.1:1"), "base64:AAAA").is_ok());
    }
}
