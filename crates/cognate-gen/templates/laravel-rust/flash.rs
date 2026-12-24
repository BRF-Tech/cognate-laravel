//! What a PHP redirect reads and leaves in the session: `back()`, `->with()`, `->withErrors()`,
//! `->withInput()` and `->onlyInput()`. The session is laravel-rust's own; a request without one
//! answers the `500` PHP answers.

use laravel::http::Request;
use serde::Serialize;
use serde_json::{Map, Value};

/// `url()->previous()`: the Referer, else the last page the session saw, else the root.
pub fn previous(request: &Request) -> String {
    let referer = request
        .headers()
        .get("referer")
        .and_then(|v| std::str::from_utf8(v.as_bytes()).ok())
        .filter(|v| !v.is_empty() && *v != "0");
    if let Some(referer) = referer {
        return laravel::url::to(referer);
    }
    match request.session().ok().and_then(|s| s.previous_url()) {
        Some(url) => php_url(&url),
        None => laravel::url::to("/"),
    }
}

/// What `redirect()->guest()` keeps for `intended()`: the page asked for, or for any request but a
/// `GET` of a page the one before it.
pub fn remember_intended(request: &Request, wants_page: bool) {
    let Ok(session) = request.session() else {
        return;
    };
    let url = if wants_page && request.method().as_str() == "GET" {
        php_url(&request.full_url())
    } else {
        previous(request)
    };
    session.put("url.intended", url);
}

/// `redirect()->intended($fallback)`: the page a guest was sent to the login from, once.
pub fn intended(request: &Request, fallback: &str) -> laravel::Result<String> {
    Ok(match request.session()?.pull::<String>("url.intended") {
        Some(url) => php_url(&url),
        None => laravel::url::to(fallback),
    })
}

/// `$request->fullUrl()` of a URL as laravel-rust keeps it: no trailing slash, and the query as
/// Symfony writes it.
fn php_url(url: &str) -> String {
    let (at, query) = url.split_once('?').unwrap_or((url, ""));
    let query = normalize_query(query);
    let root = at.trim_end_matches('/');
    match (query.is_empty(), root.matches('/').count()) {
        (true, _) => root.to_owned(),
        // `http://host`: PHP's root keeps the slash before a query.
        (false, 2) => format!("{root}/?{query}"),
        _ => format!("{root}?{query}"),
    }
}

/// `->with($key, $value)`.
pub fn with(request: &Request, key: &str, value: impl Serialize) -> laravel::Result<()> {
    request.session()?.flash(key, value);
    Ok(())
}

/// `->withErrors([$field => $messages])`: the default bag, beside the session's other bags.
pub fn errors(request: &Request, fields: Vec<(&str, Vec<String>)>) -> laravel::Result<()> {
    let session = request.session()?;
    let mut bag = Map::new();
    for (field, messages) in fields {
        let mut unique: Vec<String> = Vec::new();
        for m in messages {
            if !unique.contains(&m) {
                unique.push(m);
            }
        }
        bag.insert(field.to_owned(), Value::from(unique));
    }
    let mut bags = session.get::<Map<String, Value>>("errors").unwrap_or_default();
    bags.insert("default".to_owned(), Value::Object(bag));
    session.flash("errors", bags);
    Ok(())
}

/// `->withInput()`, or `->onlyInput(...$only)`: `$request->input()` for `old()`.
pub async fn input(request: &mut Request, only: Option<&[&str]>) -> laravel::Result<()> {
    let mut input = crate::http::php_input::input_tree(request).await?;
    if let Some(only) = only {
        // PHP's only() goes over the keys: theirs is the order, not the request's.
        input = only
            .iter()
            .filter_map(|key| Some(((*key).to_owned(), input.remove(*key)?)))
            .collect();
    }
    request.session()?.flash("_old_input", input);
    Ok(())
}

