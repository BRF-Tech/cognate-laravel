// `Route::redirect()` and `Route::permanentRedirect()` as PHP answers them. Laravel registers the
// route with `any` (`Router::redirect`: GET, HEAD, POST, PUT, PATCH, DELETE, OPTIONS) on
// `Illuminate\Routing\RedirectController`, whose `__invoke` builds the `Location` with
// `UrlGenerator::toRoute(.., absolute: false)` on a route made from the destination and answers
// with Symfony's `RedirectResponse`. laravel-rust's `route.redirect` answers with another
// `Location` and no body, so these functions follow the PHP code line by line instead
// (docs/generate.md, "Redirect routes"):
//
// - the source route's parameters go into the destination's placeholders of the same name
//   (`RouteUrlGenerator::replaceNamedParameters`); an optional placeholder (`{x?}`) without a
//   value is dropped; a required one without a value is `UrlGenerationException` (a `500`);
// - the query string isn't carried; the result is relative: the URL generator's root (scheme
//   and host) is cut off, and when the destination doesn't start with `/` the leading `/` is cut
//   off too (an absolute destination such as `https://example.com/x` stays as it was written);
// - the whole URI is percent-encoded like `rawurlencode()`, except for the characters
//   `RouteUrlGenerator::$dontEncode` keeps (`/ @ : ; , = + ! * | ? & # %`);
// - the body is the HTML page `RedirectResponse::setTargetUrl()` writes, the URL escaped like
//   `htmlspecialchars($url, ENT_QUOTES, 'UTF-8')`; an empty URL or a status that isn't a
//   redirect (201, 301, 302, 303, 307, 308) is `InvalidArgumentException` (a `500`).

#[allow(dead_code)]
const REDIRECT_PAGE_HEAD: &str = "<!DOCTYPE html>\n<html>\n    <head>\n        <meta charset=\"UTF-8\" />\n        <meta http-equiv=\"refresh\" content=\"0;url='";

/// The `Location` `RedirectController::__invoke()` answers for `destination`, given the source
/// route's parameters (decoded, as Laravel binds them). `Err` holds the placeholders no
/// parameter filled (`UrlGenerationException::forMissingParameters`).
#[allow(dead_code)]
pub fn redirect_location(
    destination: &str,
    params: &[(String, String)],
) -> Result<String, Vec<String>> {
    // `$parameters->only($route->getCompiled()->getPathVariables())`: Symfony's path variables
    // (`{name}` with word characters, after Laravel turned `{name?}` into `{name}`).
    let variables = path_variables(destination);
    let mut given: Vec<(String, String)> = params
        .iter()
        .filter(|(name, value)| {
            name != "status"
                && name != "destination"
                && variables.contains(name)
                && !value.is_empty()
        })
        .cloned()
        .collect();
    // `replaceNamedParameters`: each `{name}` / `{name?}` with a parameter of that name.
    let named = replace_braces(destination, |inner| {
        let name = inner.strip_suffix('?').unwrap_or(inner);
        let found = given.iter().position(|(n, _)| n == name);
        found.map(|i| given.remove(i).1)
    });
    // `replaceRouteParameters`: an optional placeholder left over becomes empty (no positional
    // parameter is given), then `trim(preg_replace('/\{.*?\?\}/', '', $path), '/')`.
    let optional_dropped = replace_braces(&named, |inner| inner.ends_with('?').then(String::new));
    let path = drop_optional(&optional_dropped);
    let path = path.trim_matches('/');
    // `UrlGenerationException` when a `{...}` is still there.
    let missing = brace_names(path);
    if !missing.is_empty() {
        return Err(missing);
    }
    // `format()` puts the root before `/` + the path; `to()` encodes the URI and, for a relative
    // URL, cuts the root off and returns `/` + the rest.
    let mut url = format!("/{}", encode(path));
    if !destination.starts_with('/') {
        // `Str::after($url, '/')`.
        url.remove(0);
    }
    Ok(url)
}

/// Symfony's `RedirectResponse` accepts these statuses (`isRedirect()`).
#[allow(dead_code)]
pub fn redirect_status_ok(status: u16) -> bool {
    matches!(status, 201 | 301 | 302 | 303 | 307 | 308)
}

/// `RedirectResponse::setTargetUrl()`'s page.
#[allow(dead_code)]
pub fn redirect_page(url: &str) -> String {
    let e = html_escape(url);
    format!(
        "{REDIRECT_PAGE_HEAD}{e}'\" />\n\n        <title>Redirecting to {e}</title>\n    </head>\n    <body>\n        Redirecting to <a href=\"{e}\">{e}</a>.\n    </body>\n</html>"
    )
}

/// `UrlGenerationException::forMissingParameters()`'s message for the destination's route
/// (named `laravel_route_redirect_destination` by the controller).
#[allow(dead_code)]
pub fn redirect_missing_message(destination: &str, missing: &[String]) -> String {
    let label = if missing.len() == 1 {
        "parameter"
    } else {
        "parameters"
    };
    format!(
        "Missing required {label} for [Route: laravel_route_redirect_destination] [URI: {destination}] [Missing {label}: {}].",
        missing.join(", ")
    )
}

/// Symfony's `RouteCompiler` variables: `{name}` or `{!name}` with word characters (or bytes
/// above 0x7F), after Laravel's `preg_replace('/\{(\w+?)\?\}/', '{$1}', $uri)`.
fn path_variables(uri: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = uri.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'{' {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        if j < bytes.len() && bytes[j] == b'!' {
            j += 1;
        }
        let start = j;
        while j < bytes.len()
            && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_' || bytes[j] >= 0x80)
        {
            j += 1;
        }
        // `{name?}` counts as `{name}` (only for an ASCII word name, as `\w` matches).
        let optional = j < bytes.len()
            && bytes[j] == b'?'
            && start == i + 1
            && bytes[start..j]
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || *b == b'_');
        let end = if optional { j + 1 } else { j };
        if j > start && end < bytes.len() && bytes[end] == b'}' {
            out.push(String::from_utf8_lossy(&bytes[start..j]).into_owned());
            i = end + 1;
        } else {
            i += 1;
        }
    }
    out
}

/// `preg_replace_callback('/\{(.*?)(\?)?\}/', ..)` and `'/\{.*?\}/'`: each `{` up to the first
/// `}` after it (a `.` doesn't match a newline). `with` gets what is between the braces and
/// returns the replacement, or `None` to keep the placeholder.
fn replace_braces(s: &str, mut with: impl FnMut(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}').filter(|c| !after[..*c].contains('\n')) else {
            out.push_str(&rest[..=open]);
            rest = after;
            continue;
        };
        out.push_str(&rest[..open]);
        let inner = &after[..close];
        match with(inner) {
            Some(value) => out.push_str(&value),
            None => {
                out.push('{');
                out.push_str(inner);
                out.push('}');
            }
        }
        rest = &after[close + 1..];
    }
    out.push_str(rest);
    out
}

/// `preg_replace('/\{.*?\?\}/', '', $path)`: each `{` up to the first `?}` after it.
fn drop_optional(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        match after.find("?}").filter(|c| !after[..*c].contains('\n')) {
            Some(close) => {
                out.push_str(&rest[..open]);
                rest = &after[close + 2..];
            }
            None => {
                out.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// `preg_match_all('/{(.*?)}/', $uri)`'s names.
fn brace_names(s: &str) -> Vec<String> {
    let mut names = Vec::new();
    let _ = replace_braces(s, |inner| {
        names.push(inner.to_owned());
        None
    });
    names
}

/// `strtr(rawurlencode($uri), $dontEncode)`.
fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric()
            || matches!(
                b,
                b'-' | b'_'
                    | b'.'
                    | b'~'
                    | b'/'
                    | b'@'
                    | b':'
                    | b';'
                    | b','
                    | b'='
                    | b'+'
                    | b'!'
                    | b'*'
                    | b'|'
                    | b'?'
                    | b'&'
                    | b'#'
                    | b'%'
            )
        {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `htmlspecialchars($s, ENT_QUOTES, 'UTF-8')`.
fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#039;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            other => out.push(other),
        }
    }
    out
}
