//! A status without an `errors::` view: the page is Symfony's, byte for byte
//! (php/tests/fixtures/symfony-error-page.json), and only where PHP renders it.

use laravel::http::Method;
use laravel::testing::MakesHttpRequests;

fn app() -> laravel::Application {
    crate::routes_app(&[])
}

const POST_ONLY_MISS: &str = "/route-methods/quills/7";

fn page_405() -> String {
    let table: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../php/tests/fixtures/symfony-error-page.json"
    ))
    .unwrap();
    table["page_405"].as_str().unwrap().to_owned()
}

#[laravel::test(app = app)]
async fn a_405_is_symfonys_page(app: laravel::Application) {
    let html = app
        .request(Method::POST, POST_ONLY_MISS)
        .header("accept", "text/html")
        .await;
    assert_eq!(html.status().as_u16(), 405);
    assert_eq!(html.header("allow"), Some("GET, HEAD"));
    assert_eq!(
        html.header("content-type"),
        Some("text/html; charset=utf-8")
    );
    assert_eq!(html.header("cache-control"), Some("no-cache, private"));
    assert_eq!(html.text(), page_405());

    // A request that wants JSON gets JSON, and a status with a view its view.
    let json = app
        .request(Method::POST, POST_ONLY_MISS)
        .header("accept", "application/json")
        .await;
    assert_eq!(json.status().as_u16(), 405);
    assert_eq!(json.header("content-type"), Some("application/json"));
    let missing = app
        .request(Method::GET, "/nowhere")
        .header("accept", "text/html")
        .await;
    assert_eq!(missing.status().as_u16(), 404);
    assert!(!missing.text().contains("Oops! An Error Occurred"));
}
