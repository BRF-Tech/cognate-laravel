
/// PHP's `input()` on a `web` route that reads it (src/http/php_input.rs): a JSON body that isn't
/// JSON answers 501 before the session and the CSRF check read it (laravel-rust 0.1.5 answers 400
/// there, where PHP's `json_decode()` gives null and the route answers), and the same body on a
/// path no route answers leaves the router's answer as it is.
#[laravel::test(app = boot_app)]
async fn boot_php_input(app: laravel::Application) {
    app.request(laravel::http::Method::POST, "/cognate-input-route")
        .header("accept", "application/json")
        .header("content-type", "application/json")
        .body("{\"name\":")
        .await
        .assert_status(501_u16);
    app.post("/cognate-boot-check")
        .header("accept", "application/json")
        .header("content-type", "application/json")
        .body("{\"name\":")
        .await
        .assert_status(404_u16);
}
