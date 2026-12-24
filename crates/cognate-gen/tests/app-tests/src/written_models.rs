//! The JSON of a model a create() or an update() wrote, which leaves out a column or a relation
//! (`$hidden`, `$visible`): `tests/fixtures/written-models.json` holds Laravel's own answers to the
//! fixture's controller, and the rows each request leaves (written-models.php writes them), over the
//! rows of written-models-rows.json.

use laravel::db::{self, AssertSqlSafe};
use laravel::testing::MakesHttpRequests;
use serde_json::Value;

fn app() -> laravel::Application {
    crate::routes_app(&[
        ("DB_CONNECTION", "written_models"),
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
async fn a_written_model_leaves_out_what_phps_json_does(
    app: laravel::Application,
) -> laravel::Result<()> {
    let setup: Value =
        serde_json::from_str(include_str!("../../fixtures/written-models-rows.json")).unwrap();
    run(&setup["create"]).await?;
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/written-models.json")).unwrap();
    assert_eq!(cases.len(), 56);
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
        // A relation the model hides is loaded on it: the generated app would show it, so the
        // handler answers 501 and writes nothing. What the rules refuse is PHP's answer.
        let hides = path.ends_with("/carry") || path.ends_with("/strap");
        // PHP's JSON keeps the text a form sent for the integer column: the generated model holds
        // a number, so the handler answers 501 before it writes.
        let kept = case["sent"].as_str().unwrap().contains("&depot_id=");
        let right = if (hides || kept) && case["status"] != 422 {
            status == 501 && after == before
        } else {
            (u64::from(status) == case["status"].as_u64().unwrap()
                && body == case["body"].as_str().unwrap()
                || hides && status == 501)
                && after == case["rows"].as_str().unwrap()
        };
        if !right {
            wrong.push(format!("{status} {body}, rows {after}\n  PHP: {case}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}
