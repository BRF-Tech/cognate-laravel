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
