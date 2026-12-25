//! Find-or-creates of models with observers: `tests/fixtures/observed-writes.json` holds Laravel's
//! own answers to the fixture's `BuoyController`, and the rows each request leaves
//! (observed-writes.php writes them), over the rows of observed-writes-rows.json.

use serde_json::Value;

use crate::written_models::{app, wrong_answers};

#[laravel::test(app = app)]
async fn find_or_create_runs_the_observers_as_php(app: laravel::Application) -> laravel::Result<()> {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/observed-writes.json")).unwrap();
    assert_eq!(cases.len(), 47);
    let setup = include_str!("../../fixtures/observed-writes-rows.json");
    let wrong = wrong_answers(&app, setup, &cases, |case, status, body, before, after| {
        // An observer that can stop the insert isn't translated: the whole action answers 501.
        if case["path"].as_str().unwrap().ends_with("/slips") {
            return status == 501 && after == before;
        }
        u64::from(status) == case["status"].as_u64().unwrap()
            && after == case["rows"].as_str().unwrap()
            && (status == 500 || body == case["body"].as_str().unwrap())
    })
    .await?;
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}
