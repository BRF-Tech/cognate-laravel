//! Text compared with an integer column: `tests/fixtures/text-keys-sqlite.json` and
//! `text-keys-pgsql.json` are Laravel's own answers to the fixture's controller on each database
//! (text-keys.php writes them), over the rows of text-keys-rows.json.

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

async fn run(sql: &str) -> laravel::Result<()> {
    db::default_connection()?
        .query(AssertSqlSafe(sql.to_owned()))
        .unprepared()
        .await?;
    Ok(())
}

async fn check(app: laravel::Application, recorded: &str, postgres: bool) -> laravel::Result<()> {
    let rows: Vec<String> =
        serde_json::from_str(include_str!("../../fixtures/text-keys-rows.json")).unwrap();
    for sql in rows {
        run(&sql).await?;
    }
    let cases: Vec<Value> = serde_json::from_str(recorded).unwrap();
    assert!(cases.len() > 300, "{} cases", cases.len());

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
        // Text only some versions of PostgreSQL read as an integer (`0x1`, `1_0`).
        let path = case["path"].as_str().unwrap();
        if postgres && status == 501 && (path.contains("0x1") || path.contains("1_0")) {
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

#[laravel::test(app = sqlite)]
async fn text_on_an_integer_column_answers_as_php(
    app: laravel::Application,
) -> laravel::Result<()> {
    let recorded = include_str!("../../fixtures/text-keys-sqlite.json");
    check(app, recorded, false).await
}

#[laravel::test(app = postgres)]
async fn text_on_an_integer_column_of_postgres_answers_as_php(
    app: laravel::Application,
) -> laravel::Result<()> {
    if postgres_url().is_none() {
        eprintln!("not checked: COGNATE_SKIP_PG_TESTS leaves PostgreSQL out");
        return Ok(());
    }
    run("drop table if exists books").await?;
    let recorded = include_str!("../../fixtures/text-keys-pgsql.json");
    check(app, recorded, true).await?;
    run("drop table books").await
}
