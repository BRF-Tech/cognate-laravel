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
    BatchCall, BridgeFuture, CallOptions, Health, PhpBridge, PhpContext, PhpUserData, ReplayActAs,
    SessionWritten, Upload,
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
    pub fn new(config: BridgeConfig, app_key: &str) -> Result<Self, BridgeError> {
        let endpoint = config.endpoint()?;
        let key = SigningKey::from_app_key(app_key)?;
        let permits = Arc::new(Semaphore::new(config.max_concurrency.max(1)));
        let forward_permits = Arc::new(Semaphore::new(config.forward_max_concurrency.max(1)));
        let client = transport::client(
            &endpoint,
            config.pool,
            config.pool_idle_timeout,
            config.max_concurrency + config.forward_max_concurrency,
        );

        Ok(Self {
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

    /// The PHP app's bridge schema (`GET /_phrust/schema`), for `cargo phrust bridge generate`.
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
                    "the response is larger than {max} bytes (PHRUST_BRIDGE_MAX_RESPONSE)"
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
            let boundary = format!("phrust-{}", protocol::nonce()?);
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
                "the {status} response isn't signed: is PHRUST_BRIDGE_URL the PHP app, with the bridge enabled?"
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
                Err(BridgeError::Php(Box::new(error)))
            }
            _ => Err(BridgeError::invalid(format!(
                "HTTP {status} with a mismatched bridge body"
            ))),
        }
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
            let outgoing = call_request("call", service, method, args, &options, None)?;

            self.exchange(
                &outgoing,
                options.timeout.unwrap_or(self.config.timeout),
                options.retryable(),
            )
            .await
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
            let outgoing = call_request("call", service, method, args, &options, None)?;

            self.exchange_download(
                &outgoing,
                options.timeout.unwrap_or(self.config.timeout),
                options.idempotent,
            )
            .await
        })
    }

    fn call_batch<'a>(
        &'a self,
        calls: Vec<BatchCall>,
        options: CallOptions,
    ) -> BridgeFuture<'a, Vec<Result<Value, BridgeError>>> {
        Box::pin(async move {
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
            if !options.call.uploads.is_empty() {
                return Err(BridgeError::config(
                    "a queued call can't carry files: the files are gone once the request ends",
                ));
            }
            let key = match options.call.idempotency_key.clone() {
                Some(key) => key,
                None => format!("phrust-{}", protocol::nonce()?),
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
        Box::pin(async move {
            let session_cookie = self.session_cookie().await?;
            let cookies = forwarded_cookies(cookie_header, &session_cookie);
            let body = json!({ "cookies": cookies, "ops": ops });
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
        })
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

const USER_AGENT_VALUE: &str = concat!("phrust/", env!("CARGO_PKG_VERSION"));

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
            Err(BridgeError::Php(Box::new(error)))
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
