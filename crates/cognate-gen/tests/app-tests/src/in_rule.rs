//! An `in:` and a `not_in:` rule: `tests/fixtures/in-rule.json` is Laravel's own answers to the
//! fixture's controller (in-rule.php writes it).

use laravel::testing::MakesHttpRequests;
use serde_json::Value;

fn app() -> laravel::Application {
    crate::routes_app(&[])
}

#[laravel::test(app = app)]
async fn values_in_and_not_in_a_list_answer_as_php(app: laravel::Application) {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/in-rule.json")).unwrap();
    assert_eq!(cases.len(), 11);

    for case in &cases {
        let response = app
            .request(laravel::http::Method::POST, "/route-methods/skiffs")
            .header("accept", "application/json")
            .header("content-type", "application/json")
            .body(case["sent"].as_str().unwrap().to_owned())
            .await;
        assert_eq!(
            response.status().as_u16(),
            case["status"].as_u64().unwrap() as u16,
            "{case}"
        );
        assert_eq!(response.text(), case["body"].as_str().unwrap(), "{case}");
    }
}
