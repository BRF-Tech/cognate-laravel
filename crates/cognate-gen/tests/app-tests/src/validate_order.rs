//! A missing row and an input the rules refuse, in one request: PHP binds the route's models before
//! the action validates, so the row's 404 comes first. `tests/fixtures/validate-order.json` is
//! Laravel's own answers to the fixture's controller (validate-order.php writes it). The refused
//! inputs lack a field, so that no rule's reading of a value's type decides a case.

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
async fn a_missing_row_answers_before_the_input_is_validated(
    app: laravel::Application,
) -> laravel::Result<()> {
    for sql in [
        "CREATE TABLE barges (id INTEGER PRIMARY KEY, name VARCHAR NOT NULL, created_at DATETIME, updated_at DATETIME)",
        "CREATE TABLE chests (id INTEGER PRIMARY KEY, name VARCHAR NOT NULL, created_at DATETIME, updated_at DATETIME)",
        "INSERT INTO barges (id, name) VALUES (1, 'rope'), (2, 'sealed')",
        "INSERT INTO chests (id, name) VALUES (1, 'tin')",
    ] {
        db::default_connection()?
            .query(AssertSqlSafe(sql.to_owned()))
            .unprepared()
            .await?;
    }
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/validate-order.json")).unwrap();
    assert_eq!(cases.len(), 32);

    let mut wrong = Vec::new();
    for case in &cases {
        let (path, sent) = (
            case["path"].as_str().unwrap(),
            case["sent"].as_str().unwrap(),
        );
        let response = app
            .request(laravel::http::Method::PATCH, path)
            .header("accept", "application/json")
            .header("content-type", "application/json")
            .body(sent.to_owned())
            .await;
        let (status, body) = (response.status().as_u16(), response.text());
        // Not translated, and says so: an enum parameter, a form request, a body that isn't JSON.
        let gap = path.contains("/rig/")
            || path.ends_with("/load")
            || serde_json::from_str::<Value>(sent).is_err();
        let right = if gap {
            status == 501
        } else {
            u64::from(status) == case["status"].as_u64().unwrap()
                && body == case["body"].as_str().unwrap()
        };
        if !right {
            wrong.push(format!("{status} {body}, PHP: {case}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}
