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
async fn php_request_guard_checks_the_shared_requests_before_sending() {
    #[derive(serde::Deserialize)]
    struct Case {
        id: String,
        method: String,
        target: String,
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
    let config = BridgeConfig::new(&url).forwarding(["/panel"]);
    let bridge = HttpBridge::new(config, APP_KEY).unwrap();
    for case in cases {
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
