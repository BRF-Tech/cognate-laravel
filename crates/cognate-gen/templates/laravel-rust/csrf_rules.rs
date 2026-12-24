/// The `web` group's CSRF middleware as the PHP app configures it (`ir::CsrfConfig`).
pub struct PhpCsrf {
    /// The middleware the group runs; `None` when the app took it out.
    pub class: Option<&'static str>,
    /// `getExcludedPaths()`.
    pub except: &'static [&'static str],
    pub origin_only: bool,
    pub allow_same_site: bool,
    /// Laravel 13's origin step (`hasValidOrigin`): false for Laravel 12's `VerifyCsrfToken`, and
    /// for an app whose Laravel major php-facts doesn't record (the token only).
    pub origin_check: bool,
    /// `$addHttpCookie`.
    pub add_http_cookie: bool,
    /// The routes that leave it out: their PHP methods, domain and Laravel Rust URI.
    pub excluded: &'static [(&'static [&'static str], Option<&'static str>, &'static str)],
    /// What the generator couldn't read (cognate/review.json): the check refuses with
    /// `501`, never with the defaults in its place.
    pub unread: Option<&'static str>,
}

/// Whether the current route leaves the CSRF middleware out (`->withoutMiddleware(..)`).
fn excluded(csrf: &PhpCsrf, request: &Request) -> bool {
    let Some(route) = request.current_route() else {
        return false;
    };
    let method = request.method().as_str();
    csrf.excluded.iter().any(|(methods, domain, uri)| {
        *uri == route.uri() && *domain == route.domain() && methods.contains(&method)
    })
}

/// `inExceptArray` (Concerns/ExcludesPaths.php:13-24): each path, trimmed of `/` unless it is
/// `/`, against the full URL and the decoded path (`Request::fullUrlIs`, `Request::is`).
fn in_except(csrf: &PhpCsrf, request: &Request) -> bool {
    if csrf.except.is_empty() {
        return false;
    }
    let url = full_url(request);
    let path = decoded_path(request);
    csrf.except.iter().any(|except| {
        let except = if *except == "/" {
            *except
        } else {
            except.trim_matches('/')
        };
        str_is(except, url.as_bytes()) || str_is(except, &path)
    })
}

/// What PHP's CSRF middleware decides before the token, for a request that isn't reading or
/// excepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CsrfStep {
    /// The request goes on without a token.
    Pass,
    /// `originOnly` refuses it: `OriginMismatchException`, a 403.
    OriginMismatch,
    /// The token decides (`tokensMatch`).
    Token,
}

/// Laravel 13's origin step (`hasValidOrigin`, :143-160): `Sec-Fetch-Site: same-origin` passes,
/// `same-site` with `allowSameSite`, and `originOnly` refuses the rest. Laravel 12's
/// `VerifyCsrfToken::handle` has no such step, nor does an app whose Laravel major php-facts
/// doesn't record (`origin_check: false`): the token decides.
fn csrf_step(sec_fetch_site: Option<&[u8]>, csrf: &PhpCsrf) -> CsrfStep {
    if !csrf.origin_check {
        return CsrfStep::Token;
    }
    match sec_fetch_site {
        Some(b"same-origin") => CsrfStep::Pass,
        Some(b"same-site") if csrf.allow_same_site => CsrfStep::Pass,
        _ if csrf.origin_only => CsrfStep::OriginMismatch,
        _ => CsrfStep::Token,
    }
}

/// `Str::is` (Support/Str.php:557-591): `*` matches anything, other characters themselves, over
/// the whole value; a value that isn't UTF-8 matches only exactly (the `u` pattern fails).
fn str_is(pattern: &str, value: &[u8]) -> bool {
    if pattern == "*" || pattern.as_bytes() == value {
        return true;
    }
    if std::str::from_utf8(value).is_err() {
        return false;
    }
    glob(pattern.as_bytes(), value)
}

fn glob(pattern: &[u8], value: &[u8]) -> bool {
    let (mut p, mut v) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while v < value.len() {
        if p < pattern.len() && pattern[p] == b'*' {
            star = Some((p, v));
            p += 1;
        } else if p < pattern.len() && pattern[p] == value[v] {
            p += 1;
            v += 1;
        } else if let Some((sp, sv)) = star {
            p = sp + 1;
            v = sv + 1;
            star = Some((sp, sv + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|b| *b == b'*')
}

/// `Request::decodedPath()` (Http/Request.php:186-201): the path without its outer `/` (`/` for
/// the root), percent-decoded.
fn decoded_path(request: &Request) -> Vec<u8> {
    let path = request.path().trim_matches('/');
    raw_url_decode(if path.is_empty() { "/" } else { path })
}

/// PHP's `rawurldecode`: `%XX` a byte, `+` itself.
fn raw_url_decode(text: &str) -> Vec<u8> {
    decode(text, false)
}

/// `Request::fullUrl()` (Http/Request.php): the URL without trailing `/`, then `?` (`/?` at the
/// root) and the query string as Symfony normalizes it (`Request::normalizeQueryString`).
fn full_url(request: &Request) -> String {
    let path = request.path();
    let url = format!("{}{path}", request.origin());
    let url = url.trim_end_matches('/');
    match request
        .uri()
        .query()
        .map(normalize_query)
        .filter(|q| !q.is_empty())
    {
        Some(query) => format!("{url}{}{query}", if path == "/" { "/?" } else { "?" }),
        None => url.to_owned(),
    }
}

// cognate: query_string.rs
