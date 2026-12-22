
/// Exercise the generated web stack without relying on the application's
/// action to accept an empty form, have a database or allow a guest.
fn csrf_boot_app() -> laravel::Application {
    csrf_boot_app_for(None)
}

fn csrf_boot_app_for(major: Option<u64>) -> laravel::Application {
    crate::configure()
        .with_middleware(move |middleware, _| {
            if let Some(major) = major {
                middleware.web(|web| {
                    web.replace(crate::http::php_input::NativeCsrf(Some(major)));
                });
            }
        })
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.post("/cognate-boot-csrf", || async { "accepted" });
                route.get("/cognate-boot-cookies", || async {
                    laravel::http::Response::new("issued").with_cookie(("other-cookie", "cognate-boot-token"))
                });
                route.get("/cognate-boot-denied", || async {
                    Err::<laravel::http::Response, _>(laravel::abort_with(403, "CSRF token mismatch."))
                });
            });
        })
        .with_errors(|errors, _| {
            errors.respond(|response, error, request| {
                if request.header("x-custom-render") == Some("yes") {
                    let e = crate::errors::Exception::of_request(error, request);
                    assert!(e.is(crate::errors::HTTP_EXCEPTION[0]));
                    assert_eq!(e.status_code(), 419);
                    assert_eq!(e.message, "CSRF token mismatch.");
                    assert_eq!(response.status().as_u16(), 419);
                    assert!(!response.headers().contains_key("x-csrf-error"));
                    return laravel::http::Response::new("handled")
                        .with_status(409)
                        .with_header("x-csrf-error", "application");
                }
                response
            });
        })
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_DEBUG", "false"),
            ("QUEUE_CONNECTION", "sync"),
            ("CACHE_STORE", "memory"),
            ("SESSION_DRIVER", "memory"),
        ])
        .create()
}

/// laravel-rust's CSRF check reads `_token` from PHP's `input()`, the query's included, as PHP's
/// `VerifyCsrfToken` does with `$request->input('_token')` (the observatory fixture's CSRF cases,
/// `query_token`: a JSON body with the page's token in the query passes in PHP). A cross-site
/// request with the session's token in the query passes the check; one with another token answers
/// 419.
#[laravel::test(app = csrf_boot_app)]
async fn boot_php_input_csrf_query_token(app: laravel::Application) {
    let send = |token: &str| {
        app.post(format!("/cognate-boot-csrf?_token={token}"))
            .with_session(serde_json::json!({ "_token": "cognate-boot-token" }))
            .header("sec-fetch-site", "cross-site")
            .header("accept", "application/json")
            .header("content-type", "application/json")
            .body("{}")
    };
    let passed = send("cognate-boot-token").await;
    passed.assert_status(200_u16).assert_header_missing("x-csrf-error");
    assert_eq!(passed.text(), "accepted");
    send("forged")
        .await
        .assert_status(419_u16)
        .assert_header_missing("x-csrf-error")
        .assert_json_path("message", "CSRF token mismatch.");

    let missing = app
        .request(laravel::http::Method::POST, "/cognate-input-route")
        .header("sec-fetch-site", "cross-site")
        .header("accept", "text/html")
        .await;
    let expected = if REFUSED_PAGES.contains(&"419") { 501_u16 } else { 419_u16 };
    missing.assert_status(expected).assert_header_missing("x-csrf-error");
    if expected == 419 {
        missing.assert_header_contains("content-type", "text/html");
    }

    let custom = app
        .post("/cognate-boot-csrf")
        .header("sec-fetch-site", "cross-site")
        .header("x-custom-render", "yes")
        .header("accept", "application/json")
        .await;
    custom.assert_status(409_u16).assert_header("x-csrf-error", "application");
    assert_eq!(custom.text(), "handled");

    // An ordinary denial with exactly the same message stays a 403.
    app.get("/cognate-boot-denied")
        .header("accept", "application/json")
        .await
        .assert_status(403_u16)
        .assert_header_missing("x-csrf-error");
}

// Exercise both recorded Laravel majors on the same kernel and route.
fn csrf_12() -> laravel::Application {
    csrf_boot_app_for(Some(12))
}

fn csrf_13() -> laravel::Application {
    csrf_boot_app_for(Some(13))
}

async fn csrf_major(app: &laravel::Application, origin_passes: bool) {
    crate::http::php_input::check_csrf_sources(app).await;
    for token in [None, Some("bad"), Some("cognate-boot-token")] {
        let mut request = app
            .post("/cognate-boot-csrf")
            .with_session(serde_json::json!({ "_token": "cognate-boot-token" }))
            .header("accept", "application/json")
            .header("sec-fetch-site", "same-origin");
        if let Some(token) = token {
            request = request.header("x-csrf-token", token);
        }
        let ok = origin_passes || token == Some("cognate-boot-token");
        let response = request.await;
        response.assert_status(if ok { 200_u16 } else { 419_u16 }).assert_header_missing("x-csrf-error");
        if ok {
            assert_eq!(response.text(), "accepted");
        }
    }

    // Two encrypted cookies with the same plaintext. Only XSRF-TOKEN may be replayed
    // as the X-XSRF-TOKEN header, including when PHP skips the literal "0".
    let response = app
        .get("/cognate-boot-cookies")
        .with_session(serde_json::json!({ "_token": "cognate-boot-token" }))
        .await;
    response.assert_status(200_u16).assert_cookie("XSRF-TOKEN", "cognate-boot-token")
        .assert_cookie("other-cookie", "cognate-boot-token");
    let cookie = |name: &str| {
        response.headers().get_all("set-cookie").iter()
            .filter_map(laravel_http::cookie::parse_set_cookie)
            .find(|cookie| cookie.name() == name)
            .expect("encrypted test cookie")
            .value().to_owned()
    };
    for (name, header, status) in [
        ("XSRF-TOKEN", "0", 200_u16),
        ("other-cookie", "0", 419),
        ("XSRF-TOKEN", "bad", 419),
    ] {
        app.post("/cognate-boot-csrf")
            .with_session(serde_json::json!({ "_token": "cognate-boot-token" }))
            .header("sec-fetch-site", "cross-site")
            .header("accept", "application/json")
            .header("content-type", "application/x-www-form-urlencoded")
            .header("x-csrf-token", header)
            .header("x-xsrf-token", cookie(name))
            .body("_token=0")
            .await
            .assert_status(status)
            .assert_header_missing("x-csrf-error");
    }
}

#[laravel::test(app = csrf_12)]
async fn boot_csrf_laravel_12(app: laravel::Application) {
    csrf_major(&app, false).await;
}

#[laravel::test(app = csrf_13)]
async fn boot_csrf_laravel_13(app: laravel::Application) {
    csrf_major(&app, true).await;
}
