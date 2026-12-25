//! A null where a response's body goes, and a column's cast where pluck() and toArray() read it:
//! `tests/fixtures/null-answers.json` holds Laravel's own answers to the fixture's controller
//! (null-answers.php writes them), over each set of rows of null-answers-rows.json.

use laravel::db::{self, AssertSqlSafe};
use laravel::testing::MakesHttpRequests;
use serde_json::Value;

/// Rows with an enum column's text that is no case's, where PHP answers what it read.
const UNREAD: [&str; 12] = [
    "unknown /api/lockets/column",
    "unknown /api/lockets/filled",
    "unknown /api/lockets/returned-column",
    "unknown /api/lockets/returned-notes",
    "unknown /api/lockets/answer-column",
    "unknown /api/lockets/answer-notes",
    "unknown /api/lockets/names",
    "unknown /api/lockets/one",
    "unknown_null /api/lockets/column",
    "unknown_null /api/lockets/returned-column",
    "unknown_null /api/lockets/answer-column",
    "unknown_null /api/lockets/names",
];

fn app() -> laravel::Application {
    crate::routes_app(&[
        ("DB_CONNECTION", "null_answers"),
        ("DATABASE_URL", "sqlite::memory:"),
        ("DB_WRITE_URL", ""),
        ("DB_READ_HOSTS", ""),
    ])
}

async fn run(sql: &Value) -> laravel::Result<()> {
    for sql in sql.as_array().unwrap() {
        db::default_connection()?
            .query(AssertSqlSafe(sql.as_str().unwrap().to_owned()))
            .unprepared()
            .await?;
    }
    Ok(())
}

#[laravel::test(app = app)]
async fn a_null_and_a_cast_column_answer_as_php(app: laravel::Application) -> laravel::Result<()> {
    let setup: Value =
        serde_json::from_str(include_str!("../../fixtures/null-answers-rows.json")).unwrap();
    run(&setup["create"]).await?;
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/null-answers.json")).unwrap();
    assert_eq!(cases.len(), 120);

    let mut wrong = Vec::new();
    let mut unread = Vec::new();
    let mut rows = "";
    for case in &cases {
        if rows != case["rows"].as_str().unwrap() {
            rows = case["rows"].as_str().unwrap();
            run(&setup["sets"][rows]).await?;
        }
        let response = app
            .request(
                laravel::http::Method::GET,
                case["path"].as_str().unwrap(),
            )
            .header("accept", "application/json")
            .await;
        let status = response.status().as_u16();
        let content_type = response
            .headers()
            .get("content-type")
            .map(|v| v.to_str().unwrap().to_owned());
        let body = if status == 204 {
            // The server writes no body for a 204, whatever the handler gave it.
            String::new()
        } else {
            response.text()
        };
        // The model's enum field holds one of the cases, so a row with another text can't be read
        // at all: a 500 also where PHP reads only the row's other attributes.
        if status == 500 && rows != "known" && case["status"] != 500 {
            unread.push(format!("{rows} {}", case["path"].as_str().unwrap()));
            continue;
        }
        if u64::from(status) != case["status"].as_u64().unwrap()
            || content_type.as_deref() != case["type"].as_str()
            || body != case["body"].as_str().unwrap()
        {
            wrong.push(format!("{status} {content_type:?} {body}\n  PHP: {case}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} answers\n{}",
        wrong.len(),
        cases.len(),
        wrong.join("\n")
    );
    assert_eq!(unread, UNREAD);
    Ok(())
}
