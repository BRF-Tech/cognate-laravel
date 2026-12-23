//! PHP's length-aware paginator, but for its models: what `->paginate()` reads of the request and
//! the count, and the JSON it gives (`LengthAwarePaginator`, `UrlWindow`, `PaginationState`,
//! `PaginatedResourceResponse`).

use laravel::http::Request;
use serde_json::{Map, Value, json};

/// What the paginator knows: `total` rows, `$perPage` of the call (0: the model's own 15), the
/// request's page and URL, and its query when the paginator carries it.
pub async fn state(
    request: &mut Request,
    total: i64,
    per_page: i64,
    sides: i64,
    with_query: bool,
    previous: String,
    next: String,
) -> laravel::Result<Value> {
    let per_page = if per_page == 0 { 15 } else { per_page };
    if per_page < 0 {
        return Err(crate::php::not_translated("a page of a negative size"));
    }
    let page = page_number(crate::http::middleware::input_value(request, "page").await?);
    if (page - 1).checked_mul(per_page).is_none() || page == i64::MAX {
        return Err(crate::php::not_translated("a page past PHP's integers"));
    }
    let query = if with_query {
        query_of(request.uri().query().unwrap_or(""))?
    } else {
        Map::new()
    };
    let path = format!("{}{}", request.origin(), request.path());
    Ok(json!({
        "total": total,
        "per_page": per_page,
        "page": page,
        "last": (total / per_page + i64::from(total % per_page > 0)).max(1),
        "sides": sides,
        "path": path.trim_end_matches('/'),
        "query": query,
        "previous": previous,
        "next": next,
    }))
}

/// `filter_var($page, FILTER_VALIDATE_INT)`, 1 for what isn't a page's number.
fn page_number(input: Option<Value>) -> i64 {
    let text = match input {
        Some(Value::String(s)) => s,
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(true)) => return 1,
        _ => return 1,
    };
    let digits = text.strip_prefix('+').unwrap_or(&text);
    let canonical = digits.bytes().all(|b| b.is_ascii_digit()) && !digits.starts_with('0');
    match digits.parse::<i64>() {
        Ok(n) if canonical && n >= 1 => n,
        _ => 1,
    }
}

/// `$request->query()` for the links: text by name, without `page` and without what the global
/// middleware makes null.
fn query_of(raw: &str) -> laravel::Result<Map<String, Value>> {
    let mut out = Map::new();
    for part in raw.split('&').filter(|p| !p.is_empty()) {
        let (key, value) = part.split_once('=').unwrap_or((part, ""));
        let (Ok(key), Ok(value)) = (
            String::from_utf8(url_decode(key)),
            String::from_utf8(url_decode(value)),
        ) else {
            return Err(crate::php::not_translated("a query that isn't UTF-8 in a paginator's links"));
        };
        if key.contains(['[', '.', ' ', '\0'])
            || key.is_empty()
            || key.trim_start_matches('-').bytes().all(|b| b.is_ascii_digit())
        {
            return Err(crate::php::not_translated(
                "a query parameter of this name in a paginator's links",
            ));
        }
        if key == "page" {
            continue;
        }
        let kept = matches!(
            key.as_str(),
            "current_password" | "password" | "password_confirmation"
        );
        let text = if kept {
            value.as_str()
        } else {
            value.trim_matches(|c: char| {
                c.is_whitespace() || matches!(c, '\u{feff}' | '\u{200b}' | '\u{200e}')
            })
        };
        // A null keeps the key's place, and `http_build_query()` leaves it out.
        let value = if text.is_empty() {
            Value::Null
        } else {
            Value::from(text)
        };
        out.insert(key, value);
    }
    Ok(out)
}

fn int(state: &Value, key: &str) -> i64 {
    state[key].as_i64().unwrap_or(0)
}

/// The rows before the page.
pub fn offset(state: &Value) -> u64 {
    u64::try_from((int(state, "page") - 1) * int(state, "per_page")).unwrap_or(0)
}

/// The most rows of a page.
pub fn limit(state: &Value) -> u64 {
    u64::try_from(int(state, "per_page")).unwrap_or(0)
}

/// `$paginator->url($page)`.
fn url(state: &Value, page: i64) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(query) = state["query"].as_object() {
        for (key, value) in query {
            if let Some(text) = value.as_str() {
                parts.push(format!(
                    "{}={}",
                    raw_url_encode(key.as_bytes()),
                    raw_url_encode(text.as_bytes())
                ));
            }
        }
    }
    parts.push(format!("page={}", page.max(1)));
    format!(
        "{}?{}",
        state["path"].as_str().unwrap_or(""),
        parts.join("&")
    )
}

/// `$paginator->linkCollection()`.
fn links(state: &Value) -> Vec<Value> {
    let (page, last, sides) = (
        int(state, "page"),
        int(state, "last"),
        int(state, "sides"),
    );
    // `UrlWindow`: the ranges of pages, dots between them.
    let window = sides + 4;
    let ranges: Vec<(i64, i64)> = if last < sides * 2 + 8 {
        vec![(1, last)]
    } else if page <= window {
        vec![(1, window + sides), (last - 1, last)]
    } else if page > last - window {
        vec![(1, 2), (last - (window + (sides - 1)), last)]
    } else {
        vec![(1, 2), (page - sides, page + sides), (last - 1, last)]
    };
    let mut out = vec![json!({
        "url": (page > 1).then(|| url(state, page - 1)),
        "label": state["previous"],
        "page": (page > 1).then(|| page - 1),
        "active": false,
    })];
    for (i, (from, to)) in ranges.into_iter().enumerate() {
        if i > 0 {
            out.push(json!({"url": null, "label": "...", "active": false}));
        }
        for n in from..=to {
            out.push(json!({
                "url": url(state, n),
                "label": n.to_string(),
                "page": n,
                "active": n == page,
            }));
        }
    }
    out.push(json!({
        "url": (page < last).then(|| url(state, page + 1)),
        "label": state["next"],
        "page": (page < last).then(|| page + 1),
        "active": false,
    }));
    out
}

/// `$paginator->toArray()` with its models' JSON.
pub fn page_array(state: Value, data: Value) -> Value {
    let (page, last, per_page) = (
        int(&state, "page"),
        int(&state, "last"),
        int(&state, "per_page"),
    );
    let count = data.as_array().map_or(0, |rows| rows.len() as i64);
    let from = (page - 1) * per_page + 1;
    json!({
        "current_page": page,
        "data": data,
        "first_page_url": url(&state, 1),
        "from": (count > 0).then_some(from),
        "last_page": last,
        "last_page_url": url(&state, last),
        "links": links(&state),
        "next_page_url": (page < last).then(|| url(&state, page + 1)),
        "path": state["path"],
        "per_page": per_page,
        "prev_page_url": (page > 1).then(|| url(&state, page - 1)),
        "to": (count > 0).then_some(from + count - 1),
        "total": state["total"],
    })
}

/// A resource collection of the page: `data`, and `links` and `meta` in place of the paginator's
/// own keys.
#[allow(dead_code)]
pub fn page_resource(state: Value, data: Value) -> Value {
    let mut all = match page_array(state, data) {
        Value::Object(all) => all,
        other => return other,
    };
    let mut take = |key: &str| all.shift_remove(key).unwrap_or(Value::Null);
    let data = take("data");
    let links = json!({
        "first": take("first_page_url"),
        "last": take("last_page_url"),
        "prev": take("prev_page_url"),
        "next": take("next_page_url"),
    });
    json!({"data": data, "links": links, "meta": all})
}

/// PHP's `urldecode()`.
fn url_decode(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |at: usize| bytes.get(at).and_then(|b| (*b as char).to_digit(16));
        match (bytes[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(a), Some(b)) => {
                out.push((a * 16 + b) as u8);
                i += 2;
            }
            (b'+', _, _) => out.push(b' '),
            (b, _, _) => out.push(b),
        }
        i += 1;
    }
    out
}

/// PHP's `rawurlencode()`.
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
