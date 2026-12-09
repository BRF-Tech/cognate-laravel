
/// The `errors::` views whose page the app refuses (`REFUSED_VIEWS` in `src/errors.rs`: the
/// generator has no copy of its Laravel major's): such a page answers 501.
const REFUSED_PAGES: &[&str] = &[];

/// A route per case of php/tests/fixtures/cache-control.json, answering with the status and the
/// headers the app set there (an error page's case with the error), and two routes that answer
/// errors; each registered as a route outside the groups is (`src/routes/plain.rs`): its route
/// check first.
fn cache_control_routes(route: &mut laravel::routing::Router) {
    for (i, case) in crate::php::cache_control_tests::CACHE_CONTROL_CASES.iter().enumerate() {
        let (sets, error_page, status) = (case.1, case.5, case.6);
        route
            .get(&format!("/cache-control/case/{i}"), move || async move {
                if error_page {
                    return Err(crate::errors::Exception::http(status, String::new()));
                }
                let mut response = laravel::http::Response::new("x".to_owned())
                    .with_status(laravel::http::StatusCode::from_u16(status).unwrap());
                for &(header, value) in sets {
                    response.headers_mut().insert(
                        laravel::http::header::HeaderName::from_bytes(header.as_bytes()).unwrap(),
                        laravel::http::HeaderValue::from_str(value).unwrap(),
                    );
                }
                Ok::<_, laravel::Error>(response)
            })
            .middleware(crate::route_check::route_check);
    }
    route
        .get("/cache-control/abort", || async {
            Err::<laravel::http::Response, _>(crate::errors::Exception::http(404, String::new()))
        })
        .middleware(crate::route_check::route_check);
    route
        .get("/cache-control/fail", || async {
            Err::<laravel::http::Response, _>(laravel::Error::msg("cache-control"))
        })
        .middleware(crate::route_check::route_check);
}

/// The application with those routes added, with `APP_DEBUG` off.
fn cache_control_app() -> laravel::Application {
    crate::configure()
        .with_routing(|routing, _| {
            routing.routes(cache_control_routes);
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

/// The app sends each case's cache headers as PHP does (`Cache-Control`, `Pragma`, `Expires`),
/// through the route claim, and an error's response, which takes them from the error's
/// placeholder, has PHP's `no-cache, private`. Not here: the HTTP/1.0 and HTTPS cases (a test
/// request is HTTP/1.1 to the app's `http` URL; `crate::php`'s test has them). An error page the
/// app refuses (`REFUSED_PAGES`) answers 501, with PHP's cache headers.
#[laravel::test(app = cache_control_app)]
async fn the_cache_headers_are_phps(app: laravel::Application) {
    for (i, &(name, _, protocol, https, user_agent, error_page, status, cache_control, pragma, expires)) in
        crate::php::cache_control_tests::CACHE_CONTROL_CASES.iter().enumerate()
    {
        if protocol != "HTTP/1.1" || https {
            continue;
        }
        let mut request = app.get(format!("/cache-control/case/{i}"));
        if !user_agent.is_empty() {
            request = request.header("user-agent", user_agent);
        }
        let response = request.await;
        let status = if error_page && REFUSED_PAGES.contains(&status.to_string().as_str()) {
            501
        } else {
            status
        };
        assert_eq!(response.status().as_u16(), status, "{name}");
        assert_eq!(response.header("cache-control").unwrap_or(""), cache_control, "{name}");
        assert_eq!(response.header("pragma").unwrap_or(""), pragma, "{name}");
        assert_eq!(response.header("expires").unwrap_or(""), expires, "{name}");
    }
    for path in ["/cache-control/abort", "/cache-control/fail"] {
        let response = app.get(path).await;
        assert_eq!(response.header("cache-control"), Some("no-cache, private"), "{path}");
    }
}
