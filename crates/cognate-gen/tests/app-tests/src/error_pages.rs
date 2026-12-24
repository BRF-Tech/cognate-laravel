//! Laravel's own error pages in a browser: `tests/fixtures/error-pages.json` is what Laravel answers
//! where a handler stops, where no route matches and where a form has no token (error-pages.php
//! writes it).

use laravel::http::Method;
use laravel::testing::MakesHttpRequests;
use serde_json::Value;

fn app() -> laravel::Application {
    crate::routes_app(&[])
}

#[laravel::test(app = app)]
async fn an_error_page_is_phps(app: laravel::Application) {
    let cases: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/error-pages.json")).unwrap();
    let statuses: Vec<_> = cases.iter().filter_map(|c| c["status"].as_u64()).collect();
    assert_eq!(statuses, [403, 403, 404, 419, 500, 200, 419, 404]);

    for case in &cases {
        let method = Method::from_bytes(case["method"].as_str().unwrap().as_bytes()).unwrap();
        let path = case["path"].as_str().unwrap();
        let response = app
            .request(method.clone(), path)
            .header("accept", "text/html")
            // The test client says `same-origin` itself, which needs no token.
            .header("sec-fetch-site", "cross-site")
            .await;
        let what = format!("{method} {path}");
        assert_eq!(
            u64::from(response.status().as_u16()),
            case["status"],
            "{what}"
        );
        for (name, key) in [
            ("content-type", "content_type"),
            ("cache-control", "cache_control"),
        ] {
            assert_eq!(response.header(name), case[key].as_str(), "{what}: {name}");
        }
        assert_eq!(response.text(), case["body"].as_str().unwrap(), "{what}");
    }
}
