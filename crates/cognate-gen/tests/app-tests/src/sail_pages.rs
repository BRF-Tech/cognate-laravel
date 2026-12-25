//! Views that call methods of their model, and views of the app's own namespace:
//! `tests/fixtures/sail-pages.json` is the pages Laravel answers for the fixture's `SailController`
//! (sail-pages.php writes it).

use laravel::db::{self, AssertSqlSafe};
use laravel::testing::MakesHttpRequests;
use serde_json::Value;

/// What the generated app answers with 501, whatever PHP does: a date printed as it is, an array
/// printed as text, a value drawn at random, a model a method gives, and a model written as JSON
/// after a method loaded a relation of it.
const STOPS: [&str; 5] = ["moment", "listed", "drawn", "first", "whole"];

fn app() -> laravel::Application {
    crate::ledger_pages::app_in("sails", |_| {})
}

#[laravel::test(app = app)]
async fn pages_that_call_model_methods_answer_as_php(app: laravel::Application) -> laravel::Result<()> {
    let rows: Vec<String> =
        serde_json::from_str(include_str!("../../fixtures/sail-pages-rows.json")).unwrap();
    for sql in rows {
        db::default_connection()?
            .query(AssertSqlSafe(sql))
            .unprepared()
            .await?;
    }
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/sail-pages.json")).unwrap();
    assert_eq!(cases.len(), 22);
    let mut wrong = Vec::new();
    for case in &cases {
        let path = case["path"].as_str().unwrap();
        if STOPS.iter().any(|page| path.ends_with(page)) {
            continue;
        }
        let response = app
            .get(path)
            .header("host", "localhost")
            .header("accept", "text/html")
            .await;
        let status = response.status().as_u16();
        let php = case["body"].as_str().unwrap_or_default();
        let ours = if case["body"].is_null() { String::new() } else { response.text() };
        println!("answered {path}: {status}, {} bytes", ours.len());
        if u64::from(status) != case["status"].as_u64().unwrap() || ours != php {
            wrong.push(format!("{path}: {status}\n{ours}\nPHP: {}\n{php}", case["status"]));
        }
    }
    for page in STOPS {
        let status = app.get(&format!("/sails/7/{page}")).await.status().as_u16();
        if status != 501 {
            wrong.push(format!("{page}: {status}, want 501"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
    Ok(())
}
