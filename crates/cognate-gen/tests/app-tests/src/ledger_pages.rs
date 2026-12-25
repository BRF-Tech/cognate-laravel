//! Views with anonymous components, slots, `route()` with parameters, `@error` and `old()`, and with
//! relations the handler didn't load: `tests/fixtures/ledger-pages.json` is the pages Laravel answers for the fixture's controller
//! (ledger-pages.php writes it).

use std::collections::BTreeMap;

use laravel::db::{self, AssertSqlSafe};
use laravel::testing::MakesHttpRequests;
use serde_json::Value;

fn copy(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}

fn app() -> laravel::Application {
    app_in("pages", |_| {})
}

pub(crate) fn app_in(name: &str, change: impl Fn(&std::path::Path)) -> laravel::Application {
    // A directory of its own: the test writes to the app's `public`.
    let base = std::env::temp_dir().join(format!("ledger-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let golden = concat!(env!("CARGO_MANIFEST_DIR"), "/../golden/routes-app/resources");
    copy(golden.as_ref(), &base.join("resources"));
    change(&base);
    crate::routes_app_in(&base, &[
        ("APP_NAME", "Ledgers & co"),
        ("APP_URL", "http://localhost"),
        ("DB_CONNECTION", "orders"),
        ("DATABASE_URL", "sqlite::memory:"),
        ("DB_WRITE_URL", ""),
        ("DB_READ_HOSTS", ""),
    ])
}

#[laravel::test(app = app)]
async fn pages_with_components_answer_as_php(app: laravel::Application) -> laravel::Result<()> {
    for sql in [
        "CREATE TABLE barges (id INTEGER PRIMARY KEY, name VARCHAR NOT NULL, created_at DATETIME, updated_at DATETIME)",
        "CREATE TABLE anchors (id INTEGER PRIMARY KEY, barge_id INTEGER NOT NULL, name VARCHAR NOT NULL)",
        "CREATE TABLE ports (id INTEGER PRIMARY KEY, name VARCHAR NOT NULL)",
        "CREATE TABLE barge_port (barge_id INTEGER NOT NULL, port_id INTEGER NOT NULL)",
        "INSERT INTO ports (id, name) VALUES (1, 'Oslo'), (2, 'Bergen')",
        "INSERT INTO barge_port (barge_id, port_id) VALUES (7, 2), (7, 1)",
        "INSERT INTO barges (id, name, created_at) VALUES (7, 'seal''ed', '2024-03-02 21:05:09'), (8, 'bare', '2024-03-02 21:05:09')",
        "INSERT INTO anchors (id, barge_id, name) VALUES (1, 7, 'bow'), (2, 7, 'stern & \"spare\"'), (3, 7, 'kedge')",
        "CREATE TABLE crews (id INTEGER PRIMARY KEY, barge_id INTEGER NOT NULL, name VARCHAR NOT NULL, deleted_at DATETIME)",
        "CREATE TABLE badges (id INTEGER PRIMARY KEY, crew_id INTEGER, giver_id INTEGER NOT NULL)",
        "INSERT INTO crews (id, barge_id, name, deleted_at) WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 31) SELECT i, 7 + i % 2, 'hand ' || i, CASE WHEN i IN (3, 31) THEN '2024-03-02 21:05:09' END FROM n",
        "INSERT INTO badges (id, crew_id, giver_id) VALUES (1, 1, 1), (2, 3, 1), (3, NULL, 3)",
    ] {
        db::default_connection()?
            .query(AssertSqlSafe(sql.to_owned()))
            .unprepared()
            .await?;
    }
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/ledger-pages.json")).unwrap();
    assert_eq!(cases.len(), 32);
    let mut cookies: BTreeMap<String, String> = BTreeMap::new();
    let mut wrong = Vec::new();
    let public = laravel::config().app.public_path("");
    for case in &cases {
        let _ = std::fs::remove_dir_all(&public);
        for (name, text) in case["public"].as_object().unwrap() {
            let file = public.join(name);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text.as_str().unwrap()).unwrap();
        }
        let text = |key: &str| case[key].as_str().unwrap();
        let method: laravel::http::Method = text("method").parse().unwrap();
        let sent: Vec<String> = cookies.iter().map(|(k, v)| format!("{k}={v}")).collect();
        let mut request = app
            .request(method, text("path"))
            .header("host", "localhost")
            .header("accept", "text/html")
            .header("referer", "http://localhost/ledger-form")
            .header("sec-fetch-site", "same-origin")
            .header("cookie", &sent.join("; "));
        if text("method") == "POST" {
            request = request
                .header("content-type", "application/x-www-form-urlencoded")
                .body(text("form").to_owned());
        }
        let response = request.await;
        for cookie in response.headers().get_all("set-cookie") {
            let pair = cookie.to_str().unwrap().split(';').next().unwrap();
            let (name, value) = pair.split_once('=').unwrap();
            cookies.insert(name.to_owned(), value.to_owned());
        }
        let status = response.status().as_u16();
        let (ours, php) = match case.get("location") {
            Some(to) => (
                response
                    .headers()
                    .get("location")
                    .map(|v| v.to_str().unwrap().to_owned())
                    .unwrap_or_default(),
                to.as_str().unwrap(),
            ),
            // Laravel's own error page: its status only.
            None if case.get("body").is_none() => (String::new(), ""),
            None => (response.text(), text("body")),
        };
        println!("answered {} {}: {status}, {} bytes", text("method"), text("path"), ours.len());
        if u64::from(status) != case["status"].as_u64().unwrap() || ours != php {
            wrong.push(format!(
                "{} {}: {status}\n{ours}\nPHP: {}\n{php}",
                case["method"], case["path"], case["status"]
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
    // A related row PHP leaves out as deleted, on a key that can't be null: no answer.
    let response = app
        .request(laravel::http::Method::GET, "/ledger-givers")
        .header("accept", "text/html")
        .await;
    assert_eq!(response.status().as_u16(), 501);
    Ok(())
}

/// The assets view as the generator writes it for Laravel before 13.8.0: that release's tags
/// (ledger-assets-flat.json, `ledger-pages.php assets` with Laravel 12).
fn flat_app() -> laravel::Application {
    app_in("flat", |base| {
        let view = base.join("resources/views/ledger/assets.html");
        let text = std::fs::read_to_string(&view).unwrap();
        let flat = text.replace("php_vite(", "php_vite_flat(");
        assert_ne!(text, flat);
        std::fs::write(view, flat).unwrap();
    })
}

#[laravel::test(app = flat_app)]
async fn assets_of_an_older_laravel_answer_as_php(app: laravel::Application) -> laravel::Result<()> {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/ledger-assets-flat.json")).unwrap();
    assert_eq!(cases.len(), 1);
    let build = laravel::config().app.public_path("build");
    std::fs::create_dir_all(&build).unwrap();
    std::fs::write(
        build.join("manifest.json"),
        cases[0]["public"]["build/manifest.json"].as_str().unwrap(),
    )
    .unwrap();
    let response = app.get("/ledger-assets").header("host", "localhost").await;
    assert_eq!(response.status().as_u16(), 200);
    assert_eq!(response.text(), cases[0]["body"].as_str().unwrap());
    Ok(())
}
