//! `HttpBridge` against a stand-in PHP server that speaks `cognate.bridge/1`: it verifies every
//! request's signature and nonce the way `VerifyBridgeRequest` does, and signs its answers.
//! (The real PHP side runs in the example's end-to-end test.)

use std::collections::HashSet;
use std::convert::Infallible;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use cognate::protocol::{self, SigningKey};
use cognate::{BridgeConfig, BridgeError, CallOptions, HttpBridge, PhpBridge};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};

/// A public test key, shared by the server and the clients below.
const APP_KEY: &str = "base64:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

#[derive(Default)]
struct Server {
    requests: AtomicUsize,
    connections: AtomicUsize,
    active: AtomicUsize,
    max_active: AtomicUsize,
    flaky_failures: AtomicUsize,
    nonces: Mutex<HashSet<String>>,
    last_body: Mutex<Value>,
}

type Reply = (StatusCode, Value, Signing);

#[derive(Clone, Copy, PartialEq)]
enum Signing {
    Signed,
    Unsigned,
    Forged,
}

impl Server {
    async fn handle(
        self: Arc<Self>,
        request: Request<Incoming>,
    ) -> Result<Response<Full<Bytes>>, Infallible> {
        self.requests.fetch_add(1, Ordering::SeqCst);
        let active = self.active.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_active.fetch_max(active, Ordering::SeqCst);

        let (parts, body) = request.into_parts();
        let body = body
            .collect()
            .await
            .map(|collected| collected.to_bytes())
            .unwrap_or_default();
        let header = |name: &str| {
            parts
                .headers
                .get(name)
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default()
                .to_owned()
        };
        let nonce = header(protocol::HEADER_NONCE);
        let endpoint = parts
            .uri
            .path()
            .trim_start_matches("/_cognate-bridge/")
            .to_owned();

        let key = SigningKey::from_app_key(APP_KEY).unwrap();
        let payload = protocol::request_payload(
            parts.method.as_str(),
            &endpoint,
            &header(protocol::HEADER_TIMESTAMP),
            &nonce,
            &body,
        );
        let (status, value, signing) = if !key.verify(&payload, &header(protocol::HEADER_SIGNATURE))
        {
            error(401, "signature_invalid", Signing::Unsigned)
        } else if !self.nonces.lock().unwrap().insert(nonce.clone()) {
            error(401, "nonce_reused", Signing::Unsigned)
        } else {
            let input: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            *self.last_body.lock().unwrap() = input.clone();
            self.answer(&endpoint, &input, &parts.headers).await
        };

        let body = serde_json::to_vec(&value).unwrap();
        let mut response = Response::builder()
            .status(status)
            .header("content-type", "application/json");
        match signing {
            Signing::Signed => {
                response = response.header(
                    protocol::HEADER_SIGNATURE,
                    key.sign(&protocol::response_payload(&nonce, status.as_u16(), &body)),
                );
            }
            Signing::Forged => {
                response = response.header(protocol::HEADER_SIGNATURE, "0".repeat(64))
            }
            Signing::Unsigned => {}
        }
        self.active.fetch_sub(1, Ordering::SeqCst);

        Ok(response.body(Full::new(Bytes::from(body))).unwrap())
    }

    async fn answer(&self, endpoint: &str, input: &Value, headers: &hyper::HeaderMap) -> Reply {
        match endpoint {
            "health" => ok(json!({
                "protocol": "cognate.bridge/1",
                "package": "0.0.1",
                "php": "8.4.0",
                "laravel": "13.0.0",
                "sapi": "cli-server",
                "schema_digest": "sha256:abc",
                "max_execution_time": 30,
                "session_cookie": "php_session",
            })),
            "schema" => ok(json!({ "protocol": "cognate.bridge/1", "digest": "sha256:abc" })),
            "session/touch" => ok(json!({"id":null,"token":null,"config":null})),
            "session/write" => ok(json!({"cookie":null})),
            "auth/user" => {
                let user = if input["cookies"]["php_session"] == "valid-session" {
                    json!({ "type": "user", "id": 7, "attributes": { "name": "Ada" } })
                } else {
                    Value::Null
                };
                ok(json!({ "user": user }))
            }
            "call" => self.call(input, headers).await,
            _ => error(404, "not_found", Signing::Unsigned),
        }
    }

    async fn call(&self, input: &Value, headers: &hyper::HeaderMap) -> Reply {
        let args = &input["args"];
        match (input["service"].as_str(), input["method"].as_str()) {
            (Some("test"), Some("ping")) => ok(args["message"].clone()),
            (Some("test"), Some("headers")) => ok(json!({
                "schema": headers.get(protocol::HEADER_SCHEMA).and_then(|v| v.to_str().ok()),
                "idempotency_key": headers.get(protocol::HEADER_IDEMPOTENCY_KEY).and_then(|v| v.to_str().ok()),
            })),
            (Some("test"), Some("fail")) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({ "ok": false, "error": {
                    "code": "application_error",
                    "message": "The method threw an exception.",
                    "exception": "RuntimeException",
                    "trace_id": "trace-1",
                }}),
                Signing::Signed,
            ),
            (Some("test"), Some("sleep")) => {
                tokio::time::sleep(Duration::from_millis(args["ms"].as_u64().unwrap_or(0))).await;
                ok(Value::Null)
            }
            (Some("test"), Some("flaky")) => {
                let remaining = self.flaky_failures.load(Ordering::SeqCst);
                if remaining > 0 {
                    self.flaky_failures.fetch_sub(1, Ordering::SeqCst);
                    error(503, "unavailable", Signing::Unsigned)
                } else {
                    ok(json!("recovered"))
                }
            }
            (Some("test"), Some("unsigned")) => (
                StatusCode::OK,
                json!({ "ok": true, "result": 1 }),
                Signing::Unsigned,
            ),
            (Some("test"), Some("forged")) => (
                StatusCode::OK,
                json!({ "ok": true, "result": 1 }),
                Signing::Forged,
            ),
            (Some("test"), Some("big")) => ok(json!("x".repeat(4096))),
            _ => error(404, "not_exposed", Signing::Signed),
        }
    }
}

fn ok(result: Value) -> Reply {
    (
        StatusCode::OK,
        json!({ "ok": true, "result": result }),
        Signing::Signed,
    )
}

fn error(status: u16, code: &str, signing: Signing) -> Reply {
    (
        StatusCode::from_u16(status).unwrap(),
        json!({ "ok": false, "error": { "code": code, "message": "refused" } }),
        signing,
    )
}

async fn tcp_server() -> (Arc<Server>, String) {
    let server = Arc::new(Server::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let shared = Arc::clone(&server);
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            shared.connections.fetch_add(1, Ordering::SeqCst);
            serve(Arc::clone(&shared), TokioIo::new(stream));
        }
    });

    (server, url)
}

fn serve<T>(server: Arc<Server>, io: T)
where
    T: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        let service = service_fn(move |request| Arc::clone(&server).handle(request));
        let _ = http1::Builder::new().serve_connection(io, service).await;
    });
}

fn bridge(url: &str, configure: impl FnOnce(&mut BridgeConfig)) -> HttpBridge {
    let mut config = BridgeConfig::new(url);
    config.retries = 2;
    configure(&mut config);
    HttpBridge::new(config, APP_KEY).unwrap()
}

#[tokio::test]
async fn pooled_connections_are_reused_and_can_be_turned_off() {
    let (server, url) = tcp_server().await;
    let pooled = bridge(&url, |_| {});
    for _ in 0..10 {
        pooled
            .call("test", "ping", json!({ "message": "again" }))
            .await
            .unwrap();
    }
    assert_eq!(server.connections.load(Ordering::SeqCst), 1);

    let (server, url) = tcp_server().await;
    let unpooled = bridge(&url, |config| config.pool = false);
    for _ in 0..10 {
        unpooled
            .call("test", "ping", json!({ "message": "again" }))
            .await
            .unwrap();
    }
    assert_eq!(server.connections.load(Ordering::SeqCst), 10);
}

#[tokio::test]
async fn calls_return_the_result_over_tcp() {
    let (server, url) = tcp_server().await;
    let bridge = bridge(&url, |_| {});

    let result = bridge
        .call("test", "ping", json!({ "message": "hello" }))
        .await
        .unwrap();

    assert_eq!(result, json!("hello"));
    assert_eq!(
        *server.last_body.lock().unwrap(),
        json!({ "service": "test", "method": "ping", "args": { "message": "hello" } })
    );
}

#[cfg(unix)]
#[tokio::test]
async fn calls_return_the_result_over_a_unix_socket() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("php.sock");
    let listener = tokio::net::UnixListener::bind(&path).unwrap();
    let server = Arc::new(Server::default());
    let shared = Arc::clone(&server);
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            serve(Arc::clone(&shared), TokioIo::new(stream));
        }
    });
    let bridge = bridge(&format!("unix://{}", path.display()), |_| {});

    assert_eq!(
        bridge
            .call("test", "ping", json!({ "message": "over uds" }))
            .await
            .unwrap(),
        json!("over uds")
    );
    assert_eq!(bridge.health().await.unwrap().schema_digest, "sha256:abc");
    assert_eq!(server.requests.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn php_errors_keep_their_code_status_and_trace() {
    let (_, url) = tcp_server().await;
    let bridge = bridge(&url, |_| {});

    let error = bridge.call("test", "fail", json!({})).await.unwrap_err();
    // The method threw: the host's uncaught error, a variant of its own (500 in a Laravel Rust
    // app, docs/bridge-peers.md decision 3).
    let BridgeError::Application(php) = &error else {
        panic!("{error}")
    };
    assert_eq!((php.status, php.code.as_str()), (500, "application_error"));
    assert_eq!(php.exception.as_deref(), Some("RuntimeException"));
    assert_eq!(php.trace_id.as_deref(), Some("trace-1"));

    let error = bridge.call("test", "nope", json!({})).await.unwrap_err();
    assert_eq!(
        (error.status(), error.code()),
        (Some(404), Some("not_exposed"))
    );
    assert!(matches!(error, BridgeError::Php(_)), "{error}");
}

#[tokio::test]
async fn unsigned_and_forged_success_responses_are_refused() {
    let (_, url) = tcp_server().await;
    let bridge = bridge(&url, |_| {});

    let unsigned = bridge
        .call("test", "unsigned", json!({}))
        .await
        .unwrap_err();
    assert!(
        matches!(unsigned, BridgeError::InvalidResponse(_)),
        "{unsigned}"
    );

    let forged = bridge.call("test", "forged", json!({})).await.unwrap_err();
    assert!(
        matches!(forged, BridgeError::InvalidResponse(_)),
        "{forged}"
    );
}

#[tokio::test]
async fn requests_under_another_key_are_refused_by_php() {
    let (_, url) = tcp_server().await;
    let bridge = HttpBridge::new(
        BridgeConfig::new(&url),
        "base64:HyAhIiMkJSYnKCkqKywtLi8wMTIzNDU2Nzg5Ojs8PT4=",
    )
    .unwrap();

    let error = bridge
        .call("test", "ping", json!({ "message": "x" }))
        .await
        .unwrap_err();

    assert_eq!(
        (error.status(), error.code()),
        (Some(401), Some("signature_invalid"))
    );
}

#[tokio::test]
async fn options_travel_as_headers() {
    let (_, url) = tcp_server().await;
    let bridge = bridge(&url, |_| {});

    let result = bridge
        .call_with(
            "test",
            "headers",
            json!({}),
            CallOptions::new()
                .schema("sha256:abc")
                .idempotency_key("order-7"),
        )
        .await
        .unwrap();

    assert_eq!(
        result,
        json!({ "schema": "sha256:abc", "idempotency_key": "order-7" })
    );
}

#[tokio::test]
async fn slow_calls_time_out() {
    let (_, url) = tcp_server().await;
    let bridge = bridge(&url, |config| config.timeout = Duration::from_millis(200));

    let error = bridge
        .call("test", "sleep", json!({ "ms": 2_000 }))
        .await
        .unwrap_err();
    assert!(
        matches!(error, BridgeError::Timeout { queued: false, .. }),
        "{error}"
    );

    let quick = bridge
        .call_with(
            "test",
            "sleep",
            json!({ "ms": 400 }),
            CallOptions::new().timeout(Duration::from_secs(2)),
        )
        .await;
    assert!(quick.is_ok(), "a per-call timeout overrides the client's");
}

#[tokio::test]
async fn only_repeatable_calls_are_retried() {
    let (server, url) = tcp_server().await;
    let bridge = bridge(&url, |_| {});

    server.flaky_failures.store(2, Ordering::SeqCst);
    let error = bridge.call("test", "flaky", json!({})).await.unwrap_err();
    assert_eq!(
        error.status(),
        Some(503),
        "a call that isn't idempotent goes once"
    );
    assert_eq!(server.requests.load(Ordering::SeqCst), 1);

    server.flaky_failures.store(2, Ordering::SeqCst);
    server.requests.store(0, Ordering::SeqCst);
    let result = bridge
        .call_with(
            "test",
            "flaky",
            json!({}),
            CallOptions::new().idempotent(true),
        )
        .await
        .unwrap();
    assert_eq!(result, json!("recovered"));
    assert_eq!(
        server.requests.load(Ordering::SeqCst),
        3,
        "each attempt is signed with a new nonce"
    );

    server.flaky_failures.store(2, Ordering::SeqCst);
    server.requests.store(0, Ordering::SeqCst);
    bridge
        .call_with(
            "test",
            "flaky",
            json!({}),
            CallOptions::new().idempotency_key("k-1"),
        )
        .await
        .unwrap();
    assert_eq!(server.requests.load(Ordering::SeqCst), 3);

    server.flaky_failures.store(5, Ordering::SeqCst);
    server.requests.store(0, Ordering::SeqCst);
    let error = bridge
        .call_with(
            "test",
            "flaky",
            json!({}),
            CallOptions::new().idempotent(true),
        )
        .await
        .unwrap_err();
    assert_eq!(error.status(), Some(503));
    assert_eq!(
        server.requests.load(Ordering::SeqCst),
        3,
        "1 attempt + 2 retries"
    );
}

#[tokio::test]
async fn concurrency_is_limited() {
    let (server, url) = tcp_server().await;
    let bridge = Arc::new(bridge(&url, |config| {
        config.max_concurrency = 2;
        config.queue_timeout = Duration::from_secs(5);
    }));

    let calls: Vec<_> = (0..6)
        .map(|_| {
            let bridge = Arc::clone(&bridge);
            tokio::spawn(async move { bridge.call("test", "sleep", json!({ "ms": 100 })).await })
        })
        .collect();
    for call in calls {
        call.await.unwrap().unwrap();
    }
    assert_eq!(server.max_active.load(Ordering::SeqCst), 2);

    let single = Arc::new(self::bridge(&url, |config| {
        config.max_concurrency = 1;
        config.queue_timeout = Duration::from_millis(100);
    }));
    let busy = {
        let single = Arc::clone(&single);
        tokio::spawn(async move { single.call("test", "sleep", json!({ "ms": 500 })).await })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    let error = single
        .call("test", "ping", json!({ "message": "x" }))
        .await
        .unwrap_err();
    assert!(
        matches!(error, BridgeError::Timeout { queued: true, .. }),
        "{error}"
    );
    busy.await.unwrap().unwrap();
}

#[tokio::test]
async fn an_unreachable_php_app_is_a_transport_error() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let bridge = bridge(&url, |config| config.retries = 0);

    let error = bridge
        .call("test", "ping", json!({ "message": "x" }))
        .await
        .unwrap_err();

    assert!(matches!(error, BridgeError::Transport(_)), "{error}");
    assert!(error.is_transient());
}

#[tokio::test]
async fn responses_over_the_limit_are_refused() {
    let (_, url) = tcp_server().await;
    let bridge = bridge(&url, |config| config.max_response = 1024);

    let error = bridge.call("test", "big", json!({})).await.unwrap_err();

    assert!(
        error.to_string().contains("larger than 1024 bytes"),
        "{error}"
    );
}

#[cfg(feature = "laravel")]
#[tokio::test]
async fn both_session_calls_sign_the_visitor_seen_by_laravel() {
    let (server, url) = tcp_server().await;
    let bridge = bridge(&url, |_| {});
    let peer: std::net::SocketAddr = "192.0.2.12:1234".parse().unwrap();
    let request = laravel::http::Request::from_http(
        Request::builder()
            .extension(laravel::axum::extract::ConnectInfo(peer))
            .header("X-Forwarded-For", "198.51.100.7")
            .header("User-Agent", "Example browser")
            .body(laravel::axum::body::Body::empty())
            .unwrap(),
    );
    let visitor = cognate::SessionVisitor::from_request(&request);
    let expected = json!({"ip":"192.0.2.12","user_agent":"Example browser"});
    bridge
        .session_touch_from("", None, true, Some(visitor.clone()))
        .await
        .unwrap();
    assert_eq!(server.last_body.lock().unwrap()["client"], expected);
    bridge
        .session_write_from("", json!([{"op":"migrate","destroy":true}]), Some(visitor))
        .await
        .unwrap();
    assert_eq!(server.last_body.lock().unwrap()["client"], expected);
}

#[tokio::test]
async fn a_session_is_held_for_what_php_would_miss() {
    let (server, url) = tcp_server().await;
    let bridge = bridge(&url, |_| {});
    for (hold_for, body) in [
        (&["flash", "previous"][..], json!(["flash", "previous"])),
        (&[], Value::Null),
    ] {
        let ask = cognate::SessionAsk {
            hold: true,
            hold_for,
            ..Default::default()
        };
        let visitor = cognate::SessionVisitor {
            ip: "192.0.2.7".parse().unwrap(),
            user_agent: "Example browser".to_owned(),
        };
        let touched = bridge
            .session_touch_user("", None, false, visitor, ask)
            .await
            .unwrap();
        // An older bridge package says nothing of it, and holds the session.
        assert!(!touched.released);
        let sent = server.last_body.lock().unwrap().clone();
        assert_eq!(sent["hold"], json!(true));
        assert_eq!(sent["hold_for"], body);
    }
}

#[tokio::test]
async fn the_user_is_found_from_the_php_session_cookie_only() {
    let (server, url) = tcp_server().await;
    let bridge = bridge(&url, |_| {});

    let user = bridge
        .user("rust_session=abc; php_session=valid-session; theme=dark")
        .await
        .unwrap()
        .unwrap();
    assert_eq!((user.model_type.as_str(), user.id_i64()), ("user", Some(7)));
    assert_eq!(user.attribute::<String>("name").as_deref(), Some("Ada"));
    assert_eq!(
        *server.last_body.lock().unwrap(),
        json!({ "cookies": { "php_session": "valid-session" } })
    );
    assert_eq!(
        server.requests.load(Ordering::SeqCst),
        2,
        "health once for the cookie name, then auth/user"
    );

    assert_eq!(bridge.user("php_session=expired").await.unwrap(), None);
    server.requests.store(0, Ordering::SeqCst);
    assert_eq!(bridge.user("rust_session=abc").await.unwrap(), None);
    assert_eq!(
        server.requests.load(Ordering::SeqCst),
        0,
        "no PHP session cookie, no call"
    );
}

/// An app asks from its `main`, before it has a runtime.
#[cfg(feature = "laravel")]
#[tokio::test(flavor = "multi_thread")]
async fn the_name_of_phps_session_cookie_is_asked_before_the_app_starts() {
    let (_server, url) = tcp_server().await;
    let closed = "http://127.0.0.1:1".to_owned();
    for (url, more, name) in [
        (Some(&url), None, Some("php_session")),
        (
            Some(&url),
            Some(("COGNATE_BRIDGE_SESSION_COOKIE", "named")),
            Some("named"),
        ),
        (
            Some(&url),
            Some(("COGNATE_BRIDGE_BOOT_CHECK", "false")),
            None,
        ),
        (Some(&closed), None, None),
        (None, None, None),
    ] {
        let env: laravel::config::Env = [("APP_KEY", APP_KEY)]
            .into_iter()
            .chain(url.map(|url| ("COGNATE_BRIDGE_URL", url.as_str())))
            .chain(more)
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect();
        let asked = std::thread::spawn(move || cognate::php_session_cookie(&env));
        let asked = tokio::task::spawn_blocking(move || asked.join().unwrap())
            .await
            .unwrap();
        assert_eq!(asked.as_deref(), name, "{url:?} {more:?}");
    }
}
