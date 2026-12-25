//! Language lines whose key the request gives, as text, as JSON and in a view:
//! `tests/fixtures/loom-values.json` holds Laravel's own answers to the fixture's `LoomController`, and
//! the rows each request leaves (loom-values.php writes them), over the rows of
//! skein-values-rows.json. PHP converts no group of lines to text.

use laravel::db::{self, AssertSqlSafe};
use laravel::testing::MakesHttpRequests;
use serde_json::Value;

fn app() -> laravel::Application {
    crate::routes_app(&[
        ("DB_CONNECTION", "loom_values"),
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
async fn lines_and_groups_answer_as_php(app: laravel::Application) -> laravel::Result<()> {
    let setup: Value =
        serde_json::from_str(include_str!("../../fixtures/skein-values-rows.json")).unwrap();
    run(&setup["create"]).await?;
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/loom-values.json")).unwrap();
    assert_eq!(cases.len(), 224);
    let rows = async || -> laravel::Result<String> {
        Ok(db::default_connection()?
            .query(AssertSqlSafe(setup["rows"].as_str().unwrap().to_owned()))
            .scalar::<String>()
            .await?
            .unwrap_or_default())
    };

    let mut wrong = Vec::new();
    for case in &cases {
        run(&setup["reset"]).await?;
        let before = rows().await?;
        let path = case["path"].as_str().unwrap();
        let response = app
            .request("POST".parse().unwrap(), path)
            .header("accept", "application/json")
            .header("content-type", "application/json")
            .body(case["sent"].as_str().unwrap().to_owned())
            .await;
        let (status, body) = (response.status().as_u16(), response.text());
        let after = rows().await?;
        // A function's own TypeError for a group: the request answers 501 before the write.
        let refused = path.ends_with("/loud") && case["raised"][0] == "TypeError";
        let right = if refused {
            status == 501 && after == before
        } else {
            u64::from(status) == case["status"].as_u64().unwrap()
                && body == case["body"].as_str().unwrap()
                && after == case["rows"].as_str().unwrap()
        };
        if !right {
            wrong.push(format!("{status} {body}, rows {after}\n  PHP: {case}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}
