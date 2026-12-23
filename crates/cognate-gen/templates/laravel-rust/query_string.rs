/// Symfony's `Request::normalizeQueryString` (`HeaderUtils::parseQuery`, `ksort`,
/// `http_build_query(.., PHP_QUERY_RFC3986)`) for parameters without brackets; a query with a
/// `[..]` parameter is kept as it was sent.
fn normalize_query(query: &str) -> String {
    let mut pairs: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    for part in query.split('&') {
        let (key, value) = part.split_once('=').unwrap_or((part, ""));
        let mut key = url_decode(key);
        if let Some(nul) = key.iter().position(|b| *b == 0) {
            key.truncate(nul);
        }
        let start = key.iter().position(|b| *b != b' ').unwrap_or(key.len());
        let key = key[start..].to_vec();
        if key.contains(&b'[') {
            return query.to_owned();
        }
        if key.is_empty() {
            continue;
        }
        let value = url_decode(value);
        match pairs.iter_mut().find(|(k, _)| *k == key) {
            Some(pair) => pair.1 = value,
            None => pairs.push((key, value)),
        }
    }
    pairs.sort_by(|(a, _), (b, _)| php_key_cmp(a, b));
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", raw_url_encode(k), raw_url_encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

/// `ksort`'s comparison of two array keys (PHP 8, `SORT_REGULAR`): a decimal integer key is an
/// int; numeric strings compare as numbers, anything else byte by byte.
fn php_key_cmp(a: &[u8], b: &[u8]) -> std::cmp::Ordering {
    fn int_key(k: &[u8]) -> Option<i64> {
        let text = std::str::from_utf8(k).ok()?;
        let digits = text.strip_prefix('-').unwrap_or(text);
        let canonical = !digits.is_empty()
            && digits.bytes().all(|b| b.is_ascii_digit())
            && (digits == "0" || !digits.starts_with('0'))
            && text != "-0";
        canonical.then(|| text.parse().ok()).flatten()
    }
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

/// PHP's `rawurldecode`: `%XX` a byte, `+` itself.
#[allow(dead_code)]
fn raw_url_decode(text: &str) -> Vec<u8> {
    decode(text, false)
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
