//! Inertia's global middleware `EnsureGetOnRedirect`
//! (vendor/inertiajs/inertia-laravel/src/Middleware/EnsureGetOnRedirect.php, Inertia 3.0.5 on): a
//! `302` to an Inertia request that is a `PUT`, `PATCH` or `DELETE` is a `303`, so the browser
//! follows it with a `GET`.

use laravel::axum::http::{HeaderMap, Method};
use laravel::http::{Next, Request, Response, StatusCode, middleware};

/// Appended to the global middleware in `src/app.rs`, after the one that applies `_method`: PHP
/// reads the method after it as well.
#[middleware]
pub async fn get_on_redirect(request: Request, next: Next) -> laravel::Result<Response> {
    let applies = follows_with_get(request.method(), request.headers());
    let response = next.run(request).await;
    Ok(if applies && response.status().as_u16() == 302 {
        response.with_status(StatusCode::SEE_OTHER)
    } else {
        response
    })
}

/// `$request->header('X-Inertia')` as PHP's condition, so neither `""` nor `"0"`.
fn follows_with_get(method: &Method, headers: &HeaderMap) -> bool {
    let inertia = headers
        .get("x-inertia")
        .is_some_and(|v| !matches!(v.as_bytes(), b"" | b"0"));
    inertia && matches!(*method, Method::PUT | Method::PATCH | Method::DELETE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use laravel::axum::http::HeaderValue;

    #[test]
    fn only_an_inertia_write_that_keeps_its_method_is_followed_with_get() {
        for (method, header, expected) in [
            (Method::PUT, Some("true"), true),
            (Method::PATCH, Some("true"), true),
            (Method::DELETE, Some("1"), true),
            (Method::POST, Some("true"), false),
            (Method::GET, Some("true"), false),
            (Method::PUT, Some("0"), false),
            (Method::PUT, Some(""), false),
            (Method::PUT, None, false),
        ] {
            let mut headers = HeaderMap::new();
            if let Some(value) = header {
                headers.insert("x-inertia", HeaderValue::from_static(value));
            }
            assert_eq!(
                follows_with_get(&method, &headers),
                expected,
                "{method} {header:?}"
            );
        }
    }
}
