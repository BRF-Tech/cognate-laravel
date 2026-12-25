//! A null where a response's body goes, and a column's cast where pluck() and toArray() read it:
//! `tests/fixtures/null-answers.json` holds Laravel's own answers to the fixture's controller
//! (null-answers.php writes them), over each set of rows of null-answers-rows.json.

use laravel::db::{self, AssertSqlSafe};
use laravel::testing::MakesHttpRequests;
use serde_json::Value;

fn app() -> laravel::Application {
    crate::routes_app(&[
        ("DB_CONNECTION", "null_answers"),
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
async fn a_null_and_a_cast_column_answer_as_php(app: laravel::Application) -> laravel::Result<()> {
    let setup: Value =
        serde_json::from_str(include_str!("../../fixtures/null-answers-rows.json")).unwrap();
    run(&setup["create"]).await?;
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/null-answers.json")).unwrap();
    assert_eq!(cases.len(), 120);

    let mut wrong = Vec::new();
    let mut rows = "";
    for case in &cases {
        if rows != case["rows"].as_str().unwrap() {
            rows = case["rows"].as_str().unwrap();
            run(&setup["sets"][rows]).await?;
        }
        let response = app
            .request(laravel::http::Method::GET, case["path"].as_str().unwrap())
            .header("accept", "application/json")
            .await;
        let status = response.status().as_u16();
        let content_type = response
            .headers()
            .get("content-type")
            .map(|v| v.to_str().unwrap().to_owned());
        let body = if status == 204 {
            // The server writes no body for a 204, whatever the handler gave it.
            String::new()
        } else {
            response.text()
        };
        if u64::from(status) != case["status"].as_u64().unwrap()
            || content_type.as_deref() != case["type"].as_str()
            || body != case["body"].as_str().unwrap()
        {
            wrong.push(format!("{status} {content_type:?} {body}\n  PHP: {case}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {} answers\n{}",
        wrong.len(),
        cases.len(),
        wrong.join("\n")
    );
    Ok(())
}

#[laravel::test(app = app)]
async fn only_reading_the_enum_cast_requires_a_case(
    _app: laravel::Application,
) -> laravel::Result<()> {
    use ::app::models::{Locket, ParcelState};
    use laravel::Enum;

    let setup: Value =
        serde_json::from_str(include_str!("../../fixtures/null-answers-rows.json")).unwrap();
    run(&setup["create"]).await?;
    run(&setup["sets"]["unknown"]).await?;
    assert_eq!(
        ParcelState::VARIANTS,
        &[
            ParcelState::Packed,
            ParcelState::OnTheWay,
            ParcelState::Received
        ]
    );
    assert!(serde_json::from_str::<ParcelState>(r#""OPEN""#).is_err());
    let mut row = Locket::find(1).await?.unwrap();
    assert!(!ParcelState::VARIANTS.contains(&row.state));
    assert!(serde_json::to_value(&row.state).is_err());
    assert!(serde_json::to_value(&row).is_err());
    assert_eq!(
        Locket::query()
            .filter(Locket::state.eq(ParcelState::Packed))
            .count()
            .await?,
        0
    );
    row.update().name("gold".to_owned()).await?;
    row.update().name("changed".to_owned()).await?;
    let stored: (String, String) = db::default_connection()?
        .query(AssertSqlSafe(
            "SELECT name, state FROM lockets WHERE id = 1".to_owned(),
        ))
        .select_one_as()
        .await?
        .unwrap();
    assert_eq!(stored, ("changed".to_owned(), "OPEN".to_owned()));
    Ok(())
}
