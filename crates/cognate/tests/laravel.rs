//! The service provider, `Inject<dyn PhpBridge>` and `PhpUser` in a Laravel Rust app, with a
//! test double in place of the PHP app.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use cognate::{
    BridgeError, BridgeFuture, CallOptions, Health, PhpBridge, PhpBridgeServiceProvider, PhpUser,
    PhpUserData,
};
use laravel::Application;
use laravel::config::Env;
use laravel::container::Inject;
use laravel::routing::Params;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

/// A public test key.
const APP_KEY: &str = "base64:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

struct FakeBridge {
    user_calls: AtomicUsize,
    health: Option<Health>,
}

impl FakeBridge {
    fn new(health: Option<Health>) -> Arc<Self> {
        Arc::new(Self {
            user_calls: AtomicUsize::new(0),
            health,
        })
    }
}

impl PhpBridge for FakeBridge {
    fn call_with<'a>(
        &'a self,
        service: &'a str,
        method: &'a str,
        args: Value,
        _: CallOptions,
    ) -> BridgeFuture<'a, Value> {
        Box::pin(async move {
            let answer = |status: u16, code: &str| {
                BridgeError::from_answer(cognate::PhpError {
                    status,
                    code: code.to_owned(),
                    message: "a secret detail".to_owned(),
                    exception: None,
                    exception_chain: Vec::new(),
                    trace_id: Some("t-1".to_owned()),
                    details: None,
                })
            };
            match (service, method) {
                ("test", "ping") => Ok(args["message"].clone()),
                ("test", "throws") => Err(answer(500, "application_error")),
                ("test", "refused") => Err(answer(404, "not_exposed")),
                ("test", "transaction") => {
                    Err(BridgeError::TransactionOpen("textkit.record".to_owned()))
                }
                _ => Err(BridgeError::Transport("the PHP app is down".to_owned())),
            }
        })
    }

    fn user<'a>(&'a self, cookie_header: &'a str) -> BridgeFuture<'a, Option<PhpUserData>> {
        self.user_calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move {
            if cookie_header.contains("php_session=broken") {
                return Err(BridgeError::Transport("the PHP app is down".to_owned()));
            }
            Ok(cookie_header
                .contains("php_session=ada")
                .then(|| PhpUserData {
                    via: Some("session".to_owned()),
                    model_type: "user".to_owned(),
                    id: json!(7),
                    attributes: serde_json::Map::from_iter([("name".to_owned(), json!("Ada"))]),
                }))
        })
    }

    fn health(&self) -> BridgeFuture<'_, Health> {
        let health = self.health.clone();
        Box::pin(async move { health.ok_or(BridgeError::Unsupported("health")) })
    }
}

fn health(digest: &str) -> Health {
    serde_json::from_value(json!({
        "protocol": "cognate.bridge/1",
        "schema_digest": digest,
        "max_execution_time": 30,
        "session_cookie": "php_session",
    }))
    .unwrap()
}

fn app(fake: Arc<FakeBridge>, provider: PhpBridgeServiceProvider) -> Application {
    Application::configure()
        .replace_env(Env::from_iter([
            ("APP_KEY", APP_KEY),
            ("SESSION_COOKIE", "rust_session"),
            ("COGNATE_BRIDGE_URL", "http://127.0.0.1:9"),
        ]))
        .with_providers(move |providers| {
            providers.add(provider);
        })
        .with_services(move |app| {
            let fake = Arc::clone(&fake);
            app.singleton_as(move |_| {
                let fake = Arc::clone(&fake);
                async move { Ok(fake as Arc<dyn PhpBridge>) }
            });
        })
        .with_routing(|routing, _| {
            routing.routes(|route| {
                route.get("/me", |user: PhpUser| async move {
                    format!(
                        "{} #{}",
                        user.attribute::<String>("name").unwrap_or_default(),
                        user.id_string()
                    )
                });
                route.get("/maybe", |user: Option<PhpUser>| async move {
                    user.map_or_else(|| "guest".to_owned(), |user| user.id_string())
                });
                route.get(
                    "/twice",
                    |first: PhpUser, second: Option<PhpUser>| async move {
                        format!(
                            "{} {}",
                            first.id_string(),
                            second.map(|user| user.id_string()).unwrap_or_default()
                        )
                    },
                );
                route.get("/ping", |bridge: Inject<dyn PhpBridge>| async move {
                    let pong = bridge
                        .call("test", "ping", json!({ "message": "pong" }))
                        .await?;
                    Ok::<_, laravel::Error>(pong.as_str().unwrap_or_default().to_owned())
                });
                route.get("/down", |bridge: Inject<dyn PhpBridge>| async move {
                    bridge.call("test", "down", json!({})).await?;
                    Ok::<_, laravel::Error>("unreachable")
                });
                route.get(
                    "/fails/{method}",
                    |bridge: Inject<dyn PhpBridge>, Params(method): Params<String>| async move {
                        bridge.call("test", &method, json!({})).await?;
                        Ok::<_, laravel::Error>("unreachable")
                    },
                );
            });
        })
        .create()
}

#[tokio::test]
async fn routes_inject_the_bridge() {
    let app = app(FakeBridge::new(None), PhpBridgeServiceProvider::new());

    app.get("/ping").await.assert_ok().assert_see("pong");
}

#[tokio::test]
async fn failed_bridge_calls_answer_502_without_the_php_message() {
    let app = app(FakeBridge::new(None), PhpBridgeServiceProvider::new());

    app.get("/down")
        .await
        .assert_status(502)
        .assert_dont_see("the PHP app is down");
}

/// The host's uncaught error is 500, as if the call had failed in the Rust app (decision 3 of
/// docs/bridge-peers.md; it was 502), and so is a call refused inside a transaction; a refusal by
/// the host and no answer stay 502. The page never shows the host's message.
#[tokio::test]
async fn a_hosts_uncaught_error_answers_500_and_the_rest_502() {
    let app = app(FakeBridge::new(None), PhpBridgeServiceProvider::new());

    for (method, status) in [
        ("throws", 500),
        ("transaction", 500),
        ("refused", 502),
        ("down", 502),
    ] {
        app.get(format!("/fails/{method}"))
            .await
            .assert_status(status)
            .assert_dont_see("a secret detail")
            .assert_dont_see("the PHP app is down");
    }
}

#[tokio::test]
async fn php_user_is_the_user_logged_in_to_php() {
    let fake = FakeBridge::new(None);
    let app = app(Arc::clone(&fake), PhpBridgeServiceProvider::new());

    app.get("/me")
        .header("cookie", "rust_session=x; php_session=ada")
        .await
        .assert_ok()
        .assert_see("Ada #7");
    app.get("/me")
        .header("cookie", "php_session=bob")
        .await
        .assert_status(401);
    app.get("/maybe")
        .header("cookie", "php_session=bob")
        .await
        .assert_see("guest");
    app.get("/maybe")
        .header("cookie", "php_session=ada")
        .await
        .assert_see("7");
}

#[tokio::test]
async fn php_user_asks_once_per_request() {
    let fake = FakeBridge::new(None);
    let app = app(Arc::clone(&fake), PhpBridgeServiceProvider::new());

    app.get("/twice")
        .header("cookie", "php_session=ada")
        .await
        .assert_see("7 7");

    assert_eq!(fake.user_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn requests_without_cookies_are_guests_without_a_call() {
    let fake = FakeBridge::new(None);
    let app = app(Arc::clone(&fake), PhpBridgeServiceProvider::new());

    app.get("/maybe").await.assert_see("guest");

    assert_eq!(fake.user_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_failing_bridge_fails_the_request_instead_of_making_a_guest() {
    let app = app(FakeBridge::new(None), PhpBridgeServiceProvider::new());

    app.get("/maybe")
        .header("cookie", "php_session=broken")
        .await
        .assert_status(502);
}

#[tokio::test]
async fn the_app_boots_when_the_schema_matches() {
    let app = app(
        FakeBridge::new(Some(health("sha256:abc"))),
        PhpBridgeServiceProvider::expecting("sha256:abc"),
    );

    assert!(app.boot().await.is_ok());
}

#[tokio::test]
async fn the_app_refuses_to_boot_against_another_schema() {
    let app = app(
        FakeBridge::new(Some(health("sha256:new"))),
        PhpBridgeServiceProvider::expecting("sha256:abc"),
    );

    let error = app.boot().await.unwrap_err();

    assert!(
        error.to_string().contains("generated from sha256:abc"),
        "{error}"
    );
}

#[tokio::test]
async fn a_bridge_without_health_skips_the_boot_check() {
    let app = app(
        FakeBridge::new(None),
        PhpBridgeServiceProvider::expecting("sha256:abc"),
    );

    assert!(app.boot().await.is_ok());
}
