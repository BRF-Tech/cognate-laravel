//! What calls carry since v0.3, against a stand-in PHP server: the acting user in the signed
//! body, files sent as multipart (the signed JSON is the `call` part), files returned as signed
//! bytes (`Download`), and queued calls (`queue/dispatch`).

use std::convert::Infallible;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use cognate::protocol::{self, SigningKey};
use cognate::{
    BridgeConfig, BridgeError, CallOptions, DispatchOptions, HttpBridge, PhpBridge, PhpUserData,
    Upload,
};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};

/// A public test key.
const APP_KEY: &str = "base64:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

/// A multipart body's file parts: part name, file name, bytes.
type Files = Vec<(String, String, Vec<u8>)>;

#[derive(Default)]
struct Seen {
    /// The signed JSON of each request (the `call` part of a multipart one).
    bodies: Vec<Value>,
    /// Each multipart request's file parts: name, file name, bytes.
    files: Vec<Files>,
    idempotency_keys: Vec<Option<String>>,
}

/// What the stand-in answers to a download call.
#[derive(Clone, Copy, PartialEq)]
enum DownloadAnswer {
    Signed,
    TamperedBody,
}

struct Server {
    seen: Mutex<Seen>,
    download: DownloadAnswer,
}

impl Server {
    async fn handle(
        self: Arc<Self>,
        request: Request<Incoming>,
    ) -> Result<Response<Full<Bytes>>, Infallible> {
        let (parts, body) = request.into_parts();
        let body = body.collect().await.unwrap().to_bytes();
        let header = |name: &str| {
            parts
                .headers
                .get(name)
                .and_then(|value| value.to_str().ok())
                .unwrap_or_default()
                .to_owned()
        };
        let key = SigningKey::from_app_key(APP_KEY).unwrap();
        let nonce = header(protocol::HEADER_NONCE);
        let endpoint = parts
            .uri
            .path()
            .trim_start_matches("/_cognate-bridge/")
            .to_owned();
        let content_type = header("content-type");

        let (signed_body, files) = match content_type.split_once("boundary=") {
            Some((_, boundary)) if content_type.starts_with("multipart/form-data") => {
                split_multipart(&body, boundary)
            }
            _ => (body.to_vec(), Vec::new()),
        };
        let payload = protocol::request_payload(
            parts.method.as_str(),
            &endpoint,
            &header(protocol::HEADER_TIMESTAMP),
            &nonce,
            &signed_body,
        );
        assert!(
            key.verify(&payload, &header(protocol::HEADER_SIGNATURE)),
            "the request's signature covers its JSON"
        );
        let input: Value = serde_json::from_slice(&signed_body).unwrap();
        {
            let mut seen = self.seen.lock().unwrap();
            seen.bodies.push(input.clone());
            seen.files.push(files);
            seen.idempotency_keys.push(
                parts
                    .headers
                    .get(protocol::HEADER_IDEMPOTENCY_KEY)
                    .map(|value| value.to_str().unwrap().to_owned()),
            );
        }

        if endpoint == "call" && input["method"] == "export" {
            let bytes: &[u8] = b"id,name\n1,Ada\n";
            let meta = protocol::encode_envelope(&json!({
                "length": bytes.len(), "name": "people.csv", "type": "text/csv"
            }));
            let signature = key.sign(&protocol::download_payload(
                &nonce,
                200,
                &meta,
                &protocol::sha256_hex(bytes),
            ));
            let sent: &[u8] = if self.download == DownloadAnswer::Signed {
                bytes
            } else {
                b"id,name\n1,Eve\n"
            };
            return Ok(Response::builder()
                .status(200)
                .header("content-type", "application/octet-stream")
                .header(protocol::HEADER_DOWNLOAD, meta)
                .header(protocol::HEADER_SIGNATURE, signature)
                .body(Full::new(Bytes::from_static(sent)))
                .unwrap());
        }

        let (status, answer, replayed) = match endpoint.as_str() {
            "batch" => {
                let outcomes: Vec<Value> = input["calls"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|call| {
                        if call["method"] == "fail" {
                            json!({ "status": 404, "ok": false, "error": { "code": "not_exposed", "message": "x" } })
                        } else {
                            json!({ "status": 200, "ok": true, "result": call })
                        }
                    })
                    .collect();
                (200, json!({ "ok": true, "result": outcomes }), false)
            }
            "queue/dispatch" => {
                let first = self.seen.lock().unwrap().bodies.len() == 1;
                (
                    200,
                    json!({ "ok": true, "result": { "job": "job-1", "connection": "database", "queue": null, "expires_at": 1_800_000_000 } }),
                    !first,
                )
            }
            _ => (200, json!({ "ok": true, "result": input }), false),
        };
        let body = serde_json::to_vec(&answer).unwrap();
        let mut response = Response::builder()
            .status(status)
            .header("content-type", "application/json")
            .header(
                protocol::HEADER_SIGNATURE,
                key.sign(&protocol::response_payload(&nonce, status, &body)),
            );
        if replayed {
            response = response.header("idempotent-replayed", "true");
        }
        Ok(response.body(Full::new(Bytes::from(body))).unwrap())
    }
}

/// The `call` part and the file parts of a multipart body.
fn split_multipart(body: &[u8], boundary: &str) -> (Vec<u8>, Files) {
    let text = body.to_vec();
    let delimiter = format!("--{boundary}").into_bytes();
    let mut parts = Vec::new();
    let mut start = 0;
    while let Some(position) = find(&text[start..], &delimiter) {
        let at = start + position;
        if start != 0 {
            // The part runs up to the CRLF before the delimiter.
            parts.push(text[start..at - 2].to_vec());
        }
        start = at + delimiter.len() + 2;
        if text[at + delimiter.len()..].starts_with(b"--") {
            break;
        }
    }
    let mut call = Vec::new();
    let mut files = Vec::new();
    for part in parts {
        let split = find(&part, b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&part[..split]).to_string();
        let content = part[split + 4..].to_vec();
        let name = head
            .split("name=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap()
            .to_owned();
        if name == "call" {
            call = content;
        } else {
            let file_name = head
                .split("filename=\"")
                .nth(1)
                .unwrap()
                .split('"')
                .next()
                .unwrap()
                .to_owned();
            files.push((name, file_name, content));
        }
    }
    (call, files)
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

async fn serve(download: DownloadAnswer) -> (Arc<Server>, HttpBridge) {
    let server = Arc::new(Server {
        seen: Mutex::new(Seen::default()),
        download,
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let state = Arc::clone(&server);
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let state = Arc::clone(&state);
            tokio::spawn(async move {
                let service = service_fn(move |request| Arc::clone(&state).handle(request));
                let _ = http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
    });
    let bridge = HttpBridge::new(BridgeConfig::new(format!("http://{address}")), APP_KEY).unwrap();
    (server, bridge)
}

fn ada() -> PhpUserData {
    serde_json::from_value(json!({ "type": "user", "id": 7, "attributes": {}, "via": "session" }))
        .unwrap()
}

#[tokio::test]
async fn the_acting_user_travels_in_the_signed_body() {
    let (server, bridge) = serve(DownloadAnswer::Signed).await;

    bridge
        .call_with(
            "account",
            "whoami",
            json!({}),
            CallOptions::new().acting_as(&ada()),
        )
        .await
        .unwrap();
    bridge
        .call_with(
            "account",
            "whoami",
            json!({}),
            CallOptions::new().acting_as_id(Some("admin"), "u-1"),
        )
        .await
        .unwrap();
    bridge.call("account", "whoami", json!({})).await.unwrap();

    let seen = server.seen.lock().unwrap();
    assert_eq!(seen.bodies[0]["acting_as"], json!({ "id": 7 }));
    assert_eq!(
        seen.bodies[1]["acting_as"],
        json!({ "guard": "admin", "id": "u-1" })
    );
    assert!(
        seen.bodies[2].get("acting_as").is_none(),
        "a guest by default"
    );
}

#[tokio::test]
async fn files_go_as_multipart_parts_named_in_the_signed_json() {
    let (server, bridge) = serve(DownloadAnswer::Signed).await;
    let mut options = CallOptions::new();
    let file = options.attach(Upload::new(
        "people.csv",
        "text/csv",
        &b"id,name\n1,Ada\n"[..],
    ));
    let photo = options.attach(Upload::new(
        "me.png",
        "image/png",
        vec![0x89, b'P', b'N', b'G'],
    ));

    bridge
        .call_with(
            "files",
            "inspect",
            json!({ "file": file, "photo": photo }),
            options,
        )
        .await
        .unwrap();

    let seen = server.seen.lock().unwrap();
    assert_eq!(
        seen.bodies[0]["args"]["file"],
        json!({ "upload": {
            "part": "upload0", "name": "people.csv", "type": "text/csv", "size": 14,
            "sha256": protocol::sha256_hex(b"id,name\n1,Ada\n"),
        } })
    );
    assert_eq!(seen.bodies[0]["args"]["photo"]["upload"]["part"], "upload1");
    assert_eq!(
        seen.files[0],
        vec![
            (
                "upload0".to_owned(),
                "people.csv".to_owned(),
                b"id,name\n1,Ada\n".to_vec()
            ),
            (
                "upload1".to_owned(),
                "me.png".to_owned(),
                vec![0x89, b'P', b'N', b'G']
            ),
        ]
    );
}

#[tokio::test]
async fn a_download_streams_its_signed_bytes() {
    let (_, bridge) = serve(DownloadAnswer::Signed).await;

    let download = bridge
        .download_with("files", "export", json!({}), CallOptions::new())
        .await
        .unwrap();

    assert_eq!(
        (
            download.name.as_str(),
            download.content_type.as_str(),
            download.length
        ),
        ("people.csv", "text/csv", 14)
    );
    assert_eq!(
        download.bytes().await.unwrap(),
        Bytes::from_static(b"id,name\n1,Ada\n")
    );
}

#[tokio::test]
async fn a_download_whose_bytes_changed_fails() {
    let (_, bridge) = serve(DownloadAnswer::TamperedBody).await;

    let download = bridge
        .download_with("files", "export", json!({}), CallOptions::new())
        .await
        .unwrap();

    let error = download.bytes().await.unwrap_err();
    assert!(
        error.to_string().contains("don't match PHP's signature"),
        "{error}"
    );
}

#[tokio::test]
async fn a_json_answer_to_a_download_is_an_error() {
    let (_, bridge) = serve(DownloadAnswer::Signed).await;

    let error = bridge
        .download_with("files", "inspect", json!({}), CallOptions::new())
        .await
        .unwrap_err();

    assert!(matches!(error, BridgeError::InvalidResponse(_)), "{error}");
}

#[tokio::test]
async fn dispatch_always_sends_an_idempotency_key_and_says_when_it_was_replayed() {
    let (server, bridge) = serve(DownloadAnswer::Signed).await;

    let first = bridge
        .dispatch(
            "diagnostics",
            "increment",
            json!({ "name": "x" }),
            DispatchOptions::new()
                .acting_as(&ada())
                .tries(2)
                .queue("bridge"),
        )
        .await
        .unwrap();
    let again = bridge
        .dispatch(
            "diagnostics",
            "increment",
            json!({ "name": "x" }),
            DispatchOptions::new().idempotency_key(&first.idempotency_key),
        )
        .await
        .unwrap();

    assert_eq!(first.job, "job-1");
    assert!(!first.replayed);
    assert!(again.replayed);
    assert!(first.idempotency_key.starts_with("cognate-"));
    {
        let seen = server.seen.lock().unwrap();
        assert_eq!(
            seen.idempotency_keys,
            vec![
                Some(first.idempotency_key.clone()),
                Some(first.idempotency_key.clone())
            ]
        );
        assert_eq!(
            seen.bodies[0]["job"],
            json!({ "queue": "bridge", "tries": 2 })
        );
        assert_eq!(seen.bodies[0]["acting_as"], json!({ "id": 7 }));
    }

    let mut with_file = DispatchOptions::new();
    with_file
        .call
        .attach(Upload::new("a.txt", "text/plain", &b"x"[..]));
    assert!(
        bridge
            .dispatch("files", "inspect", json!({}), with_file)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn calls_inside_a_context_scope_run_in_it() {
    let (server, bridge) = serve(DownloadAnswer::Signed).await;
    let tenant = cognate::PhpContext {
        name: "tenant".to_owned(),
        id: "acme".to_owned(),
        data: serde_json::Map::new(),
    };

    cognate::with_context(tenant, async {
        bridge.call("notes", "all", json!({})).await.unwrap();
        bridge
            .dispatch(
                "notes",
                "add",
                json!({ "body": "x" }),
                DispatchOptions::new(),
            )
            .await
            .unwrap();
    })
    .await;
    bridge.call("notes", "all", json!({})).await.unwrap();

    let seen = server.seen.lock().unwrap();
    assert_eq!(seen.bodies[0]["context"], json!({ "tenant": "acme" }));
    assert_eq!(seen.bodies[1]["context"], json!({ "tenant": "acme" }));
    assert!(seen.bodies[2].get("context").is_none());
}

#[tokio::test]
async fn a_batch_answers_each_call_in_order() {
    let (_, bridge) = serve(DownloadAnswer::Signed).await;

    let outcomes = bridge
        .call_batch(
            vec![
                cognate::BatchCall::new("diagnostics", "ping", json!({ "message": "a" })),
                cognate::BatchCall::new("diagnostics", "fail", json!({})),
                cognate::BatchCall::new("account", "whoami", json!({})).acting_as(&ada()),
            ],
            CallOptions::new().acting_as_id(None, 9),
        )
        .await
        .unwrap();

    assert_eq!(outcomes.len(), 3);
    assert_eq!(
        outcomes[0].as_ref().unwrap()["args"],
        json!({ "message": "a" })
    );
    assert_eq!(
        outcomes[0].as_ref().unwrap()["acting_as"],
        json!({ "id": 9 })
    );
    let error = outcomes[1].as_ref().unwrap_err();
    assert_eq!(
        (error.status(), error.code()),
        (Some(404), Some("not_exposed"))
    );
    assert_eq!(
        outcomes[2].as_ref().unwrap()["acting_as"],
        json!({ "id": 7 }),
        "a call's own user wins"
    );
}
