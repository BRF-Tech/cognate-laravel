//! `HttpBridge::peer` against a stand-in Go package host (`bridge.Host`, docs/bridge-peers.md):
//! the host verifies each call under the `laravel-go` audience key, records its body and answers
//! signed. (The real Go host runs in the example's end-to-end test.)

use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use cognate::protocol::{self, AUDIENCE_GO, SigningKey};
use cognate::{
    BatchCall, BridgeConfig, BridgeError, CallOptions, DispatchOptions, HttpBridge, PhpBridge,
    PhpContext, PhpUserData, Upload, with_context,
};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use serde_json::{Map, Value, json};

/// A public test key.
const APP_KEY: &str = "base64:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

#[derive(Default)]
struct Host {
    bodies: Mutex<Vec<Value>>,
    headers: Mutex<Vec<hyper::HeaderMap>>,
}

impl Host {
    async fn handle(
        self: Arc<Self>,
        request: Request<Incoming>,
    ) -> Result<Response<Full<Bytes>>, Infallible> {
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
        let key = SigningKey::peer(APP_KEY, AUDIENCE_GO).unwrap();
        let payload = protocol::request_payload(
            parts.method.as_str(),
            &endpoint,
            &header(protocol::HEADER_TIMESTAMP),
            &nonce,
            &body,
        );
        if !key.verify(&payload, &header(protocol::HEADER_SIGNATURE)) {
            let body = r#"{"ok":false,"error":{"code":"signature_invalid","message":"no"}}"#;
            return Ok(Response::builder()
                .status(401)
                .body(Full::new(Bytes::from(body)))
                .unwrap());
        }
        let input: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        self.bodies.lock().unwrap().push(input.clone());
        self.headers.lock().unwrap().push(parts.headers.clone());

        let (status, answer) = match (endpoint.as_str(), input["method"].as_str()) {
            ("health", _) => (
                200,
                json!({ "ok": true, "result": { "protocol": "cognate.bridge/1", "host": "go", "audience": "laravel-go", "schema_digest": "sha256:go", "max_execution_time": 0, "session_cookie": "" } }),
            ),
            (_, Some("jammed")) => (
                500,
                json!({ "ok": false, "error": { "code": "application_error", "message": "The printer is jammed.", "exception": "App\\Exceptions\\PrinterJammed", "exception_chain": ["App\\Exceptions\\PrinterJammed"], "trace_id": "t-1", "details": null } }),
            ),
            (_, Some("long")) => (
                422,
                json!({ "ok": false, "error": { "code": "validation_failed", "message": "Too long.", "exception": "Illuminate\\Validation\\ValidationException", "exception_chain": ["Illuminate\\Validation\\ValidationException", "Exception", "Stringable", "Throwable"], "trace_id": null, "details": { "errors": { "text": ["Too long."] } } } }),
            ),
            _ => (200, json!({ "ok": true, "result": "ok" })),
        };
        let body = serde_json::to_vec(&answer).unwrap();
        Ok(Response::builder()
            .status(status)
            .header("content-type", "application/json")
            .header(
                protocol::HEADER_SIGNATURE,
                key.sign(&protocol::response_payload(&nonce, status, &body)),
            )
            .body(Full::new(Bytes::from(body)))
            .unwrap())
    }

    fn last(&self) -> Value {
        self.bodies.lock().unwrap().last().cloned().unwrap()
    }

    fn calls(&self) -> usize {
        self.bodies.lock().unwrap().len()
    }
}

async fn host() -> (Arc<Host>, String) {
    let host = Arc::new(Host::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let served = Arc::clone(&host);
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let host = Arc::clone(&served);
            tokio::spawn(async move {
                let service = service_fn(move |request| Arc::clone(&host).handle(request));
                let _ = http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
    });
    (host, url)
}

fn peer(url: &str) -> HttpBridge {
    HttpBridge::peer(BridgeConfig::new(url), APP_KEY, AUDIENCE_GO).unwrap()
}

fn now_ms() -> u64 {
    u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
}

#[tokio::test]
async fn calls_are_signed_for_the_go_audience_and_carry_their_scope() {
    let (host, url) = host().await;
    let bridge = peer(&url);
    let before = now_ms();

    let options = CallOptions::new()
        .schema("sha256:go")
        .timeout(Duration::from_secs(3));
    let result = bridge
        .call_with("textkit", "shout", json!({ "text": "hi" }), options)
        .await
        .unwrap();
    assert_eq!(result, "ok");

    let body = host.last();
    assert_eq!(body["service"], "textkit");
    assert_eq!(body["args"], json!({ "text": "hi" }));
    assert_eq!(body["scope"]["chain"], json!(["rust"]));
    let deadline = body["scope"]["deadline"].as_u64().unwrap();
    assert!(
        (before + 2_700..before + 3_000).contains(&deadline),
        "{deadline}"
    );
    assert!(
        body.get("tenant").is_none()
            && body.get("acting_as").is_none()
            && body.get("context").is_none()
    );
    assert_eq!(
        host.headers.lock().unwrap()[0][protocol::HEADER_SCHEMA],
        "sha256:go"
    );

    // The PHP bridge's key isn't the host's: the host refuses it.
    let php = HttpBridge::new(BridgeConfig::new(&url), APP_KEY).unwrap();
    let error = php.call("textkit", "shout", json!({})).await.unwrap_err();
    assert_eq!(error.status(), Some(401), "{error}");

    let health = bridge.check_host("sha256:go").await.unwrap();
    assert_eq!(health.schema_digest, "sha256:go");
    let error = bridge.check_host("sha256:other").await.unwrap_err();
    assert!(
        matches!(error, BridgeError::SchemaMismatch { .. }),
        "{error}"
    );
}

#[tokio::test]
async fn the_tenant_and_the_acting_user_travel_as_a_peer_takes_them() {
    let (host, url) = host().await;
    let bridge = peer(&url);
    let user = PhpUserData {
        model_type: "user".to_owned(),
        id: json!(7),
        attributes: Map::from_iter([("name".to_owned(), json!("Ada"))]),
        via: None,
    };
    let tenant = PhpContext {
        name: "tenant".to_owned(),
        id: "acme".to_owned(),
        data: Map::from_iter([("schema".to_owned(), json!("tenant_acme"))]),
    };

    with_context(tenant.clone(), async {
        bridge
            .call_with(
                "textkit",
                "greet",
                json!({}),
                CallOptions::new().acting_as(&user).needs_tenant(true),
            )
            .await
            .unwrap();
    })
    .await;
    let body = host.last();
    assert_eq!(
        body["acting_as"],
        json!({ "id": 7, "attributes": { "name": "Ada" } })
    );
    assert_eq!(
        body["tenant"],
        json!({ "id": "acme", "data": { "schema": "tenant_acme" } })
    );

    let sent = host.calls();
    let error = bridge
        .call_with(
            "textkit",
            "greet",
            json!({}),
            CallOptions::new().needs_tenant(true),
        )
        .await
        .unwrap_err();
    assert!(error.to_string().contains("caller's tenant"), "{error}");
    let other = PhpContext {
        name: "locale".to_owned(),
        id: "tr".to_owned(),
        data: Map::new(),
    };
    let error = bridge
        .call_with(
            "textkit",
            "shout",
            json!({}),
            CallOptions::new().context(&other),
        )
        .await
        .unwrap_err();
    assert!(error.to_string().contains("locale"), "{error}");
    let mut with_file = CallOptions::new();
    let _ = with_file.attach(Upload::new("a.txt", "text/plain", &b"a"[..]));
    let error = bridge
        .call_with("textkit", "shout", json!({}), with_file)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("files"), "{error}");
    assert!(matches!(
        bridge
            .call_batch(
                vec![BatchCall::new("textkit", "shout", json!({}))],
                CallOptions::new()
            )
            .await,
        Err(BridgeError::Unsupported(_))
    ));
    assert!(matches!(
        bridge
            .dispatch("textkit", "shout", json!({}), DispatchOptions::new())
            .await,
        Err(BridgeError::Unsupported(_))
    ));
    assert_eq!(host.calls(), sent, "every refusal happened before sending");
}

#[tokio::test]
async fn the_hosts_errors_keep_their_variant_and_chain() {
    let (_, url) = host().await;
    let bridge = peer(&url);

    let error = bridge
        .call("textkit", "jammed", json!({}))
        .await
        .unwrap_err();
    let BridgeError::Application(answer) = &error else {
        panic!("{error}")
    };
    assert_eq!(answer.exception_chain, ["App\\Exceptions\\PrinterJammed"]);
    assert_eq!(
        (answer.status, answer.trace_id.as_deref()),
        (500, Some("t-1"))
    );

    let error = bridge.call("textkit", "long", json!({})).await.unwrap_err();
    let BridgeError::Php(answer) = &error else {
        panic!("{error}")
    };
    assert_eq!(answer.code, "validation_failed");
    assert_eq!(answer.exception_chain.len(), 4);
}

/// Without the `database` feature the client can't tell whether a transaction is open, so a
/// call that touches the host's database is refused rather than sent blind.
#[cfg(not(feature = "database"))]
#[tokio::test]
async fn a_call_that_touches_the_database_needs_the_database_feature() {
    let (host, url) = host().await;
    let error = peer(&url)
        .call_with(
            "textkit",
            "record",
            json!({}),
            CallOptions::new().touches_database(true),
        )
        .await
        .unwrap_err();
    assert!(error.to_string().contains("`database` feature"), "{error}");
    assert_eq!(host.calls(), 0);
}

/// With the `database` feature, outside a transaction the call is sent (inside one it is refused:
/// the example's end-to-end test opens a real transaction).
#[cfg(feature = "database")]
#[tokio::test]
async fn a_call_that_touches_the_database_is_sent_outside_a_transaction() {
    let (host, url) = host().await;
    peer(&url)
        .call_with(
            "textkit",
            "record",
            json!({}),
            CallOptions::new().touches_database(true),
        )
        .await
        .unwrap();
    assert_eq!(host.calls(), 1);
}
