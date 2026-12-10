
/// laravel-rust's CSRF check reads `_token` from PHP's `input()`, the query's included, as PHP's
/// `VerifyCsrfToken` does with `$request->input('_token')` (the observatory fixture's CSRF cases,
/// `query_token`: a JSON body with the page's token in the query passes in PHP). A cross-site
/// request with the session's token in the query passes the check; one with another token answers
/// 419.
#[laravel::test(app = boot_app)]
async fn boot_php_input_csrf_query_token(app: laravel::Application) {
    let send = |token: &str| {
        app.request(laravel::http::Method::POST, format!("/cognate-input-route?_token={token}"))
            .with_session(serde_json::json!({ "_token": "cognate-boot-token" }))
            .header("sec-fetch-site", "cross-site")
            .header("accept", "application/json")
            .header("content-type", "application/json")
            .body("{}")
    };
    let passed = send("cognate-boot-token").await;
    assert_ne!(passed.status().as_u16(), 419, "{}", passed.text());
    send("forged").await.assert_status(419_u16);
}
