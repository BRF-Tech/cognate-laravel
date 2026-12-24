//! A form's text written to an integer column and to a column with an enum cast:
//! `tests/fixtures/parcel-forms-sqlite.json` and `parcel-forms-pgsql.json` are Laravel's own answers
//! to the fixture's controller on each database, and the row each one leaves (parcel-forms.php
//! writes them), over the rows of parcel-forms-rows.json.

use crate::driver_values::{driver_app, postgres_url};
use crate::parcel_counts::POSTGRES_TABLES;
use laravel::db::{self, AssertSqlSafe};
use laravel::testing::MakesHttpRequests;
use serde_json::Value;

fn sqlite() -> laravel::Application {
    driver_app("sqlite::memory:")
}

fn postgres() -> laravel::Application {
    postgres_url().map_or_else(sqlite, |url| driver_app(&url))
}

/// A body's JSON written one way, with this run's own times as `now`.
fn json(body: &str) -> String {
    let Ok(mut v) = serde_json::from_str::<Value>(body) else {
        return body.to_owned();
    };
    if let Some(Value::String(at)) = v.get_mut("updated_at")
        && !at.starts_with("2026-01-02")
    {
        *at = "now".to_owned();
    }
    v.to_string()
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

/// Text or a number no rule says is an integer, which the generated app may refuse with a 501.
fn unusual(sent: &str) -> bool {
    [
        "depot_id=%2B2", "depot_id=02", "depot_id=2.0", "depot_id=2e0", "depot_id=2abc", "depot_id=abc",
        r#""depot_id":"+2""#, r#""depot_id":"02""#, r#""depot_id":"2.0""#, r#""depot_id":"2e0""#,
        r#""depot_id":"2abc""#, r#""depot_id":"abc""#, r#""depot_id":2.0"#, r#""depot_id":2.5"#,
        r#""depot_id":true"#, r#""depot_id":[]"#,
    ]
    .iter()
    .any(|u| sent.contains(u))
}

async fn check(app: laravel::Application, database: &str, recorded: &str) -> laravel::Result<()> {
    let rows: Value =
        serde_json::from_str(include_str!("../../fixtures/parcel-forms-rows.json")).unwrap();
    let rows = &rows[database];
    run(&rows["create"]).await?;
    let cases: Vec<Value> = serde_json::from_str(recorded).unwrap();
    assert!(cases.len() > 90, "{} cases", cases.len());

    let mut wrong = Vec::new();
    for case in &cases {
        run(&rows["reset"]).await?;
        let method = case["method"].as_str().unwrap().parse().unwrap();
        let sent = case["sent"].as_str().unwrap_or_default();
        let mut request = app
            .request(method, case["path"].as_str().unwrap())
            .header("host", "localhost")
            .header("accept", "application/json");
        if let Some(kind) = case["type"].as_str() {
            request = request.header("content-type", kind).body(sent.to_owned());
        }
        let response = request.await;
        let (status, body) = (response.status().as_u16(), response.text());
        let refused = status == 501 && unusual(sent);
        if !refused
            && (u64::from(status) != case["status"].as_u64().unwrap()
                || json(&body) != json(case["body"].as_str().unwrap()))
        {
            wrong.push(format!("{status} {body}\n  PHP: {case}"));
            continue;
        }
        // A refused write leaves the row as it was.
        if refused {
            continue;
        }
        let row = app
            .request(
                laravel::http::Method::GET,
                case["row"].as_str().unwrap(),
            )
            .header("host", "localhost")
            .header("accept", "application/json")
            .await;
        let (status, body) = (row.status().as_u16(), row.text());
        let then = &case["then"];
        if u64::from(status) != then["status"].as_u64().unwrap()
            || json(&body) != json(then["body"].as_str().unwrap())
        {
            wrong.push(format!("the row: {status} {body}\n  PHP: {case}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}

#[laravel::test(app = sqlite)]
async fn a_forms_text_is_written_as_php(app: laravel::Application) -> laravel::Result<()> {
    let recorded = include_str!("../../fixtures/parcel-forms-sqlite.json");
    check(app, "sqlite", recorded).await
}

#[laravel::test(app = postgres)]
async fn a_forms_text_is_written_to_postgres_as_php(
    app: laravel::Application,
) -> laravel::Result<()> {
    if postgres_url().is_none() {
        eprintln!("not checked: COGNATE_SKIP_PG_TESTS leaves PostgreSQL out");
        return Ok(());
    }
    let _tables = POSTGRES_TABLES.lock().await;
    let drop = serde_json::json!(["drop table if exists parcels", "drop table if exists depots"]);
    run(&drop).await?;
    let recorded = include_str!("../../fixtures/parcel-forms-pgsql.json");
    check(app, "pgsql", recorded).await?;
    run(&drop).await
}
