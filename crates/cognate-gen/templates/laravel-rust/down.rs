//! `php artisan down` closes this app too: `PreventRequestsDuringMaintenance` over the file that command
//! writes, `storage/framework/down` under the base path, or the one `COGNATE_DOWN_FILE` names where PHP's
//! storage is elsewhere. A request that goes to PHP gets PHP's own answer. `--secret` and `--redirect` are
//! PHP's alone: here such a visitor gets the `503`.

use std::path::PathBuf;

use laravel::config::Config;
use laravel::http::header::HeaderName;
use laravel::http::{HeaderValue, Next, Request, Response, StatusCode, middleware};
use serde_json::Value;

struct DownFile(PathBuf);

pub fn configure(config: &mut Config, named: Option<String>) {
    let named = named.filter(|name| !name.is_empty());
    let file = named.as_deref().unwrap_or("storage/framework/down");
    let file = config.app.base_path.join(file);
    config.set(DownFile(file));
}

#[middleware]
pub async fn closed(request: Request, next: Next) -> laravel::Result<Response> {
    let read = laravel::config()
        .get::<DownFile>()
        .map(|file| std::fs::read(&file.0));
    let down: Value = match read {
        None => return Ok(next.run(request).await),
        Some(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(next.run(request).await);
        }
        // A file that can't be read closes the app as well.
        Some(read) => read
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default(),
    };
    // The file has the list of the moment the command ran: an old or edited one opens nothing PHP keeps closed.
    let mut except = down["except"].as_array().into_iter().flatten();
    if except.any(|path| path.as_str().is_some_and(|path| request.resembles(path)))
        && DOWN_EXCEPT.iter().any(|path| request.resembles(path))
    {
        return Ok(next.run(request).await);
    }
    let status = down["status"]
        .as_u64()
        .and_then(|status| u16::try_from(status).ok())
        .and_then(|status| StatusCode::from_u16(status).ok())
        .unwrap_or(StatusCode::SERVICE_UNAVAILABLE);
    // Only a page has the command's `--render`.
    let page = down["template"]
        .as_str()
        .filter(|_| !crate::errors::expects_json(&request));
    // PHP prepares only the error page of these answers, and that adds HTTP/1.0's headers.
    let http10 = page.is_none()
        && !crate::errors::expects_json(&request)
        && request
            .extension::<crate::route_check::RequestFacts>()
            .is_some_and(|facts| facts.http10);
    let mut response = match page {
        Some(page) => {
            let mut response = Response::new(page.to_owned()).with_status(status);
            response.headers_mut().insert(
                "content-type",
                HeaderValue::from_static("text/html; charset=utf-8"),
            );
            response
        }
        None => laravel::http::IntoResponse::into_response(crate::errors::Exception::http(
            status.as_u16(),
            "Service Unavailable",
        )),
    };
    for (key, name) in [("retry", "retry-after"), ("refresh", "refresh")] {
        let text = match &down[key] {
            Value::Number(seconds) => seconds.to_string(),
            Value::String(text) => text.clone(),
            _ => continue,
        };
        if let Ok(value) = HeaderValue::try_from(text) {
            response
                .headers_mut()
                .insert(HeaderName::from_static(name), value);
        }
    }
    crate::php::page_cache_control(response.headers_mut());
    if http10 {
        crate::php::php_cache_headers(response.headers_mut(), true, false, "");
    }
    // The route the connector named isn't checked: a request with a wrong name gets this answer too,
    // which has nothing of any route's.
    Ok(crate::route_check::answered(response))
}
