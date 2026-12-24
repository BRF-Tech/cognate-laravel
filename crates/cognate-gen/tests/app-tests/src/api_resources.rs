//! API resources: `tests/fixtures/api-resources.json` is Laravel's own answers to the fixture's
//! controller (api-resources.php writes it), over the rows of api-resources-rows.json.

use laravel::db::{self, AssertSqlSafe};
use laravel::testing::MakesHttpRequests;
use serde_json::Value;

fn app() -> laravel::Application {
    crate::routes_app(&[
        ("DB_CONNECTION", "shelves"),
        ("DATABASE_URL", "sqlite::memory:"),
        ("DB_WRITE_URL", ""),
        ("DB_READ_HOSTS", ""),
    ])
}

/// The body with this run's own times written as `now`, as the recorder writes them.
fn without_now(body: &str) -> String {
    let mut out = String::new();
    for (i, part) in body.split('"').enumerate() {
        if i > 0 {
            out.push('"');
        }
        let time = part.len() == 27 && part.ends_with('Z') && part.as_bytes()[10] == b'T';
        out.push_str(if time && !part.starts_with("2026-01-02") {
            "now"
        } else {
            part
        });
    }
    out
}

/// A body's JSON written one way: PHP escapes `/` and what isn't ASCII, which is the same JSON.
fn json(body: &str) -> String {
    serde_json::from_str::<Value>(body).map_or_else(|_| body.to_owned(), |v| v.to_string())
}

#[laravel::test(app = app)]
async fn a_resource_answers_as_php(app: laravel::Application) -> laravel::Result<()> {
    let rows: Vec<String> =
        serde_json::from_str(include_str!("../../fixtures/api-resources-rows.json")).unwrap();
    for sql in rows {
        db::default_connection()?
            .query(AssertSqlSafe(sql))
            .unprepared()
            .await?;
    }
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/api-resources.json")).unwrap();
    assert_eq!(cases.len(), 45);

    let mut wrong = Vec::new();
    for case in &cases {
        let method = case["method"].as_str().unwrap().parse().unwrap();
        let mut request = app
            .request(method, case["path"].as_str().unwrap())
            .header("accept", "application/json");
        if let Some(sent) = case["sent"].as_str() {
            request = request
                .header("content-type", "application/json")
                .body(sent.to_owned());
        }
        let response = request.await;
        let (status, body) = (response.status().as_u16(), without_now(&response.text()));
        // A read the generator refuses, whatever PHP answers.
        if case["refused"] == true {
            if status != 501 {
                wrong.push(format!("{status} {body}\n  want 501, PHP: {case}"));
            }
            continue;
        }
        if u64::from(status) != case["status"].as_u64().unwrap()
            || json(&body) != json(case["body"].as_str().unwrap())
        {
            wrong.push(format!("{status} {body}\n  PHP: {case}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}
