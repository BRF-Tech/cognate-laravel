//! Counts of rows: `tests/fixtures/parcel-counts.json` is Laravel's own answers to the fixture's
//! controller (parcel-counts.php writes it), over the rows of parcel-counts-rows.json.

use crate::driver_values::{driver_app, postgres_url};
use laravel::db::{self, AssertSqlSafe};
use laravel::testing::MakesHttpRequests;
use serde_json::Value;

fn sqlite() -> laravel::Application {
    driver_app("sqlite::memory:")
}

fn postgres() -> laravel::Application {
    postgres_url().map_or_else(sqlite, |url| driver_app(&url))
}

/// A body's JSON written one way: PHP escapes `/` and what isn't ASCII, which is the same JSON.
fn json(body: &str) -> String {
    serde_json::from_str::<Value>(body).map_or_else(|_| body.to_owned(), |v| v.to_string())
}

/// One test at a time has the tables `parcels` and `depots` in the PostgreSQL database.
pub(crate) static POSTGRES_TABLES: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn run(sql: &str) -> laravel::Result<()> {
    db::default_connection()?
        .query(AssertSqlSafe(sql.to_owned()))
        .unprepared()
        .await?;
    Ok(())
}

async fn check(app: laravel::Application) -> laravel::Result<()> {
    let rows: Vec<String> =
        serde_json::from_str(include_str!("../../fixtures/parcel-counts-rows.json")).unwrap();
    for sql in rows {
        run(&sql).await?;
    }
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/parcel-counts.json")).unwrap();
    assert_eq!(cases.len(), 11);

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
        if u64::from(status) != case["status"].as_u64().unwrap()
            || json(&body) != json(case["body"].as_str().unwrap())
        {
            wrong.push(format!("{status} {body}\n  PHP: {case}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}

#[laravel::test(app = sqlite)]
async fn a_count_answers_as_php(app: laravel::Application) -> laravel::Result<()> {
    check(app).await
}

#[laravel::test(app = postgres)]
async fn a_count_on_postgres_answers_as_php(app: laravel::Application) -> laravel::Result<()> {
    if postgres_url().is_none() {
        eprintln!("not checked: COGNATE_SKIP_PG_TESTS leaves PostgreSQL out");
        return Ok(());
    }
    let _tables = POSTGRES_TABLES.lock().await;
    for table in ["parcels", "depots"] {
        run(&format!("drop table if exists {table}")).await?;
    }
    check(app).await?;
    run("drop table parcels").await?;
    run("drop table depots").await
}
