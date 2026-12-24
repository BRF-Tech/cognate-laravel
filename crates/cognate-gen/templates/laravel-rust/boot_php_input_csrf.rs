use crate::http::php_input::PhpCsrf;

/// Exercise the generated web stack without relying on the application's
/// action to accept an empty form, have a database or allow a guest.
fn csrf_boot_app() -> laravel::Application {
    match crate::http::php_input::LARAVEL_MAJOR {
        Some(13) => csrf_13(),
        _ => csrf_12(),
    }
}

/// The app's own stack with this configuration in place of the app's.
fn csrf_boot_app_for(csrf: &'static PhpCsrf) -> laravel::Application {
    crate::configure()
        .with_middleware(move |middleware, _| {
            middleware.web(|web| {
                web.replace(crate::http::php_input::NativeCsrf(csrf));
            });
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
    const CSRF: PhpCsrf = PhpCsrf::defaults(false);
    csrf_boot_app_for(&CSRF)
}

fn csrf_13() -> laravel::Application {
    const CSRF: PhpCsrf = PhpCsrf::defaults(true);
    csrf_boot_app_for(&CSRF)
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

fn csrf_origin_only() -> laravel::Application {
    const CSRF: PhpCsrf = PhpCsrf { origin_only: true, ..PhpCsrf::defaults(true) };
    csrf_boot_app_for(&CSRF)
}

fn csrf_same_site() -> laravel::Application {
    const CSRF: PhpCsrf = PhpCsrf { allow_same_site: true, ..PhpCsrf::defaults(true) };
    csrf_boot_app_for(&CSRF)
}

fn csrf_except() -> laravel::Application {
    const CSRF: PhpCsrf = PhpCsrf { except: &["/cognate-boot-*"], ..PhpCsrf::defaults(true) };
    csrf_boot_app_for(&CSRF)
}

fn csrf_excluded() -> laravel::Application {
    const CSRF: PhpCsrf = PhpCsrf {
        excluded: &[(&["POST"], None, "/cognate-boot-csrf")],
        ..PhpCsrf::defaults(true)
    };
    csrf_boot_app_for(&CSRF)
}

fn csrf_removed() -> laravel::Application {
    const CSRF: PhpCsrf = PhpCsrf { class: None, ..PhpCsrf::defaults(true) };
    csrf_boot_app_for(&CSRF)
}

fn csrf_no_cookie() -> laravel::Application {
    const CSRF: PhpCsrf = PhpCsrf { add_http_cookie: false, ..PhpCsrf::defaults(true) };
    csrf_boot_app_for(&CSRF)
}

fn csrf_unread() -> laravel::Application {
    const CSRF: PhpCsrf = PhpCsrf { unread: Some("computed"), ..PhpCsrf::defaults(true) };
    csrf_boot_app_for(&CSRF)
}

/// Each case: `Sec-Fetch-Site`, whether the valid token is sent, the status; a passed request
/// sends `XSRF-TOKEN` when `cookie` says so.
async fn csrf_cases(app: &laravel::Application, cookie: bool, cases: &[(&str, bool, u16)]) {
    for &(site, token, status) in cases {
        let mut request = app
            .post("/cognate-boot-csrf")
            .with_session(serde_json::json!({ "_token": "cognate-boot-token" }))
            .header("accept", "application/json")
            .header("sec-fetch-site", site);
        if token {
            request = request.header("x-csrf-token", "cognate-boot-token");
        }
        let response = request.await;
        response.assert_status(status).assert_header_missing("x-csrf-error");
        let sent = response.headers().get_all("set-cookie").iter()
            .filter_map(laravel_http::cookie::parse_set_cookie)
            .any(|c| c.name() == "XSRF-TOKEN");
        assert_eq!(sent, cookie && status == 200, "{site}, token {token}: XSRF-TOKEN");
        if status == 403 {
            response.assert_json_path("message", "Origin mismatch.");
        }
    }
}

/// `preventRequestForgery(originOnly: true)`: no token passes, and no `XSRF-TOKEN` is sent.
#[laravel::test(app = csrf_origin_only)]
async fn boot_csrf_origin_only(app: laravel::Application) {
    csrf_cases(&app, false, &[
        ("same-origin", false, 200),
        ("same-site", true, 403),
        ("cross-site", true, 403),
        ("none", true, 403),
    ])
    .await;
}

/// `preventRequestForgery(allowSameSite: true)`.
#[laravel::test(app = csrf_same_site)]
async fn boot_csrf_allow_same_site(app: laravel::Application) {
    csrf_cases(&app, true, &[
        ("same-origin", false, 200),
        ("same-site", false, 200),
        ("cross-site", false, 419),
        ("cross-site", true, 200),
    ])
    .await;
}

/// `preventRequestForgery(except: [..])`: no check, `XSRF-TOKEN` still sent.
#[laravel::test(app = csrf_except)]
async fn boot_csrf_except(app: laravel::Application) {
    csrf_cases(&app, true, &[("cross-site", false, 200)]).await;
}

/// `->withoutMiddleware(..)` on the route: no check, no `XSRF-TOKEN`.
#[laravel::test(app = csrf_excluded)]
async fn boot_csrf_excluded_route(app: laravel::Application) {
    csrf_cases(&app, false, &[("cross-site", false, 200)]).await;
}

/// The middleware taken out of the group.
#[laravel::test(app = csrf_removed)]
async fn boot_csrf_removed(app: laravel::Application) {
    csrf_cases(&app, false, &[("cross-site", false, 200)]).await;
}

/// A class with `$addHttpCookie = false`.
#[laravel::test(app = csrf_no_cookie)]
async fn boot_csrf_without_its_cookie(app: laravel::Application) {
    csrf_cases(&app, false, &[
        ("same-origin", false, 200),
        ("cross-site", true, 200),
        ("cross-site", false, 419),
    ])
    .await;
}

/// A configuration the generator couldn't read: a write answers 501, a read goes on.
#[laravel::test(app = csrf_unread)]
async fn boot_csrf_unread(app: laravel::Application) {
    csrf_cases(&app, true, &[("same-origin", true, 501), ("cross-site", false, 501)]).await;
    app.get("/cognate-boot-cookies")
        .with_session(serde_json::json!({ "_token": "cognate-boot-token" }))
        .await
        .assert_status(200_u16);
}
