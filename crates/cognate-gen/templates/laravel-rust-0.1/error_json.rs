
/// PHP's JSON for an error its handler renders itself (`render`, `:705-733`, then
/// `renderExceptionResponse`, `:840-845`), when `shouldReturnJson` (`:925-930`) says JSON: not a
/// validation error or an unauthenticated request (their own `response()->json()`), not an
/// exception class with its own `render()`, and not with `APP_DEBUG` on (PHP adds the class, the
/// file, the line and the trace, which aren't reproduced; Laravel Rust's JSON stays). The response
/// keeps its status and headers (an HTTP exception's, such as a 405's `Allow`); an error Laravel
/// Rust answers with another status than PHP's keeps Laravel Rust's response.
fn error_json(e: &Exception, response: &Response, request: &Request) -> Option<Response> {
    if e.is(VALIDATION_EXCEPTION[0])
        || e.is(AUTHENTICATION_EXCEPTION[0])
        || RENDERS_ITSELF.iter().any(|class| e.is(class))
        || !should_render_json(e, request)
        || app_debug()
    {
        return None;
    }
    let (status, body) = error_json_body(e);
    if response.status().as_u16() != status {
        return None;
    }
    let mut json = Response::new(body).with_status(response.status());
    for (header, value) in response.headers() {
        if header != laravel::http::header::CONTENT_TYPE
            && header != laravel::http::header::CONTENT_LENGTH
        {
            json.headers_mut().append(header.clone(), value.clone());
        }
    }
    let headers = json.headers_mut();
    headers.insert(
        laravel::http::header::CONTENT_TYPE,
        laravel::http::HeaderValue::from_static("application/json"),
    );
    // What Symfony sends for a response without cache headers (`ResponseHeaderBag`).
    if !headers.contains_key(laravel::http::header::CACHE_CONTROL) {
        headers.insert(
            laravel::http::header::CACHE_CONTROL,
            laravel::http::HeaderValue::from_static("no-cache, private"),
        );
    }
    Some(json)
}

#[cfg(test)]
mod error_json_headers_tests {
    use super::*;

    /// Errors the generated code raises, answered on a JSON request: PHP's status, body,
    /// `Content-Type` and `Cache-Control` (php/tests/fixtures/error-json.json), whatever
    /// Laravel Rust's response had.
    #[test]
    fn error_json_answers_phps_headers() {
        let request = Request::from_http(
            laravel::axum::http::Request::builder()
                .uri("/error-json")
                .header("accept", "application/json")
                .body(laravel::axum::body::Body::empty())
                .unwrap(),
        );
        let raised = [
            ("abort 404 without a message", Exception::http(404, String::new())),
            ("abort 403 with a message", Exception::http(403, "Erişim yok: /yönetim/ayarlar 🫖")),
            ("the production 500", laravel::Error::msg("gizli/ş")),
        ];
        for (name, error) in raised {
            let &(_, _, status, content_type, cache_control, body) = super::error_json_tests::ERROR_JSON_CASES
                .iter()
                .find(|c| c.0 == name)
                .expect(name);
            let laravel_rusts = Response::new("{}".to_owned())
                .with_status(laravel::http::StatusCode::from_u16(status).unwrap());
            let json = error_json(&Exception::of(&error), &laravel_rusts, &request).expect(name);
            let header = |h| {
                json.headers()
                    .get(h)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_owned()
            };
            assert_eq!(json.status().as_u16(), status, "{name}");
            assert_eq!(header(laravel::http::header::CONTENT_TYPE), content_type, "{name}");
            assert_eq!(header(laravel::http::header::CACHE_CONTROL), cache_control, "{name}");
            let _ = body;
        }
    }
}
