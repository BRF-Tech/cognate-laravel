//! `http_forward` on the client side, against a stand-in PHP server that checks the forward
//! signature the way `ForwardedRequests` does and signs its answers. (The real PHP side runs in
//! the example's PHP tests and end-to-end test.)

use std::convert::Infallible;
use std::net::IpAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use base64::Engine as _;
use bytes::Bytes;
use cognate::protocol::{self, SigningKey};
use cognate::{
    BridgeBody, BridgeConfig, BridgeError, ForwardClient, ForwardRequest, ForwardRoute, HttpBridge,
    PhpBridge, PhpContext,
};
use http_body_util::{BodyExt, Full};
use hyper::body::{Frame, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};

const APP_KEY: &str = "base64:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const BIG: usize = 20 * 1024 * 1024;

#[derive(Default)]
struct Server {
    requests: AtomicUsize,
    /// The body of each request, with the names of its headers.
    bodies: std::sync::Mutex<Vec<(Vec<String>, Bytes)>>,
}

type Body = http_body_util::combinators::BoxBody<Bytes, Infallible>;

fn full(bytes: impl Into<Bytes>) -> Body {
    Full::new(bytes.into()).boxed()
}

impl Server {
    async fn handle(
        self: Arc<Self>,
        request: Request<Incoming>,
    ) -> Result<Response<Body>, Infallible> {
        self.requests.fetch_add(1, Ordering::SeqCst);
        let (parts, body) = request.into_parts();
        let header = |name: &str| {
            parts
                .headers
                .get(name)
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default()
                .to_owned()
        };
        let target = parts
            .uri
            .path_and_query()
            .map(|target| target.as_str())
            .unwrap_or_default()
            .trim_start_matches("/_cognate-bridge/forward")
            .to_owned();
        let nonce = header(protocol::HEADER_NONCE);
        let envelope = header(protocol::HEADER_FORWARD);
        let key = SigningKey::from_app_key(APP_KEY).unwrap();
        let payload = protocol::forward_payload(
            parts.method.as_str(),
            &target,
            &header(protocol::HEADER_TIMESTAMP),
            &nonce,
            &envelope,
        );
        if !key.verify(&payload, &header(protocol::HEADER_SIGNATURE)) {
            return Ok(Response::builder()
                .status(401)
                .body(full("unsigned"))
                .unwrap());
        }
        let decoded: Value = serde_json::from_slice(
            &base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(&envelope)
                .unwrap(),
        )
        .unwrap();
        let body = body.collect().await.unwrap().to_bytes();
        let names = parts.headers.keys().map(ToString::to_string).collect();
        self.bodies.lock().unwrap().push((names, body.clone()));

        let sign = |status: u16| key.sign(&protocol::forward_response_payload(&nonce, status));
        let response = match target.split('?').next().unwrap_or_default() {
            "/panel/echo" => {
                let names: Vec<&str> = parts.headers.keys().map(|name| name.as_str()).collect();
                Response::builder()
                    .status(StatusCode::CREATED)
                    .header("set-cookie", "a=1; Path=/")
                    .header("set-cookie", "b=2; Path=/; HttpOnly")
                    .header("connection", "x-hop")
                    .header("x-hop", "1")
                    .header("location", "https://app.example.com/panel/next")
                    .header("x-cognate-directive", "for-the-connector")
                    .header(protocol::HEADER_SIGNATURE, sign(201))
                    .body(full(
                        json!({
                            "method": parts.method.as_str(),
                            "target": target,
                            "envelope": decoded,
                            "headers": names,
                            "content_length": header("content-length"),
                            "body": String::from_utf8_lossy(&body),
                        })
                        .to_string(),
                    ))
                    .unwrap()
            }
            "/panel/big" => Response::builder()
                .header(protocol::HEADER_SIGNATURE, sign(200))
                .body(Big { left: BIG }.boxed())
                .unwrap(),
            // Outside the prefixes: only a forward by route comes this far.
            "/posts" => {
                let refused = decoded["route"] == "GET|HEAD posts";
                let status = if refused { 409 } else { 201 };
                let mut answer = Response::builder()
                    .status(status)
                    .header(protocol::HEADER_SIGNATURE, sign(status));
                if refused {
                    answer = answer.header(protocol::HEADER_COGNATE_DIRECTIVE, "refused");
                }
                answer.body(full(decoded.to_string())).unwrap()
            }
            "/panel/unsigned" => Response::builder().body(full("not the PHP app")).unwrap(),
            _ => Response::builder()
                .status(404)
                .header(protocol::HEADER_SIGNATURE, sign(404))
                .body(full("missing"))
                .unwrap(),
        };

        Ok(response)
    }
}

/// A body of `BIG` bytes, produced frame by frame as the client reads it.
struct Big {
    left: usize,
}

impl hyper::body::Body for Big {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        if self.left == 0 {
            return std::task::Poll::Ready(None);
        }
        let size = self.left.min(65_536);
        self.left -= size;
        std::task::Poll::Ready(Some(Ok(Frame::data(Bytes::from(vec![b'x'; size])))))
    }
}

async fn server() -> (Arc<Server>, String) {
    let server = Arc::new(Server::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let shared = Arc::clone(&server);
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let server = Arc::clone(&shared);
            tokio::spawn(async move {
                let service = service_fn(move |request| Arc::clone(&server).handle(request));
                let _ = http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
    });
    (server, url)
}

fn bridge(url: &str) -> HttpBridge {
    let mut config = BridgeConfig::new(url).forwarding(["/panel"]);
    config.forward_max_body = 1024;
    config.forward_guard.raw.push("POST /panel/echo".to_owned());
    HttpBridge::new(config, APP_KEY).unwrap()
}

fn request(method: &str, uri: &str) -> http::request::Builder {
    Request::builder().method(method).uri(uri)
}

fn send(builder: http::request::Builder, body: BridgeBody) -> ForwardRequest {
    let mut request = builder.body(body).unwrap();
    request.extensions_mut().insert(ForwardClient {
        ip: "203.0.113.9".parse::<IpAddr>().unwrap(),
        secure: true,
        host: "app.example.com".to_owned(),
    });
    request
}

fn body(bytes: &'static [u8]) -> BridgeBody {
    cognate::forward::body(Full::new(Bytes::from_static(bytes)))
}

async fn text(response: cognate::ForwardResponse) -> (u16, http::HeaderMap, Bytes) {
    let (parts, body) = response.into_parts();
    (
        parts.status.as_u16(),
        parts.headers,
        body.collect().await.unwrap().to_bytes(),
    )
}

#[tokio::test]
async fn forwarded_requests_carry_a_signed_envelope_and_come_back_whole() {
    let (_, url) = server().await;
    let bridge = bridge(&url);

    let request = send(
        request("POST", "/panel/echo?x=1&y=%20")
            .header("content-length", "5")
            .header("cookie", "php_session=abc; other=1")
            .header("x-forwarded-for", "198.51.100.7")
            .header("x-cognate-bridge-forward", "spoofed")
            .header("connection", "keep-alive, x-custom")
            .header("x-custom", "hop")
            .header("x-csrf-token", "token"),
        body(b"hello"),
    );
    let (status, headers, body) = text(bridge.forward(request).await.unwrap()).await;

    assert_eq!(status, 201);
    let cookies: Vec<_> = headers.get_all("set-cookie").iter().collect();
    assert_eq!(cookies.len(), 2, "every Set-Cookie comes back");
    assert_eq!(headers["location"], "https://app.example.com/panel/next");
    assert!(headers.get(protocol::HEADER_SIGNATURE).is_none());
    assert_eq!(headers["x-cognate-directive"], "for-the-connector");
    assert!(headers.get("x-hop").is_none() && headers.get("connection").is_none());

    let echoed: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(echoed["target"], "/panel/echo?x=1&y=%20");
    assert_eq!(echoed["body"], "hello");
    assert_eq!(echoed["content_length"], "5");
    assert_eq!(
        echoed["envelope"],
        json!({ "context": {}, "for": "203.0.113.9", "host": "app.example.com", "length": 5, "proto": "https" })
    );
    let sent: Vec<&str> = echoed["headers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap())
        .collect();
    assert!(
        sent.contains(&"cookie") && sent.contains(&"x-csrf-token"),
        "{sent:?}"
    );
    for dropped in ["x-forwarded-for", "x-custom"] {
        assert!(!sent.contains(&dropped), "{dropped} reached PHP: {sent:?}");
    }
}

#[tokio::test]
async fn requests_the_client_must_not_forward_never_leave_it() {
    let (server, url) = server().await;
    let bridge = bridge(&url);

    for (uri, status) in [
        ("/admin", 404),
        ("/panelists", 404),
        ("/panel/../_cognate-bridge/call", 400),
        ("/panel/%2e%2e/x", 400),
    ] {
        let error = bridge
            .forward(send(request("GET", uri), body(b"")))
            .await
            .unwrap_err();
        assert!(
            matches!(error, BridgeError::Refused { status: refused, .. } if refused == status),
            "{uri}: {error}"
        );
    }
    let too_large = send(
        request("POST", "/panel/echo").header("content-length", "2048"),
        body(b""),
    );
    assert!(matches!(
        bridge.forward(too_large).await.unwrap_err(),
        BridgeError::Refused { status: 413, .. }
    ));
    let no_client = Request::builder()
        .uri("/panel/echo")
        .body(body(b""))
        .unwrap();
    assert!(matches!(
        bridge.forward(no_client).await.unwrap_err(),
        BridgeError::Config(_)
    ));

    assert_eq!(server.requests.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_named_route_replaces_the_prefix_list() {
    let (server, url) = server().await;
    let config = BridgeConfig::new(&url).forwarding_routes(["POST posts", "GET|HEAD posts"]);
    let bridge = HttpBridge::new(config, APP_KEY).unwrap();
    let to = |method: &str, route: Option<ForwardRoute>| {
        let mut request = send(request(method, "/posts"), body(b""));
        if let Some(route) = route {
            request.extensions_mut().insert(route);
        }
        request
    };
    let named = |id: &str| Some(ForwardRoute::Named(id.to_owned()));

    let answer = bridge.forward(to("POST", named("POST posts"))).await;
    let (status, _, sent) = text(answer.unwrap()).await;
    assert_eq!(status, 201);
    assert_eq!(
        std::str::from_utf8(&sent).unwrap(),
        r#"{"context":{},"for":"203.0.113.9","host":"app.example.com","length":null,"proto":"https","route":"POST posts"}"#
    );

    // PHP's refusal of a route is no answer to the browser.
    let error = bridge
        .forward(to("GET", named("GET|HEAD posts")))
        .await
        .unwrap_err();
    assert!(matches!(error, BridgeError::InvalidResponse(_)), "{error}");
    assert_eq!(server.requests.load(Ordering::SeqCst), 2);

    // PHP's router finds the route, among the listed ones.
    let router = Some(ForwardRoute::Router("unmatched"));
    let answer = bridge.forward(to("PATCH", router.clone())).await;
    let (_, _, sent) = text(answer.unwrap()).await;
    let sent: serde_json::Value = serde_json::from_slice(&sent).unwrap();
    assert_eq!(sent["fallback"], "unmatched");
    assert_eq!(server.requests.load(Ordering::SeqCst), 3);
    let none = HttpBridge::new(BridgeConfig::new(&url), APP_KEY).unwrap();
    let error = none.forward(to("PATCH", router)).await.unwrap_err();
    assert!(matches!(error, BridgeError::Config(_)), "{error}");

    // A route that isn't listed, and the path without a route, never leave the app.
    let error = bridge
        .forward(to("DELETE", named("DELETE posts")))
        .await
        .unwrap_err();
    assert!(matches!(error, BridgeError::Config(_)), "{error}");
    let error = bridge.forward(to("POST", None)).await.unwrap_err();
    assert!(
        matches!(error, BridgeError::Refused { status: 404, .. }),
        "{error}"
    );
    assert_eq!(server.requests.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn chunked_bodies_get_a_length_and_a_limit() {
    let (_, url) = server().await;
    let bridge = bridge(&url);

    let chunked = send(
        request("POST", "/panel/echo").header("transfer-encoding", "chunked"),
        body(b"chunked body"),
    );
    let (_, _, echoed) = text(bridge.forward(chunked).await.unwrap()).await;
    let echoed: Value = serde_json::from_slice(&echoed).unwrap();
    assert_eq!(echoed["content_length"], "12");
    assert_eq!(echoed["envelope"]["length"], 12);

    let big = send(
        request("POST", "/panel/echo").header("transfer-encoding", "chunked"),
        cognate::forward::body(Full::new(Bytes::from(vec![b'x'; 4096]))),
    );
    assert!(matches!(
        bridge.forward(big).await.unwrap_err(),
        BridgeError::Refused { status: 413, .. }
    ));
}

#[tokio::test]
async fn large_answers_stream_past_the_call_limit() {
    let (_, url) = server().await;
    let bridge = bridge(&url);
    assert!(bridge.config().max_response < BIG);

    let response = bridge
        .forward(send(request("GET", "/panel/big"), body(b"")))
        .await
        .unwrap();
    let mut body = response.into_body();
    let mut total = 0;
    while let Some(frame) = body.frame().await {
        total += frame.unwrap().into_data().map_or(0, |data| data.len());
    }

    assert_eq!(total, BIG);
}

#[tokio::test]
async fn unsigned_answers_are_refused() {
    let (_, url) = server().await;

    let error = bridge(&url)
        .forward(send(request("GET", "/panel/unsigned"), body(b"")))
        .await
        .unwrap_err();

    assert!(matches!(error, BridgeError::InvalidResponse(_)), "{error}");
    let other = HttpBridge::new(
        BridgeConfig::new(&url).forwarding(["/panel"]),
        "base64:HyAhIiMkJSYnKCkqKywtLi8wMTIzNDU2Nzg5Ojs8PT4=",
    )
    .unwrap();
    let error = other
        .forward(send(request("GET", "/panel/echo"), body(b"")))
        .await
        .unwrap_err();
    assert!(matches!(error, BridgeError::InvalidResponse(_)), "{error}");
}

#[tokio::test]
async fn contexts_travel_in_the_signed_envelope() {
    let (_, url) = server().await;
    let bridge = bridge(&url);
    let tenant = PhpContext {
        name: "tenant".to_owned(),
        id: "acme".to_owned(),
        data: serde_json::Map::new(),
    };

    let dynamic: &dyn PhpBridge = &bridge;
    let response = dynamic
        .in_context(&tenant)
        .forward(send(request("GET", "/panel/echo"), body(b"")))
        .await
        .unwrap();
    let (_, _, echoed) = text(response).await;
    let echoed: Value = serde_json::from_slice(&echoed).unwrap();

    assert_eq!(echoed["envelope"]["context"], json!({ "tenant": "acme" }));
    assert_eq!(echoed["envelope"]["length"], Value::Null);
}

#[tokio::test]
async fn a_diff_replay_travels_in_the_signed_envelope_only_when_set() {
    let (_, url) = server().await;
    let bridge = bridge(&url);

    let mut replayed = send(request("GET", "/panel/echo"), body(b""));
    replayed.extensions_mut().insert(cognate::ForwardReplay {
        act_as: Some("web:7".to_owned()),
        now: Some("2026-12-03T10:00:00+00:00".to_owned()),
        token: "replay-token".to_owned(),
        ..Default::default()
    });
    let (_, _, echoed) = text(bridge.forward(replayed).await.unwrap()).await;
    let echoed: Value = serde_json::from_slice(&echoed).unwrap();
    // Without HTTP answers or config: the envelope a replay always had.
    assert_eq!(
        echoed["envelope"]["replay"],
        json!({ "act_as": "web:7", "now": "2026-12-03T10:00:00+00:00", "token": "replay-token" })
    );

    // The HTTP client's recorded answers and the test's config travel as the shim got them.
    let mut with_extras = send(request("GET", "/panel/echo"), body(b""));
    with_extras.extensions_mut().insert(cognate::ForwardReplay {
        act_as: None,
        now: None,
        token: "replay-token".to_owned(),
        http_fakes: Some("W10=".to_owned()),
        config: Some("{\"app.env\":\"demo\",\"app.debug\":false}".to_owned()),
    });
    let (_, _, echoed) = text(bridge.forward(with_extras).await.unwrap()).await;
    let echoed: Value = serde_json::from_slice(&echoed).unwrap();
    assert_eq!(
        echoed["envelope"]["replay"],
        json!({
            "act_as": null,
            "config": "{\"app.env\":\"demo\",\"app.debug\":false}",
            "http_fakes": "W10=",
            "now": null,
            "token": "replay-token"
        })
    );

    let plain = send(request("GET", "/panel/echo"), body(b""));
    let (_, _, echoed) = text(bridge.forward(plain).await.unwrap()).await;
    let echoed: Value = serde_json::from_slice(&echoed).unwrap();
    assert!(echoed["envelope"].get("replay").is_none());
}

/// The connector's headers never reach PHP on a forward (the bridge drops every `x-cognate-*`
/// header of the browser's request and sends only its own), and the request still verifies there.
#[tokio::test]
async fn the_connectors_headers_are_dropped_on_a_forward() {
    let (_, url) = server().await;
    let bridge = bridge(&url);
    let connector = [
        "x-cognate-route",
        "x-cognate-nonce",
        "x-cognate-replayable",
        "x-cognate-directive",
        "x-cognate-directive-signature",
        "x-cognate-served-by",
    ];
    let mut builder = request("POST", "/panel/echo");
    for name in connector {
        builder = builder.header(name, "x");
    }
    let (status, _, body) = text(bridge.forward(send(builder, body(b"hi"))).await.unwrap()).await;
    // 201: the stand-in verified the signature.
    assert_eq!(status, 201);
    let echoed: Value = serde_json::from_slice(&body).unwrap();
    let sent: Vec<&str> = echoed["headers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap())
        .collect();
    assert!(
        !sent.iter().any(|name| connector.contains(name)),
        "{sent:?}"
    );
}

#[tokio::test]
async fn prefix_permissions_use_ordered_connector_ids() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("policy.json");
    let (server, url) = server().await;
    let mut cfg = BridgeConfig::new(&url).forwarding(["/panel"]);
    cfg.forward_guard.policy = Some(path.to_str().unwrap().to_owned());
    assert!(HttpBridge::new(cfg.clone(), APP_KEY).is_err());
    std::fs::write(
        &path,
        r#"{
        "raw":["POST //{tenant}.example.com/panel/{x?}"],
        "routes":[
            {"id":"POST panel/reserved","methods":["POST"],"regex":"^/panel/reserved$"},
            {"id":"POST //{tenant}.example.com/panel/{x?}","methods":["POST"],
             "regex":"^/panel(?:/[^/]+)?$","host_regex":"^[^.]+[.]example[.]com$"}
        ]
    }"#,
    )
    .unwrap();
    let bridge = HttpBridge::new(cfg, APP_KEY).unwrap();
    for path in ["/panel", "/panel/echo"] {
        let request = send(request("POST", path), body(b"raw"));
        bridge.forward(request).await.unwrap();
    }
    let request = send(request("POST", "/panel/reserved"), body(b"raw"));
    assert!(matches!(
        bridge.forward(request).await,
        Err(BridgeError::Refused { status: 415, .. })
    ));
    assert_eq!(server.requests.load(Ordering::SeqCst), 2);
}

const FILE: &str = "--Box\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a\"\r\n\r\nx\r\n--Box--\r\n";

/// An app from before the check has no list. Its uploads and raw bodies keep passing; the other
/// checks hold.
#[tokio::test]
async fn without_a_list_files_and_raw_bodies_pass() {
    let (server, url) = server().await;
    let config = BridgeConfig::new(&url).forwarding(["/panel"]);
    let bridge = HttpBridge::new(config, APP_KEY).unwrap();

    for (media, data) in [(MULTIPART, FILE), ("text/plain", "a")] {
        let answer = bridge.forward(chunked("/panel/echo", media, data)).await;
        assert_eq!(answer.unwrap().status(), 201, "{media}");
    }
    let sent = server.bodies.lock().unwrap().clone();
    assert_eq!(sent.len(), 2);
    let unlisted = |names: &[String]| names.iter().any(|name| name == "x-unlisted");
    assert!(!sent.iter().any(|(names, _)| unlisted(names)));

    let large = format!("a={}", "a".repeat(2 << 20));
    for (media, data, status) in [("application/json", "{", 400), (FORM, large.as_str(), 413)] {
        let error = bridge.forward(chunked("/panel/echo", media, data)).await;
        assert!(
            matches!(error, Err(BridgeError::Refused { status: s, .. }) if s == status),
            "{media}"
        );
    }
}

fn refused(answer: Result<cognate::ForwardResponse, BridgeError>) -> bool {
    matches!(answer, Err(BridgeError::Refused { status: 415, .. }))
}

/// The list the app was built with decides, unless a file is named; a file that can't be read
/// stops the app.
#[tokio::test]
async fn the_embedded_list_decides_unless_a_file_is_named() {
    let (_, url) = server().await;
    let mut config = BridgeConfig::new(&url).forwarding(["/panel"]);
    let route = r#""routes":[{"id":"PUT panel/echo","methods":["PUT"],"regex":"^/panel/echo$"}]"#;
    config.forward_guard.embedded = Some(format!(r#"{{"uploads":["PUT panel/echo"],{route}}}"#));

    // The form is a POST that names PUT in `_method`.
    let bridge = HttpBridge::new(config.clone(), APP_KEY).unwrap();
    let answer = bridge
        .forward(chunked("/panel/echo", MULTIPART, FILE))
        .await;
    assert_eq!(answer.unwrap().status(), 201);
    assert!(refused(
        bridge
            .forward(chunked("/panel/other", MULTIPART, FILE))
            .await
    ));
    assert!(refused(
        bridge
            .forward(chunked("/panel/echo", "text/plain", "a"))
            .await
    ));

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("policy.json").display().to_string();
    config.forward_guard.policy = Some(path.clone());
    let error = HttpBridge::new(config.clone(), APP_KEY).unwrap_err();
    assert!(error.to_string().contains(&path), "{error}");
    std::fs::write(&path, "{}").unwrap();
    let bridge = HttpBridge::new(config, APP_KEY).unwrap();
    assert!(refused(
        bridge
            .forward(chunked("/panel/echo", MULTIPART, FILE))
            .await
    ));
}

#[tokio::test]
async fn php_request_guard_checks_the_shared_requests_before_sending() {
    #[derive(serde::Deserialize)]
    struct Case {
        id: String,
        method: String,
        #[serde(default)]
        target: String,
        #[serde(default)]
        only: Vec<String>,
        #[serde(rename = "type")]
        media: Option<String>,
        encoding: Option<String>,
        body: Option<String>,
        hex: Option<String>,
        expect: u16,
    }

    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/vectors/php-request-guard.json");
    let mut vectors: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let cases: Vec<Case> = serde_json::from_value(vectors["requests"].take()).unwrap();
    assert!(!cases.is_empty());
    let (server, url) = server().await;
    let mut config = BridgeConfig::new(&url).forwarding(["/panel"]);
    config.forward_guard.restrict_unlisted = true;
    let bridge = HttpBridge::new(config, APP_KEY).unwrap();
    for case in cases {
        // An HTTP library ends a target at `#` and refuses one that isn't UTF-8, before this code.
        if !case.only.is_empty() && !case.only.iter().any(|side| side == "rust") {
            continue;
        }
        let id = case.id;
        let data = match case.hex {
            Some(encoded) => hex::decode(encoded).unwrap(),
            None => case.body.unwrap_or_default().into_bytes(),
        };
        let mut builder = request(&case.method, &case.target).header("content-length", data.len());
        if let Some(media) = case.media {
            builder = builder.header("content-type", media);
        }
        if let Some(encoding) = case.encoding {
            builder = builder.header("content-encoding", encoding);
        }
        let stream = cognate::forward::body(Full::new(Bytes::copy_from_slice(&data)));
        let before = server.requests.load(Ordering::SeqCst);
        let answer = bridge.forward(send(builder, stream)).await;
        let count = server.requests.load(Ordering::SeqCst) - before;
        if case.expect == 0 {
            let (status, _, body) = text(answer.unwrap()).await;
            assert_eq!((count, status), (1, 201), "{id}");
            let echo: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(echo["body"].as_str().unwrap().as_bytes(), data, "{id}");
            assert_eq!(echo["target"], case.target, "{id}");
        } else {
            assert_eq!(count, 0, "{id} reached PHP");
            assert!(
                matches!(answer, Err(BridgeError::Refused { status, .. }) if status == case.expect),
                "{id} did not return the expected local refusal"
            );
        }
    }
}

/// The shared file's other sections: the route lists, hosts, transfer codings and the limit of a
/// part's headers.
#[tokio::test]
async fn php_request_guard_checks_the_shared_grants_hosts_and_codings() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/vectors/php-request-guard.json");
    let vectors: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let section = |name: &str| vectors[name].as_array().unwrap().clone();
    let (server, url) = server().await;
    let ask = async |bridge: &HttpBridge, request: ForwardRequest, case: &Value| {
        let before = server.requests.load(Ordering::SeqCst);
        let answer = bridge.forward(request).await;
        let sent = server.requests.load(Ordering::SeqCst) - before;
        if case["expect"] == 0 {
            assert!(answer.is_ok(), "{case}: {}", answer.unwrap_err());
            assert_eq!(sent, 1, "{case}");
        } else {
            let status = match answer {
                Err(BridgeError::Refused { status, .. }) => status,
                _ => 0,
            };
            assert_eq!(
                (case["expect"].as_u64().unwrap(), sent),
                (status.into(), 0),
                "{case}"
            );
        }
    };
    let content = |data: Vec<u8>| cognate::forward::body(Full::new(Bytes::from(data)));

    for case in section("policies") {
        let mut config = BridgeConfig::new(&url).forwarding(["/"]);
        let guard = &mut config.forward_guard;
        guard.restrict_unlisted = case["policy"] != "missing";
        match case["policy"].as_str().unwrap() {
            "missing" => {}
            "upload" => guard.uploads.extend([
                "POST app.example.com/panel/domain".to_owned(),
                "POST /panel/upload".to_owned(),
                "POST /livewire-12345678/upload-file".to_owned(),
            ]),
            "raw" => guard.raw.push("POST /panel/hook".to_owned()),
            "extra" => guard.headers.extend(
                [
                    "X-App-Region",
                    "X-Hook-Signature",
                    "X-Forwarded-For",
                    "X-Cognate-Example",
                ]
                .map(str::to_owned),
            ),
            "disabled" => guard.disabled = true,
            "depth-one" => guard.json_depth = 1,
            "one-byte" => guard.form_max_body = 1,
            other => panic!("unknown policy {other}"),
        }
        let bridge = HttpBridge::new(config, APP_KEY).unwrap();
        let data = match case["hex"].as_str() {
            Some(encoded) => hex::decode(encoded).unwrap(),
            None => {
                let (body, tail) = (case["body"].as_str().unwrap(), case["tail"].as_str());
                let tail = tail.unwrap_or_default();
                let size = case["size"].as_u64().unwrap_or_default();
                let size = usize::try_from(size).unwrap();
                let fill = "a".repeat(size.saturating_sub(body.len() + tail.len()));
                [body, &fill, tail].concat().into_bytes()
            }
        };
        let mut builder = request(
            case["method"].as_str().unwrap(),
            case["target"].as_str().unwrap(),
        );
        builder = if case["chunked"] == true {
            builder.header("transfer-encoding", "chunked")
        } else {
            builder.header("content-length", data.len())
        };
        if let Some(media) = case["type"].as_str() {
            builder = builder.header("content-type", media);
        }
        for field in case["fields"].as_array().into_iter().flatten() {
            builder = builder.header(field[0].as_str().unwrap(), field[1].as_str().unwrap());
        }
        server.bodies.lock().unwrap().clear();
        let mut request = send(builder, content(data.clone()));
        if let Some(host) = case["host"].as_str() {
            let client = request.extensions_mut().get_mut::<ForwardClient>().unwrap();
            client.host = host.to_owned();
        }
        ask(&bridge, request, &case).await;
        for (names, body) in server.bodies.lock().unwrap().iter() {
            assert!(body == &data, "{case}: another body");
            for (list, kept) in [("keep", true), ("drop", false)] {
                for name in case[list].as_array().into_iter().flatten() {
                    let name = name.as_str().unwrap().to_ascii_lowercase();
                    assert_eq!(names.contains(&name), kept, "{case}: {name}");
                }
            }
        }
    }

    let bridge = HttpBridge::new(BridgeConfig::new(&url).forwarding(["/panel"]), APP_KEY).unwrap();
    for case in section("hosts") {
        let host = case["host"].as_str().unwrap();
        for field in [host, "php_app"] {
            let builder = request("GET", "/panel/echo").header("host", field);
            let mut request = send(builder, content(Vec::new()));
            let client = request.extensions_mut().get_mut::<ForwardClient>().unwrap();
            client.host = host.to_owned();
            ask(&bridge, request, &case).await;
        }
    }
    for case in section("headers") {
        let mut builder = request("POST", "/panel/echo");
        for field in case["fields"].as_array().unwrap() {
            builder = builder.header(field[0].as_str().unwrap(), field[1].as_str().unwrap());
        }
        // The HTTP library has no name or value it can't send.
        if builder.headers_ref().is_none() {
            assert_eq!(case["expect"], 400, "{case}");
            continue;
        }
        server.bodies.lock().unwrap().clear();
        ask(&bridge, send(builder, content(Vec::new())), &case).await;
        for (names, _) in server.bodies.lock().unwrap().iter() {
            for (list, kept) in [("keep", true), ("drop", false)] {
                for name in case[list].as_array().unwrap() {
                    let name = name.as_str().unwrap().to_ascii_lowercase();
                    assert_eq!(names.contains(&name), kept, "{case}: {name}");
                }
            }
        }
    }
    for case in section("transfer") {
        let mut builder = request("POST", "/panel/echo").header("content-type", "application/json");
        for coding in case["coding"].as_array().unwrap() {
            builder = builder.header("transfer-encoding", coding.as_str().unwrap());
        }
        ask(&bridge, send(builder, content(b"{}".to_vec())), &case).await;
    }
    for case in section("limits") {
        if case["kind"] != "partHeader" {
            continue;
        }
        let size = usize::try_from(case["bytes"].as_u64().unwrap()).unwrap();
        let (head, tail) = ("Content-Disposition: form-data; name=\"", "\"\r\n");
        let name = "a".repeat(size - head.len() - tail.len());
        let data = format!("--Box\r\n{head}{name}{tail}\r\nx\r\n--Box--\r\n");
        ask(&bridge, chunked("/panel/echo", MULTIPART, &data), &case).await;
    }
}

#[tokio::test]
async fn a_whole_address_reaches_php_only_with_the_same_host_header() {
    let (server, url) = server().await;
    let bridge = bridge(&url);
    let whole = |target| request("GET", target);
    let own = "http://app.example.com/panel/echo";
    let secure = "https://app.example.com/panel/echo";
    for (target, same) in [
        (own, "app.example.com"),
        (own, "APP.example.com"),
        ("http://APP.example.com/panel/echo", "app.example.com"),
        (own, "app.example.com:80"),
        ("http://app.example.com:80/panel/echo", "app.example.com"),
        ("http://app.example.com:81/panel/echo", "app.example.com:81"),
        (secure, "app.example.com"),
        (secure, "app.example.com:443"),
        ("https://app.example.com:443/panel/echo", "app.example.com"),
    ] {
        let answer = bridge
            .forward(send(whole(target).header("host", same), body(b"")))
            .await;
        assert!(answer.is_ok(), "{target} {same}: {}", answer.unwrap_err());
    }
    let sent = server.requests.load(Ordering::SeqCst);
    for (target, hosts) in [
        (own, &[][..]),
        (own, &["other.example.com"]),
        (own, &["app.example.com:81"]),
        (own, &["app.example.com:443"]),
        (secure, &["app.example.com:80"]),
        ("http://app.example.com:81/panel/echo", &["app.example.com"]),
        (own, &["app.example.com", "app.example.com"]),
        (own, &["app.example.com", "other.example.com"]),
        ("http://other.example.com/panel/echo", &["app.example.com"]),
        ("http://me@app.example.com/panel/echo", &["app.example.com"]),
        (
            "http://me@app.example.com/panel/echo",
            &["me@app.example.com"],
        ),
    ] {
        let builder = hosts
            .iter()
            .fold(whole(target), |builder, host| builder.header("host", *host));
        let answer = bridge.forward(send(builder, body(b""))).await;
        assert!(
            matches!(answer, Err(BridgeError::Refused { status: 400, .. })),
            "{target} {hosts:?}"
        );
    }
    // The client's connection is plain, whatever the request line says.
    for (target, plain) in [
        (own, true),
        (secure, false),
        ("ftp://app.example.com/panel/echo", false),
    ] {
        let mut request = send(whole(target).header("host", "app.example.com"), body(b""));
        let client = request.extensions_mut().get_mut::<ForwardClient>().unwrap();
        client.secure = false;
        assert_eq!(bridge.forward(request).await.is_ok(), plain, "{target}");
    }
    assert_eq!(server.requests.load(Ordering::SeqCst), sent + 1);
}

/// Through a whole Laravel Rust app: only a trusted proxy makes a request secure for PHP.
#[cfg(feature = "laravel")]
#[tokio::test]
async fn only_a_trusted_proxy_makes_a_request_secure_for_php() {
    use laravel::testing::prelude::*;

    let (server, url) = server().await;
    let app = |proxies: &'static str| {
        let bridge = Arc::new(bridge(&url));
        laravel::Application::configure()
            .replace_env(laravel::config::Env::from_iter([
                ("APP_KEY", APP_KEY),
                ("APP_ENV", "testing"),
            ]))
            .with_services(move |app| {
                let bridge = Arc::clone(&bridge);
                app.singleton_as(move |_| {
                    let bridge = Arc::clone(&bridge);
                    async move { Ok(bridge as Arc<dyn PhpBridge>) }
                });
            })
            .with_routing(|routing, _| {
                routing.routes(|route| cognate::forward_routes(route, &["/panel".to_owned()]));
            })
            .with_middleware(move |middleware, _| {
                middleware.try_trust_proxies([proxies]).unwrap();
            })
            .create()
    };
    let (direct, proxied) = (app("192.0.2.1"), app("127.0.0.1"));
    let (plain, secure) = (
        "http://app.example.com/panel/echo",
        "https://app.example.com/panel/echo",
    );
    // The app, the request line, X-Forwarded-Proto, and the scheme PHP gets or a refusal.
    for (app, target, forwarded, proto) in [
        (&direct, plain, None, Some("http")),
        (&direct, plain, Some("https"), Some("http")),
        (&direct, secure, None, None),
        (&direct, secure, Some("https"), None),
        (&proxied, plain, None, Some("http")),
        (&proxied, plain, Some("https"), Some("https")),
        (&proxied, secure, Some("https"), Some("https")),
        (&proxied, secure, Some("http"), None),
        (&proxied, secure, None, None),
    ] {
        let before = server.requests.load(Ordering::SeqCst);
        let mut request = app.get(target);
        if let Some(forwarded) = forwarded {
            request = request.header("x-forwarded-proto", forwarded);
        }
        let response = request.await;
        let sent = server.requests.load(Ordering::SeqCst) - before;
        let case = format!("{target} {forwarded:?} {proto:?}: {}", response.text());
        match proto {
            Some(proto) => {
                assert_eq!((response.status().as_u16(), sent), (201, 1), "{case}");
                let echoed: Value = serde_json::from_str(&response.text()).unwrap();
                assert_eq!(echoed["envelope"]["proto"], proto, "{case}");
            }
            None => assert_eq!((response.status().as_u16(), sent), (400, 0), "{case}"),
        }
    }
}

#[tokio::test]
async fn a_method_that_a_route_names_reaches_php() {
    let (_server, url) = server().await;
    let mut config = BridgeConfig::new(&url).forwarding(["/panel"]);
    config.forward_guard.embedded = Some(
        r#"{"routes":[{"id":"REPORT panel/echo","methods":["REPORT"],"regex":"^/panel/echo$"}]}"#
            .to_owned(),
    );
    let bridge = HttpBridge::new(config, APP_KEY).unwrap();
    let ask = |method| bridge.forward(send(request(method, "/panel/echo"), body(b"")));
    assert!(ask("REPORT").await.is_ok());
    assert!(matches!(
        ask("PURGE").await,
        Err(BridgeError::Refused { status: 405, .. })
    ));
}

/// Laravel Rust reads a request without a host as one for `localhost`.
#[cfg(feature = "laravel")]
#[tokio::test]
async fn a_request_without_a_host_has_no_host_for_php() {
    use laravel::axum::body::Body as AxumBody;

    let host = |builder: http::request::Builder| {
        let request = builder.body(AxumBody::empty()).unwrap();
        let request = cognate::forward::from_laravel(request);
        let client = request.extensions().get::<ForwardClient>().cloned();
        client.unwrap().host
    };
    assert_eq!(host(request("GET", "/panel/echo")), "");
    let named = request("GET", "/panel/echo").header("host", "app.example.com");
    assert_eq!(host(named), "app.example.com");
}

#[tokio::test]
async fn a_raw_body_has_only_the_forward_limit() {
    let (server, url) = server().await;
    let mut config = BridgeConfig::new(&url).forwarding(["/panel"]);
    config.forward_guard.raw.push("POST /panel/echo".to_owned());
    let bridge = HttpBridge::new(config, APP_KEY).unwrap();
    let sent = format!("[\"{}\"]", "a".repeat(3 << 20));
    let json = "application/json";

    let answer = bridge.forward(chunked("/panel/echo", json, &sent)).await;
    assert_eq!(answer.unwrap().status(), 201);
    assert!(server.bodies.lock().unwrap()[0].1 == sent.as_bytes());
    // The same route with a slash at the end; the stand-in has no such page.
    let answer = bridge.forward(chunked("/panel/echo/", json, &sent)).await;
    assert_eq!(answer.unwrap().status(), 404);

    let error = bridge
        .forward(chunked("/panel/other", json, &sent))
        .await
        .unwrap_err();
    assert!(
        matches!(error, BridgeError::Refused { status: 413, .. }),
        "{error}"
    );
}

/// A form whose length isn't declared.
fn chunked(uri: &str, media: &str, data: &str) -> ForwardRequest {
    let builder = request("POST", uri)
        .header("transfer-encoding", "chunked")
        .header("content-type", media)
        .header("x-unlisted", "1");
    let data = Bytes::copy_from_slice(data.as_bytes());
    send(builder, cognate::forward::body(Full::new(data)))
}

const FORM: &str = "application/x-www-form-urlencoded";
const MULTIPART: &str = "multipart/form-data; boundary=Box";

fn upload(size: usize) -> String {
    format!(
        "--Box\r\nContent-Disposition: form-data; name=\"_method\"\r\n\r\nPUT\r\n\
         --Box\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a\"\r\n\r\n\
         {}\r\n--Box--\r\n",
        "a".repeat(size)
    )
}

#[tokio::test]
async fn every_way_to_php_is_checked() {
    let (server, url) = server().await;
    let mut config = BridgeConfig::new(&url)
        .forwarding(["/panel"])
        .forwarding_routes(["POST panel/echo"]);
    let uploads = &mut config.forward_guard.uploads;
    uploads.push("POST /panel/echo".to_owned());
    let bridge = HttpBridge::new(config, APP_KEY).unwrap();

    for route in [
        None,
        Some(ForwardRoute::Named("POST panel/echo".to_owned())),
        Some(ForwardRoute::Router("approx")),
    ] {
        let to = |uri: &str, media: &str, data: &str| {
            let mut request = chunked(uri, media, data);
            if let Some(route) = &route {
                request.extensions_mut().insert(route.clone());
            }
            request
        };
        server.bodies.lock().unwrap().clear();
        let deep = format!("{}{}", "[".repeat(65), "]".repeat(65));
        let large = format!("a={}", "a".repeat(2 << 20));
        for (uri, media, data, status) in [
            ("/panel/echo", "application/json", deep.as_str(), 400),
            ("/panel/echo", FORM, "a=%zz", 400),
            ("/panel/echo", "text/plain", "a", 415),
            ("/panel/echo", FORM, large.as_str(), 413),
            ("/panel/echo.php", FORM, "a=1", 400),
        ] {
            let error = bridge.forward(to(uri, media, data)).await.unwrap_err();
            assert!(
                matches!(error, BridgeError::Refused { status: s, .. } if s == status),
                "{route:?} {uri} {media}: {error}"
            );
        }
        assert!(server.bodies.lock().unwrap().is_empty(), "{route:?}");

        let sent = upload(3 << 20);
        let answer = bridge.forward(to("/panel/echo", MULTIPART, &sent)).await;
        assert_eq!(answer.unwrap().status(), 201, "{route:?}");
        let got = server.bodies.lock().unwrap().clone();
        assert_eq!(got.len(), 1, "{route:?}");
        assert!(got[0].1 == sent.as_bytes(), "{route:?}: another body");
        assert!(!got[0].0.iter().any(|name| name == "x-unlisted"));
    }
}

/// The choice reads up to 1 MiB of a form for its `_method`, and the check before PHP reads it all,
/// into a temporary file when it is multipart. PHP still gets every byte, once.
#[cfg(feature = "laravel")]
#[tokio::test]
async fn a_body_read_for_its_method_reaches_php_whole() {
    use cognate::forward::forward_route_to_php;
    use cognate::{FrontRoute, FrontRoutes};
    use laravel::axum::body::Body as AxumBody;

    let route = |id, methods, php| FrontRoute {
        id,
        methods,
        scheme: None,
        regex: "(?s)^/posts/(?:[^/]+)$",
        host_regex: None,
        approx: false,
        php,
        looked_at: false,
    };
    let routes = FrontRoutes::new(&[
        route("PUT posts/{post}", &["PUT"], true),
        route("DELETE posts/{post}", &["DELETE"], false),
    ])
    .unwrap();
    let (server, url) = server().await;
    let mut config = BridgeConfig::new(&url).forwarding_routes(["PUT posts/{post}"]);
    let uploads = &mut config.forward_guard.uploads;
    uploads.push("POST /posts/{post}".to_owned());
    let bridge = HttpBridge::new(config, APP_KEY).unwrap();

    let form = |size: usize| format!("_method=PUT&a={}", "a".repeat(size));
    let named = ForwardRoute::Named("PUT posts/{post}".to_owned());
    let router = ForwardRoute::Router("approx");
    for (media, data, choice, reaches) in [
        (FORM, form(1000), &named, true),
        (FORM, form(1 << 20), &router, true),
        (FORM, form(2 << 20), &router, false),
        (MULTIPART, upload(1000), &named, true),
        (MULTIPART, upload(3 << 20), &router, true),
    ] {
        for declared in [true, false] {
            let what = format!("{media}, {} bytes, declared: {declared}", data.len());
            server.bodies.lock().unwrap().clear();
            let builder = request("POST", "/posts/7")
                .header("host", "localhost")
                .header("content-type", media);
            let builder = if declared {
                builder.header("content-length", data.len())
            } else {
                builder.header("transfer-encoding", "chunked")
            };
            // In pieces, as a server reads it from the network.
            let pieces = Pieces(Bytes::from(data.clone()));
            let request = builder.body(AxumBody::new(pieces)).unwrap();
            let request = laravel::http::Request::from_http(request);
            let request = routes.choose(request).await.unwrap().into_http();
            let chosen = request.extensions().get::<ForwardRoute>().cloned();
            assert_eq!(chosen.as_ref(), Some(choice), "{what}");
            let answer = forward_route_to_php(&bridge, choice.clone(), request).await;
            let got = server.bodies.lock().unwrap().clone();
            // What the check refuses gets its answer here.
            assert_eq!(answer.unwrap().status() == 413, !reaches, "{what}");
            assert_eq!(got.len(), usize::from(reaches), "{what}");
            if reaches {
                assert!(got[0].1 == data.as_bytes(), "{what}: another body");
            }
        }
    }
}

/// A body in pieces of 64 KiB.
#[cfg(feature = "laravel")]
struct Pieces(Bytes);

#[cfg(feature = "laravel")]
impl hyper::body::Body for Pieces {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        if self.0.is_empty() {
            return std::task::Poll::Ready(None);
        }
        let size = self.0.len().min(65_536);
        let piece = self.0.split_to(size);
        std::task::Poll::Ready(Some(Ok(Frame::data(piece))))
    }
}

/// A connection that breaks once PHP has the forward: PHP may have run it, so it isn't sent again. (hyper
/// repeats only a request it hasn't begun to write.)
#[tokio::test]
async fn a_forward_php_has_read_isnt_sent_again() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    // The connection each request came on.
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let requests = Arc::clone(&seen);
    tokio::spawn(async move {
        let mut connections = 0;
        loop {
            let connection = connections;
            connections += 1;
            let (stream, _) = listener.accept().await.unwrap();
            let requests = Arc::clone(&requests);
            tokio::spawn(async move {
                let mut stream = BufReader::new(stream);
                loop {
                    let mut line = String::new();
                    while line != "\r\n" {
                        line.clear();
                        if stream.read_line(&mut line).await.unwrap_or(0) == 0 {
                            return;
                        }
                    }
                    let count = {
                        let mut requests = requests.lock().unwrap();
                        requests.push(connection);
                        requests.len()
                    };
                    if count > 1 {
                        return;
                    }
                    let answer = b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n";
                    stream.write_all(answer).await.unwrap();
                }
            });
        }
    });
    let bridge = bridge(&url);
    // The first answer isn't signed, which is an error too, but its connection is kept.
    for _ in 0..2 {
        let get = send(request("GET", "/panel"), body(b""));
        assert!(bridge.forward(get).await.is_err());
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(*seen.lock().unwrap(), [0, 0]);
}

/// Chunks of 100 bytes, and how many were read.
struct Counted {
    chunks: usize,
    read: Arc<AtomicUsize>,
}

impl hyper::body::Body for Counted {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        if self.read.load(Ordering::SeqCst) == self.chunks {
            return std::task::Poll::Ready(None);
        }
        self.read.fetch_add(1, Ordering::SeqCst);
        std::task::Poll::Ready(Some(Ok(Frame::data(Bytes::from_static(&[b'x'; 100])))))
    }
}

/// One piece, and then nothing, not even an end.
struct Stalled(bool);

impl hyper::body::Body for Stalled {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        if std::mem::replace(&mut self.0, true) {
            return std::task::Poll::Pending;
        }
        std::task::Poll::Ready(Some(Ok(Frame::data(Bytes::from_static(b"x")))))
    }
}

#[tokio::test]
async fn a_refused_body_that_never_ends_gets_its_answer() {
    let (_server, url) = server().await;
    let bridge = bridge(&url);
    let body = cognate::forward::body(Stalled(false));
    let request = request("GET", "/panel/echo").header("content-type", "application/json");
    let answer = bridge.forward(send(request, body));
    let answer = tokio::time::timeout(std::time::Duration::from_secs(20), answer).await;
    let error = answer.expect("an answer in time").unwrap_err();
    assert!(
        matches!(error, BridgeError::Refused { status: 400, .. }),
        "{error}"
    );
}

/// The frames of one body, then those of another.
struct Then<A, B>(Option<A>, B);

impl<A, B> hyper::body::Body for Then<A, B>
where
    A: hyper::body::Body<Data = Bytes, Error = Infallible> + Unpin,
    B: hyper::body::Body<Data = Bytes, Error = Infallible> + Unpin,
{
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        if let Some(first) = &mut self.0 {
            match std::pin::Pin::new(first).poll_frame(cx) {
                std::task::Poll::Ready(None) => self.0 = None,
                frame => return frame,
            }
        }
        std::pin::Pin::new(&mut self.1).poll_frame(cx)
    }
}

/// Always one more frame, with nothing in it.
struct Empty;

impl hyper::body::Body for Empty {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        std::task::Poll::Ready(Some(Ok(Frame::data(Bytes::new()))))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_body_of_empty_frames_gets_its_answer() {
    let (_server, url) = server().await;
    let bridge = bridge(&url);
    let first = Full::new(Bytes::from_static(b"x"));
    let body = cognate::forward::body(Then(Some(first), Empty));
    let request = request("GET", "/panel/echo").header("content-type", "application/json");
    let answer = tokio::spawn(async move { bridge.forward(send(request, body)).await });
    let answer = tokio::time::timeout(std::time::Duration::from_secs(20), answer).await;
    let error = answer.expect("an answer in time").unwrap().unwrap_err();
    assert!(
        matches!(error, BridgeError::Refused { status: 400, .. }),
        "{error}"
    );
}

/// The one slot there is goes to the next request while the client of a refused one is waited for.
#[tokio::test]
async fn a_refused_body_holds_no_slot() {
    let (server, url) = server().await;
    let mut config = BridgeConfig::new(&url).forwarding(["/panel"]);
    config.forward_max_concurrency = 1;
    config.queue_timeout = std::time::Duration::from_millis(500);
    let bridge = HttpBridge::new(config, APP_KEY).unwrap();
    let refused = request("GET", "/panel/echo").header("content-type", "application/json");
    let refused = bridge.forward(send(refused, cognate::forward::body(Stalled(false))));
    let next = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        bridge
            .forward(send(request("GET", "/panel/echo"), body(b"")))
            .await
    };
    let (refused, next) = tokio::join!(refused, next);
    assert!(refused.is_err());
    next.expect("a slot for the next request");
    assert_eq!(server.requests.load(Ordering::SeqCst), 1);
}

/// A server closes the connection of a body it hasn't read, and the client may lose the answer.
#[tokio::test]
async fn a_refused_body_is_read_up_to_the_limit() {
    let (server, url) = server().await;
    let bridge = bridge(&url);
    let json = "application/json";
    for (method, name, value, status) in [
        ("GET", "content-type", json, 400),
        ("POST", "content-encoding", "gzip", 415),
        (
            "POST",
            "content-type",
            "application/json; charset=latin1",
            415,
        ),
        ("POST", "content-type", "application/json; charset", 400),
    ] {
        // The limit is 1024 bytes: all of 8 chunks, and no more than 11 of 1000.
        for (chunks, want) in [(8, 8), (1000, 11)] {
            let read = Arc::new(AtomicUsize::new(0));
            let body = cognate::forward::body(Counted {
                chunks,
                read: Arc::clone(&read),
            });
            let request = request(method, "/panel/echo").header(name, value);
            let error = bridge.forward(send(request, body)).await.unwrap_err();
            assert!(
                matches!(error, BridgeError::Refused { status: s, .. } if s == status),
                "{method} {value}: {error}"
            );
            assert_eq!(read.load(Ordering::SeqCst), want, "{method} {value}");
        }
    }
    assert_eq!(server.requests.load(Ordering::SeqCst), 0);
}
