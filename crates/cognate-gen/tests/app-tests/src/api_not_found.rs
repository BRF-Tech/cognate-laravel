//! A path no route has, under `/api` and elsewhere: PHP looks only at what the request accepts, so a
//! browser gets the HTML page under `/api` too. `tests/fixtures/api-not-found.json` is Laravel's own
//! answers (api-not-found.php writes it).

use laravel::http::Method;
use laravel::testing::MakesHttpRequests;
use serde_json::Value;

fn app() -> laravel::Application {
    crate::routes_app(&[])
}

async fn send(app: &laravel::Application, case: &Value, path: &str) -> (u16, [String; 2], String) {
    let method = Method::from_bytes(case["method"].as_str().unwrap().as_bytes()).unwrap();
    let mut request = app.request(method, path);
    if let Some(accept) = case["accept"].as_str() {
        request = request.header("accept", accept);
    }
    if case["ajax"].as_bool().unwrap() {
        request = request.header("x-requested-with", "XMLHttpRequest");
    }
    let response = request.await;
    let header = |name| response.header(name).unwrap_or_default().to_owned();
    (
        response.status().as_u16(),
        [header("content-type"), header("cache-control")],
        response.text(),
    )
}

#[laravel::test(app = app)]
async fn an_unknown_api_path_answers_as_php(app: laravel::Application) {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/api-not-found.json")).unwrap();
    assert_eq!(cases.len(), 45);

    for case in &cases {
        let (status, [content_type, cache_control], body) =
            send(&app, case, case["path"].as_str().unwrap()).await;
        assert_eq!(status, case["status"].as_u64().unwrap() as u16, "{case}");
        assert_eq!(
            content_type,
            case["content_type"].as_str().unwrap(),
            "{case}"
        );
        assert_eq!(
            cache_control,
            case["cache_control"].as_str().unwrap(),
            "{case}"
        );
        match case["json"].as_str() {
            Some(json) => assert_eq!(body, json, "{case}"),
            // The app's 404 page, the same wherever the path is.
            None => assert_eq!(body, send(&app, case, "/elsewhere").await.2, "{case}"),
        }
    }
}
