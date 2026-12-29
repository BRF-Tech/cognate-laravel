//! How the PHP app configures its HTTP middleware: any `Host` in production, and config/cors.php.

use laravel::http::Method;
use laravel::testing::MakesHttpRequests;

fn production() -> laravel::Application {
    crate::routes_app(&[
        ("APP_ENV", "production"),
        ("APP_URL", "https://quay.example"),
        (
            "APP_KEY",
            "base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        ),
    ])
}

/// PHP has no `TrustHosts` unless the app asks for it: a `Host` that isn't `APP_URL`'s is served.
#[laravel::test(app = production)]
async fn a_host_that_is_not_the_apps_is_served_in_production(app: laravel::Application) {
    for host in ["quay.example", "10.4.0.12:8080", "pier.example"] {
        let response = app
            .request(Method::GET, "/elsewhere")
            .header("host", host)
            .await;
        assert_eq!(response.status().as_u16(), 404, "{host}");
    }
}

/// The routes under `harbour/*` answer the two origins of config/cors.php and no other.
#[laravel::test(app = production)]
async fn cors_answers_as_the_apps_config_says(app: laravel::Application) {
    let cases = [
        ("/harbour/1", "https://quay.example", true),
        ("/harbour/1", "https://north.pier.example", true),
        ("/harbour/1", "https://pier.example", false),
        ("/harbour/1", "https://quay.example.net", false),
        ("/api/harbour", "https://quay.example", false),
    ];
    for (path, origin, allowed) in cases {
        let expected = allowed.then_some(origin);
        let preflight = app
            .request(Method::OPTIONS, path)
            .header("origin", origin)
            .header("access-control-request-method", "POST")
            .header("access-control-request-headers", "x-berth")
            .await;
        let header = |name| preflight.header(name);
        assert_eq!(
            header("access-control-allow-origin"),
            expected,
            "{path} {origin}"
        );
        if allowed {
            assert_eq!(preflight.status().as_u16(), 204);
            assert_eq!(header("access-control-allow-methods"), Some("GET, POST"));
            assert_eq!(header("access-control-allow-headers"), Some("x-berth"));
            assert_eq!(header("access-control-allow-credentials"), Some("true"));
            assert_eq!(header("access-control-max-age"), Some("600"));
        }
        let response = app
            .request(Method::GET, path)
            .header("origin", origin)
            .await;
        let header = |name| response.header(name);
        assert_eq!(
            header("access-control-allow-origin"),
            expected,
            "{path} {origin}"
        );
        if allowed {
            assert_eq!(header("access-control-expose-headers"), Some("X-Tide"));
        }
    }
}

/// PHP adds neither security header. The app's session isn't PHP's, and neither is its cookie's name.
#[laravel::test(app = production)]
async fn a_page_has_phps_headers_and_session_cookie(app: laravel::Application) {
    let response = app.request(Method::GET, "/flash/input").await;
    for name in ["x-frame-options", "x-content-type-options"] {
        assert_eq!(response.header(name), None, "{name}");
    }
    let cookies: Vec<&str> = response
        .headers()
        .get_all("set-cookie")
        .iter()
        .map(|v| v.to_str().unwrap().split('=').next().unwrap())
        .collect();
    assert!(
        cookies.contains(&"app_rust_session") && !cookies.contains(&"harbour-session"),
        "{cookies:?}"
    );
}
