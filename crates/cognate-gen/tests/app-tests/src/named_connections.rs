//! Models of another connection than the current one: `tests/fixtures/named-connections.json` holds
//! Laravel's own answers to the fixture's `LogbookController` (named-connections.php writes them),
//! over the rows of named-connections-rows.json. The generated app has the default connection alone:
//! each action on the other answers 501 and writes nothing. `apart` and `keyed` read the default one.

use laravel::db::{self, AssertSqlSafe};
use laravel::testing::MakesHttpRequests;
use serde_json::Value;

fn app() -> laravel::Application {
    app::configure()
        .for_testing(concat!(env!("CARGO_MANIFEST_DIR"), "/../golden/routes-app"))
        .with_envs([
            ("APP_DEBUG", "false"),
            ("QUEUE_CONNECTION", "sync"),
            ("CACHE_STORE", "memory"),
            ("SESSION_DRIVER", "memory"),
            ("DB_CONNECTION", "app"),
            ("DATABASE_URL", "sqlite::memory:"),
            ("DB_WRITE_URL", ""),
            ("DB_READ_HOSTS", ""),
        ])
        .create()
}

async fn run(sql: &Value) -> laravel::Result<()> {
    db::connection("app")?
        .query(AssertSqlSafe(sql.as_str().unwrap().to_owned()))
        .unprepared()
        .await?;
    Ok(())
}

#[laravel::test(app = app)]
async fn a_model_of_another_connection_is_refused(
    app: laravel::Application,
) -> laravel::Result<()> {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/named-connections.json")).unwrap();
    assert_eq!(cases.len(), 77);
    let setup: Value =
        serde_json::from_str(include_str!("../../fixtures/named-connections-rows.json")).unwrap();
    let rows = async || {
        db::connection("app")?
            .query(AssertSqlSafe(setup["rows"].as_str().unwrap().to_owned()))
            .scalar::<String>()
            .await
    };
    run(&setup["create"]).await?;
    for sql in setup["reset"]["app"].as_array().unwrap() {
        run(sql).await?;
    }
    let before = rows().await?;
    let mut wrong = Vec::new();
    for case in &cases {
        let path = case["path"].as_str().unwrap();
        let response = app
            .request(case["method"].as_str().unwrap().parse().unwrap(), path)
            .header("accept", "application/json")
            .header("content-type", "application/json")
            .body(case["sent"].as_str().unwrap().to_owned())
            .await;
        let (status, body) = (response.status().as_u16(), response.text());
        let after = rows().await?;
        let default = ["/api/logbook/apart/", "/api/logbook/keyed/"]
            .iter()
            .any(|start| path.starts_with(start));
        let right = if default {
            u64::from(status) == case["status"].as_u64().unwrap()
                && body == case["body"].as_str().unwrap()
        } else {
            status == 501
        };
        if !right || after != before {
            wrong.push(format!("{status} {body}, rows {after:?}\n  PHP: {case}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}
