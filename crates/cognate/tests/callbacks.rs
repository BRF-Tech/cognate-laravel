//! `callback_routes` in a Laravel Rust app: the PHP app's signed callbacks reach only the
//! registered handlers, from an allowed transport, once; anything else is refused before a
//! handler runs.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use cognate::protocol::{self, SigningKey};
use cognate::{Callback, Callbacks, JobOutcome};
use laravel::Application;
use laravel::config::Env;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

/// A public test key.
const APP_KEY: &str = "base64:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

#[derive(Default)]
struct Received {
    callbacks: Vec<Callback>,
    jobs: Vec<JobOutcome>,
}

fn app(received: &Arc<Mutex<Received>>, allow: &str) -> Application {
    let on_media = Arc::clone(received);
    let on_job = Arc::clone(received);
    let callbacks = Callbacks::new()
        .on("media.converted", move |callback: Callback| {
            let received = Arc::clone(&on_media);
            async move {
                let media: i64 = callback.data::<Value>()?["media"].as_i64().unwrap_or(0);
                received.lock().unwrap().callbacks.push(callback);
                Ok(json!({ "stored": media }))
            }
        })
        .on("broken.handler", |_callback: Callback| async move {
            Err(laravel::abort(500))
        })
        .on_job(move |outcome, _callback| {
            let received = Arc::clone(&on_job);
            async move {
                received.lock().unwrap().jobs.push(outcome);
                Ok(Value::Null)
            }
        });

    Application::configure()
        .replace_env(Env::from_iter([
            ("APP_KEY", APP_KEY),
            ("APP_ENV", "testing"),
            ("COGNATE_BRIDGE_CALLBACK_ALLOW", allow),
            // No PHP app here: the provider only brings the bridge's config section.
            ("COGNATE_BRIDGE_URL", "http://127.0.0.1:9"),
            ("COGNATE_BRIDGE_BOOT_CHECK", "false"),
        ]))
        .with_providers(|providers| {
            providers.add(cognate::PhpBridgeServiceProvider::new());
        })
        // A reverse proxy on loopback the app trusts: Laravel Rust keeps the forwarding headers
        // of trusted proxies only (it strips them from every other peer before any route runs).
        .with_middleware(|middleware, _| {
            middleware.trust_proxies(["127.0.0.1"]);
        })
        .with_routing(move |routing, config| {
            routing.routes(cognate::callback_routes(config, callbacks));
        })
        .create()
}

fn now() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        .to_string()
}

/// A callback the way PHP's CallbackClient sends it.
fn body(name: &str, data: Value) -> String {
    json!({ "data": data, "id": "cb-1", "name": name, "sent_at": 1 }).to_string()
}

async fn send(
    app: &Application,
    name: &str,
    body: &str,
    nonce: &str,
    timestamp: &str,
    extra: &[(&str, &str)],
    ip: IpAddr,
) -> TestResponse {
    let key = SigningKey::from_app_key(APP_KEY).unwrap();
    let signature = key.sign(&protocol::callback_payload(
        &format!("callback/{name}"),
        timestamp,
        nonce,
        body.as_bytes(),
    ));
    let mut request = app
        .post(format!("/_cognate-bridge/callback/{name}"))
        .with_ip(ip)
        .header("content-type", "application/json")
        .header(protocol::HEADER_TIMESTAMP, timestamp)
        .header(protocol::HEADER_NONCE, nonce)
        .header(protocol::HEADER_SIGNATURE, &signature);
    for (name, value) in extra {
        request = request.header(name, value);
    }
    request.body(body.to_owned()).await
}

const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

#[tokio::test]
async fn a_signed_callback_reaches_its_handler_and_the_answer_is_signed() {
    let received = Arc::new(Mutex::new(Received::default()));
    let app = app(&received, "loopback");
    let body = body("media.converted", json!({ "media": 7 }));

    let response = send(
        &app,
        "media.converted",
        &body,
        "nonce-0000000000001",
        &now(),
        &[],
        LOOPBACK,
    )
    .await;

    response
        .assert_ok()
        .assert_exact_json(json!({ "ok": true, "result": { "stored": 7 } }));
    let key = SigningKey::from_app_key(APP_KEY).unwrap();
    let signature = response.headers()[protocol::HEADER_SIGNATURE]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(key.verify(
        &protocol::callback_response_payload(
            "nonce-0000000000001",
            200,
            response.text().as_bytes()
        ),
        &signature
    ));
    let callbacks = &received.lock().unwrap().callbacks;
    assert_eq!(callbacks.len(), 1);
    assert_eq!(callbacks[0].id, "cb-1");
    assert_eq!(callbacks[0].nonce, "nonce-0000000000001");
}

#[tokio::test]
async fn job_outcomes_decode_for_their_handler() {
    let received = Arc::new(Mutex::new(Received::default()));
    let app = app(&received, "loopback");
    let outcome = json!({
        "job": "j-1", "idempotency_key": "k", "service": "diagnostics", "method": "increment",
        "context": {}, "status": "completed", "result": 3, "attempts": 1
    });

    send(
        &app,
        "cognate.job",
        &body("cognate.job", outcome),
        "nonce-0000000000002",
        &now(),
        &[],
        LOOPBACK,
    )
    .await
    .assert_ok();

    let jobs = &received.lock().unwrap().jobs;
    assert!(jobs[0].completed());
    assert_eq!(jobs[0].result, Some(json!(3)));
}

#[tokio::test]
async fn unlisted_unsigned_and_proxied_callbacks_look_like_missing_routes() {
    let received = Arc::new(Mutex::new(Received::default()));
    let app = app(&received, "loopback");
    let body = body("media.converted", json!({ "media": 7 }));

    // A name nobody registered, even when signed.
    send(
        &app,
        "user.deleted",
        &body.replace("media.converted", "user.deleted"),
        "nonce-0000000000003",
        &now(),
        &[],
        LOOPBACK,
    )
    .await
    .assert_status(404);
    // No signature.
    app.post("/_cognate-bridge/callback/media.converted")
        .body(body.clone())
        .await
        .assert_status(404);
    // Through a proxy.
    send(
        &app,
        "media.converted",
        &body,
        "nonce-0000000000004",
        &now(),
        &[("x-forwarded-for", "203.0.113.9")],
        LOOPBACK,
    )
    .await
    .assert_status(404);
    // A client header Laravel Rust doesn't strip.
    send(
        &app,
        "media.converted",
        &body,
        "nonce-0000000000011",
        &now(),
        &[("x-real-ip", "203.0.113.9")],
        LOOPBACK,
    )
    .await
    .assert_status(404);
    // From another host.
    send(
        &app,
        "media.converted",
        &body,
        "nonce-0000000000005",
        &now(),
        &[],
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)),
    )
    .await
    .assert_status(404);

    assert!(received.lock().unwrap().callbacks.is_empty());
}

#[tokio::test]
async fn bad_signatures_old_timestamps_and_replays_are_refused() {
    let received = Arc::new(Mutex::new(Received::default()));
    let app = app(&received, "loopback");
    let body = body("media.converted", json!({ "media": 7 }));

    send(
        &app,
        "media.converted",
        &body,
        "nonce-0000000000006",
        "1000",
        &[],
        LOOPBACK,
    )
    .await
    .assert_status(401);
    // Signed for one name, sent to another.
    let other = body.replace("media.converted", "cognate.job");
    let key = SigningKey::from_app_key(APP_KEY).unwrap();
    let timestamp = now();
    let signature = key.sign(&protocol::callback_payload(
        "callback/media.converted",
        &timestamp,
        "nonce-0000000000007",
        other.as_bytes(),
    ));
    app.post("/_cognate-bridge/callback/cognate.job")
        .header(protocol::HEADER_TIMESTAMP, &timestamp)
        .header(protocol::HEADER_NONCE, "nonce-0000000000007")
        .header(protocol::HEADER_SIGNATURE, &signature)
        .body(other)
        .await
        .assert_status(401);

    send(
        &app,
        "media.converted",
        &body,
        "nonce-0000000000008",
        &now(),
        &[],
        LOOPBACK,
    )
    .await
    .assert_ok();
    send(
        &app,
        "media.converted",
        &body,
        "nonce-0000000000008",
        &now(),
        &[],
        LOOPBACK,
    )
    .await
    .assert_status(401)
    .assert_json_path("error.code", "nonce_reused");

    assert_eq!(received.lock().unwrap().callbacks.len(), 1);
}

#[tokio::test]
async fn allowed_networks_and_failing_handlers() {
    let received = Arc::new(Mutex::new(Received::default()));
    let app = app(&received, "loopback,10.0.0.0/8");

    send(
        &app,
        "media.converted",
        &body("media.converted", json!({ "media": 1 })),
        "nonce-0000000000009",
        &now(),
        &[],
        IpAddr::V4(Ipv4Addr::new(10, 1, 2, 3)),
    )
    .await
    .assert_ok();
    // A handler that fails answers a signed 500, so PHP retries it.
    let response = send(
        &app,
        "broken.handler",
        &body("broken.handler", Value::Null),
        "nonce-0000000000010",
        &now(),
        &[],
        LOOPBACK,
    )
    .await;
    response.assert_status(500);
    assert!(response.headers().contains_key(protocol::HEADER_SIGNATURE));
}
