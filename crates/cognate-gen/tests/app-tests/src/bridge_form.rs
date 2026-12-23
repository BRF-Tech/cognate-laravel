//! A form PHP would refuse, in an app whose web routes keep PHP's session through the bridge: the
//! golden bridge-app with a stand-in for the PHP side. The messages reach the page the browser goes
//! back to, or the answer says they can't.

use std::sync::Arc;

use bridge_app::configure;
use cognate::protocol::{
    AUDIENCE_RUST, HEADER_COGNATE_DIRECTIVE, HEADER_COGNATE_DIRECTIVE_SIGNATURE,
    HEADER_COGNATE_NONCE, HEADER_COGNATE_REPLAYABLE, SigningKey, flash_reroute_directive,
};
use cognate::{
    BridgeError, BridgeFuture, CallOptions, PhpBridge, PreviousUrl, SessionSettings,
    SessionTouched,
};
use laravel::http::Method;
use laravel::testing::MakesHttpRequests;
use serde_json::{Value, json};

const APP_KEY: &str = "base64:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const TOKEN: &str = "tttttttttttttttttttttttttttttttttttttttt";
const NONCE: &str = "00112233445566778899aabbccddeeff";
const OWN: &str = "http://localhost/notes/new";
const LIST: &str = "http://localhost/notes/list";
const OTHER: &str = "http://localhost/panel/notes";

struct Php;

impl PhpBridge for Php {
    fn call_with<'a>(
        &'a self,
        _: &'a str,
        _: &'a str,
        _: Value,
        _: CallOptions,
    ) -> BridgeFuture<'a, Value> {
        Box::pin(async { Err(BridgeError::Unsupported("call_with")) })
    }

    fn session_touch<'a>(
        &'a self,
        _: &'a str,
        _: Option<PreviousUrl>,
        _: bool,
    ) -> BridgeFuture<'a, SessionTouched> {
        Box::pin(async {
            Ok(SessionTouched {
                id: Some("i".repeat(40)),
                token: Some(TOKEN.to_owned()),
                config: Some(SessionSettings {
                    cookie: "php_session".to_owned(),
                    lifetime: 120,
                    expire_on_close: false,
                    path: Some("/".to_owned()),
                    domain: None,
                    secure: None,
                    http_only: true,
                    same_site: Some("lax".to_owned()),
                    partitioned: false,
                }),
                xsrf: true,
                ..SessionTouched::default()
            })
        })
    }
}

fn app() -> laravel::Application {
    configure()
        .for_testing(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../golden/bridge-app"
        ))
        .with_envs([
            ("APP_KEY", APP_KEY),
            ("APP_DEBUG", "false"),
            ("QUEUE_CONNECTION", "sync"),
            ("CACHE_STORE", "memory"),
            ("SESSION_DRIVER", "memory"),
            ("SESSION_COOKIE", "own_session"),
            ("COGNATE_BRIDGE_URL", "http://127.0.0.1:9"),
        ])
        .with_services(|app| {
            app.singleton_as(|_| async { Ok(Arc::new(Php) as Arc<dyn PhpBridge>) });
        })
        .create()
}

#[derive(Clone, Copy, PartialEq)]
enum Sent {
    /// By the browser itself.
    Bare,
    /// By the connector, which holds the body or doesn't.
    Held,
    Streamed,
}

#[laravel::test(app = app)]
async fn a_refused_form_keeps_its_messages_or_goes_to_php(app: laravel::Application) {
    let get = |cookies: &str| {
        app.request(Method::GET, "/notes/new")
            .header("host", "localhost")
            .header("accept", "text/html")
            .header("cookie", cookies.to_owned())
    };
    let page = get("").await;
    assert_eq!(page.status().as_u16(), 200);
    let cookies = |headers: &laravel::http::HeaderMap| {
        headers
            .get_all("set-cookie")
            .iter()
            .map(|v| v.to_str().unwrap().split(';').next().unwrap().to_owned())
            .collect::<Vec<_>>()
            .join("; ")
    };
    let first = cookies(page.headers());
    // Another tab: another page of this app after the form's.
    let list = app
        .request(Method::GET, "/notes/list")
        .header("host", "localhost")
        .header("accept", "text/html")
        .header("cookie", first.clone())
        .await;
    assert_eq!(list.status().as_u16(), 200);

    let key = SigningKey::peer(APP_KEY, AUDIENCE_RUST).unwrap();
    let (directive, signature) = flash_reroute_directive(&key, NONCE).unwrap();
    for (path, body, referer, sent, want) in [
        ("/notes", "title=short", Some(OTHER), Sent::Bare, 200),
        ("/notes", "title=too+long", Some(OWN), Sent::Bare, 302),
        ("/notes", "title=too+long", Some(OWN), Sent::Held, 302),
        ("/notes", "title=too+long", Some(LIST), Sent::Bare, 302),
        ("/notes", "title=too+long", Some(OTHER), Sent::Bare, 501),
        ("/notes", "title=too+long", Some(OTHER), Sent::Held, 409),
        ("/notes", "title=too+long", Some(OTHER), Sent::Streamed, 501),
        ("/notes", "title=too+long", None, Sent::Bare, 501),
        ("/notes", "title=too+long", None, Sent::Held, 409),
        ("/notes/stages", "title=", Some(OTHER), Sent::Held, 409),
        // The first validation passed: what ran after it may have written something.
        ("/notes/stages", "title=x", Some(OTHER), Sent::Held, 501),
        ("/notes/stages", "title=x", Some(OWN), Sent::Held, 302),
    ] {
        let case = format!("{path} {body} {referer:?}");
        let mut request = app
            .request(Method::POST, path)
            .header("host", "localhost")
            .header("accept", "text/html")
            .header("content-type", "application/x-www-form-urlencoded")
            .header("x-csrf-token", TOKEN)
            .header("cookie", first.clone())
            .body(body.to_owned());
        if let Some(referer) = referer {
            request = request.header("referer", referer);
        }
        if sent != Sent::Bare {
            request = request.header(HEADER_COGNATE_NONCE, NONCE);
        }
        if sent == Sent::Held {
            request = request.header(HEADER_COGNATE_REPLAYABLE, "1");
        }
        let response = request.await;
        assert_eq!(response.status().as_u16(), want, "{case}");
        let header = |name: &str| response.headers().get(name).map(|v| v.to_str().unwrap());
        if want == 409 {
            assert_eq!(header(HEADER_COGNATE_DIRECTIVE), Some(&*directive), "{case}");
            assert_eq!(
                header(HEADER_COGNATE_DIRECTIVE_SIGNATURE),
                Some(&*signature),
                "{case}"
            );
        } else {
            assert_eq!(header(HEADER_COGNATE_DIRECTIVE), None, "{case}");
        }
        if want != 302 {
            assert!(response.session("errors").is_none(), "{case}");
            continue;
        }
        assert_eq!(header("location"), referer, "{case}");
        let (field, message) = if path == "/notes" {
            ("title", "The title field must not be greater than 5 characters.")
        } else {
            ("body", "The body field is required.")
        };
        let errors = response.session("errors").expect("errors");
        assert!(errors.to_string().contains(message), "{case}: {errors}");
        assert!(errors.to_string().contains(field), "{case}: {errors}");
        // The form's page has them, and the page after it doesn't.
        let page = get(&first).await;
        assert_eq!(page.status().as_u16(), 200, "{case}");
        assert!(get(&first).await.session("errors").is_none(), "{case}");
    }

    let refused = app
        .request(Method::POST, "/notes")
        .header("host", "localhost")
        .header("accept", "application/json")
        .header("content-type", "application/x-www-form-urlencoded")
        .header("x-csrf-token", TOKEN)
        .header("cookie", first)
        .body("title=".to_owned())
        .await;
    assert_eq!(refused.status().as_u16(), 422);
    assert_eq!(
        serde_json::from_str::<Value>(&refused.text()).unwrap()["errors"],
        json!({"title": ["The title field is required."]})
    );
}
