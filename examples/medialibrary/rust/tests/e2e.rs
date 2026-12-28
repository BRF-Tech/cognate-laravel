//! End to end against the example's running PHP app (`examples/medialibrary/e2e.sh` starts it and
//! sets `COGNATE_BRIDGE_E2E_PHP_URL`). Without that variable, the tests pass without doing anything.

#[path = "support/php_http.rs"]
mod php_http;

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cognate::{BridgeConfig, BridgeError, CallOptions, HttpBridge, PhpBridge};
use laravel::Application;
use laravel::axum::http::Method;
use laravel::config::Env;
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use medialibrary_example::php;
use serde_json::{Value, json};

/// The example's seeded user (database/seeders/DatabaseSeeder.php): test credentials only.
const EMAIL: &str = "ada@example.com";
const PASSWORD: &str = "example-password";

fn php_url() -> Option<String> {
    let url = std::env::var("COGNATE_BRIDGE_E2E_PHP_URL")
        .ok()
        .filter(|url| !url.is_empty());
    if url.is_none() {
        eprintln!("COGNATE_BRIDGE_E2E_PHP_URL isn't set: run examples/medialibrary/e2e.sh");
    }
    url
}

fn app_key() -> String {
    std::env::var("APP_KEY").expect("e2e.sh exports the example's test APP_KEY")
}

fn app(url: &str) -> Application {
    let database = std::env::var("DB_DATABASE").expect("e2e.sh exports DB_DATABASE");
    medialibrary_example::configure()
        .replace_env(Env::from_iter([
            ("APP_KEY".to_owned(), app_key()),
            ("APP_ENV".to_owned(), "testing".to_owned()),
            ("DB_CONNECTION".to_owned(), "sqlite".to_owned()),
            ("DATABASE_URL".to_owned(), format!("sqlite://{database}")),
            (
                "SESSION_COOKIE".to_owned(),
                "example_rust_session".to_owned(),
            ),
            ("COGNATE_BRIDGE_URL".to_owned(), url.to_owned()),
            ("COGNATE_BRIDGE_TIMEOUT".to_owned(), "25".to_owned()),
            ("COGNATE_BRIDGE_FORWARD".to_owned(), forwarded().join(",")),
            (
                "COGNATE_BRIDGE_FORWARD_UPLOADS".to_owned(),
                "POST /panel/upload".to_owned(),
            ),
        ]))
        .create()
}

/// What the Rust app forwards to PHP: the example's /panel routes, and Livewire 4's endpoints,
/// whose prefix Livewire derives from APP_KEY (the PHP side's config computes the same).
fn forwarded() -> Vec<String> {
    let hash = cognate::protocol::sha256_hex(format!("{}livewire-endpoint", app_key()).as_bytes());
    vec!["/panel".to_owned(), format!("/livewire-{}", &hash[..8])]
}

/// `name=value` of each `Set-Cookie`, as a browser sends them back.
fn set_cookies(response: &TestResponse) -> BTreeMap<String, String> {
    response
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .filter_map(|value| value.split(';').next())
        .filter_map(|pair| pair.split_once('='))
        .map(|(name, value)| (name.trim().to_owned(), value.trim().to_owned()))
        .collect()
}

/// The text between `before` and the next `after`.
fn between<'a>(text: &'a str, before: &str, after: &str) -> &'a str {
    text.split(before)
        .nth(1)
        .and_then(|rest| rest.split(after).next())
        .unwrap_or_else(|| panic!("`{before}` not found in {text}"))
}

/// The path and query of a URL or a path: Livewire writes its URLs with `url()`.
fn path_of(url: &str) -> String {
    let url = html_unescape(url);
    match url.split_once("://") {
        Some((_, rest)) => rest
            .find('/')
            .map_or_else(|| "/".to_owned(), |slash| rest[slash..].to_owned()),
        None => url,
    }
}

fn html_unescape(text: &str) -> String {
    text.replace("&quot;", "\"")
        .replace("&#039;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// A client of its own, with the same timeout as the app's: shorter than FrankenPHP's
/// `max_execution_time` (30 s), and long enough for a cold PHP worker on a busy CI machine.
fn bridge(url: &str) -> HttpBridge {
    let mut config = BridgeConfig::new(url);
    config.timeout = Duration::from_secs(25);
    HttpBridge::new(config, &app_key()).unwrap()
}

fn cookie_header(cookies: &BTreeMap<String, String>) -> String {
    cookies
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join("; ")
}

fn unique(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{prefix}-{}-{nanos}", std::process::id())
}

/// Waits up to 60 seconds for callbacks to reach the example's served Rust app (e2e.sh runs it,
/// and a PHP queue worker), and returns the data of the first one `pick` accepts. The served app
/// lists what it recorded at `GET /callbacks/{name}`; the test app shares its database.
async fn callback_received(app: &Application, name: &str, pick: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..300 {
        let listed = app.get(format!("/callbacks/{name}")).await;
        listed.assert_ok();
        if let Some(found) = listed
            .json()
            .as_array()
            .unwrap()
            .iter()
            .find(|callback| pick(callback))
        {
            return found.clone();
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    panic!("no matching `{name}` callback reached the Rust app");
}

fn callbacks_served() -> bool {
    let served = std::env::var_os("COGNATE_BRIDGE_E2E_CALLBACKS").is_some();
    if !served {
        eprintln!(
            "COGNATE_BRIDGE_E2E_CALLBACKS isn't set: e2e.sh serves the Rust app and a queue worker"
        );
    }
    served
}

#[tokio::test]
async fn the_app_boots_against_the_php_app() {
    let Some(url) = php_url() else { return };

    app(&url)
        .boot()
        .await
        .expect("the boot check passes: same protocol and schema digest");

    let health = bridge(&url).health().await.unwrap();
    assert_eq!(health.schema_digest, php::SCHEMA_DIGEST);
    assert_eq!(health.session_cookie, "example_php_session");
    eprintln!(
        "PHP side: {} {} on {}",
        health.php, health.laravel, health.sapi
    );
}

#[tokio::test]
async fn php_user_is_the_user_logged_in_to_php() {
    let Some(url) = php_url() else { return };
    let app = app(&url);
    let cookies = php_http::login(&url, EMAIL, PASSWORD).await;
    let header = cookie_header(&cookies);

    let expected = json!({ "type": "user", "id": 1, "name": "Ada Example", "email": EMAIL });
    // In the `web` group, Laravel Rust's EncryptCookies decrypts the PHP cookie (same APP_KEY).
    app.get("/me")
        .header("cookie", &header)
        .await
        .assert_ok()
        .assert_exact_json(&expected);
    // Outside it, the cookie reaches PhpUser encrypted, and PHP decrypts it.
    app.get("/api/me")
        .header("cookie", &header)
        .await
        .assert_ok()
        .assert_exact_json(&expected);

    app.get("/me").await.assert_status(401);
    app.get("/api/me")
        .header("cookie", "example_php_session=forged")
        .await
        .assert_status(401);
}

#[tokio::test]
async fn media_add_attaches_a_file_through_medialibrary() {
    let Some(url) = php_url() else { return };
    let app = app(&url);
    let name = format!("{}.txt", unique("notes"));
    let inbox = std::env::var("MEDIA_EXAMPLE_INBOX").expect("e2e.sh exports MEDIA_EXAMPLE_INBOX");

    let response = app
        .post("/posts/1/media")
        .header("accept", "application/json")
        // Laravel Rust trims request strings, like Laravel's TrimStrings: no trailing newline.
        .json(json!({ "name": name, "content": "Hello from Laravel Rust" }))
        .await;

    response
        .assert_ok()
        .assert_json_path("media.owner", json!({ "type": "post", "id": 1 }))
        .assert_json_path("media.fileName", &name)
        .assert_json_path("media.mimeType", "text/plain")
        .assert_json_path("media.size", 23)
        .assert_json_path("row.model_type", "post")
        .assert_json_path("row.model_id", 1)
        .assert_json_path("row.collection_name", "attachments")
        .assert_json_path("row.file_name", &name);
    assert!(
        !std::path::Path::new(&inbox).join(&name).exists(),
        "medialibrary moved the file out of the inbox"
    );

    let listed = app.get("/posts/1/media").await;
    listed.assert_ok();
    assert!(
        listed
            .json()
            .as_array()
            .unwrap()
            .iter()
            .any(|media| media["fileName"] == name.as_str()),
        "media.list returns the new file"
    );

    app.post("/posts/1/media")
        .header("accept", "application/json")
        .json(json!({ "name": "../.env", "content": "x" }))
        .await
        .assert_status(422);
}

#[tokio::test]
async fn generated_clients_round_trip_values() {
    let Some(url) = php_url() else { return };
    let bridge = bridge(&url);
    let sample = php::Sample {
        title: "Ünïcode / \"quotes\"".to_owned(),
        visibility: php::Visibility::Unlisted,
        priority: php::Priority::High,
        numbers: vec![1, 2, 3],
        labels: [("tr".to_owned(), "Merhaba".to_owned())]
            .into_iter()
            .collect(),
        history: vec![php::Priority::Low, php::Priority::Normal],
        ratio: 0.5,
        pinned: true,
        published_at: Some("2026-12-02T10:00:00.000+00:00".to_owned()),
        note: None,
    };

    let echoed = php::diagnostics(&bridge)
        .echo(sample.clone())
        .await
        .unwrap();

    assert_eq!(echoed, sample);
}

#[tokio::test]
async fn idempotency_keys_replay_the_first_outcome() {
    let Some(url) = php_url() else { return };
    let bridge = bridge(&url);
    let counter = unique("counter");
    let key = unique("key");

    let client = php::diagnostics(&bridge).with_options(CallOptions::new().idempotency_key(&key));
    let first = client.increment(counter.clone()).await.unwrap();
    let again = client.increment(counter.clone()).await.unwrap();
    let fresh = php::diagnostics(&bridge).increment(counter).await.unwrap();

    assert_eq!(first, again);
    assert_eq!(fresh, first + 1);
}

#[tokio::test]
async fn application_errors_reach_rust_without_their_message() {
    let Some(url) = php_url() else { return };

    let error = php::diagnostics(&bridge(&url)).fail().await.unwrap_err();

    let BridgeError::Application(php_error) = &error else {
        panic!("{error}")
    };
    assert_eq!(
        (php_error.status, php_error.code.as_str()),
        (500, "application_error")
    );
    assert_eq!(php_error.exception.as_deref(), Some("RuntimeException"));
    assert!(php_error.trace_id.is_some());
    let text = error.to_string();
    assert!(
        !text.contains(".env") && !text.contains('/') && !text.contains("Could not open"),
        "{text}"
    );
}

#[tokio::test]
async fn the_real_server_enforces_the_allow_list() {
    let Some(url) = php_url() else { return };

    let error = bridge(&url)
        .call(
            "media",
            "purge",
            json!({ "post": { "type": "post", "id": 1 } }),
        )
        .await
        .unwrap_err();

    assert_eq!(
        (error.status(), error.code()),
        (Some(404), Some("not_exposed"))
    );
}

#[tokio::test]
async fn the_real_server_refuses_unsigned_requests() {
    let Some(url) = php_url() else { return };

    let response = php_http::send(
        &url,
        "GET",
        "/_cognate-bridge/health",
        None,
        &BTreeMap::new(),
    )
    .await;

    assert_eq!(response.status, 404, "{}", response.body);
    assert!(response.body.contains("not_found"), "{}", response.body);

    let forwarded = php_http::send(
        &url,
        "GET",
        "/_cognate-bridge/forward/panel/whoami",
        None,
        &BTreeMap::new(),
    )
    .await;
    assert_eq!(forwarded.status, 404, "{}", forwarded.body);
}

#[tokio::test]
async fn forwarded_requests_reach_php_as_the_browser_sent_them() {
    let Some(url) = php_url() else { return };
    let app = app(&url);

    let whoami = app.get("/panel/whoami?q=hi").await;
    whoami.assert_ok();
    let body = whoami.json();
    assert_eq!(body["ip"], "127.0.0.1", "{body}");
    assert_eq!(body["query"], "hi");
    assert_eq!(body["cognate_headers"], json!([]), "{body}");
    assert!(whoami.header("x-cognate-bridge-signature").is_none());

    // Not forwarded: neither the Rust app nor the PHP app has these routes for it.
    app.get("/whoami").await.assert_status(404);
    app.get("/panelists").await.assert_status(404);

    app.get("/panel/go")
        .await
        .assert_status(302)
        .assert_header_contains("location", "/panel/counter")
        .assert_cookie_present("example_seen");
    app.get("/panel/cached")
        .header("if-none-match", "\"v1\"")
        .await
        .assert_status(304);
    let head = app.request(Method::HEAD, "/panel/counter").await;
    head.assert_ok();
    assert!(head.text().is_empty());
    app.get("/panel/private")
        .await
        .assert_status(302)
        .assert_header_contains("location", "/login");
}

#[tokio::test]
async fn forwarded_downloads_stream_past_the_call_limit() {
    let Some(url) = php_url() else { return };

    let download = app(&url).get("/panel/download").await;

    download.assert_ok();
    let body = download.text();
    assert_eq!(
        body.len(),
        32 * 1024 * 1024,
        "more than COGNATE_BRIDGE_MAX_RESPONSE"
    );
    assert!(body.starts_with("cognate-forward-cognate-forward-"));
}

#[tokio::test]
async fn livewire_and_csrf_work_through_the_rust_app() {
    let Some(url) = php_url() else { return };
    let app = app(&url);

    let page = app.get("/panel/counter").await;
    page.assert_ok();
    let html = page.text();
    let token = between(&html, "name=\"csrf-token\" content=\"", "\"").to_owned();
    let snapshot = html_unescape(between(&html, "wire:snapshot=\"", "\""));
    let cookies = set_cookies(&page);
    assert!(cookies.contains_key("example_php_session"), "{cookies:?}");
    let cookie = cookie_header(&cookies);

    // Livewire's script, from the package's own route (under the forwarded prefix), and its 304.
    let livewire = &forwarded()[1];
    let script_src = path_of(between(&html, "<script src=\"", "\""));
    let update_uri = path_of(between(&html, "data-update-uri=\"", "\""));
    assert!(script_src.starts_with(livewire.as_str()), "{script_src}");
    assert!(update_uri.starts_with(livewire.as_str()), "{update_uri}");
    let script = app.get(&script_src).await;
    script.assert_ok();
    assert!(script.text().len() > 10_000);
    if let Some(modified) = script.header("last-modified") {
        app.get(&script_src)
            .header("if-modified-since", modified)
            .await
            .assert_status(304);
    }

    let update = json!({
        "_token": token,
        "components": [{
            "snapshot": snapshot,
            "updates": {},
            "calls": [{ "path": "", "method": "increment", "params": [] }]
        }]
    });
    // Laravel 13 lets same-origin requests (Sec-Fetch-Site, which the test client sends) through
    // without a token; cross-site, only the session's token passes. The header is forwarded as
    // the browser sent it.
    let response = app
        .post(&update_uri)
        .header("cookie", &cookie)
        .header("sec-fetch-site", "cross-site")
        .header("x-livewire", "1")
        .json(&update)
        .await;
    response.assert_ok();
    let html = response.json()["components"][0]["effects"]["html"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    assert!(html.contains("<span id=\"count\">1</span>"), "{html}");

    // Without the session's token, PHP's CSRF check refuses the update.
    let forged = json!({ "_token": "forged", "components": update["components"].clone() });
    app.post(&update_uri)
        .header("cookie", &cookie)
        .header("sec-fetch-site", "cross-site")
        .header("x-livewire", "1")
        .json(&forged)
        .await
        .assert_status(419);

    // A multipart upload, streamed to PHP's own parser.
    let boundary = "cognate-e2e-boundary";
    let multipart = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"field\"\r\n\r\nkept\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"photo.txt\"\r\nContent-Type: text/plain\r\n\r\nforwarded upload\r\n--{boundary}--\r\n"
    );
    let upload = app
        .post("/panel/upload")
        .header("cookie", &cookie)
        .header("sec-fetch-site", "cross-site")
        .header("x-csrf-token", &token)
        .header(
            "content-type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(multipart.clone())
        .await;
    upload.assert_ok();
    assert_eq!(upload.json()["name"], "photo.txt");
    assert_eq!(upload.json()["size"], 16);
    assert_eq!(upload.json()["field"], "kept");
    assert_eq!(
        upload.json()["sha256"],
        cognate::protocol::sha256_hex(b"forwarded upload")
    );
    app.post("/panel/upload")
        .header("cookie", &cookie)
        .header("sec-fetch-site", "cross-site")
        .header(
            "content-type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(multipart)
        .await
        .assert_status(419);
}

#[tokio::test]
async fn tenant_context_runs_calls_and_forwards_in_the_tenant() {
    let Some(url) = php_url() else { return };
    let app = app(&url);
    let body = unique("note");

    let added = app
        .post("/tenants/acme.localhost/notes")
        .header("accept", "application/json")
        .json(json!({ "body": body }))
        .await;
    added.assert_ok();
    let tenant = &added.json()["tenant"];
    assert_eq!(tenant["name"], "tenant");
    assert_eq!(tenant["id"], "acme");
    assert_eq!(tenant["data"]["database"], "tenant_acme.sqlite");
    assert_eq!(tenant["data"]["driver"], "sqlite");
    assert!(
        tenant["data"].get("password").is_none() && tenant["data"].get("username").is_none(),
        "{tenant}"
    );

    let notes = app.get("/tenants/acme.localhost/notes").await;
    notes.assert_ok();
    assert_eq!(notes.json()["tenant"], "acme");
    assert!(
        notes.json()["notes"]
            .as_array()
            .unwrap()
            .contains(&Value::String(body))
    );

    app.get("/tenants/nowhere.localhost/notes")
        .await
        .assert_status(404);
    app.get("/tenants/acme.localhost/panel/tenant")
        .await
        .assert_ok()
        .assert_exact_json(json!({ "tenant": "acme" }));
    app.get("/panel/tenant")
        .await
        .assert_ok()
        .assert_exact_json(json!({ "tenant": null }));

    // Outside the tenant, the tenant's table isn't there.
    let error = php::notes(&bridge(&url)).all().await.unwrap_err();
    assert_eq!(error.code(), Some("application_error"));
}

#[tokio::test]
async fn generated_adapters_call_the_package() {
    let Some(url) = php_url() else { return };
    let app = app(&url);
    let name = format!("{}.txt", unique("photo"));

    let added = app
        .post("/posts/1/photos")
        .header("accept", "application/json")
        .json(json!({ "name": name, "content": "not really a photo" }))
        .await;

    added.assert_ok();
    assert_eq!(added.json()["file_name"], name.as_str());
    assert_eq!(added.json()["collection_name"], "photos");
    assert_eq!(added.json()["size"], 18);

    let count = php::medialibrary(&bridge(&url))
        .media_count(php::PostRef::new(1), Some("photos".to_owned()))
        .await
        .unwrap();
    assert!(count >= 1);
}

#[tokio::test]
async fn pooled_connections_are_reused() {
    let Some(url) = php_url() else { return };
    let bridge = bridge(&url);

    for _ in 0..20 {
        php::diagnostics(&bridge).ping("pool").await.unwrap();
    }
}

#[tokio::test]
async fn the_real_server_refuses_another_key() {
    let Some(url) = php_url() else { return };
    let other = HttpBridge::new(
        BridgeConfig::new(&url),
        "base64:HyAhIiMkJSYnKCkqKywtLi8wMTIzNDU2Nzg5Ojs8PT4=",
    )
    .unwrap();

    let error = other.health().await.unwrap_err();

    assert_eq!(
        (error.status(), error.code()),
        (Some(401), Some("signature_invalid"))
    );
}

#[tokio::test]
async fn the_real_server_refuses_non_loopback_peers() {
    if php_url().is_none() {
        return;
    }
    let Some(external) = std::env::var("COGNATE_BRIDGE_E2E_EXTERNAL_URL")
        .ok()
        .filter(|url| !url.is_empty())
    else {
        eprintln!("COGNATE_BRIDGE_E2E_EXTERNAL_URL isn't set (Unix socket run): skipped");
        return;
    };

    let error = bridge(&external).health().await.unwrap_err();

    assert_eq!(
        (error.status(), error.code()),
        (Some(403), Some("transport_not_allowed")),
        "{error}"
    );
}

#[tokio::test]
async fn calls_run_as_the_php_user_and_php_policies_decide() {
    let Some(url) = php_url() else { return };
    let app = app(&url);
    let ada = cookie_header(&php_http::login(&url, EMAIL, PASSWORD).await);
    let bob = cookie_header(&php_http::login(&url, "bob@example.com", PASSWORD).await);
    let title = unique("Renamed");

    app.post("/posts/1/title")
        .header("cookie", &ada)
        .header("accept", "application/json")
        .json(json!({ "title": title }))
        .await
        .assert_ok()
        .assert_json_path("title", &title)
        .assert_json_path("by", 1);
    // Bob isn't the author: PHP's PostPolicy says no.
    app.post("/posts/1/title")
        .header("cookie", &bob)
        .header("accept", "application/json")
        .json(json!({ "title": "Bob was here" }))
        .await
        .assert_status(403);
    // A guest never reaches PHP.
    app.post("/posts/1/title")
        .header("accept", "application/json")
        .json(json!({ "title": "x" }))
        .await
        .assert_status(401);

    // Without acting_as the call is a guest, and a method that needs a user refuses it.
    let bridge = bridge(&url);
    assert_eq!(php::account(&bridge).whoami().await.unwrap(), None);
    let error = bridge
        .call(
            "account",
            "renamePost",
            json!({ "post": { "type": "post", "id": 1 }, "title": "x" }),
        )
        .await
        .unwrap_err();
    assert_eq!(
        (error.status(), error.code()),
        (Some(401), Some("unauthenticated"))
    );
}

#[tokio::test]
async fn remember_me_cookies_find_the_user_without_a_session() {
    let Some(url) = php_url() else { return };
    let app = app(&url);
    let cookies = php_http::login_with(&url, EMAIL, PASSWORD, true).await;
    // The browser kept only the remember-me cookie (its session expired).
    let remembered: BTreeMap<String, String> = cookies
        .into_iter()
        .filter(|(name, _)| name.starts_with("remember_web_"))
        .collect();
    assert_eq!(remembered.len(), 1, "the PHP app set a remember-me cookie");

    app.get("/api/me")
        .header("cookie", cookie_header(&remembered))
        .await
        .assert_ok()
        .assert_json_path("id", 1);
    let user = bridge(&url)
        .user(&cookie_header(&remembered))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(user.via.as_deref(), Some("remember"));
}

#[tokio::test]
async fn files_go_to_php_and_come_back() {
    let Some(url) = php_url() else { return };
    let app = app(&url);

    let body = "line one\nline two\n";
    app.post("/files/notes.txt/inspect")
        .body(body)
        .await
        .assert_ok()
        .assert_json_path("name", "notes.txt")
        .assert_json_path("size", body.len())
        .assert_json_path("sha256", cognate::protocol::sha256_hex(body.as_bytes()))
        .assert_json_path("label", "from rust");

    let response = app.get("/exports/report.txt").await;
    response
        .assert_ok()
        .assert_header("content-type", "text/plain")
        .assert_header(
            "content-disposition",
            "attachment; filename=\"report.txt\"; filename*=UTF-8''report%2Etxt",
        );
    assert_eq!(response.text(), "made in PHP\nsent by Rust\n");

    // A streamed response on the PHP side, read whole and checked.
    let download = php::files(&bridge(&url)).report(1000).await.unwrap();
    assert_eq!(download.name, "squares.csv");
    let bytes = download.bytes().await.unwrap();
    assert!(bytes.starts_with(b"n,square\n1,1\n"));
    assert!(bytes.ends_with(b"1000,1000000\n"));
}

#[tokio::test]
async fn a_callback_from_inside_a_call_or_a_forward_is_refused() {
    let Some(url) = php_url() else { return };

    let error = php::files(&bridge(&url)).call_back().await.unwrap_err();
    assert_eq!(
        (error.status(), error.code()),
        (Some(500), Some("reentry_refused"))
    );

    app(&url)
        .get("/panel/callback-now")
        .await
        .assert_status(409)
        .assert_json_path("refused", true);
}

#[tokio::test]
async fn queued_calls_run_on_a_php_worker_and_report_back() {
    let Some(url) = php_url() else { return };
    if !callbacks_served() {
        return;
    }
    let app = app(&url);
    let counter = unique("queued");

    let response = app.post(format!("/jobs/increment/{counter}")).await;
    response.assert_ok().assert_json_path("replayed", false);
    let job = response.json()["job"].as_str().unwrap().to_owned();

    let callback = callback_received(&app, "cognate.job", |callback| {
        callback["id"] == format!("job:{job}:completed").as_str()
    })
    .await;
    let outcome = &callback["data"];
    assert_eq!(outcome["status"], "completed");
    assert_eq!(outcome["result"], 1);
    assert_eq!(outcome["service"], "diagnostics");
}

#[tokio::test]
async fn a_package_event_in_a_forwarded_request_calls_rust_back_from_the_queue() {
    let Some(url) = php_url() else { return };
    if !callbacks_served() {
        return;
    }
    let app = app(&url);

    // medialibrary makes the thumbnail inside the forwarded request; its event fires there.
    let response = app.get("/panel/posts/1/image").await;
    response.assert_ok().assert_json_path("thumb", true);
    let media = response.json()["media"].as_i64().unwrap();

    let callback = callback_received(&app, "media.converted", |callback| {
        callback["data"]["media"]["id"] == media
    })
    .await;
    let data = &callback["data"];
    assert_eq!(data["media"], json!({ "type": "media", "id": media }));
    assert_eq!(data["conversion"], "thumb");
    assert_eq!(data["collection"], "images");
}

#[tokio::test]
async fn a_batch_runs_many_calls_in_one_request() {
    let Some(url) = php_url() else { return };
    let counter = unique("batched");

    let outcomes = bridge(&url)
        .call_batch(
            vec![
                cognate::BatchCall::new("diagnostics", "increment", json!({ "name": counter })),
                cognate::BatchCall::new("media", "purge", json!({})),
                cognate::BatchCall::new("diagnostics", "increment", json!({ "name": counter })),
            ],
            CallOptions::new(),
        )
        .await
        .unwrap();

    assert_eq!(outcomes[0].as_ref().unwrap(), &json!(1));
    assert_eq!(
        outcomes[1].as_ref().unwrap_err().code(),
        Some("not_exposed")
    );
    assert_eq!(outcomes[2].as_ref().unwrap(), &json!(2));
}
