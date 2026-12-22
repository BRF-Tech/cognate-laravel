
use laravel::http::Middleware;

/// Keep the native web session and its cookie. Laravel 12 always requires a token for
/// writes. Laravel 13 checks the origin first. Unknown majors require the token too.
pub(crate) struct NativeCsrf(pub(crate) Option<u64>);

impl Middleware for NativeCsrf {
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        use laravel::http::middleware::{PreventRequestForgery, TokenMismatch};
        use subtle::ConstantTimeEq;

        let guard = PreventRequestForgery::new();
        let same_origin = request.header("sec-fetch-site") == Some("same-origin");
        if matches!(*request.method(), Method::HEAD | Method::GET | Method::OPTIONS)
            || (self.0 == Some(13) && same_origin)
        {
            return guard.handle(request, next).await;
        }

        here(&request)?;
        let (field, query_only) = csrf_input(&mut request).await?;
        let header = request.headers().get("x-csrf-token").map(|value| value.as_bytes());
        // A truthy non-string wins over both headers and fails PHP's is_string check.
        if crate::php::json_truthy(&field) && !field.is_string() {
            return Err(TokenMismatch.into());
        }
        // Delegate whenever the native checker would select the same credential.
        // PHP's ?: also skips "0", and a non-text header must never fall through.
        if !same_origin && !query_only && field.as_str() != Some("0")
            && header != Some(b"0".as_slice())
            && request.headers().get("x-csrf-token").is_none_or(|h| h.to_str().is_ok())
        {
            return guard.handle(request, next).await;
        }

        let token = if let Some(value) = field.as_str().filter(|s| !s.is_empty() && *s != "0") {
            value.as_bytes().to_vec()
        } else if let Some(value) = header.filter(|v| !v.is_empty() && *v != b"0") {
            value.to_vec()
        } else {
            let Some(encrypted) = request.header("x-xsrf-token") else {
                return Err(TokenMismatch.into());
            };
            // The framework verifies the cookie name with the current and previous keys.
            let Some(value) = laravel_http::cookie::decrypt_value("XSRF-TOKEN", encrypted, request.encrypter()?) else {
                return Err(TokenMismatch.into());
            };
            value.into_bytes()
        };
        let Some(session) = request.extension::<laravel::session::Session>() else {
            return Err(TokenMismatch.into());
        };
        if token.is_empty() || !bool::from(token.as_slice().ct_eq(session.token().as_bytes())) {
            return Err(TokenMismatch.into());
        }
        // Already verified against this request's session. Only this invocation skips the
        // second check so the native cookie and Precognition handling stay intact.
        let path = request.path().to_owned();
        guard.except([path]).handle(request, next).await
    }
}
