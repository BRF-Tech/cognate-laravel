//! A page of models: `tests/fixtures/api-pages.json` is Laravel's own answers to the fixture's
//! controller (api-pages.php writes it), over the rows of api-resources-rows.json and 27 more books.

use laravel::db::{self, AssertSqlSafe};
use laravel::testing::MakesHttpRequests;
use serde_json::Value;

fn app() -> laravel::Application {
    crate::routes_app(&[
        ("DB_CONNECTION", "pages"),
        ("DATABASE_URL", "sqlite::memory:"),
        ("DB_WRITE_URL", ""),
        ("DB_READ_HOSTS", ""),
    ])
}

/// A body's JSON written one way: PHP escapes `/` and what isn't ASCII, which is the same JSON.
fn json(body: &str) -> String {
    serde_json::from_str::<Value>(body).map_or_else(|_| body.to_owned(), |v| v.to_string())
}

#[laravel::test(app = app)]
async fn a_page_answers_as_php(app: laravel::Application) -> laravel::Result<()> {
    let mut rows: Vec<String> =
        serde_json::from_str(include_str!("../../fixtures/api-resources-rows.json")).unwrap();
    for id in 4..=30 {
        let shelf = if id % 2 == 1 { "1" } else { "NULL" };
        rows.push(format!(
            "INSERT INTO books (id, shelf_id, title, pages) VALUES ({id}, {shelf}, 'Book {id}', 200)"
        ));
    }
    for sql in rows {
        db::default_connection()?
            .query(AssertSqlSafe(sql))
            .unprepared()
            .await?;
    }
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/api-pages.json")).unwrap();
    assert_eq!(cases.len(), 62);

    let mut wrong = Vec::new();
    for case in &cases {
        let response = app
            .request(
                laravel::http::Method::GET,
                case["path"].as_str().unwrap(),
            )
            .header("host", "localhost")
            .header("accept", "application/json")
            .await;
        let (status, body) = (response.status().as_u16(), response.text());
        // A relation the model declares before the counted one: PHP shows the count first.
        if case["path"].as_str().unwrap().starts_with("/api/pages/counted") {
            if status != 501 {
                wrong.push(format!("{status} {body}\n  want 501: {case}"));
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
