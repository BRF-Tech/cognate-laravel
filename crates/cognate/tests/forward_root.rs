//! `forward_routes` with the prefix `/`: every request no route of the Rust app takes goes to PHP,
//! whatever its method and also under the API prefix (laravel-rust 0.4 gives an app with API routes
//! a JSON 404 of its own there, and its `fallback` takes only GET and HEAD). A test double stands in
//! for the PHP app and records what reaches it.

use std::sync::{Arc, Mutex};

use cognate::{
    BridgeError, BridgeFuture, CallOptions, ForwardRequest, ForwardResponse, PhpBridge,
    PhpBridgeServiceProvider, forward_routes,
};
use http_body_util::{BodyExt, Full};
use laravel::Application;
use laravel::config::Env;
use laravel::http::Method;
use laravel::testing::prelude::*;
use serde_json::Value;

/// A public test key.
const APP_KEY: &str = "base64:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

/// What reached PHP: method, path with its query, body.
type Reached = Arc<Mutex<Vec<(String, String, String)>>>;

struct Php(Reached);

impl PhpBridge for Php {
    fn call_with<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: Value,
        _: CallOptions,
    ) -> BridgeFuture<'a, Value> {
        Box::pin(async { Err(BridgeError::Unsupported("call")) })
    }

    fn forward(&self, request: ForwardRequest) -> BridgeFuture<'_, ForwardResponse> {
        Box::pin(async move {
            let (parts, body) = request.into_parts();
            let body = body
                .collect()
                .await
                .map_err(|error| BridgeError::Transport(error.to_string()))?
                .to_bytes();
            self.0.lock().unwrap().push((
                parts.method.to_string(),
                parts.uri.path_and_query().unwrap().to_string(),
                String::from_utf8_lossy(&body).into_owned(),
            ));
            Ok(http::Response::builder()
                .status(202)
                .header("x-answered-by", "php")
                .body(cognate::forward::body(Full::new(
                    bytes::Bytes::from_static(b"from PHP"),
                )))
                .unwrap())
        })
    }
}

/// An app with a web route, an API route and `/` forwarded, as a hand-written configuration has it.
fn app(reached: &Reached) -> Application {
    let reached = Arc::clone(reached);
    Application::configure()
        .replace_env(Env::from_iter([
            ("APP_KEY", APP_KEY),
            ("COGNATE_BRIDGE_URL", "http://127.0.0.1:9"),
        ]))
        .with_providers(|providers| {
            providers.add(PhpBridgeServiceProvider::new());
        })
        .with_services(move |app| {
            let reached = Arc::clone(&reached);
            app.singleton_as(move |_| {
                let php = Arc::new(Php(Arc::clone(&reached)));
                async move { Ok(php as Arc<dyn PhpBridge>) }
            });
        })
        .with_routing(|routing, _| {
            routing
                .web(|route| {
                    route.get("/here", || async { "from Rust" });
                })
                .api(|route| {
                    route.get("/here", || async { "from Rust's API" });
                })
                .routes(|route| forward_routes(route, &["/".to_owned()]));
        })
        .create()
}

#[tokio::test]
async fn every_method_no_route_takes_reaches_php() {
    let reached = Reached::default();
    let app = app(&reached);

    for path in [
        "/",
        "/elsewhere?page=2",
        "/a/deeper/path",
        "/api",
        "/api/elsewhere?page=2",
        "/api/a/deeper/path",
    ] {
        for method in ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"] {
            for accept in ["application/json", "text/html,application/xhtml+xml"] {
                let sent = if matches!(method, "POST" | "PUT" | "PATCH") {
                    r#"{"a":1}"#
                } else {
                    ""
                };
                let mut request = app
                    .request(Method::from_bytes(method.as_bytes()).unwrap(), path)
                    .header("accept", accept);
                if !sent.is_empty() {
                    request = request
                        .header("content-type", "application/json")
                        .body(sent);
                }
                let response = request.await;
                let case = format!("{method} {path} ({accept})");
                assert_eq!(response.status().as_u16(), 202, "{case}");
                assert_eq!(response.header("x-answered-by"), Some("php"), "{case}");
                if method != "HEAD" {
                    assert_eq!(response.text(), "from PHP", "{case}");
                }
                assert_eq!(
                    std::mem::take(&mut *reached.lock().unwrap()),
                    [(method.to_owned(), path.to_owned(), sent.to_owned())],
                    "{case}"
                );
            }
        }
    }
}

#[tokio::test]
async fn the_apps_own_routes_stay_in_rust() {
    let reached = Reached::default();
    let app = app(&reached);

    for (path, body) in [("/here", "from Rust"), ("/api/here", "from Rust's API")] {
        let response = app.get(path).await;
        assert_eq!(response.status().as_u16(), 200, "{path}");
        assert_eq!(response.text(), body, "{path}");
    }

    assert!(reached.lock().unwrap().is_empty());
}
