
use laravel::http::Middleware;

/// The web group's CSRF check on this app's own session, as the PHP app configures it
/// ([`CSRF`]). Laravel 12 always requires a token for writes. Laravel 13 checks the origin
/// first. Unknown majors require the token too.
pub(crate) struct NativeCsrf(pub(crate) &'static PhpCsrf);

#[cfg(test)]
impl PhpCsrf {
    /// Laravel's own configuration, for a major with the origin step or without it.
    pub const fn defaults(origin_check: bool) -> PhpCsrf {
        PhpCsrf {
            class: Some("Illuminate\\Foundation\\Http\\Middleware\\PreventRequestForgery"),
            except: &[],
            origin_only: false,
            allow_same_site: false,
            origin_check,
            add_http_cookie: true,
            excluded: &[],
            unread: None,
        }
    }
}

impl Middleware for NativeCsrf {
    async fn handle(&self, mut request: Request, next: Next) -> laravel::Result<Response> {
        use laravel::http::middleware::{PreventRequestForgery, TokenMismatch};
        use subtle::ConstantTimeEq;

        let csrf = self.0;
        if csrf.class.is_none() || excluded(csrf, &request) {
            // No CSRF middleware runs: no check, and no XSRF-TOKEN.
            return Ok(next.run(request).await);
        }
        let guard = PreventRequestForgery::new();
        // shouldAddXsrfTokenCookie()
        let adds = csrf.add_http_cookie && !csrf.origin_only;
        let reading = matches!(*request.method(), Method::HEAD | Method::GET | Method::OPTIONS);
        if let Some(unread) = csrf.unread
            && !reading
        {
            return Err(crate::php::not_translated(format!(
                "the app's CSRF configuration isn't translated ({unread}; cognate/review.json)"
            )));
        }
        let step = if reading || crate::replay::is_replay_copy() || in_except(csrf, &request) {
            CsrfStep::Pass
        } else {
            csrf_step(request.headers().get("sec-fetch-site").map(|v| v.as_bytes()), csrf)
        };
        match step {
            CsrfStep::Pass if !adds => return Ok(next.run(request).await),
            CsrfStep::Pass => {
                // Only this invocation skips the check: the native cookie and Precognition
                // handling stay intact.
                let path = request.path().to_owned();
                return guard.except([path]).handle(request, next).await;
            }
            // OriginMismatchException, rendered as a 403 HttpException (`prepareException`).
            CsrfStep::OriginMismatch => {
                return Err(crate::errors::Exception::http(403, "Origin mismatch."));
            }
            CsrfStep::Token => {}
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
        let same_origin = request.header("sec-fetch-site") == Some("same-origin");
        if adds && !same_origin && !query_only && field.as_str() != Some("0")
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
        if !adds {
            return Ok(next.run(request).await);
        }
        // Already verified against this request's session: no second check, as above.
        let path = request.path().to_owned();
        guard.except([path]).handle(request, next).await
    }
}
