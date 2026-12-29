//! `forward_routes` with the prefix `/`: every request no route of the Rust app takes goes to PHP,
//! whatever its method and also under the API prefix (laravel-rust 0.4 gives an app with API routes
//! a JSON 404 of its own there, and its `fallback` takes only GET and HEAD). A test double stands in
//! for the PHP app and records what reaches it.

use std::sync::{Arc, Mutex};

use cognate::forward::forward_routes_with_api_prefix;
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
    configured(reached, "/api", false, |route| {
        forward_routes(route, &["/".to_owned()]);
    })
}

fn configured(
    reached: &Reached,
    api_prefix: &'static str,
    custom_fallback: bool,
    register: impl FnOnce(&mut laravel::routing::Router) + 'static,
) -> Application {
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
        .with_routing(move |routing, _| {
            if api_prefix != "/api" {
                routing.api_prefix(api_prefix);
            }
            routing
                .routes(register)
                .web(|route| {
                    route.get("/here", || async { "from Rust" });
                })
                .api(move |route| {
                    route.get("/here", || async { "from Rust's API" });
                    if custom_fallback {
                        route.fallback(|| async { "native API fallback" });
                    }
                });
        })
        .create()
}

#[tokio::test]
async fn every_method_no_route_takes_reaches_php() {
    let reached = Reached::default();
    let app = app(&reached);

    let paths = [
        "/",
        "/elsewhere?page=2",
        "/a/deeper/path",
        "/api",
        "/api/elsewhere?page=2",
        "/api/a/deeper/path",
    ];
    assert_forwarded(&app, &reached, &paths).await;
}

const METHODS: [&str; 7] = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"];

async fn assert_forwarded(app: &Application, reached: &Reached, paths: &[&str]) {
    for &path in paths {
        for method in METHODS {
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

/// The framework reads 2 MiB of a body and 16 MiB of a multipart one, and a forward has its own limit.
#[tokio::test]
async fn a_large_body_reaches_php_whole() {
    let reached = Reached::default();
    let prefixes = ["/panel".to_owned(), "/exact$".to_owned()];
    let some = configured(&reached, "/api", false, move |route| {
        forward_routes(route, &prefixes);
    });
    let all = app(&reached);

    for (app, path) in [
        (&some, "/panel"),
        (&some, "/panel/upload"),
        (&some, "/exact"),
        (&all, "/panel/upload"),
        (&all, "/api/upload"),
    ] {
        for media in [
            "multipart/form-data; boundary=x",
            "application/octet-stream",
        ] {
            for size in [3 << 20, 17 << 20] {
                let sent = "a".repeat(size);
                let response = app
                    .request(Method::POST, path)
                    .header("content-type", media)
                    .body(sent)
                    .await;
                let case = format!("{path}, {media}, {size} bytes");
                assert_eq!(response.status().as_u16(), 202, "{case}");
                let reached = std::mem::take(&mut *reached.lock().unwrap());
                assert_eq!(reached.len(), 1, "{case}");
                assert_eq!(reached[0].2.len(), size, "{case}");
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

#[tokio::test]
async fn a_root_forward_preserves_native_routes_and_method_negotiation() {
    let reached = Reached::default();
    let app = configured(&reached, "/api", false, |route| {
        let prefixes = ["/here", "/$", "/", "/api/here", "/here", "/"].map(str::to_owned);
        forward_routes(route, &prefixes);
        route.get("/", || async { "home" });
        route.get("/missing", || async { laravel::abort(404) });
        route.get("/files/{*name}", || async { "file" });
    });

    assert_eq!(app.get("/").await.text(), "home");
    assert_eq!(app.get("/files/a/b").await.text(), "file");
    assert_eq!(app.get("/missing").await.status().as_u16(), 404);
    for path in ["/", "/here", "/api/here", "/files/a/b"] {
        let head = app.request(Method::HEAD, path).await;
        assert_eq!(head.status().as_u16(), 200, "{path}");
        for method in ["POST", "PUT", "PATCH", "DELETE", "OPTIONS"] {
            let status = if method == "OPTIONS" { 200 } else { 405 };
            let response = app
                .request(Method::from_bytes(method.as_bytes()).unwrap(), path)
                .await;
            assert_eq!(response.status().as_u16(), status, "{path}");
            assert_eq!(response.header("allow"), Some("GET, HEAD"), "{path}");
        }
    }
    assert!(reached.lock().unwrap().is_empty());
    assert_eq!(app.get("/elsewhere").await.status().as_u16(), 202);
    assert_eq!(reached.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_native_root_wildcard_still_owns_its_paths() {
    let reached = Reached::default();
    let app = configured(&reached, "/api", false, |route| {
        forward_routes(route, &["/".to_owned()]);
        route.get("/{*rest}", || async { "native" });
    });

    assert_eq!(app.get("/elsewhere").await.text(), "native");
    let response = app.request(Method::PUT, "/api/elsewhere").await;
    assert_eq!(response.status().as_u16(), 405);
    assert!(reached.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_grouped_root_forward_stays_under_its_prefix() {
    let reached = Reached::default();
    let app = configured(&reached, "/api", false, |route| {
        route.prefix("/panel").group(|route| {
            forward_routes(route, &["/".to_owned()]);
        });
    });

    for path in ["/", "/api/elsewhere", "/outside"] {
        assert_eq!(app.get(path).await.status().as_u16(), 404, "{path}");
    }
    assert!(reached.lock().unwrap().is_empty());
    for path in ["/panel", "/panel/a/b", "/panel/api/items"] {
        let response = app.request(Method::PATCH, path).await;
        assert_eq!(response.status().as_u16(), 202, "{path}");
    }
    assert_eq!(reached.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn a_custom_api_prefix_forwards_past_the_frameworks_automatic_404() {
    let reached = Reached::default();
    let app = configured(&reached, "/v2", false, |route| {
        forward_routes_with_api_prefix(route, &["/".to_owned()], "/v2");
    });

    assert_eq!(app.get("/v2/here").await.text(), "from Rust's API");
    assert!(reached.lock().unwrap().is_empty());
    let paths = ["/v2", "/v2/a/b?page=2", "/api", "/api/elsewhere", "/"];
    assert_forwarded(&app, &reached, &paths).await;
}

#[tokio::test]
async fn an_applications_api_fallback_keeps_its_own_method_rules() {
    for prefix in ["/api", "/v2"] {
        let reached = Reached::default();
        let app = configured(&reached, prefix, true, move |route| {
            let prefixes = ["/".to_owned()];
            if prefix == "/api" {
                forward_routes(route, &prefixes);
            } else {
                forward_routes_with_api_prefix(route, &prefixes, prefix);
            }
        });

        for path in [prefix.to_owned(), format!("{prefix}/a/b")] {
            for method in METHODS {
                let response = app
                    .request(Method::from_bytes(method.as_bytes()).unwrap(), &path)
                    .await;
                let status = if matches!(method, "GET" | "HEAD") {
                    200
                } else {
                    404
                };
                assert_eq!(response.status().as_u16(), status, "{method} {path}");
                if method == "GET" {
                    assert_eq!(response.text(), "native API fallback", "{path}");
                }
            }
        }
        assert!(reached.lock().unwrap().is_empty());
        assert_forwarded(&app, &reached, &["/", "/outside"]).await;
    }
}

#[tokio::test]
async fn overlapping_exact_and_tree_prefixes_are_registered_once() {
    let reached = Reached::default();
    let app = configured(&reached, "/api", false, |route| {
        let prefixes = ["/$", "/$", "/docs$", "/docs", "/docs", "/one$"].map(str::to_owned);
        forward_routes(route, &prefixes);
    });

    for path in ["/one/more", "/outside", "/docs2"] {
        assert_eq!(app.get(path).await.status().as_u16(), 404, "{path}");
    }
    assert!(reached.lock().unwrap().is_empty());
    assert_forwarded(&app, &reached, &["/", "/one", "/docs", "/docs/a/b"]).await;
}
