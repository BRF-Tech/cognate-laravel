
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
    // Its cache headers come from the route claim (`src/route_check.rs`), or for a router miss
    // from `respond` (`crate::route_check::miss_cache_headers`).
    json.headers_mut().insert(
        laravel::http::header::CONTENT_TYPE,
        laravel::http::HeaderValue::from_static("application/json"),
    );
    Some(json)
}

/// The headers of the page PHP's handler renders for an error it answers no other way
/// (`prepareResponse`, `:952-965`: not a validation error, an unauthenticated request, an
/// exception class with its own `render()` or a request PHP answers with JSON):
/// `toIlluminateResponse` makes the page's computed `Cache-Control` its own
/// (`crate::php::page_cache_control`). The route claim, or `respond` for a router miss, computes
/// the response's from it.
fn page_headers(e: &Exception, request: &Request, mut response: Response) -> Response {
    let page = !(e.is(VALIDATION_EXCEPTION[0])
        || e.is(AUTHENTICATION_EXCEPTION[0])
        || RENDERS_ITSELF.iter().any(|class| e.is(class))
        || should_render_json(e, request));
    if page {
        crate::php::page_cache_control(response.headers_mut());
    }
    response
}

#[cfg(test)]
mod error_json_headers_tests {
    use super::*;

    /// Errors the generated code raises, answered on a JSON request: PHP's status, body and
    /// `Content-Type` (php/tests/fixtures/error-json.json), whatever Laravel Rust's response
    /// had; the `Cache-Control` the route claim gives a response without one
    /// (`crate::php::php_cache_headers`) is the table's.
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
            let mut cached = laravel::http::HeaderMap::new();
            crate::php::php_cache_headers(&mut cached, false, false, "");
            assert_eq!(header(laravel::http::header::CACHE_CONTROL), "", "{name}");
            assert_eq!(
                cached.get(laravel::http::header::CACHE_CONTROL).unwrap().to_str().unwrap(),
                cache_control,
                "{name}"
            );
            let _ = body;
        }
    }

    /// Where the generated code stops, the answer is its 501: the app's render callbacks don't
    /// see it (PHP has no such error to hand them), and the body doesn't say why (the log does).
    #[tokio::test]
    async fn a_guard_answers_501_before_the_apps_callbacks() {
        let request = Request::from_http(
            laravel::axum::http::Request::builder()
                .uri("/api/guard")
                .header("accept", "application/json")
                .body(laravel::axum::body::Body::empty())
                .unwrap(),
        );
        let error = Exception::not_raised_as_php();
        let reason = Exception::of(&error).message;
        let laravel_rusts = Response::new("{}".to_owned())
            .with_status(laravel::http::StatusCode::NOT_IMPLEMENTED);
        let answer = respond(laravel_rusts, &error, &request);
        assert_eq!(answer.status().as_u16(), 501);
        let body = laravel::axum::body::to_bytes(answer.into_http().into_body(), usize::MAX)
            .await
            .unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();
        assert!(!body.contains(&reason), "{body}");
        if should_render_json(&Exception::of(&error), &request) {
            let json: serde_json::Value = serde_json::from_str(&body).unwrap();
            assert_eq!(json, serde_json::json!({ "message": "Not Implemented" }));
        }
    }
}
