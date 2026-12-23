//! Views with anonymous components, slots, `route()` with parameters, `@error` and `old()`, and with
//! relations the handler didn't load: `tests/fixtures/ledger-pages.json` is the pages Laravel answers for the fixture's controller
//! (ledger-pages.php writes it).

use std::collections::BTreeMap;

use laravel::db::{self, AssertSqlSafe};
use laravel::testing::MakesHttpRequests;
use serde_json::Value;

fn app() -> laravel::Application {
    crate::routes_app(&[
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
        "INSERT INTO anchors (id, barge_id, name) VALUES (1, 7, 'bow'), (2, 7, 'stern & \"spare\"')",
    ] {
        db::default_connection()?
            .query(AssertSqlSafe(sql.to_owned()))
            .unprepared()
            .await?;
    }
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/ledger-pages.json")).unwrap();
    assert_eq!(cases.len(), 13);
    let mut cookies: BTreeMap<String, String> = BTreeMap::new();
    let mut wrong = Vec::new();
    for case in &cases {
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
            None => (response.text(), text("body")),
        };
        if u64::from(status) != case["status"].as_u64().unwrap() || ours != php {
            wrong.push(format!(
                "{} {}: {status}\n{ours}\nPHP: {}\n{php}",
                case["method"], case["path"], case["status"]
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
    Ok(())
}
