//! The JSON of a model a create() or an update() wrote, which leaves out a column or a relation
//! (`$hidden`, `$visible`): `tests/fixtures/written-models.json` holds Laravel's own answers to the
//! fixture's controller, and the rows each request leaves (written-models.php writes them), over the
//! rows of written-models-rows.json.

use laravel::db::{self, AssertSqlSafe};
use laravel::testing::MakesHttpRequests;
use serde_json::Value;

pub(crate) fn app() -> laravel::Application {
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

/// Sends the cases of a fixture to the app, each over the fixture's rows, and gives the ones whose
/// answer isn't right: `right(case, status, body, rows before, rows after)`.
pub(crate) async fn wrong_answers(
    app: &laravel::Application,
    setup: &str,
    cases: &[Value],
    right: impl Fn(&Value, u16, &str, &str, &str) -> bool,
) -> laravel::Result<Vec<String>> {
    let setup: Value = serde_json::from_str(setup).unwrap();
    run(&setup["create"]).await?;
    let rows = async || -> laravel::Result<String> {
        Ok(db::default_connection()?
            .query(AssertSqlSafe(setup["rows"].as_str().unwrap().to_owned()))
            .scalar::<String>()
            .await?
            .unwrap_or_default())
    };

    let mut wrong = Vec::new();
    for case in cases {
        run(&setup["reset"]).await?;
        let before = rows().await?;
        let response = app
            .request(
                case["method"].as_str().unwrap().parse().unwrap(),
                case["path"].as_str().unwrap(),
            )
            .header("accept", "application/json")
            .header("content-type", case["type"].as_str().unwrap())
            .body(case["sent"].as_str().unwrap().to_owned())
            .await;
        let (status, body) = (response.status().as_u16(), response.text());
        let after = rows().await?;
        if !right(case, status, &body, &before, &after) {
            wrong.push(format!("{status} {body}, rows {after}\n  PHP: {case}"));
        }
    }
    Ok(wrong)
}

#[laravel::test(app = app)]
async fn a_written_model_leaves_out_what_phps_json_does(
    app: laravel::Application,
) -> laravel::Result<()> {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/written-models.json")).unwrap();
    assert_eq!(cases.len(), 170);
    let setup = include_str!("../../fixtures/written-models-rows.json");
    let wrong = wrong_answers(&app, setup, &cases, |case, status, body, before, after| {
        let path = case["path"].as_str().unwrap();
        // A relation the model hides is loaded on it: the generated app would show it, so the
        // handler answers 501 and writes nothing. What the rules refuse is PHP's answer.
        let hides = path.ends_with("/carry") || path.ends_with("/strap");
        // The integer sent as text: a created or updated model's JSON has it as sent, and a
        // resource that leaves it out shows nothing of it. A model with a loaded relation, and
        // text the column would change (`+1`), answer 501 before the write.
        let sent = case["sent"].as_str().unwrap();
        let text = sent.contains("&depot_id=")
            || sent.contains("\"depot_id\":\"") && !sent.contains("\"depot_id\":\"\"");
        let told = [
            "/api/satchels",
            "/api/satchels/open",
            "/api/satchels/wear",
            "/api/satchels/1",
            "/api/panniers/1",
            "/api/satchels/tag",
            "/api/satchels/1/tag",
        ];
        let kept = text && (!told.contains(&path) || sent.contains("\"+1\"") || sent.contains("\"-0\""));
        if (hides || kept) && case["status"] != 422 {
            status == 501 && after == before
        } else {
            (u64::from(status) == case["status"].as_u64().unwrap()
                && body == case["body"].as_str().unwrap()
                || hides && status == 501)
                && after == case["rows"].as_str().unwrap()
        }
    })
    .await?;
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}
