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
            // PHP answers it before its router: behind the connector too, whatever route takes `OPTIONS`.
            let named = app
                .request(Method::OPTIONS, path)
                .header("origin", origin)
                .header("access-control-request-method", "POST")
                .header("x-cognate-route", "OPTIONS harbour/{berth}")
                .await;
            assert_eq!(named.status().as_u16(), 204);
            assert_eq!(named.header("cache-control"), Some("no-cache, private"));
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

/// The file `php artisan down` writes, which the test below names.
fn down_file() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("cognate-down-{}", std::process::id()))
}

fn may_close() -> laravel::Application {
    crate::routes_app(&[
        ("COGNATE_DOWN_FILE", down_file().to_str().unwrap()),
        (
            "APP_KEY",
            "base64:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        ),
    ])
}

/// `php artisan down` closes this app too, until `php artisan up`.
#[laravel::test(app = may_close)]
async fn artisan_down_closes_the_app(app: laravel::Application) {
    let ask = async |path: &str| {
        app.request(Method::GET, path)
            .header("accept", "application/json")
            .await
    };
    // As the connector sends it, with the route it chose.
    let named = async |route: &str, accept: &str| {
        app.request(Method::GET, "/flash/input")
            .header("accept", accept)
            .header("x-cognate-route", route)
            .await
    };
    const ROUTE: &str = "GET|HEAD flash/input";
    let _ = std::fs::remove_file(down_file());
    // Open, the page redirects back.
    assert_eq!(ask("/flash/input").await.status().as_u16(), 302);
    assert_eq!(named(ROUTE, "text/html").await.status().as_u16(), 302);
    assert_eq!(named("GET|HEAD other", "text/html").await.status().as_u16(), 409);
    let down = r#"{"except":["elsewhere","flash/*"],"redirect":null,"retry":60,"refresh":15,"secret":null,"status":503,"template":null}"#;
    std::fs::write(down_file(), down).unwrap();
    let closed = ask("/flash/input").await;
    assert_eq!(closed.status().as_u16(), 503);
    assert_eq!(closed.header("retry-after"), Some("60"));
    assert_eq!(closed.header("refresh"), Some("15"));
    assert!(closed.text().contains("Service Unavailable"), "{}", closed.text());
    // The connector's request gets the same, and so does one with the name of another route.
    for route in [ROUTE, "GET|HEAD other"] {
        for accept in ["application/json", "text/html"] {
            let closed = named(route, accept).await;
            assert_eq!(closed.status().as_u16(), 503, "{route} {accept}");
            assert_eq!(closed.header("retry-after"), Some("60"));
            assert_eq!(closed.header("refresh"), Some("15"));
            assert_eq!(closed.header("cache-control"), Some("no-cache, private"));
            assert_eq!(closed.header("x-cognate-directive"), None);
        }
    }
    // A path PHP leaves open too, which no route has. The file alone opens none.
    assert_eq!(ask("/elsewhere").await.status().as_u16(), 404);
    std::fs::write(down_file(), r#"{"status":500,"template":"<p>Back soon</p>"}"#).unwrap();
    let page = app
        .request(Method::GET, "/flash/input")
        .header("accept", "text/html")
        .await;
    assert_eq!((page.status().as_u16(), page.text().as_str()), (500, "<p>Back soon</p>"));
    let page = named(ROUTE, "text/html").await;
    assert_eq!((page.status().as_u16(), page.text().as_str()), (500, "<p>Back soon</p>"));
    assert_eq!(page.header("cache-control"), Some("no-cache, private"));
    // PHP has no page for a request that expects JSON.
    let json = ask("/flash/input").await;
    assert_eq!(json.status().as_u16(), 500);
    assert!(!json.text().contains("Back soon"), "{}", json.text());
    // One that can't be read closes the app as well.
    std::fs::write(down_file(), "{").unwrap();
    assert_eq!(ask("/flash/input").await.status().as_u16(), 503);
    assert_eq!(named(ROUTE, "text/html").await.status().as_u16(), 503);
    std::fs::remove_file(down_file()).unwrap();
    assert_eq!(ask("/flash/input").await.status().as_u16(), 302);
}
