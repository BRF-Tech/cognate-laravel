//! Writes of a many-to-many relation: `tests/fixtures/band-skills.json` is Laravel's own answers to
//! the fixture's controller and the rows it left after each request (band-skills.php writes it),
//! over the rows of band-skills-rows.json.

use laravel::db::{self, AssertSqlSafe};
use laravel::testing::MakesHttpRequests;
use serde_json::Value;

fn app() -> laravel::Application {
    crate::routes_app(&[
        ("DB_CONNECTION", "bands"),
        ("DATABASE_URL", "sqlite::memory:"),
        ("DB_WRITE_URL", ""),
        ("DB_READ_HOSTS", ""),
    ])
}

/// The rows' text with this run's own times written as `now`, as the recorder writes them.
fn without_now(rows: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut words = rows.split(' ');
    while let Some(word) = words.next() {
        if word.len() == 10 && word.as_bytes()[4] == b'-' && word != "2026-01-02" {
            // The time beside the day, and the comma after it.
            let time = words.next().unwrap_or_default();
            out.push(if time.ends_with(',') { "now," } else { "now" });
        } else {
            out.push(word);
        }
    }
    out.join(" ")
}

/// A body's JSON written one way: PHP escapes `/` and what isn't ASCII, which is the same JSON.
/// This run's own times are `now` in it too.
fn json(body: &str) -> String {
    let times = regex::Regex::new(r#""\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d\.\d{6}Z""#).unwrap();
    let body = times.replace_all(body, |at: &regex::Captures| match &at[0] {
        set if set.starts_with("\"2026-01-02T03:04:05.") || set.contains("T00:00:00.") => {
            set.to_owned()
        }
        _ => "\"now\"".to_owned(),
    });
    serde_json::from_str::<Value>(&body).map_or_else(|_| body.to_string(), |v| v.to_string())
}

#[laravel::test(app = app)]
async fn a_many_to_many_relation_is_written_as_php(app: laravel::Application) -> laravel::Result<()> {
    let rows: Vec<String> =
        serde_json::from_str(include_str!("../../fixtures/band-skills-rows.json")).unwrap();
    for sql in rows {
        db::default_connection()?
            .query(AssertSqlSafe(sql))
            .unprepared()
            .await?;
    }
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/band-skills.json")).unwrap();
    assert_eq!(cases.len(), 65);

    let reads: Vec<String> =
        serde_json::from_str(include_str!("../../fixtures/band-skills-reads.json")).unwrap();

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
        let (status, body) = (response.status().as_u16(), response.text());
        let mut rows = Vec::new();
        for sql in &reads {
            let found = db::default_connection()?
                .query(AssertSqlSafe(sql.clone()))
                .scalar::<String>()
                .await?;
            rows.push(without_now(&found.unwrap_or_default()));
        }
        // Reading a SQLite column under a `date` cast in the handler is a named 501.
        if case["path"].as_str().unwrap().ends_with("/day") {
            if status != 501 || serde_json::json!(rows) != case["rows"] {
                wrong.push(format!("{status} {body} {rows:?}\n  want 501: {case}"));
            }
            continue;
        }
        if u64::from(status) != case["status"].as_u64().unwrap()
            || json(&body) != json(case["body"].as_str().unwrap())
            || serde_json::json!(rows) != case["rows"]
        {
            wrong.push(format!("{status} {body} {rows:?}\n  PHP: {case}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}
