
/// The routes of php/tests/fixtures/router-errors.json, registered as a route outside the groups
/// is (`src/routes/plain.rs`): its route check first.
fn router_errors_routes(route: &mut laravel::routing::Router) {
    route.get("/router-errors/items/{item}", router_errors_route).middleware(crate::route_check::route_check);
    route.post("/router-errors/items/new", router_errors_route).middleware(crate::route_check::route_check);
    route.put("/router-errors/items/{item}", router_errors_route).middleware(crate::route_check::route_check);
    route.delete("/router-errors/items/{item}", router_errors_route).middleware(crate::route_check::route_check);
    route.patch("/router-errors/notes", router_errors_route).middleware(crate::route_check::route_check);
    route.post("/router-errors/notes", router_errors_route).middleware(crate::route_check::route_check);
    route.get("/router-errors/only-get", router_errors_route).middleware(crate::route_check::route_check);
}

async fn router_errors_route() -> laravel::Result<laravel::http::Response> {
    Ok(laravel::http::Response::new("route".to_owned()))
}

/// The application with those routes added, with `APP_DEBUG` off.
fn router_errors_app() -> laravel::Application {
    crate::configure()
        .with_routing(|routing, _| {
            routing.routes(router_errors_routes);
        })
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_DEBUG", "false"),
            ("COGNATE_BRIDGE_URL", "http://127.0.0.1:9"),
            ("QUEUE_CONNECTION", "sync"),
            ("CACHE_STORE", "memory"),
            ("SESSION_DRIVER", "memory"),
        ])
        .create()
}

/// The app answers a status without a view with Symfony's page (the report's `error_pages` unit).
const SYMFONY_PAGE: bool = false;

/// The app answers each request of the table as PHP does: status, `Allow`, `Content-Type`, the
/// cache headers, and the JSON body byte for byte. Not here: an HTML `405`'s `Content-Type`
/// where the app hasn't PHP's page (`SYMFONY_PAGE`); a body for `HEAD` (none goes out); the HTTP/1.0 requests (a
/// test request is HTTP/1.1; `crate::route_check`'s test has them); a path the bridge forwards to
/// PHP; and `PATCH router-errors/items/new`, whose `Allow` in PHP has the methods of
/// `router-errors/items/{item}` too, a route on another Laravel Rust pattern. A page the app
/// refuses (`REFUSED_PAGES`) answers 501, with the rest as PHP's.
#[laravel::test(app = router_errors_app)]
async fn the_router_answers_as_php(app: laravel::Application) {
    for &(method, path, accept, protocol, status, allow, content_type, cache_control, pragma, expires, body, _) in
        crate::route_check::router_errors_tests::ROUTER_ERRORS_CASES
    {
        if protocol != "HTTP/1.1"
            || (method, path) == ("PATCH", "/router-errors/items/new")
            || crate::route_check::forwarded(path, status == 404)
        {
            continue;
        }
        let case = format!("{method} {path} {accept}");
        let status = if accept == "html" && REFUSED_PAGES.contains(&status.to_string().as_str()) {
            501
        } else {
            status
        };
        let response = app
            .request(laravel::http::Method::from_bytes(method.as_bytes()).unwrap(), path)
            .header(
                "accept",
                if accept == "json" { "application/json" } else { "text/html" },
            )
            .await;
        assert_eq!(response.status().as_u16(), status, "{case}");
        assert_eq!(response.header("allow").unwrap_or(""), allow, "{case}");
        assert_eq!(response.header("cache-control").unwrap_or(""), cache_control, "{case}");
        assert_eq!(response.header("pragma").unwrap_or(""), pragma, "{case}");
        assert_eq!(response.header("expires").unwrap_or(""), expires, "{case}");
        if accept == "json" || status != 405 || SYMFONY_PAGE {
            assert_eq!(response.header("content-type").unwrap_or(""), content_type, "{case}");
        }
        if accept == "json" && method != "HEAD" {
            assert_eq!(response.text(), body, "{case}");
        }
    }
}
