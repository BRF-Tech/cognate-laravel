//! `Route::redirect()` / `Route::permanentRedirect()` routes for laravel-rust 0.1.5:
//! `src/http/handlers/route_redirects.rs`, one handler per route over
//! `templates/laravel-rust-0.1/redirect.rs` (PHP's `RedirectController` and Symfony's
//! `RedirectResponse`, rule by rule). laravel-rust's own `route.redirect` answers with another
//! `Location` and no body, so it isn't used.

use std::fmt::Write as _;

use super::laravel_rust_0_1::HEADER;
use crate::ir::App;
use crate::names::string_literal as lit;

const RUNTIME: &str = include_str!("../../templates/laravel-rust-0.1/redirect.rs");

/// The response a handler builds from the template's rules (laravel-rust types).
const GLUE: &str = r#"
use laravel::axum::body::Body;
use laravel::axum::http::{HeaderValue, StatusCode, header};
use laravel::axum::response::Response;

/// PHP's `UrlGenerationException`, which a destination placeholder no parameter fills throws.
const URL_GENERATION_EXCEPTION: &[&str] = &[
    "Illuminate\\Routing\\Exceptions\\UrlGenerationException",
    "Exception",
    "Throwable",
];

/// PHP's `InvalidArgumentException`, which Symfony's `RedirectResponse` throws for an empty URL
/// or a status that isn't a redirect.
const INVALID_ARGUMENT_EXCEPTION: &[&str] = &[
    "InvalidArgumentException",
    "LogicException",
    "Exception",
    "Throwable",
];

/// `RedirectController::__invoke()`: the `Location` from the destination and the route's
/// parameters, Symfony's `RedirectResponse` page and headers. `Cache-Control` is what Symfony
/// sends: `no-cache, private`, except for a `301`, whose constructor removes it.
fn answer(request: &laravel::http::Request, destination: &str, status: u16) -> laravel::Result<Response> {
    let params: Vec<(String, String)> = request
        .current_route()
        .map(|route| route.params().to_vec())
        .unwrap_or_default();
    let url = match redirect_location(destination, &params) {
        Ok(url) => url,
        Err(missing) => {
            return Err(crate::errors::Exception::app(
                URL_GENERATION_EXCEPTION,
                redirect_missing_message(destination, &missing),
                Vec::new(),
            ));
        }
    };
    if url.is_empty() {
        return Err(crate::errors::Exception::app(
            INVALID_ARGUMENT_EXCEPTION,
            "Cannot redirect to an empty URL.",
            Vec::new(),
        ));
    }
    if !redirect_status_ok(status) {
        return Err(crate::errors::Exception::app(
            INVALID_ARGUMENT_EXCEPTION,
            format!("The HTTP status code is not a redirect (\"{status}\" given)."),
            Vec::new(),
        ));
    }
    let location = HeaderValue::try_from(url.as_str()).map_err(|_| laravel::abort(500))?;
    let mut response = Response::new(Body::from(redirect_page(&url)));
    *response.status_mut() = StatusCode::from_u16(status).map_err(|_| laravel::abort(500))?;
    let headers = response.headers_mut();
    headers.insert(header::LOCATION, location);
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"));
    if status != 301 {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache, private"));
    }
    Ok(response)
}
"#;

pub fn module(app: &App) -> String {
    let mut s = format!(
        "{HEADER}\n//! The app's redirect routes (`Route::redirect()`, `Route::permanentRedirect()`), answered as\n//! PHP's `RedirectController` answers them.\n\n"
    );
    for r in &app.redirects {
        let _ = writeln!(
            s,
            "/// PHP: `{}`{}: `{}`, `{}`.\npub async fn {}(request: laravel::http::Request) -> laravel::Result<Response> {{\n    answer(&request, {}, {})\n}}\n",
            r.route,
            r.source
                .as_ref()
                .map(|at| format!(" ({at})"))
                .unwrap_or_default(),
            r.destination,
            r.status,
            r.function,
            lit(&r.destination),
            r.status
        );
    }
    s.push_str(GLUE);
    s.push('\n');
    s.push_str(RUNTIME);
    s
}
