//! Rust -> Go end to end: the example's Rust app calls the textkit Go package through the Go
//! package host (`go/bridge/peertest/host`), with the typed client `cargo cognate bridge generate`
//! wrote from the host's schema (`src/textkit`). The run script starts the host and sets
//! `COGNATE_BRIDGE_E2E_GO_HOST_URL`; without it, the tests pass without doing anything and say so.

use cognate::protocol::{AUDIENCE_GO, AUDIENCE_RUST};
use cognate::{BridgeConfig, BridgeError, HttpBridge, PhpBridge, PhpContext, PhpUserData};
use laravel::Application;
use laravel::config::Env;
use laravel::testing::prelude::*;
use medialibrary_example::{TextkitHost, textkit};
use serde_json::{Map, json};

fn host_url() -> Option<String> {
    let url = std::env::var("COGNATE_BRIDGE_E2E_GO_HOST_URL")
        .ok()
        .filter(|url| !url.is_empty());
    match &url {
        Some(_) => println!("PEER-E2E: running against the Go host"),
        None => eprintln!(
            "COGNATE_BRIDGE_E2E_GO_HOST_URL isn't set: run the bridge's end-to-end script"
        ),
    }
    url
}

fn app_key() -> String {
    std::env::var("APP_KEY").expect("the run script exports the test APP_KEY")
}

fn host(url: &str) -> HttpBridge {
    HttpBridge::peer(BridgeConfig::new(url), &app_key(), AUDIENCE_GO).unwrap()
}

#[tokio::test]
async fn rust_calls_the_go_package() {
    let Some(url) = host_url() else { return };
    let bridge = host(&url);
    let health = bridge.check_host(textkit::SCHEMA_DIGEST).await.unwrap();
    assert_eq!(health.protocol, "cognate.bridge/1");
    let kit = textkit::textkit(&bridge);

    assert_eq!(kit.shout("hi", Some(2)).await.unwrap(), "HIHI");
    assert_eq!(kit.shout("hi", None).await.unwrap(), "HI");
    let badge = kit.badge("hi", Some(9)).await.unwrap();
    assert_eq!(badge.bytes().await.unwrap().as_ref(), &b"[hi] 9\n"[..]);
    assert_eq!(kit.wait(20).await.unwrap(), "waited 20 ms");
}

#[tokio::test]
async fn every_error_kind_crosses_as_what_it_means() {
    let Some(url) = host_url() else { return };
    let bridge = host(&url);
    let kit = textkit::textkit(&bridge);

    for (kind, status, code) in [
        ("long", 422, "validation_failed"),
        ("gone", 410, "http_error"),
        ("denied", 403, "forbidden"),
        ("missing", 404, "model_not_found"),
        ("nouser", 401, "unauthenticated"),
    ] {
        let error = kit.check(kind).await.unwrap_err();
        assert!(matches!(error, BridgeError::Php(_)), "{kind}: {error}");
        assert_eq!(
            (error.status(), error.code()),
            (Some(status), Some(code)),
            "{kind}"
        );
    }
    let error = kit.check("jammed").await.unwrap_err();
    let BridgeError::Application(answer) = &error else {
        panic!("{error}")
    };
    assert_eq!(answer.exception_chain, ["App\\Exceptions\\PrinterJammed"]);
    assert_eq!(answer.message, "The printer is jammed.");

    // An error no one declared, and a panic: a 500 with a trace ID and no message.
    for error in [
        kit.check("other").await.unwrap_err(),
        kit.explode().await.unwrap_err(),
    ] {
        let BridgeError::Application(answer) = &error else {
            panic!("{error}")
        };
        assert!(answer.trace_id.is_some(), "{error}");
        assert!(
            !answer.message.contains("/srv/") && !answer.message.contains("nil map"),
            "{error}"
        );
    }
    kit.check("ok").await.unwrap();

    // Over its 300 ms budget: the host stops the call and answers deadline_exceeded.
    let error = kit.wait(2_000).await.unwrap_err();
    assert_eq!(error.code(), Some("deadline_exceeded"), "{error}");
}

#[tokio::test]
async fn the_user_the_tenant_and_the_keys() {
    let Some(url) = host_url() else { return };
    let bridge = host(&url);
    let user = PhpUserData {
        model_type: "user".to_owned(),
        id: json!(7),
        attributes: Map::from_iter([("name".to_owned(), json!("Ada"))]),
        via: None,
    };
    let tenant = PhpContext {
        name: "tenant".to_owned(),
        id: "acme".to_owned(),
        data: Map::new(),
    };

    let error = textkit::textkit(&bridge).greet().await.unwrap_err();
    assert!(matches!(error, BridgeError::Config(_)), "no user: {error}");
    let greeting = cognate::with_context(tenant, async {
        textkit::textkit(&bridge).acting_as(&user).greet().await
    })
    .await
    .unwrap();
    assert_eq!(greeting, "hello Ada (7) of acme");

    // Keys of another audience, and PHP's own bridge key, sign nothing for the Go host.
    let rust = HttpBridge::peer(BridgeConfig::new(&url), &app_key(), AUDIENCE_RUST).unwrap();
    let php = HttpBridge::new(BridgeConfig::new(&url), &app_key()).unwrap();
    for other in [&rust, &php] {
        let error = other
            .call("textkit", "tally", json!({ "key": "k" }))
            .await
            .unwrap_err();
        assert_eq!(error.code(), Some("signature_invalid"), "{error}");
    }

    // An Idempotency-Key runs the call once.
    let keyed = cognate::CallOptions::new().idempotency_key("rust-e2e-tally");
    let first = textkit::textkit(&bridge)
        .with_options(keyed.clone())
        .tally("rust-e2e")
        .await
        .unwrap();
    let again = textkit::textkit(&bridge)
        .with_options(keyed)
        .tally("rust-e2e")
        .await
        .unwrap();
    assert_eq!(first, again);
}

fn app(url: &str) -> Application {
    let database = std::env::var("DB_DATABASE").expect("the run script exports DB_DATABASE");
    let (url, key) = (url.to_owned(), app_key());
    medialibrary_example::configure()
        .with_services(move |app| {
            app.instance(TextkitHost(
                HttpBridge::peer(BridgeConfig::new(&url), &key, AUDIENCE_GO).unwrap(),
            ));
        })
        .replace_env(Env::from_iter([
            ("APP_KEY".to_owned(), app_key()),
            ("APP_ENV".to_owned(), "testing".to_owned()),
            ("DB_CONNECTION".to_owned(), "sqlite".to_owned()),
            ("DATABASE_URL".to_owned(), format!("sqlite://{database}")),
            (
                "SESSION_COOKIE".to_owned(),
                "example_rust_session".to_owned(),
            ),
            (
                "COGNATE_BRIDGE_URL".to_owned(),
                "http://127.0.0.1:9".to_owned(),
            ),
            ("COGNATE_BRIDGE_BOOT_CHECK".to_owned(), "false".to_owned()),
        ]))
        .create()
}

/// A call that touches the host's database is refused inside a transaction (500, nothing sent),
/// and sent outside one.
#[tokio::test]
async fn a_database_call_is_refused_inside_a_transaction() {
    let Some(url) = host_url() else { return };
    let app = app(&url);

    app.post("/textkit/record/inside").await.assert_status(500);
    let outside = app.post("/textkit/record/outside").await;
    outside.assert_ok();
    let total = outside.json()["total"].as_i64().unwrap();
    assert!(total >= 1);
}
