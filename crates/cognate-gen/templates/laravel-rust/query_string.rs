/// Symfony's `Request::normalizeQueryString`: `HeaderUtils::parseQuery`, `ksort` and
/// `http_build_query(.., PHP_QUERY_RFC3986)`.
fn normalize_query(query: &str) -> String {
    normalize_query_of(query, SAME_NAMES_IN_ORDER)
}

/// The app's symfony/http-foundation keeps the pairs of a query as they are, in their order, where
/// PHP reads two of its names as one (`a.b` and `a_b`): 7.4.28, 8.1.16, 8.2.3 and later in those
/// branches.
const SAME_NAMES_IN_ORDER: bool = false;

/// [`normalize_query`] with that rule or without it.
fn normalize_query_of(query: &str, same_names_in_order: bool) -> String {
    let mut top: QueryParams = Vec::new();
    for part in query.split('&') {
        let (name, value) = query_pair(part);
        if let Some((base, path)) = query_path(&name) {
            set_param(&mut top, base, &path, value);
        }
    }
    if same_names_in_order {
        let mut names: Vec<Vec<u8>> = top
            .iter()
            .map(|(k, _)| k.iter().map(|b| if matches!(b, b'.' | b' ' | b'[') { b'_' } else { *b }).collect())
            .collect();
        names.sort();
        names.dedup();
        if names.len() < top.len() {
            let pairs: Vec<String> = query
                .split('&')
                .filter(|part| !part.is_empty())
                .map(|part| {
                    let (name, value) = query_pair(part);
                    format!("{}={}", raw_url_encode(&name), raw_url_encode(&value))
                })
                .collect();
            return pairs.join("&");
        }
    }
    top.sort_by(|(a, _), (b, _)| php_key_cmp(a, b));
    let mut parts = Vec::new();
    for (key, param) in &top {
        write_param(&mut parts, &raw_url_encode(key), param);
    }
    parts.join("&")
}

/// A pair of a query, decoded: its name as `HeaderUtils::parseQuery` reads it (up to a NUL, without
/// the blanks before it) and its value.
fn query_pair(part: &str) -> (Vec<u8>, Vec<u8>) {
    let (key, value) = part.split_once('=').unwrap_or((part, ""));
    let mut key = url_decode(key);
    if let Some(nul) = key.iter().position(|b| *b == 0) {
        key.truncate(nul);
    }
    let start = key.iter().position(|b| *b != b' ').unwrap_or(key.len());
    (key.split_off(start), url_decode(value))
}

/// A parameter of a query: its text, or the array its brackets made.
enum QueryParam {
    Text(Vec<u8>),
    Array(QueryParams),
}

/// A PHP array of them, in its order.
type QueryParams = Vec<(Vec<u8>, QueryParam)>;

/// A parameter's name as `php_register_variable_ex` (main/php_variables.c) reads it: the text before
/// the first `[` and the keys in brackets, `None` for `[]`. A bracket that isn't closed is text of
/// the first name, with `_` for each blank and dot after it, and ends the keys after it. `None` for
/// a name PHP drops.
fn query_path(name: &[u8]) -> Option<(Vec<u8>, Vec<Option<Vec<u8>>>)> {
    let open = name.iter().position(|b| *b == b'[').unwrap_or(name.len());
    if open == 0 {
        return None;
    }
    let (base, mut rest) = name.split_at(open);
    let mut path = Vec::new();
    while let Some(inside) = rest.strip_prefix(b"[") {
        // max_input_nesting_level
        if path.len() == 64 {
            return None;
        }
        // A blank after the bracket is skipped to find `[ ]`.
        let blank = |b: &u8| matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r');
        let skip = usize::from(inside.first().is_some_and(blank));
        let Some(end) = inside[skip..].iter().position(|b| *b == b']') else {
            if path.is_empty() {
                let text = inside.iter().map(|b| if matches!(b, b' ' | b'.') { b'_' } else { *b });
                return Some((base.iter().copied().chain([b'[']).chain(text).collect(), path));
            }
            break;
        };
        path.push((end > 0).then(|| inside[..skip + end].to_vec()));
        rest = &inside[skip + end + 1..];
    }
    Some((base.to_vec(), path))
}

fn set_param(params: &mut QueryParams, key: Vec<u8>, path: &[Option<Vec<u8>>], value: Vec<u8>) {
    let at = params.iter().position(|(k, _)| *k == key).unwrap_or_else(|| {
        params.push((key, QueryParam::Text(Vec::new())));
        params.len() - 1
    });
    let param = &mut params[at].1;
    let Some((next, path)) = path.split_first() else {
        *param = QueryParam::Text(value);
        return;
    };
    if let QueryParam::Text(_) = param {
        *param = QueryParam::Array(Vec::new());
    }
    if let QueryParam::Array(inner) = param
        && let Some(next) = next.clone().or_else(|| next_key(inner))
    {
        set_param(inner, next, path, value);
    }
}

/// The key `[]` gets: one past the greatest integer key.
fn next_key(params: &QueryParams) -> Option<Vec<u8>> {
    let next = match params.iter().filter_map(|(k, _)| int_key(k)).max() {
        Some(greatest) => greatest.checked_add(1)?,
        None => 0,
    };
    Some(next.to_string().into_bytes())
}

fn write_param(parts: &mut Vec<String>, name: &str, param: &QueryParam) {
    match param {
        QueryParam::Text(text) => parts.push(format!("{name}={}", raw_url_encode(text))),
        QueryParam::Array(inner) => {
            for (key, param) in inner {
                write_param(parts, &format!("{name}%5B{}%5D", raw_url_encode(key)), param);
            }
        }
    }
}

/// A decimal integer key, which PHP's arrays hold as an int.
fn int_key(k: &[u8]) -> Option<i64> {
    let text = std::str::from_utf8(k).ok()?;
    let digits = text.strip_prefix('-').unwrap_or(text);
    let canonical = !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
        && (digits == "0" || !digits.starts_with('0'))
        && text != "-0";
    canonical.then(|| text.parse().ok()).flatten()
}

/// `ksort`'s comparison of two array keys (PHP 8, `SORT_REGULAR`): a decimal integer key is an
/// int; numeric strings compare as numbers, anything else byte by byte.
fn php_key_cmp(a: &[u8], b: &[u8]) -> std::cmp::Ordering {
    fn numeric(k: &[u8]) -> Option<f64> {
        let text = std::str::from_utf8(k).ok()?;
        let text = text.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{0B}' | '\u{0C}'));
        let body = text.strip_prefix(['+', '-']).unwrap_or(text);
        let (mantissa, exponent) = match body.find(['e', 'E']) {
            Some(i) => (&body[..i], Some(&body[i + 1..])),
            None => (body, None),
        };
        let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
        let ok = (!whole.is_empty() || !fraction.is_empty())
            && digits(whole)
            && digits(fraction)
            && exponent.is_none_or(|e| {
                let e = e.strip_prefix(['+', '-']).unwrap_or(e);
                !e.is_empty() && digits(e)
            });
        ok.then(|| text.parse().ok()).flatten()
    }
    if let (Some(x), Some(y)) = (int_key(a), int_key(b)) {
        return x.cmp(&y);
    }
    if let (Some(x), Some(y)) = (numeric(a), numeric(b)) {
        return x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal);
    }
    a.cmp(b)
}

/// PHP's `urldecode`: `+` is a space, `%XX` a byte.
fn url_decode(text: &str) -> Vec<u8> {
    decode(text, true)
}

fn decode(text: &str, plus: bool) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' if plus => out.push(b' '),
            b'%' if i + 2 < bytes.len()
                && bytes[i + 1].is_ascii_hexdigit()
                && bytes[i + 2].is_ascii_hexdigit() =>
            {
                let hex = |b: u8| (b as char).to_digit(16).unwrap_or(0) as u8;
                out.push(hex(bytes[i + 1]) * 16 + hex(bytes[i + 2]));
                i += 2;
            }
            b => out.push(b),
        }
        i += 1;
    }
    out
}

/// PHP's `rawurlencode`: everything but `A-Za-z0-9-_.~` as `%XX`.
fn raw_url_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for b in bytes {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
