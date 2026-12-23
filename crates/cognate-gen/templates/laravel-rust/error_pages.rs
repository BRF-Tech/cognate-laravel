
// ---------------------------------------------------------------------------------------------
// Laravel's HTML error pages
// ---------------------------------------------------------------------------------------------

/// The page PHP renders for an error the app's render callbacks leave alone: Laravel's
/// `errors::<status>` view (or `errors::<d>xx`), converted to MiniJinja in `resources/errors/`
/// (the `errors` view namespace, registered in `src/app.rs`). Any other error keeps Laravel
/// Rust's response.
///
/// Laravel 13.45 `Illuminate/Foundation/Exceptions/Handler.php`: `render` (705-733) sends an
/// `AuthenticationException` and a `ValidationException` their own way, and any other error to
/// `renderExceptionResponse` (840-845): JSON when `shouldReturnJson` (925-930), else
/// `prepareResponse` (952-965), where an HTTP exception renders its view whatever `APP_DEBUG`
/// says and any other error is an `HttpException(500)` with `APP_DEBUG` off (on, PHP shows its
/// debug page). `renderHttpException` (1038-1056) renders `getHttpExceptionView` (1074-1089)
/// with the exception's status and headers. Without a view PHP renders Symfony's
/// `HtmlErrorRenderer` page (973-980, [`symfony_page`]); with `APP_DEBUG` on that is a debug page,
/// and Laravel Rust's stays, as it does when a view fails.
pub fn page(e: &Exception, response: Response, request: &Request) -> Response {
    match error_page(e, &response, request) {
        Some(page) => page,
        None => response,
    }
}

fn error_page(e: &Exception, response: &Response, request: &Request) -> Option<Response> {
    if e.is(VALIDATION_EXCEPTION[0])
        || e.is(AUTHENTICATION_EXCEPTION[0])
        || RENDERS_ITSELF.iter().any(|class| e.is(class))
    {
        return None;
    }
    if should_render_json(e, request) {
        return None;
    }
    let status = match e.status {
        Some(status) => status,
        None if app_debug() => return None,
        None => 500,
    };
    // Any other error is PHP's `500`; one Laravel Rust answers with another status isn't an
    // error PHP would have raised.
    if response.status().as_u16() != status {
        return None;
    }
    let code = status.to_string();
    let class = format!("{}xx", status / 100);
    let Some((name, frame)) = ERROR_VIEWS
        .iter()
        .find(|(name, _)| *name == code)
        .or_else(|| ERROR_VIEWS.iter().find(|(name, _)| *name == class))
    else {
        // This app's own 501 isn't an error PHP has a page for.
        let symfony = SYMFONY_PAGE
            && (400..600).contains(&status)
            && !app_debug()
            && !e.is(NOT_TRANSLATED[0]);
        return symfony
            .then(|| page_response(symfony_page(status), status, response))
            .flatten();
    };
    // COGNATE:REFUSED
    // `None`: PHP has the view, but it isn't converted (the report's `error_pages` unit).
    let (before, after) = (*frame)?;
    let data = serde_json::json!({
        // COGNATE:LOCALE
        "errors": {},
        "exception": { "message": e.message, "status": status },
    });
    let html = laravel::view::view(format!("errors::{name}"), data)
        .render()
        .ok()?;
    // Blade's engine left-trims every view it renders (`PhpEngine::evaluatePath`, Laravel 13.45
    // `View/Engines/PhpEngine.php:62`, PHP's `ltrim` characters).
    let page = format!("{before}{}{after}", html.as_str())
        .trim_start_matches([' ', '\t', '\n', '\r', '\0', '\x0B'])
        .to_owned();
    page_response(page, status, response)
}

/// A page with `status` and the headers of Laravel Rust's `response`.
fn page_response(page: String, status: u16, response: &Response) -> Option<Response> {
    let status = laravel::http::StatusCode::from_u16(status).ok()?;
    let mut page = Response::new(page).with_status(status);
    for (header, value) in response.headers() {
        if header != laravel::http::header::CONTENT_TYPE
            && header != laravel::http::header::CONTENT_LENGTH
        {
            page.headers_mut().append(header.clone(), value.clone());
        }
    }
    // What Symfony sends: `prepare()` adds the charset in lower case. Its cache headers come from
    // `respond` (`page_headers`) and the route claim (`src/route_check.rs`).
    page.headers_mut().insert(
        laravel::http::header::CONTENT_TYPE,
        laravel::http::HeaderValue::from_static("text/html; charset=utf-8"),
    );
    Some(page)
}
