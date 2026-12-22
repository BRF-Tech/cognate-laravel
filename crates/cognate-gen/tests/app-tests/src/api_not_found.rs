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

fn prefixed_app(custom: bool) -> laravel::Application {
    app::configure()
        .with_routing(move |routing, _| {
            routing.api_prefix("/v2").api(move |route| {
                route.get("/intentional", || async { laravel::abort(404) });
                if custom {
                    route.fallback(|| async { laravel::abort_with(404, "application fallback") });
                }
            });
        })
        .for_testing(concat!(env!("CARGO_MANIFEST_DIR"), "/../golden/routes-app"))
        .with_envs([
            ("APP_DEBUG", "false"),
            ("QUEUE_CONNECTION", "sync"),
            ("CACHE_STORE", "memory"),
            ("SESSION_DRIVER", "memory"),
        ])
        .create()
}

fn prefixed() -> laravel::Application {
    prefixed_app(false)
}

fn with_fallback() -> laravel::Application {
    prefixed_app(true)
}

#[laravel::test(app = prefixed)]
async fn api_misses_follow_the_prefix_and_preserve_handler_errors(app: laravel::Application) {
    for path in ["/v2", "/v2/a%20b/missing"] {
        app.get(format!("{path}?page=2"))
            .header("accept", "application/json")
            .await
            .assert_status(404_u16)
            .assert_json_path(
                "message",
                format!("The route {} could not be found.", &path[1..]),
            );
    }
    app.get("/v2/intentional")
        .header("accept", "application/json")
        .await
        .assert_status(404_u16)
        .assert_json_path("message", "Not Found");
}

#[laravel::test(app = with_fallback)]
async fn the_application_can_replace_the_api_fallback(app: laravel::Application) {
    app.get("/v2/missing")
        .header("accept", "application/json")
        .await
        .assert_status(404_u16)
        .assert_json_path("message", "application fallback");
}

#[laravel::test(app = app)]
async fn a_rejected_parameter_preserves_other_verbs_only_at_the_literal(app: laravel::Application) {
    for method in [Method::GET, Method::HEAD, Method::DELETE, Method::OPTIONS] {
        let options = method == Method::OPTIONS;
        let response = app
            .request(method, "/route-methods/spools/new?sort=asc")
            .header("accept", "application/json")
            .await;
        assert_eq!(response.status().as_u16(), if options { 200 } else { 405 });
        assert_eq!(response.header("allow"), Some("POST"));
    }
    for (path, status, allow) in [
        ("/route-methods/spools/abc", 404_u16, None),
        ("/route-methods/spools/5", 405_u16, Some("GET, HEAD")),
    ] {
        let response = app
            .request(Method::DELETE, path)
            .header("accept", "application/json")
            .await;
        assert_eq!(response.status().as_u16(), status);
        assert_eq!(response.header("allow"), allow);
    }
}
