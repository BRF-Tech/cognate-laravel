//! Rules that ask for a row (`exists`, `unique`, and `unique` but for the bound model's own row), an
//! enum's value and a list's items: `tests/fixtures/row-routes.json` is Laravel's own answers to the
//! fixture's controller (row-routes.php writes it).

use laravel::db::{self, AssertSqlSafe};
use laravel::testing::MakesHttpRequests;
use serde_json::Value;

fn app() -> laravel::Application {
    crate::routes_app(&[
        ("DB_CONNECTION", "orders"),
        ("DATABASE_URL", "sqlite::memory:"),
        ("DB_WRITE_URL", ""),
        ("DB_READ_HOSTS", ""),
    ])
}

#[laravel::test(app = app)]
async fn rules_that_ask_for_a_row_answer_as_php(app: laravel::Application) -> laravel::Result<()> {
    for sql in [
        "CREATE TABLE barges (id INTEGER PRIMARY KEY, name VARCHAR NOT NULL, created_at DATETIME, updated_at DATETIME)",
        "CREATE TABLE chests (id INTEGER PRIMARY KEY, name VARCHAR NOT NULL, created_at DATETIME, updated_at DATETIME)",
        "INSERT INTO barges (id, name) VALUES (1, 'rope'), (7, 'sealed')",
        "INSERT INTO chests (id, name) VALUES (1, 'tin'), (2, 'oak')",
    ] {
        db::default_connection()?
            .query(AssertSqlSafe(sql.to_owned()))
            .unprepared()
            .await?;
    }
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/row-routes.json")).unwrap();
    assert_eq!(cases.len(), 22);
    let mut wrong = Vec::new();
    for case in &cases {
        let text = |key: &str| case[key].as_str().unwrap();
        let method: laravel::http::Method = text("method").parse().unwrap();
        let response = app
            .request(method, text("path"))
            .header("accept", "application/json")
            .header("content-type", "application/json")
            .body(text("sent").to_owned())
            .await;
        let (status, body) = (response.status().as_u16(), response.text());
        if u64::from(status) != case["status"].as_u64().unwrap() || body != text("body") {
            wrong.push(format!("{status} {body}, PHP: {case}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}
