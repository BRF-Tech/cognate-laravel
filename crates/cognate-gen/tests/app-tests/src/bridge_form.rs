//! A form PHP would refuse, in an app whose web routes keep PHP's session through the bridge: the
//! golden bridge-app with a stand-in for the PHP side. The messages and the input go to PHP's session
//! with the request's one save, or the answer says they can't.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use bridge_app::configure;
use cognate::protocol::{
    HEADER_COGNATE_DIRECTIVE, HEADER_COGNATE_NONCE, HEADER_COGNATE_REPLAYABLE,
};
use cognate::{
    BridgeError, BridgeFuture, CallOptions, PhpBridge, PreviousUrl, SessionAsk, SessionSettings,
    SessionTouched, SessionVisitor, SessionWritten,
};
use laravel::http::{Method, Next, Request, Response, middleware};
use laravel::testing::MakesHttpRequests;
use serde_json::{Value, json};

const APP_KEY: &str = "base64:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const TOKEN: &str = "tttttttttttttttttttttttttttttttttttttttt";
const NONCE: &str = "00112233445566778899aabbccddeeff";
const OWN: &str = "http://localhost/notes/new";
const LIST: &str = "http://localhost/notes/list";
const OTHER: &str = "http://localhost/panel/notes";
const OUTSIDE: &str = "https://outside.example.test/form?via=other";
/// The page PHP's session saw last.
const BEFORE: &str = "http://localhost/panel/before";

/// The browser whose touch PHP answers with a pending flash nobody asked it to look for.
const PENDING: &str = "pending";

/// The browser whose pages take a while.
const SLOW: &str = "slow";

/// The browser whose touch finds PHP's cookie with a new name.
const RENAMED: &str = "renamed";

/// The browser whose touch finds no PHP.
const AWAY: &str = "away";

/// The browser of the other test, which runs beside the first one: `ASKED` leaves it out.
const OTHER_TEST: &str = "another test";

fn in_the_other_test(agent: &str) -> bool {
    [OTHER_TEST, SLOW, RENAMED].contains(&agent)
}

/// What each request asked of PHP's session: whether a touch held it, and what a close wrote.
#[derive(Debug, Clone, PartialEq)]
enum Asked {
    Touch(bool),
    Close(Vec<Value>),
}

static ASKED: Mutex<Vec<Asked>> = Mutex::new(Vec::new());

fn asked() -> Vec<Asked> {
    std::mem::take(&mut ASKED.lock().unwrap())
}

/// How many requests came as far as their handler.
static RAN: AtomicUsize = AtomicUsize::new(0);

/// The last of the `web` group's middleware.
#[middleware]
async fn before_the_handler(request: Request, next: Next) -> laravel::Result<Response> {
    let agent = request.header("user-agent").unwrap_or_default();
    if !in_the_other_test(agent) {
        RAN.fetch_add(1, Ordering::SeqCst);
    }
    if agent == SLOW {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }
    Ok(next.run(request).await)
}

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

    fn session_close<'a>(
        &'a self,
        _: &'a str,
        ops: Vec<Value>,
        _: Option<PreviousUrl>,
        _: SessionVisitor,
        seen: Option<Vec<String>>,
    ) -> BridgeFuture<'a, SessionWritten> {
        assert_eq!(seen, Some(vec!["status".to_owned()]));
        ASKED.lock().unwrap().push(Asked::Close(ops));
        Box::pin(async {
            Ok(SessionWritten {
                id: Some("i".repeat(40)),
                token: Some(TOKEN.to_owned()),
                ..SessionWritten::default()
            })
        })
    }

    fn session_touch_user<'a>(
        &'a self,
        _: &'a str,
        _: Option<PreviousUrl>,
        _: bool,
        visitor: SessionVisitor,
        ask: SessionAsk<'a>,
    ) -> BridgeFuture<'a, SessionTouched> {
        if visitor.user_agent == PENDING {
            return Box::pin(async {
                Ok(SessionTouched {
                    flash_pending: true,
                    ..SessionTouched::default()
                })
            });
        }
        if visitor.user_agent == AWAY {
            return Box::pin(async { Err(BridgeError::Transport("no PHP".to_owned())) });
        }
        if !in_the_other_test(&visitor.user_agent) {
            ASKED.lock().unwrap().push(Asked::Touch(ask.hold));
        }
        let previous_url = ask.read_previous.then(|| BEFORE.to_owned());
        let cookie = if visitor.user_agent == RENAMED {
            "new_session"
        } else {
            "php_session"
        };
        Box::pin(async move {
            Ok(SessionTouched {
                id: Some("i".repeat(40)),
                token: Some(TOKEN.to_owned()),
                config: Some(SessionSettings {
                    cookie: cookie.to_owned(),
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
                flash_seen: Some(vec!["status".to_owned()]),
                previous_url,
                ..SessionTouched::default()
            })
        })
    }
}

fn app() -> laravel::Application {
    app_with("own_session")
}

/// PHP answers after the app has started, with the name the app has taken.
fn same_name_app() -> laravel::Application {
    app_with("php_session")
}

fn app_with(cookie: &str) -> laravel::Application {
    configure()
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(before_the_handler);
            });
        })
        .for_testing(concat!(env!("CARGO_MANIFEST_DIR"), "/../golden/bridge-app"))
        .with_envs([
            ("APP_KEY", APP_KEY),
            ("APP_DEBUG", "false"),
            ("QUEUE_CONNECTION", "sync"),
            ("CACHE_STORE", "memory"),
            ("SESSION_DRIVER", "memory"),
            ("COGNATE_SESSION_COOKIE", cookie),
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
async fn a_refused_form_leaves_its_messages_in_php_s_session(app: laravel::Application) {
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

    // A page that reads is touched and saved at once.
    assert_eq!(asked(), [Asked::Touch(false), Asked::Touch(false)]);
    assert_eq!(RAN.swap(0, Ordering::SeqCst), 2);

    for (path, body, referer, sent, want) in [
        ("/notes", "title=short", Some(OTHER), Sent::Bare, 200),
        ("/notes", "title=too+long", Some(OWN), Sent::Bare, 302),
        ("/notes", "title=too+long", Some(OWN), Sent::Held, 302),
        ("/notes", "title=too+long", Some(LIST), Sent::Bare, 302),
        ("/notes", "title=too+long", Some(OTHER), Sent::Bare, 302),
        ("/notes", "title=too+long", Some(OTHER), Sent::Held, 302),
        // Another site, too.
        ("/notes", "title=too+long", Some(OUTSIDE), Sent::Bare, 302),
        // PHP's session names the page before it.
        ("/notes", "title=too+long", None, Sent::Bare, 302),
        ("/notes", "title=too+long", None, Sent::Streamed, 302),
        ("/notes", "title=too+long", None, Sent::Held, 302),
        ("/notes/stages", "title=x", None, Sent::Held, 302),
        ("/notes/stages", "title=x", Some(OTHER), Sent::Held, 302),
        ("/notes/stages", "title=x", Some(OWN), Sent::Held, 302),
        // Into the error bag the form names.
        (
            "/notes?_error_bag=note",
            "title=too+long",
            Some(OWN),
            Sent::Bare,
            302,
        ),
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
        // This app answers it, behind the connector too.
        assert_eq!(header(HEADER_COGNATE_DIRECTIVE), None, "{case}");
        // None of it stays in this app's own session.
        assert!(response.session("errors").is_none(), "{case}");
        let asked = asked();
        if want != 302 {
            // Saved once.
            assert_eq!(
                asked,
                [Asked::Touch(true), Asked::Close(Vec::new())],
                "{case}"
            );
            continue;
        }
        assert_eq!(header("location"), referer.or(Some(BEFORE)), "{case}");
        assert!(
            response
                .text()
                .contains(&format!("url='{}'", referer.unwrap_or(BEFORE))),
            "{case}"
        );
        let bag = if path.contains("_error_bag") {
            "note"
        } else {
            "default"
        };
        let mut input = json!({"title": body.split_once('=').unwrap().1.replace('+', " ")});
        if bag == "note" {
            input["_error_bag"] = json!(bag);
        }
        let (field, message) = if path.starts_with("/notes/stages") {
            ("body", "The body field is required.")
        } else {
            (
                "title",
                "The title field must not be greater than 5 characters.",
            )
        };
        let [Asked::Touch(true), Asked::Close(mut ops)] = <[Asked; 2]>::try_from(asked).unwrap()
        else {
            panic!("{case}")
        };
        ops.sort_by_key(|op| op["op"].to_string());
        assert_eq!(
            ops,
            [
                json!({"op": "errors", "bag": bag, "values": {field: [message]}}),
                json!({"op": "input", "values": input, "refused": ["current_password", "password", "password_confirmation"]}),
            ],
            "{case}"
        );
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

    // Every page renews `XSRF-TOKEN`, as in PHP: otherwise the cookie ends before the session does.
    let mut kept = None;
    for (agent, has) in [("quick", false), ("quick", true)] {
        asked();
        let mut request = app
            .request(Method::GET, "/notes/list")
            .header("host", "localhost")
            .header("accept", "text/html")
            .header("user-agent", agent);
        if has {
            request = request.header("cookie", kept.clone().expect("the first page sends it"));
        }
        let page = request.await;
        assert_eq!(page.status().as_u16(), 200);
        assert_eq!(asked(), [Asked::Touch(false)]);
        let token = page.cookie("XSRF-TOKEN");
        assert_eq!(token.as_deref(), Some(TOKEN), "{agent}, has it: {has}");
        // As the browser keeps it, encrypted.
        kept = kept.or_else(|| {
            let cookies = page.headers().get_all("set-cookie");
            cookies
                .iter()
                .filter_map(|cookie| cookie.to_str().ok()?.split(';').next())
                .find(|cookie| cookie.starts_with("XSRF-TOKEN="))
                .map(str::to_owned)
        });
    }

    // The page doesn't run without its flash. The status alone doesn't say so: without a session the CSRF
    // middleware fails too, after the handler.
    RAN.store(0, Ordering::SeqCst);
    let pending = app
        .request(Method::GET, "/notes/list")
        .header("host", "localhost")
        .header("accept", "text/html")
        .header("user-agent", PENDING)
        .await;
    assert_eq!(pending.status().as_u16(), 500);
    assert_eq!(
        RAN.load(Ordering::SeqCst),
        0,
        "the page ran without its flash"
    );
}

/// Never two cookies of one name, whose form would answer 419, and none before PHP has said how its own is called.
#[laravel::test(app = same_name_app)]
async fn only_php_s_cookie_has_its_name(app: laravel::Application) {
    for (agent, status, phps) in [
        (AWAY, 502, None),
        (OTHER_TEST, 200, Some("i".repeat(40))),
        (AWAY, 502, None),
    ] {
        let page = app
            .request(Method::GET, "/notes/new")
            .header("host", "localhost")
            .header("accept", "text/html")
            .header("user-agent", agent)
            .await;
        assert_eq!(page.status().as_u16(), status, "{agent}");
        let cookies = page.headers().get_all("set-cookie").iter();
        let sessions = cookies.filter(|c| c.to_str().is_ok_and(|c| c.starts_with("php_session=")));
        assert_eq!(sessions.count(), usize::from(phps.is_some()), "{agent}");
        assert_eq!(page.cookie("php_session"), phps, "{agent}");
    }
    // Another request finds a new name while this one runs.
    let page = |agent: &'static str| {
        app.request(Method::GET, "/notes/new")
            .header("host", "localhost")
            .header("accept", "text/html")
            .header("user-agent", agent)
    };
    let (slow, _) = tokio::join!(async { page(SLOW).await }, async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        page(RENAMED).await
    });
    let cookies = slow.headers().get_all("set-cookie").iter();
    let sessions: Vec<_> = cookies
        .filter(|c| c.to_str().is_ok_and(|c| c.starts_with("php_session=")))
        .collect();
    assert_eq!(sessions.len(), 1, "{sessions:?}");
    assert_eq!(slow.cookie("php_session"), Some("i".repeat(40)));
}
