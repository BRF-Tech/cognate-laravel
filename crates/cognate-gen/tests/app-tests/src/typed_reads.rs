//! A validated value of another PHP type than the code reads it as, in a handler that writes a row
//! before it reads the value: the 501 comes before the first write. The other answers, and the rows
//! left after them, are Laravel's own (tests/fixtures/typed-reads.php writes typed-reads.json).

use laravel::db::{self, AssertSqlSafe};
use laravel::testing::MakesHttpRequests;
use serde_json::Value;

const TABLES: [&str; 6] = ["barges", "hampers", "parcels", "bands", "band_skill", "ports"];

fn app() -> laravel::Application {
    crate::routes_app(&[
        ("DB_CONNECTION", "typed_reads"),
        ("DATABASE_URL", "sqlite::memory:"),
        ("DB_WRITE_URL", ""),
        ("DB_READ_HOSTS", ""),
    ])
}

#[laravel::test(app = app)]
async fn a_value_of_another_type_answers_before_the_first_write(
    app: laravel::Application,
) -> laravel::Result<()> {
    for sql in [
        "CREATE TABLE barges (id INTEGER PRIMARY KEY, name VARCHAR NOT NULL, created_at DATETIME, updated_at DATETIME)",
        "CREATE TABLE hampers (id INTEGER PRIMARY KEY, barge_id INTEGER NOT NULL, tons INTEGER NOT NULL, created_at DATETIME, updated_at DATETIME)",
        "CREATE TABLE parcels (id INTEGER PRIMARY KEY, depot_id INTEGER, state VARCHAR NOT NULL, grams INTEGER NOT NULL, created_at DATETIME, updated_at DATETIME, deleted_at DATETIME)",
        "CREATE TABLE bands (id INTEGER PRIMARY KEY, name VARCHAR NOT NULL, formed_on DATE, created_at DATETIME, updated_at DATETIME)",
        "CREATE TABLE band_skill (band_id INTEGER NOT NULL, skill_id INTEGER NOT NULL)",
        "CREATE TABLE ports (id INTEGER PRIMARY KEY, name VARCHAR NOT NULL)",
    ] {
        db::default_connection()?
            .query(AssertSqlSafe(sql.to_owned()))
            .unprepared()
            .await?;
    }
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/typed-reads.json")).unwrap();
    assert_eq!(cases.len(), 25);
    let mut wrong = Vec::new();
    for case in &cases {
        for table in TABLES {
            db::default_connection()?
                .query(AssertSqlSafe(format!("DELETE FROM {table}")))
                .unprepared()
                .await?;
        }
        let sent = case["sent"].as_str().unwrap();
        let response = app
            .request(
                laravel::http::Method::POST,
                case["path"].as_str().unwrap(),
            )
            .header("accept", "application/json")
            .header("content-type", case["type"].as_str().unwrap())
            .body(sent.to_owned())
            .await;
        let (status, body) = (response.status().as_u16(), response.text());
        let mut left = Vec::new();
        for table in TABLES {
            left.push(Value::from(db::table(table).count().await?));
        }
        // PHP writes what the rule lets through. The generated app refuses text that isn't written
        // as a whole number, a float, a boolean, text that is no case of the enum, a date only
        // strtotime() reads and a text over 72 bytes to hash, and leaves nothing written. A second
        // validate() after a write isn't translated.
        let long = "w".repeat(73);
        let other = [
            "tons=%2B", r#""tons":7.0"#, r#""tons":true"#, "depot=05", "state=nope", r#""+3""#, "2.5",
            "next+friday", &long, "name=gum",
        ]
        .iter()
        .any(|o| sent.contains(o));
        let right = if other {
            status == 501 && left.iter().all(|n| *n == 0)
        } else {
            let json = |text: &str| {
                serde_json::from_str::<Value>(text).unwrap_or_else(|_| Value::from(text))
            };
            u64::from(status) == case["status"].as_u64().unwrap()
                && json(&body) == json(case["body"].as_str().unwrap())
                && Value::from(left.clone()) == case["rows"]
        };
        if !right {
            wrong.push(format!("{status} {body}, rows {left:?}\n  PHP: {case}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}
