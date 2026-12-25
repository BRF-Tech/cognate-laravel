//! Counted loops, a foreach over an array, keyed collections, value objects, exceptions used as
//! values, sprintf() and app($class): `tests/fixtures/skein-values.json` holds Laravel's own answers
//! to the fixture's controller, and the rows each request leaves (skein-values.php writes them), over
//! the rows of skein-values-rows.json.

use laravel::db::{self, AssertSqlSafe};
use laravel::testing::MakesHttpRequests;
use serde_json::Value;

fn app() -> laravel::Application {
    crate::routes_app(&[
        ("DB_CONNECTION", "skein_values"),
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
async fn values_and_loops_answer_as_php(
    app: laravel::Application,
) -> laravel::Result<()> {
    let setup: Value =
        serde_json::from_str(include_str!("../../fixtures/skein-values-rows.json")).unwrap();
    run(&setup["create"]).await?;
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/skein-values.json")).unwrap();
    assert_eq!(cases.len(), 348);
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
            .request(case["method"].as_str().unwrap().parse().unwrap(), path)
            .header("accept", "application/json")
            .header("content-type", case["type"].as_str().unwrap())
            .body(case["sent"].as_str().unwrap().to_owned())
            .await;
        let (status, body) = (response.status().as_u16(), response.text());
        let after = rows().await?;
        // PHP goes on with a float where an integer operation leaves the integers: the request answers
        // 501 and writes nothing. So does an array's text where PHP's warning is silenced.
        let float = ["/reach", "/spread", "/load/5"].iter().any(|p| path.ends_with(p))
            && case["body"].as_str().unwrap().contains("e+");
        let right = if float || path.ends_with("/hush") {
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
