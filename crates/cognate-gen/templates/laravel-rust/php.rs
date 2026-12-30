//! PHP's semantics where translated handlers and the app's translated methods (`src/app_code.rs`)
//! need them on JSON values (PHP arrays and `mixed`) and between PHP's and the columns' types:
//! `in_array`, `empty`, `(int)`, `??`, `+` on arrays, `strict_types` checks, PHP's warnings and
//! errors on null. Each one follows PHP 8.4's rule for the case it names, or, where PHP 8.3
//! to 8.6 differ, the app's PHP versions' (`src/php_version.rs`); an error is what PHP
//! throws, raised as the app's `Exception` (a `500` unless the app's render callbacks say
//! otherwise), or, where PHP goes on and this code doesn't follow it, [`not_translated`] (a `501`).

#![allow(dead_code)]

use serde_json::Value;

use crate::errors::Exception;

fn error(classes: &'static [&'static str], message: String) -> laravel::Error {
    Exception::app(classes, message, Vec::new())
}

fn type_error(message: String) -> laravel::Error {
    error(&["TypeError", "Error", "Throwable"], message)
}

/// The generated code stops here: it doesn't do what PHP does, and `message` says what. Every
/// such place raises this error and no other: a `501` the log names with `message`, which no
/// `catch` of the app takes (its class extends none PHP has), the app's render callbacks don't
/// see and the response's body doesn't repeat (`crate::errors::respond`). The app's own `abort()`
/// stays PHP's `HttpException`.
#[track_caller]
pub fn not_translated(message: impl Into<String>) -> laravel::Error {
    laravel::Error::new(
        501,
        Exception {
            classes: crate::errors::NOT_TRANSLATED,
            message: message.into(),
            status: Some(501),
            props: Vec::new(),
            errors: Value::Null,
        },
    )
}

/// The connection a setting names for a model (its `getConnectionName()`). PHP reads the current
/// connection where the environment gives an empty name; no query starts here then.
pub fn connection_name(name: String, setting: &str) -> laravel::Result<String> {
    if name.is_empty() {
        return Err(not_translated(format!(
            "a model whose connection has no name: `config('{setting}')` is empty"
        )));
    }
    if laravel::db::connection(&name).is_err() {
        return Err(not_translated(format!(
            "a query on the connection `{name}`, which `config('{setting}')` names: this app has the one DB_CONNECTION names"
        )));
    }
    Ok(name)
}

/// Stops the start where the queue is kept in the database (`QUEUE_CONNECTION`), or PHP's cache store is,
/// on a connection this app doesn't have: the first request to use it would fail after what it had
/// written. `jobs`: the app sends jobs. `store`: the connection of PHP's cache store
/// (src/php_cache.rs). The app's own sessions and cache are on the default one (src/own_stores.rs).
pub fn known_connections(jobs: bool, store: Option<String>) -> laravel::Result<()> {
    use laravel::config::queue::{ConnectionConfig, FailedJobs};
    let config = laravel::config();
    let mut asked: Vec<(&str, Option<String>)> = vec![("the cache store in config/cache.php", store)];
    let queue = config.queue.connections.get(&config.queue.default);
    if jobs {
        if let Some(ConnectionConfig::Database(queue)) = queue {
            asked.push(("DB_QUEUE_CONNECTION", queue.connection.clone()));
        }
        if let Some(ConnectionConfig::Database(_) | ConnectionConfig::Redis(_)) = queue
            && let FailedJobs::Database(failed) = &config.queue.failed
        {
            asked.push(("DB_QUEUE_FAILED_CONNECTION", failed.connection.clone()));
        }
    }
    let database = &config.database;
    for (setting, name) in asked {
        let name = name.unwrap_or_default();
        if !name.is_empty() && name != database.default && !database.connections.contains_key(&name) {
            return Err(laravel::Error::msg(format!(
                "{setting} names the database connection `{name}`, which this app doesn't set up: it has the one DB_CONNECTION names, `{}`",
                database.default
            )));
        }
    }
    Ok(())
}

/// What `answer` stops the generated code for ([`not_translated`]), before the app's first write.
/// Any other error is PHP's, which the write itself raises.
pub fn only_stops<T>(answer: laravel::Result<T>) -> laravel::Result<()> {
    match answer {
        Err(e) if e.downcast_ref::<Exception>().is_some_and(|e| e.classes == crate::errors::NOT_TRANSLATED) => Err(e),
        _ => Ok(()),
    }
}

/// `+`, `-` and `*` of two integers: past them PHP goes on with a float, which the typed integer
/// here can't hold.
pub fn int_add(a: i64, b: i64) -> laravel::Result<i64> {
    a.checked_add(b).ok_or_else(|| overflow("+"))
}

pub fn int_sub(a: i64, b: i64) -> laravel::Result<i64> {
    a.checked_sub(b).ok_or_else(|| overflow("-"))
}

pub fn int_mul(a: i64, b: i64) -> laravel::Result<i64> {
    a.checked_mul(b).ok_or_else(|| overflow("*"))
}

fn overflow(op: &str) -> laravel::Error {
    not_translated(format!("an integer overflow in {op}: PHP goes on with a float"))
}

/// [`int_add`] on a model's integer column, in the column's own type.
pub fn column_add<T: Into<i64> + TryFrom<i64>>(a: T, b: T) -> laravel::Result<T> {
    T::try_from(int_add(a.into(), b.into())?).map_err(|_| overflow("+"))
}

/// [`int_sub`] on a model's integer column, in the column's own type.
pub fn column_sub<T: Into<i64> + TryFrom<i64>>(a: T, b: T) -> laravel::Result<T> {
    T::try_from(int_sub(a.into(), b.into())?).map_err(|_| overflow("-"))
}

/// What a rule of `crate::php_version` answers: PHP's warning is Laravel's `ErrorException`.
fn versioned<T>(answer: crate::php_version::Answer<T>) -> laravel::Result<T> {
    answer.map_err(|stop| match stop {
        crate::php_version::Stop::Warns(message) => error(&["ErrorException", "Exception", "Throwable"], message),
        crate::php_version::Stop::Unsettled(why) => not_translated(why),
    })
}

/// What the drivers say of a time that `Timestamp` doesn't hold: PostgreSQL's, and the others'.
const PG_TIME_RANGE: &str = "database temporal value is outside the supported finite range";
const TIME_RANGE: &str = "converting datetime with time zone offset `";

/// What this code's own column types say of a value they don't read (`DbTime`, `PhpJson`). The
/// driver boxes the error a type gives, and only its text is left.
const COLUMN_GAPS: [&str; 3] = [DATE_RANGE_GAP, DATE_BC_GAP, TIME_TEXT_GAP];
pub(crate) const DATE_BC_GAP: &str = "a stored date before the year 1 isn't translated";
pub(crate) const TIME_TEXT_GAP: &str =
    "a time column's text in another form than Y-m-d, Y-m-d H:i:s or ISO 8601 isn't translated";

/// PostgreSQL NUMERIC special values reach PHP as text, and PHP goes on past the last time
/// `Timestamp` holds. Match only the driver's column decode errors. The PostgreSQL decoder
/// reports both infinities alike.
pub(crate) fn numeric_decode(error: &laravel::Error) -> Option<laravel::Error> {
    use laravel::db::DatabaseError;

    let DatabaseError::ColumnDecode { source, .. } = error.downcast_ref::<DatabaseError>()? else {
        return None;
    };
    match source.to_string().as_str() {
        "PostgreSQL numeric NaN is not supported"
        | "PostgreSQL numeric infinity is not supported" => {
            Some(not_translated("PHP reads numeric NaN/Infinity as text"))
        }
        message if message == PG_TIME_RANGE || message.starts_with(TIME_RANGE) => {
            Some(not_translated("a time after 9999-12-30T22:00:00Z isn't translated"))
        }
        message if COLUMN_GAPS.contains(&message) => Some(not_translated(message)),
        _ => None,
    }
}

/// `null` for an optional slot.
pub fn none<T>() -> Option<T> {
    None
}

/// What Laravel answers with a value a route returns or `response($value, $status)` is given
/// (`Router::toResponse`, `Response::setContent`): an array, a model's too, as JSON, any other
/// value as its text, null as an empty page.
pub fn content(value: Value, status: u16) -> laravel::Result<laravel::http::Response> {
    use laravel::http::IntoResponse;
    if value.is_array() || value.is_object() {
        return Ok(Json(value).checked()?.with_status(status));
    }
    Ok(laravel::view::Html::raw(json_text(value)?).with_status(status))
}

/// The response Laravel's `Redirector` gives (`redirect($to)`, `->to()`, `->away()`,
/// `->route()`): Symfony's `RedirectResponse` (symfony/http-foundation `RedirectResponse`):
/// `Location`, `text/html; charset=utf-8` and the page `setTargetUrl()` writes, the URL escaped
/// like `htmlspecialchars($url, ENT_QUOTES, 'UTF-8')` (the same page as the `Route::redirect`
/// handlers' `redirect_page`). An empty URL or a status that isn't a redirect is its
/// `InvalidArgumentException`.
pub fn redirect_response(url: String, status: u16) -> laravel::Result<laravel::http::Response> {
    use laravel::axum::body::Body;
    use laravel::axum::http::{HeaderValue, StatusCode, header};
    const INVALID_ARGUMENT: &[&str] = &[
        "InvalidArgumentException",
        "LogicException",
        "Exception",
        "Throwable",
    ];
    if url.is_empty() {
        return Err(error(INVALID_ARGUMENT, "Cannot redirect to an empty URL.".to_owned()));
    }
    if !matches!(status, 201 | 301 | 302 | 303 | 307 | 308) {
        return Err(error(
            INVALID_ARGUMENT,
            format!("The HTTP status code is not a redirect (\"{status}\" given)."),
        ));
    }
    let mut e = String::with_capacity(url.len());
    for c in url.chars() {
        match c {
            '&' => e.push_str("&amp;"),
            '"' => e.push_str("&quot;"),
            '\'' => e.push_str("&#039;"),
            '<' => e.push_str("&lt;"),
            '>' => e.push_str("&gt;"),
            other => e.push(other),
        }
    }
    let page = format!(
        "<!DOCTYPE html>\n<html>\n    <head>\n        <meta charset=\"UTF-8\" />\n        <meta http-equiv=\"refresh\" content=\"0;url='{e}'\" />\n\n        <title>Redirecting to {e}</title>\n    </head>\n    <body>\n        Redirecting to <a href=\"{e}\">{e}</a>.\n    </body>\n</html>"
    );
    let location = HeaderValue::try_from(url.as_str()).map_err(|_| laravel::abort(500))?;
    let mut response = laravel::axum::response::Response::new(Body::from(page));
    *response.status_mut() = StatusCode::from_u16(status).map_err(|_| laravel::abort(500))?;
    let headers = response.headers_mut();
    headers.insert(header::LOCATION, location);
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    Ok(laravel::http::Response::from_http(response))
}

/// Laravel Rust's own redirect, whose body is empty, with the page and the `Content-Type` PHP's
/// has. What else the response carries stays (its headers, and what the session keeps from it).
pub fn redirect_with_page(response: laravel::http::Response) -> laravel::http::Response {
    use laravel::axum::http::header;
    let status = response.status().as_u16();
    let page = response
        .headers()
        .get(header::LOCATION)
        .and_then(|url| url.to_str().ok())
        .and_then(|url| redirect_response(url.to_owned(), status).ok());
    let Some(page) = page else {
        return response;
    };
    let (page, body) = page.into_http().into_parts();
    let (mut parts, _) = response.into_http().into_parts();
    parts.headers.remove(header::CONTENT_LENGTH);
    if let Some(kind) = page.headers.get(header::CONTENT_TYPE) {
        parts.headers.insert(header::CONTENT_TYPE, kind.clone());
    }
    laravel::http::Response::from_http(laravel::axum::http::Response::from_parts(parts, body))
}

/// PHP's `(bool)` of text: `""` and `"0"` are false.
pub fn text_truthy(v: String) -> bool {
    !v.is_empty() && v != "0"
}

/// PHP's `(bool)` of optional text.
pub fn opt_text_truthy(v: Option<String>) -> bool {
    v.is_some_and(text_truthy)
}

/// `filter_var($v, FILTER_VALIDATE_BOOLEAN)` on an input value (`$request->boolean()`): `"1"`,
/// `"true"`, `"on"` and `"yes"` in any case, around PHP's filter whitespace, are true; anything
/// else, and no value, is false (no `FILTER_NULL_ON_FAILURE`).
pub fn filter_bool(v: Option<String>) -> bool {
    v.is_some_and(|s| {
        let t = s
            .trim_matches(|c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{0b}'))
            .to_ascii_lowercase();
        matches!(t.as_str(), "1" | "true" | "on" | "yes")
    })
}

pub fn null_json() -> Value {
    Value::Null
}

pub fn opt_text_json(v: Option<String>) -> Value {
    v.map_or(Value::Null, Value::String)
}

pub fn opt_int_json(v: Option<i64>) -> Value {
    v.map_or(Value::Null, Value::from)
}

/// A `Carbon` instance in `json_encode`: its `toJSON()`, ISO 8601 in UTC with microseconds.
pub fn time_json(v: laravel::time::Timestamp) -> Value {
    Value::String(v.strftime("%Y-%m-%dT%H:%M:%S%.6fZ").to_string())
}

pub fn opt_time_json(v: Option<laravel::time::Timestamp>) -> Value {
    v.map_or(Value::Null, time_json)
}

pub fn opt_json<T: serde::Serialize>(v: Option<T>) -> Value {
    v.and_then(|x| serde_json::to_value(x).ok()).unwrap_or(Value::Null)
}

/// A value passed to a `string` parameter under `strict_types`: anything else is a `TypeError`.
pub fn strict_text(v: Value) -> laravel::Result<String> {
    match v {
        Value::String(s) => Ok(s),
        other => Err(type_error(format!(
            "Argument must be of type string, {} given",
            php_type(&other)
        ))),
    }
}

/// A value passed to a `?string` parameter under `strict_types`.
pub fn strict_opt_text(v: Value) -> laravel::Result<Option<String>> {
    match v {
        Value::Null => Ok(None),
        other => strict_text(other).map(Some),
    }
}

/// A value given to a `string` parameter without `strict_types`: PHP makes text of a number or a
/// bool, anything else is a `TypeError`.
pub fn loose_text(v: Value) -> laravel::Result<String> {
    match v {
        Value::Bool(_) | Value::Number(_) => json_text(v),
        other => strict_text(other),
    }
}

/// A value given to a `?string` parameter without `strict_types`.
pub fn loose_opt_text(v: Value) -> laravel::Result<Option<String>> {
    match v {
        Value::Null => Ok(None),
        other => loose_text(other).map(Some),
    }
}

/// PHP's name of a value's type, as `TypeError` messages give it.
pub fn php_type(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(n) if n.is_f64() => "float",
        Value::Number(_) => "int",
        Value::String(_) => "string",
        Value::Array(_) | Value::Object(_) => "array",
    }
}

/// `in_array($needle, $haystack, true)`: `===` against each value. A haystack that isn't an
/// array is PHP 8's `TypeError`.
pub fn in_array_strict(needle: Value, haystack: Value) -> laravel::Result<bool> {
    let values: Vec<&Value> = match &haystack {
        Value::Array(a) => a.iter().collect(),
        Value::Object(o) => o.values().collect(),
        other => {
            return Err(type_error(format!(
                "in_array(): Argument #2 ($haystack) must be of type array, {} given",
                php_type(other)
            )));
        }
    };
    Ok(values.into_iter().any(|v| identical(&needle, v)))
}

/// `===`: the same type and value (an int and a float are different).
pub fn identical(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            (x.is_f64() == y.is_f64()) && x.as_f64() == y.as_f64() && x.as_i64() == y.as_i64()
        }
        _ => a == b,
    }
}

/// PHP's `===` between two values as `json_decode($json, true)` gives them, which Eloquent's
/// `originalIsEquivalent` compares for an `array` or `json` cast (Laravel 13
/// `HasAttributes::castAttribute`, `fromJson`): arrays with the same keys in the same order (a
/// list's keys are `0..n`, the key `"7"` is the integer 7), each value `===`; an integer and a
/// float are different.
pub fn json_identical(a: &Value, b: &Value) -> bool {
    fn entries(v: &Value) -> Option<Vec<(Value, &Value)>> {
        match v {
            Value::Array(items) => Some(
                items
                    .iter()
                    .enumerate()
                    .map(|(i, x)| (Value::from(i as i64), x))
                    .collect(),
            ),
            Value::Object(map) => Some(
                map.iter()
                    .map(|(k, x)| {
                        let key = match k.parse::<i64>() {
                            Ok(n) if n.to_string() == *k => Value::from(n),
                            _ => Value::String(k.clone()),
                        };
                        (key, x)
                    })
                    .collect(),
            ),
            _ => None,
        }
    }
    match (entries(a), entries(b)) {
        (Some(x), Some(y)) => {
            x.len() == y.len()
                && x
                    .iter()
                    .zip(&y)
                    .all(|((ka, va), (kb, vb))| ka == kb && json_identical(va, vb))
        }
        (None, None) => identical(a, b),
        _ => false,
    }
}

/// [`json_identical`] of two values of a JSON column. One with an INF in it is the same only as
/// itself: translated code can't make another.
pub fn json_same(a: &PhpJson, b: &PhpJson) -> bool {
    if a.infinite || b.infinite {
        return a == b;
    }
    json_identical(&a.value, &b.value)
}

/// [`json_same`] on a nullable column: `null` is the same only as `null`.
pub fn json_same_opt(a: Option<&PhpJson>, b: Option<&PhpJson>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => json_same(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// PHP 8's `==` (`zend_compare`): two numeric texts, and a number and a numeric text, as numbers; a
/// number and another text as text; null and a text as text; null or a boolean and anything else by
/// truthiness; an array and a number or a text never. php/tests/fixtures/view-comparisons.json is
/// PHP's answer for every pair of its values. `None` for two arrays that differ in more than their
/// size.
fn loosely_equal(a: &Value, b: &Value) -> Option<bool> {
    let number = |n: &serde_json::Number| match n.as_i64() {
        Some(i) => Numeric::Int(i),
        None => Numeric::Float(n.as_f64().unwrap_or(0.0)),
    };
    let size = |v: &Value| match v {
        Value::Array(list) => list.len(),
        Value::Object(map) => map.len(),
        _ => 0,
    };
    Some(match (a, b) {
        (Value::String(x), Value::String(y)) => compare_texts(x.as_bytes(), y.as_bytes()) == 0,
        (Value::Number(x), Value::Number(y)) => order_numbers(&number(x), &number(y)) == 0,
        (Value::Number(n), Value::String(s)) | (Value::String(s), Value::Number(n)) => {
            match numeric_prefix(s.as_bytes()) {
                Some((m, true)) => order_numbers(&number(n), &m) == 0,
                _ => plain_text(Value::Number(n.clone())) == *s,
            }
        }
        (Value::Null, Value::String(s)) | (Value::String(s), Value::Null) => s.is_empty(),
        (Value::Null | Value::Bool(_), _) | (_, Value::Null | Value::Bool(_)) => {
            json_truthy(a) == json_truthy(b)
        }
        (Value::Array(_) | Value::Object(_), Value::Array(_) | Value::Object(_)) => {
            if size(a) == size(b) && size(a) > 0 && a != b {
                return None;
            }
            size(a) == size(b)
        }
        _ => false,
    })
}

/// `in_array($needle, $haystack)` without `strict`: PHP 8's `==` with each value until one is equal.
/// Two arrays that would have to be compared value by value answer 501 ([`not_translated`]).
pub fn in_array_loose(needle: Value, haystack: Value) -> laravel::Result<bool> {
    let values: Vec<Value> = match haystack {
        Value::Array(a) => a,
        Value::Object(o) => o.into_iter().map(|(_, v)| v).collect(),
        other => {
            return Err(type_error(format!(
                "in_array(): Argument #2 ($haystack) must be of type array, {} given",
                php_type(&other)
            )));
        }
    };
    for v in &values {
        match loosely_equal(&needle, v) {
            Some(true) => return Ok(true),
            Some(false) => {}
            None => return Err(not_translated("in_array() of two arrays without strict isn't translated")),
        }
    }
    Ok(false)
}

/// PHP's `empty()` of an array value: null, false, 0, 0.0, "", "0" and an empty array.
pub fn json_empty(v: Value) -> bool {
    match v {
        Value::Null => true,
        Value::Bool(b) => !b,
        Value::Number(n) => n.as_f64() == Some(0.0),
        Value::String(s) => s.is_empty() || s == "0",
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
    }
}

pub fn opt_int_empty(v: Option<i64>) -> bool {
    v.is_none_or(|n| n == 0)
}

pub fn opt_text_empty(v: Option<String>) -> bool {
    !opt_text_truthy(v)
}

pub fn text_empty(v: String) -> bool {
    !text_truthy(v)
}

pub fn int_empty(v: i64) -> bool {
    v == 0
}

/// PHP's `(int)` of an array value.
pub fn json_int(v: Value) -> laravel::Result<i64> {
    Ok(match v {
        Value::Null => 0,
        Value::Bool(b) => i64::from(b),
        Value::Number(n) => match n.as_i64() {
            Some(i) => i,
            None => versioned(crate::php_version::float_to_int(n.as_f64().unwrap_or(0.0), float_export))?,
        },
        Value::String(s) => string_to_int(s.as_bytes()),
        Value::Array(a) => i64::from(!a.is_empty()),
        Value::Object(o) => i64::from(!o.is_empty()),
    })
}

/// `$request->integer($key, $default)` (Laravel 13 `InteractsWithData::integer`): `intval()` of
/// the input, the default when the request doesn't have the key.
pub fn input_integer(v: Option<Value>, default: i64) -> laravel::Result<i64> {
    v.map_or(Ok(default), json_int)
}

/// `(float) $value` of an array value: a text's leading number.
pub fn json_float(v: Value) -> f64 {
    match v {
        Value::Null => 0.0,
        Value::Bool(b) => f64::from(u8::from(b)),
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => match numeric_prefix(s.as_bytes()) {
            Some((Numeric::Int(i), _)) => i as f64,
            Some((Numeric::Float(f), _)) => f,
            None => 0.0,
        },
        Value::Array(a) => f64::from(u8::from(!a.is_empty())),
        Value::Object(o) => f64::from(u8::from(!o.is_empty())),
    }
}

/// `$request->float($key)` (Laravel 13 `InteractsWithData::float`), 0 without the key.
pub fn input_float(v: Option<Value>) -> f64 {
    v.map_or(0.0, json_float)
}

/// `$request->filled($key)` (Laravel 13 `InteractsWithData::isEmptyString`): the input is there and
/// isn't null or text `trim()` leaves empty. false and an empty list are values.
pub fn input_filled(v: Option<Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::String(s)) => !s.trim_matches([' ', '\n', '\r', '\t', '\x0b', '\0']).is_empty(),
        Some(_) => true,
    }
}

/// `mb_substr($s, $start, $length)` in UTF-8 (PHP 8 `ext/mbstring`): a negative start counts
/// from the end; a negative length leaves that many characters off the end; a start past the end
/// gives `""`.
pub fn mb_substr(s: &str, start: i64, length: Option<i64>) -> String {
    let chars: Vec<char> = s.chars().collect();
    let n = chars.len() as i64;
    let from = if start < 0 { (n + start).max(0) } else { start };
    if from > n {
        return String::new();
    }
    let len = match length {
        None => n - from,
        Some(l) if l < 0 => ((n - from) + l).max(0),
        Some(l) => l.min(n - from),
    };
    chars[from as usize..(from + len) as usize].iter().collect()
}

/// `mb_strtolower($s)` in UTF-8 as PHP 8.3 and later answer it: Unicode's full lowercase mapping
/// (`char::to_lowercase`), with no language's rules, and the final-sigma condition: a capital
/// sigma preceded by a cased letter and not followed by one, case-ignorable characters skipped
/// on either side, lowers to final sigma. mbstring lowers 64 code points at a time, and the
/// condition sees past a chunk's edge only as `mb_lower_chunk` says. The generator translates
/// the call only for an app whose PHP range admits no version before 8.3. A text PHP 8.3 to 8.6
/// don't all lower alike answers 501 (`crate::php_case`).
pub fn mb_strtolower(s: &str) -> laravel::Result<String> {
    if s.is_ascii() {
        return Ok(s.to_ascii_lowercase());
    }
    if !crate::php_case::lower_settled(s) {
        return Err(not_translated(crate::php_case::GAP));
    }
    const CHUNK: usize = 64;
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let (mut prev, mut cur) = (Vec::new(), Vec::new());
    for start in (0..chars.len()).step_by(CHUNK) {
        let end = (start + CHUNK).min(chars.len());
        cur.clear();
        mb_lower_chunk(&mut cur, &chars[start..end], &prev, &chars[end..]);
        out.extend(cur.iter());
        std::mem::swap(&mut prev, &mut cur);
    }
    Ok(out)
}

/// `mb_strtoupper($s)` in UTF-8: Unicode's full uppercase mapping (`str::to_uppercase`), with no
/// language's rules. A text PHP 8.3 to 8.6 don't all map alike answers 501 (`crate::php_case`).
pub fn mb_strtoupper(s: &str) -> laravel::Result<String> {
    if !crate::php_case::upper_settled(s) {
        return Err(not_translated(crate::php_case::GAP));
    }
    Ok(s.to_uppercase())
}

/// One chunk's lowercase, appended to `out`. A capital sigma's final-sigma condition skips
/// case-ignorable characters and tests cased within the chunk; when that scan reaches the
/// chunk's start it goes on through `prev` (the previous chunk's lowercase) from its end down to
/// as many characters as `out` holds, and when it reaches the chunk's end through `rest` (the
/// input after the chunk); beyond the chunk, a cased character counts even when it is also
/// case-ignorable.
fn mb_lower_chunk(out: &mut Vec<char>, chunk: &[char], prev: &[char], rest: &[char]) {
    for (i, &c) in chunk.iter().enumerate() {
        if c == 'Σ' && final_sigma(chunk, i, &prev[out.len().min(prev.len())..], rest) {
            out.push('ς');
            continue;
        }
        out.extend(c.to_lowercase());
    }
}

/// The final-sigma condition at `chunk[i]`, as mbstring tests it: a cased letter before it and
/// none after it, case-ignorable characters skipped within the chunk; before the chunk it reads
/// `back` (the previous chunk's lowercase not yet overwritten, from its end), after it `rest`,
/// each up to its first character that is cased or not case-ignorable.
fn final_sigma(chunk: &[char], i: usize, back: &[char], rest: &[char]) -> bool {
    let before = match chunk[..i].iter().rev().copied().map(case_properties).find(|p| !p.0) {
        Some((_, cased)) => cased,
        None => cased_first(back.iter().rev()),
    };
    if !before {
        return false;
    }
    match chunk[i + 1..].iter().copied().map(case_properties).find(|p| !p.0) {
        Some((_, cased)) => !cased,
        None => !cased_first(rest.iter()),
    }
}

/// Whether the first of `chars` that is cased or not case-ignorable is cased.
fn cased_first<'a>(chars: impl Iterator<Item = &'a char>) -> bool {
    for &c in chars {
        let (ignorable, cased) = case_properties(c);
        if cased {
            return true;
        }
        if !ignorable {
            return false;
        }
    }
    false
}

/// Unicode's Case_Ignorable and Cased properties of `c`, as Rust's standard library holds them,
/// read through its final-sigma rule (`str::to_lowercase`, which skips case-ignorable characters
/// and then tests cased): `A{c}Σ` ends in final sigma when `c` is either, `1{c}Σ` when it is
/// cased and not case-ignorable. A case-ignorable character is cased when it is lowercase or
/// uppercase: no titlecase letter is case-ignorable.
fn case_properties(c: char) -> (bool, bool) {
    let final_after = |head: char| {
        let text: String = [head, c, 'Σ'].iter().collect();
        text.to_lowercase().ends_with('ς')
    };
    let (either, cased_only) = (final_after('A'), final_after('1'));
    let ignorable = either && !cased_only;
    let cased = if ignorable { c.is_lowercase() || c.is_uppercase() } else { cased_only };
    (ignorable, cased)
}

/// `trim($s)`, `ltrim($s)` and `rtrim($s)` (`crate::php_version::trimmed`).
pub fn trim(s: &str) -> laravel::Result<String> {
    versioned(crate::php_version::trim(s, true, true)).map(str::to_owned)
}

pub fn ltrim(s: &str) -> laravel::Result<String> {
    versioned(crate::php_version::trim(s, true, false)).map(str::to_owned)
}

pub fn rtrim(s: &str) -> laravel::Result<String> {
    versioned(crate::php_version::trim(s, false, true)).map(str::to_owned)
}

/// `$a + $b` on arrays: `$a`, then the keys of `$b` it doesn't have. Anything but two arrays
/// is PHP's `TypeError` ("Unsupported operand types").
pub fn json_union(a: Value, b: Value) -> laravel::Result<Value> {
    let to_pairs = |v: Value| -> Option<Vec<(String, Value)>> {
        match v {
            Value::Object(o) => Some(o.into_iter().collect()),
            Value::Array(a) => Some(a.into_iter().enumerate().map(|(i, v)| (i.to_string(), v)).collect()),
            _ => None,
        }
    };
    let (ta, tb) = (php_type(&a), php_type(&b));
    let (Some(mut left), Some(right)) = (to_pairs(a), to_pairs(b)) else {
        return Err(type_error(format!("Unsupported operand types: {ta} + {tb}")));
    };
    for (k, v) in right {
        if !left.iter().any(|(lk, _)| *lk == k) {
            left.push((k, v));
        }
    }
    // A list stays a list when its keys are 0..n in order.
    if left.iter().enumerate().all(|(i, (k, _))| *k == i.to_string()) {
        return Ok(Value::Array(left.into_iter().map(|(_, v)| v).collect()));
    }
    Ok(Value::Object(left.into_iter().collect()))
}

/// A route parameter in a named route's URL: Laravel's `RouteUrlGenerator` `rawurlencode`s the
/// URL and then puts back the characters it keeps (`$dontEncode`): `/ @ : ; , = + ! * | ? & # %`.
pub fn route_param(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b'/' | b'@' | b':' | b';' | b',' | b'=' | b'+' | b'!' | b'*' | b'|' | b'?' | b'&' | b'#'
            | b'%' => out.push(b as char),
            _ => {
                use std::fmt::Write as _;
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

/// A route parameter's text passed to the handler's `int` parameter: Laravel calls the handler
/// from code without `strict_types`, so PHP coerces the text ([`parse_arg_int_weak`]) or throws
/// its `TypeError` with `message`, a 500.
pub fn route_int(text: String, message: String) -> laravel::Result<i64> {
    parse_arg_int_weak(text.as_bytes()).ok_or_else(|| type_error(message))
}

/// [`route_int`] of an optional route parameter's text: PHP's `null` without the parameter.
pub fn opt_route_int(text: Option<String>, message: String) -> laravel::Result<Option<i64>> {
    text.map(|text| route_int(text, message)).transpose()
}

/// `bin2hex(random_bytes($n))`: from the operating system's CSPRNG, lowercase hex.
pub fn random_hex(n: i64) -> laravel::Result<String> {
    let n = usize::try_from(n).map_err(|_| {
        error(
            &["ValueError", "Error", "Throwable"],
            "random_bytes(): Argument #1 ($length) must be greater than 0".to_owned(),
        )
    })?;
    let mut buf = vec![0u8; n];
    getrandom(&mut buf)?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

/// `random_bytes(N)`.
pub fn random_bytes<const N: usize>() -> laravel::Result<[u8; N]> {
    let mut buf = [0u8; N];
    getrandom(&mut buf)?;
    Ok(buf)
}

fn getrandom(buf: &mut [u8]) -> laravel::Result<()> {
    use std::io::Read as _;
    let mut f = std::fs::File::open("/dev/urandom").map_err(|e| {
        error(
            &["Random\\RandomException", "Exception", "Throwable"],
            format!("Cannot open source device: {e}"),
        )
    })?;
    f.read_exact(buf).map_err(|e| {
        error(
            &["Random\\RandomException", "Exception", "Throwable"],
            format!("Could not gather sufficient random data: {e}"),
        )
    })
}

/// `collect()`: an empty list.
pub fn empty_list() -> Value {
    Value::Array(Vec::new())
}

/// `$a ?? $b` on an array value: `$b` when `$a` is null.
pub fn json_or(a: Value, b: Value) -> Value {
    if a.is_null() { b } else { a }
}

/// Whether an array has a key, null or not (`array_key_exists`).
pub fn json_has(a: &Value, key: &str) -> bool {
    a.get(key).is_some()
}

/// A value the request sent for a column that can't be null. A null one is the database's error
/// in PHP.
pub fn sent<T>(v: Option<T>) -> laravel::Result<T> {
    v.ok_or_else(|| not_translated("null written to a column that isn't nullable"))
}

/// A model's JSON with the column `key` after the ones in `before` unless the array had it when the
/// body set it (`there`): PHP's array then keeps its place.
pub fn json_moved(mut row: Value, key: &str, before: &[&str], there: bool) -> Value {
    if !there
        && let Value::Object(map) = &mut row
        && let Some(value) = map.shift_remove(key)
    {
        let at = map.keys().rposition(|k| before.contains(&k.as_str())).map_or(0, |i| i + 1);
        map.shift_insert(at, key.to_owned(), value);
    }
    row
}

/// A created model's JSON with `value`, which the request sent for the column `key`: PHP's model
/// keeps text of a number as text.
pub fn json_given(mut row: Value, key: String, value: Value) -> Value {
    if let Some(held) = row.get_mut(&key) {
        *held = value;
    }
    row
}

/// [`json_given`] for a column the request may leave out.
pub fn json_given_sent(row: Value, key: String, value: Value, sent: bool) -> Value {
    if sent { json_given(row, key, value) } else { row }
}

/// Eloquent's change check of an attribute without a cast, `value` as the request sent it: the
/// text of both numbers. `true` is never what a column of numbers held.
pub fn sent_changed(value: &Value, original: &Value) -> bool {
    let text = |v: &Value| match v {
        Value::Number(n) => Some(match n.as_i64() {
            Some(i) => i.to_string(),
            None => float_to_string(n.as_f64().unwrap_or(0.0)),
        }),
        Value::String(s) => Some(s.clone()),
        _ => None,
    };
    if value.is_null() {
        return !original.is_null();
    }
    match (text(value), text(original)) {
        (Some(a), Some(b)) => a != b,
        _ => true,
    }
}

/// A model's JSON without the columns the request left out.
pub fn json_sent(mut row: Value, sent: &[(&str, bool)]) -> Value {
    if let Value::Object(map) = &mut row {
        map.retain(|k, _| !sent.iter().any(|(c, there)| c == k && !there));
    }
    row
}

/// `$a ?? $b` on optional values.
pub fn or_else<T>(a: Option<T>, b: Option<T>) -> Option<T> {
    a.or(b)
}

/// An integer written to a 4-byte column: out of range is the database's error, as in PHP.
pub fn to_i32(v: i64) -> laravel::Result<i32> {
    i32::try_from(v).map_err(|_| {
        error(
            &["Illuminate\\Database\\QueryException", "PDOException", "RuntimeException", "Exception", "Throwable"],
            format!("SQLSTATE[22003]: Numeric value out of range: {v} for a 4-byte integer column"),
        )
    })
}

/// An integer written to a 2-byte column.
pub fn to_i16(v: i64) -> laravel::Result<i16> {
    i16::try_from(v).map_err(|_| {
        error(
            &["Illuminate\\Database\\QueryException", "PDOException", "RuntimeException", "Exception", "Throwable"],
            format!("SQLSTATE[22003]: Numeric value out of range: {v} for a 2-byte integer column"),
        )
    })
}

/// PHP's `encrypted` cast: `Crypt::encryptString()` with the app key.
pub fn encrypt(v: String) -> laravel::Result<String> {
    Ok(laravel::crypt::encrypt_string(&v)?)
}

/// Reading an `encrypted` cast: `Crypt::decryptString()` with the app key (a payload it can't
/// decrypt is PHP's `DecryptException`).
pub fn decrypt(v: String) -> laravel::Result<String> {
    laravel::crypt::decrypt_string(&v).map_err(|e| {
        error(
            &["Illuminate\\Contracts\\Encryption\\DecryptException", "RuntimeException", "Exception", "Throwable"],
            e.to_string(),
        )
    })
}

pub fn decrypt_opt(v: Option<String>) -> laravel::Result<Option<String>> {
    v.map(decrypt).transpose()
}

/// `pluck()` of an `encrypted` column: Eloquent casts each value it plucks, so each one is
/// decrypted ([`decrypt`]); null stays null.
pub fn decrypt_each<T: Into<Option<String>>>(values: Vec<T>) -> laravel::Result<Vec<Option<String>>> {
    values.into_iter().map(|v| decrypt_opt(v.into())).collect()
}

/// A `hashed` column read: the hash's text, which is what PHP reads and serializes.
pub fn hash_text(h: laravel::hash::PasswordHash) -> String {
    h.as_str().to_owned()
}

pub fn hash_text_opt(h: Option<laravel::hash::PasswordHash>) -> Option<String> {
    h.map(hash_text)
}

/// `pluck()` of a `hashed` column: each hash's text; null stays null.
pub fn hash_texts<T: Into<Option<laravel::hash::PasswordHash>>>(values: Vec<T>) -> Vec<Option<String>> {
    values.into_iter().map(|v| hash_text_opt(v.into())).collect()
}

/// Text PHP binds to a `uuid` column: the database reads it as a UUID (PostgreSQL's input forms:
/// hyphenated, plain, in braces, any case); text that isn't one is the database's error, PHP's
/// `QueryException`.
pub fn to_uuid(v: String) -> laravel::Result<laravel::str::Uuid> {
    laravel::str::Uuid::parse_str(v.trim()).map_err(|_| {
        error(
            &["Illuminate\\Database\\QueryException", "PDOException", "RuntimeException", "Exception", "Throwable"],
            format!("invalid input syntax for type uuid: \"{v}\""),
        )
    })
}

const QUERY_EXCEPTION: &[&str] = &["Illuminate\\Database\\QueryException", "PDOException", "RuntimeException", "Exception", "Throwable"];

/// An array value PHP binds to an integer column. `Connection::prepareBindings()` turns a bool into
/// the integer 1 or 0 (Laravel 13.45 `Connection.php:778-794`); then PDO sends an integer as one
/// and anything else as text (`(string)`, `bindValues()` `:757-770`), which the database reads; a
/// value it can't read as an integer is the database's error, PHP's `QueryException`. `null` is
/// SQL's `NULL`.
pub fn bind_opt_int(v: Value) -> laravel::Result<Option<i64>> {
    let bad = |what: String| error(QUERY_EXCEPTION, format!("SQLSTATE[22P02]: invalid input syntax for type bigint: \"{what}\""));
    match v {
        Value::Null => Ok(None),
        Value::Number(n) => match n.as_i64() {
            Some(i) => Ok(Some(i)),
            None => {
                let text = float_to_string(n.as_f64().unwrap_or(0.0));
                text.parse::<i64>().map(Some).map_err(|_| bad(text))
            }
        },
        Value::String(s) => s.trim().parse::<i64>().map(Some).map_err(|_| bad(s)),
        Value::Bool(true) => Ok(Some(1)),
        Value::Bool(false) => Ok(Some(0)),
        Value::Array(_) | Value::Object(_) => Err(error(&["ErrorException", "Exception", "Throwable"], "Array to string conversion".to_owned())),
    }
}

/// [`bind_opt_int`] for a NOT NULL column: `null` is the database's error.
pub fn bind_int(v: Value) -> laravel::Result<i64> {
    bind_opt_int(v)?.ok_or_else(|| error(QUERY_EXCEPTION, "SQLSTATE[23502]: Not null violation".to_owned()))
}

/// Text written to an integer column: the integer it spells. Text that spells it otherwise (`01`)
/// is a change to Eloquent where the number isn't, and SQLite keeps other text: those answer 501.
pub fn int_from_text(text: String) -> laravel::Result<i64> {
    match text.parse::<i64>() {
        Ok(n) if n.to_string() == text => Ok(n),
        _ => Err(not_translated(
            "text that isn't a plain whole number, written to an integer column",
        )),
    }
}

/// [`int_from_text`] of a value that may be null.
pub fn opt_int_from_text(text: Option<String>) -> laravel::Result<Option<i64>> {
    text.map(int_from_text).transpose()
}

/// Text written to a column with an enum cast: the case it is the value of. PHP's `from()` throws
/// for other text; that answers 501.
pub fn enum_from_text<T: serde::de::DeserializeOwned>(text: String) -> laravel::Result<T> {
    serde_json::from_value(Value::String(text))
        .map_err(|_| not_translated("text that is no case of the enum, written to a column with an enum cast"))
}

/// [`enum_from_text`] of a value that may be null.
pub fn opt_enum_from_text<T: serde::de::DeserializeOwned>(text: Option<String>) -> laravel::Result<Option<T>> {
    text.map(enum_from_text).transpose()
}

/// An array value PHP binds to a text column: a bool as the integer 1 or 0
/// (`Connection::prepareBindings()`, as in [`bind_opt_int`]), anything else as PHP's `(string)`,
/// `null` as SQL's `NULL`, an array PHP's "Array to string conversion".
pub fn bind_opt_text(v: Value) -> laravel::Result<Option<String>> {
    match v {
        Value::Null => Ok(None),
        Value::Bool(b) => Ok(Some(if b { "1" } else { "0" }.to_owned())),
        other => json_text(other).map(Some),
    }
}

/// [`bind_opt_text`] for a NOT NULL column.
pub fn bind_text(v: Value) -> laravel::Result<String> {
    bind_opt_text(v)?.ok_or_else(|| error(QUERY_EXCEPTION, "SQLSTATE[23502]: Not null violation".to_owned()))
}

/// `$request->input($key)` as an array value: null when the request doesn't have the key.
pub fn sent_value(v: Option<Value>) -> Value {
    v.unwrap_or(Value::Null)
}

/// `$request->input($key, $default)`: the default only when the request doesn't have the key. A
/// key sent empty or null is there: null.
pub fn sent_or(v: Option<Value>, default: impl Into<String>) -> Value {
    v.unwrap_or_else(|| Value::String(default.into()))
}

/// [`sent_or`] with an integer as the default.
pub fn sent_or_int(v: Option<Value>, default: i64) -> Value {
    v.unwrap_or_else(|| Value::from(default))
}

/// [`sent_or`] read as text; any other value than text answers 501.
pub fn input_text_or(v: Option<Value>, default: impl Into<String>) -> laravel::Result<Option<String>> {
    match sent_or(v, default) {
        Value::Null => Ok(None),
        Value::String(text) => Ok(Some(text)),
        _ => Err(not_translated("a value that isn't text sent where the app reads a text")),
    }
}

/// [`sent_or`] with an empty array as the default.
pub fn sent_or_list(v: Option<Value>) -> Value {
    v.unwrap_or_else(|| Value::Array(Vec::new()))
}

fn is_array(v: &Value) -> bool {
    v.is_array() || v.is_object()
}

fn sent_other() -> laravel::Error {
    not_translated("a request's value of another type than the column it is written to")
}

/// A request's own value written to an integer column ([`bind_opt_int`]). `own`: only an integer
/// is taken. A list or an object answers 501, here and below: `update()` stores its JSON text,
/// `create()` throws.
pub fn sent_opt_int(v: Value, own: bool) -> laravel::Result<Option<i64>> {
    if is_array(&v) || own && !(v.is_null() || v.is_i64()) {
        return Err(sent_other());
    }
    bind_opt_int(v)
}

/// [`sent_opt_int`] for a NOT NULL column.
pub fn sent_int(v: Value, own: bool) -> laravel::Result<i64> {
    bind_int(sent_opt_int(v, own)?.map_or(Value::Null, Value::from))
}

/// A request's own value written to a text column ([`bind_opt_text`]). `own`: only text is taken.
pub fn sent_opt_text(v: Value, own: bool) -> laravel::Result<Option<String>> {
    if is_array(&v) || own && !(v.is_null() || v.is_string()) {
        return Err(sent_other());
    }
    bind_opt_text(v)
}

/// [`sent_opt_text`] for a NOT NULL column.
pub fn sent_text(v: Value, own: bool) -> laravel::Result<String> {
    bind_text(sent_opt_text(v, own)?.map_or(Value::Null, Value::String))
}

/// A request's own value written to a boolean column: a JSON boolean, and `1`, `0`, `"1"` and
/// `"0"` unless `own` (only a boolean is taken). Another value answers 501: the databases read
/// other texts differently.
pub fn sent_opt_bool(v: Value, own: bool) -> laravel::Result<Option<bool>> {
    match v {
        Value::Null => Ok(None),
        Value::Bool(b) => Ok(Some(b)),
        Value::Number(n) if !own && n.as_i64() == Some(1) => Ok(Some(true)),
        Value::Number(n) if !own && n.as_i64() == Some(0) => Ok(Some(false)),
        Value::String(s) if !own && s == "1" => Ok(Some(true)),
        Value::String(s) if !own && s == "0" => Ok(Some(false)),
        _ => Err(sent_other()),
    }
}

/// [`sent_opt_bool`] for a NOT NULL column.
pub fn sent_bool(v: Value, own: bool) -> laravel::Result<bool> {
    sent_opt_bool(v, own)?.ok_or_else(|| error(QUERY_EXCEPTION, "SQLSTATE[23502]: Not null violation".to_owned()))
}

/// PHP's `foreach ($array as $key => $value)` over an array value: its entries in order, each key
/// as PHP keeps it (a list's keys are its positions; an integer-like string key is an integer).
/// Anything that isn't an array is PHP's warning ("foreach() argument must be of type
/// array|object"), which Laravel turns into an `ErrorException`.
pub fn foreach_entries(v: &Value) -> laravel::Result<Vec<(Value, Value)>> {
    match v {
        Value::Array(items) => Ok(items
            .iter()
            .enumerate()
            .map(|(i, x)| (Value::from(i as i64), x.clone()))
            .collect()),
        Value::Object(map) => Ok(map
            .iter()
            .map(|(k, x)| {
                let key = match k.parse::<i64>() {
                    Ok(n) if n.to_string() == *k => Value::from(n),
                    _ => Value::String(k.clone()),
                };
                (key, x.clone())
            })
            .collect()),
        other => Err(error(
            &["ErrorException", "Exception", "Throwable"],
            format!(
                "foreach() argument must be of type array|object, {} given",
                php_type(other)
            ),
        )),
    }
}

/// `$model->field` on a model that may be null: PHP's warning ("Attempt to read property ...
/// on null"), which Laravel turns into an `ErrorException`.
pub fn must<T>(v: Option<T>, property: impl AsRef<str>) -> laravel::Result<T> {
    v.ok_or_else(|| {
        error(
            &["ErrorException", "Exception", "Throwable"],
            format!("Attempt to read property \"{}\" on null", property.as_ref()),
        )
    })
}

/// `$x->method()` on a value that may be null: PHP's `Error` ("Call to a member function ...
/// on null").
/// No row: `new Model([..])` is a model the database doesn't have (`firstOrNew()`'s new path,
/// generators v0.12).
pub fn no_row<T>() -> Option<T> {
    None
}

pub fn must_some<T>(v: Option<T>, method: impl AsRef<str>) -> laravel::Result<T> {
    v.ok_or_else(|| {
        error(
            &["Error", "Throwable"],
            format!("Call to a member function {}() on null", method.as_ref()),
        )
    })
}

/// PHP's `(string)` of an array value ([`plain_text`]); an array is Laravel's `ErrorException` for
/// PHP's "Array to string conversion" warning.
pub fn json_text(v: Value) -> laravel::Result<String> {
    match v {
        Value::Array(_) | Value::Object(_) => Err(error(&["ErrorException", "Exception", "Throwable"], "Array to string conversion".to_owned())),
        other => Ok(plain_text(other)),
    }
}

/// `__($key)` where the code reads text and PHP's own error for a group of lines depends on what it
/// does with it: a group stops the generated code.
pub fn trans_text(line: Value) -> laravel::Result<String> {
    match line {
        Value::Array(_) | Value::Object(_) => Err(not_translated("a translation key that names a group of lines, read as text")),
        other => Ok(plain_text(other)),
    }
}

/// PHP's `(string)` of a scalar: null and false are `""`, true `"1"`, floats with `precision=14`
/// (`%.14G`). The callers have refused an array.
pub fn plain_text(v: Value) -> String {
    match v {
        Value::Null | Value::Bool(false) => String::new(),
        Value::Bool(true) => "1".to_owned(),
        Value::String(s) => s,
        Value::Number(n) => match n.as_i64() {
            Some(i) => i.to_string(),
            None => float_to_string(n.as_f64().unwrap_or(0.0)),
        },
        Value::Array(_) | Value::Object(_) => "Array".to_owned(),
    }
}

/// A key `findOrFail($key)` takes, as `ModelNotFoundException::setModel` prints it: see
/// [`model_ids`].
pub trait ModelIds {
    fn model_ids(&self) -> Vec<String>;
}

impl ModelIds for i64 {
    fn model_ids(&self) -> Vec<String> {
        vec![self.to_string()]
    }
}

impl ModelIds for String {
    fn model_ids(&self) -> Vec<String> {
        vec![self.clone()]
    }
}

/// An array value: `null` has no id, any other scalar its `(string)` ([`plain_text`]: `true` is
/// `"1"`, `false` `""`). An array never gets here: `where_opt_*` answers 501 for it first.
impl ModelIds for Value {
    fn model_ids(&self) -> Vec<String> {
        match self {
            Value::Null => Vec::new(),
            other => vec![plain_text(other.clone())],
        }
    }
}

impl<T: ModelIds> ModelIds for Option<T> {
    fn model_ids(&self) -> Vec<String> {
        self.as_ref().map_or_else(Vec::new, ModelIds::model_ids)
    }
}

/// The ids `ModelNotFoundException::setModel($class, $key)` prints for a `findOrFail($key)` that
/// found no row (Laravel 13.45 `Database/Eloquent/Builder.php:658-683`): `Arr::wrap($key)`, the
/// key as the app gave it, before its column's conversion (`"09"` stays `"09"`); none for
/// `null`. [`crate::errors::model_not_found_message`] joins them.
pub fn model_ids(key: &impl ModelIds) -> Vec<String> {
    key.model_ids()
}

/// A float as PHP prints it with `precision=14` (`echo`, string conversion): php_rt's
/// `float_to_string`, which the generator copies into this file (see the end). NAN is a text on
/// the versions that let it be one (`crate::php_version::float_to`).
pub fn float_text(f: f64) -> laravel::Result<String> {
    versioned(crate::php_version::float_to("string", f))?;
    Ok(float_to_string(f))
}

/// A nullable float as response text. Null is empty.
pub fn opt_float_text(v: Option<f64>) -> laravel::Result<String> {
    v.map_or(Ok(String::new()), float_text)
}

/// Laravel binds a float as text (PDO::PARAM_STR, precision 14). Bind the double
/// represented by that text on PostgreSQL, including its special float values.
pub fn float_param(value: f64) -> laravel::Result<f64> {
    versioned(crate::php_version::float_to("string", value))?;
    if !value.is_finite() {
        return Ok(value);
    }
    float_to_string(value)
        .parse::<f64>()
        .map_err(|_| not_translated("PHP's float parameter text cannot be bound as a double"))
}

/// SQLite keeps a non-finite parameter as text. A typed double cannot carry it there.
pub fn sqlite_float_param(value: f64) -> laravel::Result<f64> {
    if !value.is_finite() {
        return Err(not_translated("PHP stores NAN/INF as text on SQLite"));
    }
    float_param(value)
}

/// `Str::trim()` with no characters named: `\s`, `INVISIBLE_CHARACTERS` and `trim()`'s own.
fn str_trim(s: &str) -> &str {
    s.trim_matches(|c: char| {
        c.is_whitespace()
            || matches!(c,
                '\0' | '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180e}'
                | '\u{200b}'..='\u{200f}' | '\u{2060}'..='\u{2065}' | '\u{206a}'..='\u{206f}' | '\u{2800}' | '\u{3164}'
                | '\u{feff}' | '\u{ffa0}' | '\u{1d159}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0020}')
    })
}

/// The text the global `TrimStrings` leaves of the input `key`, its keys joined with dots.
pub fn trimmed<'a>(key: &str, text: &'a str) -> &'a str {
    trimmed_but(TRIM_EXCEPT, key, text)
}

fn trimmed_but<'a>(except: &[&str], key: &str, text: &'a str) -> &'a str {
    if except.iter().any(|pattern| crate::errors::str_is(pattern, key)) {
        text
    } else {
        str_trim(text)
    }
}

/// What the global `TrimStrings` and `ConvertEmptyStringsToNull` leave of the input `key`.
pub fn cleaned(key: &str, v: Value) -> Value {
    cleaned_but(TRIM_EXCEPT, key, v)
}

/// [`cleaned`], with the keys `TrimStrings` leaves as they are.
pub fn cleaned_but(except: &[&str], key: &str, v: Value) -> Value {
    match v {
        Value::String(s) => match trimmed_but(except, key, &s) {
            "" => Value::Null,
            t if t.len() == s.len() => Value::String(s),
            t => Value::String(t.to_owned()),
        },
        Value::Array(a) => Value::Array(
            a.into_iter().enumerate().map(|(i, v)| cleaned_but(except, &format!("{key}.{i}"), v)).collect(),
        ),
        Value::Object(o) => Value::Object(
            o.into_iter()
                .map(|(k, v)| {
                    let v = cleaned_but(except, &format!("{key}.{k}"), v);
                    (k, v)
                })
                .collect(),
        ),
        other => other,
    }
}

/// `is_string($x)` on an array value.
pub fn json_is_string(v: Value) -> bool {
    v.is_string()
}

/// Symfony's `Request::getPreferredLanguage($locales)` (http-foundation 7.x/8.x): the client's
/// `Accept-Language` items by quality (then order), each canonicalized (`en-us` → `en_US`),
/// tried with their combinations (`fr_Latn_FR`, `fr_Latn`, `fr_FR`, `fr`) against the
/// canonicalized locales by prefix; the first locale when nothing matches or the header is
/// missing. Quoted parameter values aren't parsed (browsers don't send them).
pub fn preferred_language(request: &laravel::http::Request, locales: Value) -> String {
    let locales: Vec<String> = match locales {
        Value::Array(a) => a.into_iter().filter_map(json_key_text).map(|l| format_locale(&l)).collect(),
        Value::Object(o) => o.into_iter().filter_map(|(_, v)| json_key_text(v)).map(|l| format_locale(&l)).collect(),
        _ => Vec::new(),
    };
    let Some(first) = locales.first().cloned() else {
        return String::new();
    };
    let header = request.header("accept-language").unwrap_or("").to_owned();
    let mut items: Vec<(f64, usize, String)> = Vec::new();
    for (i, part) in header.split(',').enumerate() {
        let mut pieces = part.split(';');
        let value = pieces.next().unwrap_or("").trim().to_owned();
        if value.is_empty() {
            continue;
        }
        let mut q = 1.0;
        for p in pieces {
            if let Some((k, v)) = p.split_once('=')
                && k.trim().eq_ignore_ascii_case("q")
            {
                q = v.trim().parse::<f64>().unwrap_or(0.0);
            }
        }
        items.push((q, i, value));
    }
    items.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1)));
    let mut languages: Vec<String> = Vec::new();
    for (_, _, v) in items {
        let l = format_locale(&v);
        if !languages.contains(&l) {
            languages.push(l);
        }
    }
    if languages.is_empty() {
        return first;
    }
    for lang in &languages {
        for combination in language_combinations(lang) {
            for locale in &locales {
                if locale.starts_with(&combination) {
                    return locale.clone();
                }
            }
        }
    }
    first
}

/// The app's symfony/http-foundation reads a region of three digits, as in `es-419` (7.4.28, 8.1.16,
/// 8.2.3 and later in those branches).
const NUMERIC_REGIONS: bool = false;

/// Symfony's `getLanguageComponents`: (language, Script, REGION).
fn language_components(locale: &str) -> (String, Option<String>, Option<String>) {
    language_components_of(locale, NUMERIC_REGIONS)
}

fn language_components_of(locale: &str, numeric_regions: bool) -> (String, Option<String>, Option<String>) {
    let l = locale.to_lowercase().replace('_', "-");
    let parts: Vec<&str> = l.split('-').collect();
    let alpha = |s: &str, min: usize, max: usize| s.len() >= min && s.len() <= max && s.bytes().all(|b| b.is_ascii_alphabetic());
    let mut i: usize;
    let language = if parts.first() == Some(&"i") && parts.len() > 1 && parts[1].len() >= 5 && alpha(parts[1], 5, usize::MAX) {
        i = 2;
        parts[1].to_owned()
    } else if parts.first().is_some_and(|p| alpha(p, 2, 3)) {
        i = 1;
        parts[0].to_owned()
    } else {
        return (l, None, None);
    };
    let mut script = None;
    if parts.get(i).is_some_and(|p| alpha(p, 4, 4)) {
        let p = parts[i];
        script = Some(format!("{}{}", p[..1].to_uppercase(), &p[1..]));
        i += 1;
    }
    let mut region = None;
    let digits = |p: &str| numeric_regions && p.len() == 3 && p.bytes().all(|b| b.is_ascii_digit());
    if parts.get(i).is_some_and(|p| alpha(p, 2, 2) || digits(p)) {
        region = Some(parts[i].to_uppercase());
        i += 1;
    }
    if i < parts.len() && parts[i..].join("-").is_empty() {
        return (l, None, None);
    }
    (language, script, region)
}

fn format_locale(locale: &str) -> String {
    let (l, s, r) = language_components(locale);
    [Some(l), s, r]
        .into_iter()
        .flatten()
        .filter(|x| !x.is_empty())
        .collect::<Vec<_>>()
        .join("_")
}

fn language_combinations(locale: &str) -> Vec<String> {
    let (l, s, r) = language_components(locale);
    let join = |parts: &[Option<&String>]| -> String {
        parts.iter().flatten().filter(|x| !x.is_empty()).map(|x| x.as_str()).collect::<Vec<_>>().join("_")
    };
    let mut out = Vec::new();
    for c in [
        join(&[Some(&l), s.as_ref(), r.as_ref()]),
        join(&[Some(&l), s.as_ref()]),
        join(&[Some(&l), r.as_ref()]),
        l.clone(),
    ] {
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// `$x === null` on an array value.
pub fn json_is_null(v: Value) -> bool {
    v.is_null()
}

/// `===` on array values.
pub fn identical_json(a: Value, b: Value) -> bool {
    identical(&a, &b)
}

/// A value PHP compares with an integer column, bound as PHP binds it.
#[derive(Clone, Debug, PartialEq)]
pub struct IntKey(laravel::db::Value<'static>);

impl From<IntKey> for laravel::db::Value<'static> {
    fn from(key: IntKey) -> Self {
        key.0
    }
}

impl laravel::model::ComparableTo<i64> for IntKey {}
impl laravel::model::ComparableTo<Option<i64>> for IntKey {}
impl laravel::model::ComparableTo<i32> for IntKey {}
impl laravel::model::ComparableTo<Option<i32>> for IntKey {}
impl laravel::model::ComparableTo<i16> for IntKey {}
impl laravel::model::ComparableTo<Option<i16>> for IntKey {}

/// Text or an array value that `where()`, `whereKey()`, `find()` or `whereIn()` compares with an
/// integer column of `bits` bits (`op`: the comparison). PHP binds text as it is and the database
/// reads it: SQLite by the column's affinity (`1.0` finds 1, `abc` finds no row), PostgreSQL as an
/// integer, or its error. `null` is `whereNull()`, or Laravel's error for another comparison
/// (`Query\Builder::invalidOperatorAndValue()`), a bool is 1 or 0. An array answers 501, and so does
/// text another database reads, or that only some versions of PostgreSQL read (`0x1f`, `1_000`).
pub fn int_key(v: impl Into<Value>, bits: i64, op: String) -> laravel::Result<IntKey> {
    int_key_on(laravel::db::default_connection()?.driver(), v.into(), bits, &op)
}

fn int_key_on(driver: laravel::db::Driver, v: Value, bits: i64, op: &str) -> laravel::Result<IntKey> {
    use laravel::db::{Driver, Value as Bound};
    let postgres = matches!(driver, Driver::Postgres);
    let int = |n: i64| -> laravel::Result<IntKey> {
        if postgres && bits == 32 {
            to_i32(n)?;
        }
        if postgres && bits == 16 {
            to_i16(n)?;
        }
        Ok(IntKey(Bound::BigInteger(Some(n))))
    };
    let text = match v {
        Value::Null if matches!(op, "eq" | "ne") => return Ok(IntKey(Bound::BigInteger(None))),
        Value::Null => {
            return Err(error(
                &["InvalidArgumentException", "LogicException", "Exception", "Throwable"],
                "Illegal operator and value combination.".to_owned(),
            ));
        }
        Value::Bool(b) => return int(i64::from(b)),
        Value::Number(n) => match n.as_i64() {
            Some(n) => return int(n),
            None => float_to_string(n.as_f64().unwrap_or(0.0)),
        },
        Value::String(s) => s,
        Value::Array(_) | Value::Object(_) => {
            return Err(not_translated("where() or find() of an array on an integer column isn't translated"));
        }
    };
    match driver {
        Driver::Sqlite => Ok(IntKey(Bound::Text(Some(text.into())))),
        Driver::Postgres => int(postgres_int(&text)?),
        _ => int(plain_int(&text)?),
    }
}

/// PostgreSQL's integer input: blanks around it, a sign, digits.
fn postgres_int(text: &str) -> laravel::Result<i64> {
    let blank = |c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c');
    let t = text.trim_matches(blank);
    let digits = t.strip_prefix(['+', '-']).unwrap_or(t);
    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
        return t.parse::<i64>().map_err(|_| {
            error(QUERY_EXCEPTION, format!("SQLSTATE[22003]: Numeric value out of range: 7 ERROR:  value \"{text}\" is out of range for type bigint"))
        });
    }
    let prefixed = digits.len() > 2 && matches!(&digits.as_bytes()[..2], [b'0', b'x' | b'X' | b'o' | b'O' | b'b' | b'B']);
    if prefixed || (digits.starts_with(|c: char| c.is_ascii_digit()) && digits.contains('_')) {
        return Err(not_translated("where() of text only some versions of PostgreSQL read as an integer isn't translated"));
    }
    Err(error(QUERY_EXCEPTION, format!("SQLSTATE[22P02]: Invalid text representation: 7 ERROR:  invalid input syntax for type bigint: \"{text}\"")))
}

/// The integer text spells the way PHP writes one, which every database reads as that integer.
fn plain_int(text: &str) -> laravel::Result<i64> {
    match text.parse::<i64>() {
        Ok(n) if !text.starts_with('+') => Ok(n),
        _ => Err(not_translated("where() of text that isn't an integer on an integer column isn't translated")),
    }
}

/// Text compared with SQLite's one-byte integer column: the integer it spells, or a 501.
pub fn text_int_key(v: String) -> laravel::Result<i64> {
    plain_int(&v)
}

/// An array value used as a text key: text as it is, an integer as its digits, null as none.
pub fn json_key_text(v: Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// The value of `where($col, $value)`, `whereKey()` or `find()` on a text column when it is an
/// array value (request input, a decoded array), bound as `Query\Builder::where()` binds it:
/// `null` is its `whereNull()` (`None`; Laravel 13.45 `Query/Builder.php:988-990`), any other
/// scalar as [`bind_opt_text`] binds it (`:1025-1027`). An array answers 501: `where()` binds its
/// first value after `Arr::flatten()` (`flattenValue()`, `:4824-4827`) and `find()` turns it into
/// `whereIn()`; neither is translated.
pub fn where_opt_text(v: Value) -> laravel::Result<Option<String>> {
    match v {
        Value::Array(_) | Value::Object(_) => Err(not_translated("where() or find() of an array on a text column isn't translated")),
        other => bind_opt_text(other),
    }
}

/// [`where_opt_text`] on an integer column: the value as [`bind_opt_int`] binds it.
pub fn where_opt_int(v: Value) -> laravel::Result<Option<i64>> {
    match v {
        Value::Array(_) | Value::Object(_) => Err(not_translated("where() or find() of an array on an integer column isn't translated")),
        Value::String(s) => plain_int(&s).map(Some),
        other => bind_opt_int(other),
    }
}

/// [`text_int_key`] of text that may be null.
pub fn where_opt_int_text(v: Option<String>) -> laravel::Result<Option<i64>> {
    v.map(text_int_key).transpose()
}

/// An optional value, or its type's empty value (`?? collect()` on a list of models).
pub fn unwrap_or_default<T: Default>(v: Option<T>) -> T {
    v.unwrap_or_default()
}

/// The `string` value of a model's `?string`-typed property where PHP reads it as a non-null
/// value (`(string) $x`): null is `""`.
pub fn opt_text_or_empty(v: Option<String>) -> String {
    v.unwrap_or_default()
}

/// An optional route parameter's `?int` value where `.` or an interpolation reads it: its
/// text, null `""`.
pub fn opt_int_text_or_empty(v: Option<i64>) -> String {
    v.map(|n| n.to_string()).unwrap_or_default()
}

/// Eloquent's `fromDateTime()` of text written to a date column (Laravel 13
/// `HasAttributes::fromDateTime` and `asDateTime`), as the point in time PHP stores. `Y-m-d` is
/// the start of that day. `Y-m-d H:i:s` and Carbon's ISO 8601 forms (`T` or a space between date
/// and time, minutes, optional seconds and fraction, an optional `Z` or offset) keep the text's
/// own wall time, which `format('Y-m-d H:i:s')` prints: the offset isn't applied and the fraction
/// is dropped. The column holds that wall time, which PHP reads back in the app's zone: the
/// point in time is that wall time in the app's zone ([`crate::clock::from_db_wall_in`]: a wall
/// time a DST gap skips moves forward, as the column then holds it). Text only `strtotime()`
/// reads (`tomorrow`, `+1 day`, an overflowing day, ...) answers 501: that path isn't
/// translated. `""` and `"0"`, which `empty()` hands to the database as they are, are the
/// database's error, as in PHP.
pub fn date_from_text(v: String) -> laravel::Result<laravel::time::Timestamp> {
    date_from_text_in(v, crate::clock::timezone())
}

/// [`date_from_text`] in an app whose zone is `tz`.
pub fn date_from_text_in(
    v: String,
    tz: &laravel::time::tz::TimeZone,
) -> laravel::Result<laravel::time::Timestamp> {
    if v.is_empty() || v == "0" {
        return Err(error(
            QUERY_EXCEPTION,
            format!("SQLSTATE[22007]: Invalid datetime format: 7 ERROR:  invalid input syntax for type timestamp: \"{v}\""),
        ));
    }
    let wall = date_wall(&v, tz).ok_or_else(|| not_translated(OTHER_DATE_TEXT))?;
    crate::clock::from_db_wall_in(wall, tz).map(crate::clock::DbTime::at)
}

/// Why [`date_from_text`] and [`date_cast_from_text`] stop.
const OTHER_DATE_TEXT: &str = "text only strtotime() reads, written to a date column, isn't translated";

pub fn opt_date_from_text(v: Option<String>) -> laravel::Result<Option<laravel::time::Timestamp>> {
    v.map(date_from_text).transpose()
}

/// The change check of a date attribute (`save()`, `update()`, `updateOrCreate()`): Eloquent's
/// `originalIsEquivalent` compares `fromDateTime()` of the value and of the original, their
/// `Y-m-d H:i:s` text (Laravel 13.45 `HasAttributes::originalIsEquivalent`): the wall clock of
/// the app's zone, to the second. Two points in time an autumn fold gives the same wall clock
/// are the same; a value is a time or a time column's value (`crate::clock::DbTime`).
pub fn time_changed(
    value: impl Into<laravel::time::Timestamp>,
    original: impl Into<laravel::time::Timestamp>,
) -> bool {
    time_changed_in(value.into(), original.into(), crate::clock::timezone())
}

/// [`time_changed`] in an app whose zone is `tz`.
pub fn time_changed_in(
    value: laravel::time::Timestamp,
    original: laravel::time::Timestamp,
    tz: &laravel::time::tz::TimeZone,
) -> bool {
    let wall = |t| crate::clock::db_text_in(crate::clock::db_time(t), tz);
    wall(value) != wall(original)
}

/// [`time_changed`] on a nullable column: null equals only null.
pub fn time_changed_opt<A, B>(value: Option<A>, original: Option<B>) -> bool
where
    A: Into<laravel::time::Timestamp>,
    B: Into<laravel::time::Timestamp>,
{
    time_changed_opt_in(
        value.map(Into::into),
        original.map(Into::into),
        crate::clock::timezone(),
    )
}

/// [`time_changed_opt`] in an app whose zone is `tz`.
pub fn time_changed_opt_in(
    value: Option<laravel::time::Timestamp>,
    original: Option<laravel::time::Timestamp>,
    tz: &laravel::time::tz::TimeZone,
) -> bool {
    match (value, original) {
        (Some(value), Some(original)) => time_changed_in(value, original, tz),
        (value, original) => value.is_some() != original.is_some(),
    }
}

/// Text written to a `date`-cast attribute (generators v0.12). Eloquent stores
/// `fromDateTime()`'s `Y-m-d H:i:s` text (Laravel 13.45 `HasAttributes::setAttribute`,
/// `fromDateTime`; empty text and `0` as they are). A PostgreSQL `date` column keeps that
/// text's day, the `Date` the generated model writes; another driver would keep text that
/// differs, so the write answers 501 there instead of diverging. So does text in another form
/// than [`date_from_text`] reads.
pub fn date_cast_from_text(v: String) -> laravel::Result<DateColumn> {
    let driver = laravel::db::default_connection()?.driver();
    if !matches!(driver, laravel::db::Driver::Postgres) {
        return Err(not_translated(
            "text written to a `date`-cast attribute is translated on PostgreSQL only: Eloquent stores `Y-m-d H:i:s` text, which another driver keeps as it is (see cognate/report.json)",
        ));
    }
    if v.is_empty() || v == "0" {
        return Err(error(
            QUERY_EXCEPTION,
            format!("SQLSTATE[22007]: Invalid datetime format: 7 ERROR:  invalid input syntax for type date: \"{v}\""),
        ));
    }
    date_wall(&v, crate::clock::timezone())
        .map(|wall| wall.date().into())
        .ok_or_else(|| not_translated(OTHER_DATE_TEXT))
}

pub fn opt_date_cast_from_text(v: Option<String>) -> laravel::Result<Option<DateColumn>> {
    v.map(date_cast_from_text).transpose()
}

/// Text written to a time column without a date cast. PHP binds the text as it is given: SQLite
/// keeps it, a PostgreSQL `timestamp(0) without time zone` column parses it
/// (php/tests/fixtures/time-writes.json, Laravel 12 and 13 on PHP 8.3 and 8.4). The generated
/// model holds a `DbTime`, which writes the `Y-m-d H:i:s` wall clock of the app's zone: the given
/// text byte for byte only when the text is exactly `Y-m-d H:i:s`, names a real second, and the
/// app's zone has that wall clock (a wall clock a fold repeats binds the same one back; one a DST
/// gap skips can't be held), on the driver whose column type the generator read (`sqlite`,
/// `pgsql`). Other text answers 501 ([`not_translated`]) instead of writing other bytes.
/// A query's text compared with such a column is bound the same way (PHP binds it as given).
pub fn uncast_time_text(v: String, driver: String) -> laravel::Result<laravel::time::Timestamp> {
    let here = laravel::db::default_connection()?.driver();
    let on = match driver.as_str() {
        "sqlite" => matches!(here, laravel::db::Driver::Sqlite),
        "pgsql" => matches!(here, laravel::db::Driver::Postgres),
        _ => false,
    };
    if !on {
        return Err(not_translated(format!(
            "text written to a time column without a date cast is translated on the driver whose column type the generator read ({driver}) only (see cognate/report.json)"
        )));
    }
    uncast_time_text_in(&v, crate::clock::timezone())
        .map_err(|why| not_translated(format!("text written to a time column without a date cast: {why}: PHP binds the text as given (see cognate/report.json)")))
}

pub fn opt_uncast_time_text(
    v: Option<String>,
    driver: String,
) -> laravel::Result<Option<laravel::time::Timestamp>> {
    v.map(|v| uncast_time_text(v, driver)).transpose()
}

/// [`uncast_time_text`]'s value in an app whose zone is `tz`, or why the text isn't written.
pub fn uncast_time_text_in(
    v: &str,
    tz: &laravel::time::tz::TimeZone,
) -> Result<laravel::time::Timestamp, &'static str> {
    let b = v.as_bytes();
    let shaped = b.len() == 19
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            10 => *c == b' ',
            13 | 16 => *c == b':',
            _ => c.is_ascii_digit(),
        });
    if !shaped {
        return Err("only `Y-m-d H:i:s` text is written as PHP writes it");
    }
    let n = |r: std::ops::Range<usize>| v[r].parse::<i16>().unwrap_or(0);
    let (y, mo, d, h, mi, s) = (n(0..4), n(5..7), n(8..10), n(11..13), n(14..16), n(17..19));
    let wall = if y >= 1 {
        laravel::time::civil::DateTime::new(y, mo as i8, d as i8, h as i8, mi as i8, s as i8, 0).ok()
    } else {
        None
    };
    let Some(wall) = wall else {
        return Err("text that names no real second (SQLite keeps it, PostgreSQL refuses it)");
    };
    if matches!(
        tz.to_ambiguous_timestamp(wall).offset(),
        laravel::time::tz::AmbiguousOffset::Gap { .. }
    ) {
        return Err("a wall time in the app zone's DST gap");
    }
    crate::clock::from_db_wall_in(wall, tz)
        .map(|v| v.at())
        .map_err(|_| "a wall time the app's zone can't hold")
}

/// Validation checks the calendar day. Eloquent stores the parsed wall
/// clock, while a date comparison uses the explicit offset to get Unix seconds.
pub(crate) struct Calendar {
    pub wall: Option<laravel::time::civil::DateTime>,
    offset: Option<i32>,
}

impl Calendar {
    pub fn instant(&self) -> Option<i64> {
        let wall = self.wall?;
        let instant = match self.offset {
            Some(offset) => laravel::time::tz::Offset::from_seconds(offset).ok()?.to_timestamp(wall).ok()?,
            None => crate::clock::from_db_wall_in(wall, crate::clock::timezone()).ok()?.at(),
        };
        Some(instant.as_second())
    }
}

pub(crate) fn calendar(text: &str) -> Option<Calendar> {
    use laravel::time::civil::Date;
    use laravel::validation::regex::Regex;
    static PATTERN: std::sync::LazyLock<Regex> =
        std::sync::LazyLock::new(|| Regex::new(r"COGNATE_CALENDAR_PATTERN").unwrap());
    if !text.is_ascii() {
        return None;
    }
    let captures = PATTERN.captures(text.trim())?;
    let field = |name: &str| captures.name(name).map_or("", |m| m.as_str());
    let number = |name: &str| field(name).parse::<i8>().unwrap_or(0);
    let (year, month, day): (i16, i8, i8) = if !field("ymd").is_empty() {
        let ymd = field("ymd");
        if ymd.bytes().all(|b| b.is_ascii_digit()) {
            (ymd[..4].parse().ok()?, ymd[4..6].parse().ok()?, ymd[6..].parse().ok()?)
        } else {
            let mut parts = ymd.split(['-', '/']);
            (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?)
        }
    } else if !field("mdy").is_empty() || !field("dmy").is_empty() {
        let us = !field("mdy").is_empty();
        let mut parts = field(if us { "mdy" } else { "dmy" }).split(['/', '-', '.']);
        let a = parts.next()?.parse().ok()?;
        let b = parts.next()?.parse().ok()?;
        let year = parts.next()?.parse().ok()?;
        if us { (year, a, b) } else { (year, b, a) }
    } else {
        let first = !field("first").is_empty();
        let name = field(if first { "first" } else { "month" });
        let months = ["January", "February", "March", "April", "May", "June",
            "July", "August", "September", "October", "November", "December"];
        let month = months.iter().position(|m| m.eq_ignore_ascii_case(name) || m[..3].eq_ignore_ascii_case(name))?;
        (field(if first { "yyyy" } else { "year" }).parse().ok()?,
            (month + 1) as i8, number(if first { "dom" } else { "day" }))
    };
    let (mut h, mi, sec) = (number("hour"), number("minute"), number("second"));
    if !field("ampm").is_empty() {
        if !(1..=12).contains(&h) {
            return None;
        }
        h = h % 12 + if field("ampm").eq_ignore_ascii_case("pm") { 12 } else { 0 };
    }
    let zone = field("zone");
    let offset = if zone.starts_with(['+', '-']) {
        let digits = zone[1..].replace(':', "");
        let hours = digits[..2].parse::<i32>().ok()?;
        let minutes = if digits.len() == 4 { digits[2..].parse::<i32>().ok()? } else { 0 };
        if hours > 14 || minutes > 59 {
            return None;
        }
        let sign = if zone.starts_with('-') { -1 } else { 1 };
        Some(sign * (hours * 3600 + minutes * 60))
    } else {
        (!zone.is_empty()).then_some(0)
    };
    let mut day = Date::new(year, month, day).ok().filter(|_| year > 0);
    if let Some(d) = day {
        let weekday = field("weekday");
        if !weekday.is_empty() {
            let names = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
            if !names[d.weekday().to_monday_zero_offset() as usize].eq_ignore_ascii_case(&weekday[..3]) {
                return None;
            }
        }
        if h == 24 && mi == 0 && sec == 0 && field("fraction").is_empty() {
            day = Some(d.tomorrow().ok()?);
            h = 0;
        }
    }
    if h > 23 || mi > 59 || sec > 59 {
        return None;
    }
    Some(Calendar {
        wall: day.map(|d| d.at(h, mi, sec, 0)),
        offset,
    })
}

/// An eight-digit numeric string passes through is_numeric() before
/// isStandardDateFormat(): Eloquent treats it as Unix seconds.
fn date_wall(text: &str, tz: &laravel::time::tz::TimeZone) -> Option<laravel::time::civil::DateTime> {
    let text = text.trim();
    if text.len() == 8 && text.bytes().all(|b| b.is_ascii_digit()) {
        let stamp = laravel::time::Timestamp::from_second(text.parse().ok()?).ok()?;
        return Some(tz.to_datetime(stamp));
    }
    let parsed = calendar(text)?;
    let wall = parsed.wall?;
    // An explicit zone preserves the wall clock even inside a local DST gap.
    // Refuse when this column's representation would silently move it.
    if parsed.offset.is_some()
        && matches!(tz.to_ambiguous_timestamp(wall).offset(), laravel::time::tz::AmbiguousOffset::Gap { .. })
    {
        return None;
    }
    Some(wall)
}

/// A date column's value written from text, as the raw attribute PHP keeps (`fromDateTime()`'s
/// `Y-m-d H:i:s` of the text's own wall time, which the column holds): the app zone's wall clock
/// of the point in time, to the second.
pub fn wall_text(at: impl Into<laravel::time::Timestamp>) -> String {
    crate::clock::db_text_in(crate::clock::db_time(at.into()), crate::clock::timezone())
}

/// `collect()` or `[]` where the other branch is a list of models: an empty list of them.
pub fn empty_vec<T>() -> Vec<T> {
    Vec::new()
}

/// PHP's array key of a value: an integer-like string (`"7"`, `"-3"`, not `"07"`) is an integer,
/// a boolean is 0 or 1, `null` is `""`, a float is truncated; an array is PHP's `TypeError`.
fn php_key(k: &Value) -> laravel::Result<Result<i64, String>> {
    Ok(match k {
        Value::String(s) => match s.parse::<i64>() {
            Ok(n) if n.to_string() == *s => Ok(n),
            _ => Err(s.clone()),
        },
        Value::Number(n) => match n.as_i64() {
            Some(i) => Ok(i),
            None => Ok(versioned(crate::php_version::float_to_int(n.as_f64().unwrap_or(0.0), float_export))?),
        },
        Value::Bool(b) => Ok(i64::from(*b)),
        Value::Null => Err(String::new()),
        _ => return Err(type_error("Cannot access offset of type array on array".to_owned())),
    })
}

/// `$a[k1][k2] = $v` / `$a[] = $v` (a `None` key) on an array value, as PHP writes it: a missing
/// level (or `null`, or `false`) becomes an array, a list stays a list while its keys stay
/// `0..n`, and becomes a map (in insertion order) otherwise; `[]` takes the next integer key
/// (one past the largest, at least 0). Writing into text, a number or `true` is PHP's `Error`
/// ("Cannot use a scalar value as an array").
pub fn json_set(target: &mut Value, keys: Vec<Option<Value>>, value: Value) -> laravel::Result<()> {
    fn set_in(node: &mut Value, keys: &[Option<Value>], value: Value) -> laravel::Result<()> {
        let Some((first, rest)) = keys.split_first() else {
            *node = value;
            return Ok(());
        };
        if matches!(node, Value::Null | Value::Bool(false)) {
            *node = Value::Array(Vec::new());
        }
        let key = match first {
            Some(k) => Some(php_key(k)?),
            None => None,
        };
        if let Value::Array(items) = node {
            match &key {
                None => {
                    items.push(Value::Null);
                    let last = items.len() - 1;
                    return set_in(&mut items[last], rest, value);
                }
                Some(Ok(i)) if *i >= 0 && (*i as usize) < items.len() => {
                    return set_in(&mut items[*i as usize], rest, value);
                }
                Some(Ok(i)) if *i >= 0 && *i as usize == items.len() => {
                    items.push(Value::Null);
                    let last = items.len() - 1;
                    return set_in(&mut items[last], rest, value);
                }
                _ => {
                    let map: serde_json::Map<String, Value> = std::mem::take(items)
                        .into_iter()
                        .enumerate()
                        .map(|(i, v)| (i.to_string(), v))
                        .collect();
                    *node = Value::Object(map);
                }
            }
        }
        match node {
            Value::Object(map) => {
                let name = match key {
                    Some(Ok(i)) => i.to_string(),
                    Some(Err(s)) => s,
                    None => {
                        let next = map
                            .keys()
                            .filter_map(|k| k.parse::<i64>().ok().filter(|n| n.to_string() == *k))
                            .max()
                            .map_or(0, |m| m + 1)
                            .max(0);
                        next.to_string()
                    }
                };
                let entry = map.entry(name).or_insert(Value::Null);
                set_in(entry, rest, value)
            }
            _ => Err(error(&["Error", "Throwable"], "Cannot use a scalar value as an array".to_owned())),
        }
    }
    set_in(target, &keys, value)
}

/// PHP's truthiness of an array value: `null`, `false`, `0`, `0.0`, `""`, `"0"` and `[]` are
/// false.
pub fn json_truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !(s.is_empty() || s == "0"),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// The statements of a callback that gives a value (a collection's `map()` callback): its
/// `return Ok(..)` ends the block, not the function around it. Only pins the block's output
/// type, so `?` inside it converts to `laravel::Error`.
#[allow(dead_code)]
pub async fn block<T, F>(f: F) -> laravel::Result<T>
where
    F: std::future::Future<Output = laravel::Result<T>>,
{
    f.await
}

/// How many rows a mass `update()` or `delete()` wrote. laravel-rust's number on SQLite also has the
/// rows that triggers and the actions of foreign keys (`ON DELETE CASCADE`) wrote; PHP's is SQLite's
/// `changes()`, which hasn't. It is the connection's own, so the transaction keeps the connection
/// between the write and the question.
#[allow(dead_code)]
pub async fn affected<F>(write: F) -> laravel::Result<i64>
where
    F: std::future::Future<Output = laravel::Result<u64>>,
{
    let connection = laravel::db::default_connection()?;
    let rows = if connection.driver() == laravel::db::Driver::Sqlite {
        let counted = connection.transaction(async |tx| -> laravel::Result<u64> {
            // No row, or no statement at all: `changes()` would be the last write's.
            if write.await? == 0 {
                return Ok(0);
            }
            let rows: Option<i64> = tx.query("select changes()").scalar().await?;
            Ok(rows.and_then(|n| u64::try_from(n).ok()).unwrap_or(0))
        });
        counted.await?
    } else {
        write.await?
    };
    Ok(i64::try_from(rows).unwrap_or(i64::MAX))
}

/// Eloquent's `createOrFirst()` after its first look (Laravel 13.45 `Eloquent\Builder`): `create`
/// inserts the row and runs the model's events, in a savepoint when a transaction is open
/// (`withSavepointIfNeeded`), and a unique violation from any of it reads the row with `first`,
/// or is the error when there is none. The model, and whether this call created it.
#[allow(dead_code)]
pub async fn create_or_first<T, C, F>(create: C, first: F) -> laravel::Result<(T, bool)>
where
    C: AsyncFnOnce() -> laravel::Result<T>,
    F: std::future::Future<Output = laravel::Result<Option<T>>>,
{
    let created = if laravel::db::in_transaction()? {
        laravel::db::transaction(async |_tx| -> laravel::Result<T> { create().await }).await
    } else {
        create().await
    };
    match created {
        Ok(row) => Ok((row, true)),
        Err(error) if laravel::db::is_unique_violation(&error) => match first.await? {
            Some(row) => Ok((row, false)),
            None => Err(error),
        },
        Err(error) => Err(error),
    }
}

/// An array from `(key, value)` pairs in order, as PHP holds it: a list when the keys are
/// `0..n` in order, a map (in insertion order) otherwise.
pub fn keyed_array(pairs: Vec<(Value, Value)>) -> Value {
    let list = pairs
        .iter()
        .enumerate()
        .all(|(i, (k, _))| k.as_i64() == Some(i as i64));
    if list {
        return Value::Array(pairs.into_iter().map(|(_, v)| v).collect());
    }
    let mut map = serde_json::Map::new();
    for (k, v) in pairs {
        let name = match k {
            Value::String(s) => s,
            other => other.to_string(),
        };
        map.insert(name, v);
    }
    Value::Object(map)
}

/// `(key, item)` pairs with each key as PHP's array key (`php_key`); a later item with the same
/// key replaces the earlier one in its place, as `$a[$key] = $item` does (`keyBy()`).
pub fn php_keyed<T>(pairs: Vec<(Value, T)>) -> laravel::Result<Vec<(Value, T)>> {
    let mut out: Vec<(Value, T)> = Vec::new();
    for (k, item) in pairs {
        let key = match php_key(&k)? {
            Ok(i) => Value::from(i),
            Err(s) => Value::String(s),
        };
        match out.iter_mut().find(|(o, _)| *o == key) {
            Some(found) => found.1 = item,
            None => out.push((key, item)),
        }
    }
    Ok(out)
}

/// `get($key)` on keyed items: the item under that PHP key.
pub fn keyed_get<T: Clone>(pairs: &[(Value, T)], key: Value) -> laravel::Result<Option<T>> {
    let key = match php_key(&key)? {
        Ok(i) => Value::from(i),
        Err(s) => Value::String(s),
    };
    Ok(pairs.iter().find(|(k, _)| *k == key).map(|(_, v)| v.clone()))
}

/// A collection's `filter()` without a callback: PHP's `array_filter`, the truthy values with
/// their keys.
pub fn coll_filter(v: &Value) -> laravel::Result<Value> {
    let kept = foreach_entries(v)?
        .into_iter()
        .filter(|(_, x)| json_truthy(x))
        .collect();
    Ok(keyed_array(kept))
}

/// A collection's `take($n)`: `array_slice($a, 0, $n, true)`, or the last `-$n` entries.
pub fn coll_take(v: &Value, n: i64) -> laravel::Result<Value> {
    let entries = foreach_entries(v)?;
    let kept = if n >= 0 {
        entries.into_iter().take(n as usize).collect()
    } else {
        let skip = entries.len().saturating_sub(n.unsigned_abs() as usize);
        entries.into_iter().skip(skip).collect()
    };
    Ok(keyed_array(kept))
}

/// A collection's `values()`: `array_values`.
pub fn coll_values(v: &Value) -> laravel::Result<Value> {
    Ok(Value::Array(foreach_entries(v)?.into_iter().map(|(_, x)| x).collect()))
}

/// Why a JSON answer with a NAN or an INF in it answers 501 ([`json_finite`]).
pub const FLOAT_JSON_GAP: &str = "PHP's json_encode throws on NAN/INF: the PHP answer is a 500";

tokio::task_local! {
    // A worker may poll many requests, and a request may move to another worker.
    static JSON_GAP: std::cell::Cell<Option<&'static str>>;
}

/// Stop from a function that returns no error: the request answers the 501 with `why`, as after a
/// lost float ([`json_request`]). Outside an HTTP request there is nothing to mark, so the job or
/// command fails here, naming `why`.
pub fn stop_request(why: &'static str) {
    if JSON_GAP.try_with(|gap| gap.set(Some(why))).is_err() {
        panic!("{why}");
    }
}

tokio::task_local! {
    // What the first `auth()->user()` of the request does (src/php_session.rs).
    static USER_ASKED: std::sync::Arc<dyn Fn() + Send + Sync>;
}

/// The request asks who is logged in. In PHP the first time logs a remembered visitor in.
pub fn user_asked() {
    let _ = USER_ASKED.try_with(|asked| asked());
}

/// `auth()->user()`: the read, after [`user_asked`].
pub async fn asks<F: std::future::Future>(user: F) -> F::Output {
    user_asked();
    user.await
}

/// Runs the rest of the request with what [`user_asked`] does.
pub async fn on_user_asked<F: std::future::Future>(
    asked: std::sync::Arc<dyn Fn() + Send + Sync>,
    request: F,
) -> F::Output {
    USER_ASKED.scope(asked, request).await
}

/// Run one HTTP request, including error rendering. Once serde_json has replaced a non-finite
/// float with null, even an unrelated response can depend on that loss. Check the result of
/// the whole pipeline, including responses that do not use `Json`.
pub async fn json_request<F: std::future::Future>(future: F) -> laravel::Result<F::Output> {
    JSON_GAP
        .scope(std::cell::Cell::new(None), async move {
            let output = future.await;
            check_json_gap()?;
            Ok(output)
        })
        .await
}

/// Inspect model casts before serde_json::json! can unwrap a serialization error.
fn checked_finite<T: ?Sized + serde::Serialize>(value: &T) -> laravel::Result<bool> {
    match value.serialize(FiniteProbe) {
        Err(ProbeError::SqliteDate) => Err(not_translated(SQLITE_DATE_GAP)),
        Err(ProbeError::SqliteTiny) => Err(not_translated(SQLITE_TINY_GAP)),
        Err(ProbeError::DateRange) => Err(not_translated(DATE_RANGE_GAP)),
        // A later field may have unsupported storage. Never hand a value that
        // fails serialization to json!, even after marking a non-finite float.
        Err(ProbeError::NotFinite) if serde_json::to_value(value).is_err() => {
            Err(not_translated(FLOAT_JSON_GAP))
        }
        Err(ProbeError::NotFinite) => Ok(false),
        Err(ProbeError::Other) => Err(laravel::Error::new(
            laravel::http::StatusCode::INTERNAL_SERVER_ERROR,
            ProbeError::Other,
        )),
        Ok(()) => Ok(true),
    }
}

/// Inspect a leaf before building a JSON value. Keep the original type and ownership.
/// Commands, jobs and spawned tasks without an HTTP scope must stop at the conversion.
pub fn json_leaf<T: serde::Serialize>(value: T) -> laravel::Result<T> {
    if !checked_finite(&value)? {
        JSON_GAP
            .try_with(|gap| gap.set(Some(FLOAT_JSON_GAP)))
            .map_err(|_| not_translated(FLOAT_JSON_GAP))?;
    }
    Ok(value)
}

/// Blade can print a non-finite float as text or pass it to `@json`. Once the
/// view data is built, serde would have discarded that distinction.
pub const FLOAT_VIEW_GAP: &str = "a view renders NAN/INF: PHP prints NAN/INF, and its @json throws";

pub fn view_float<T: serde::Serialize>(value: T) -> laravel::Result<T> {
    check_json_gap()?;
    if !checked_finite(&value)? {
        return Err(not_translated(FLOAT_VIEW_GAP));
    }
    Ok(value)
}

/// Stop before a write or an RPC. Checking the flag never clears it.
pub fn check_json_gap() -> laravel::Result<()> {
    if let Some(why) = JSON_GAP.try_with(std::cell::Cell::get).unwrap_or(None) {
        return Err(not_translated(why));
    }
    Ok(())
}

/// A JSON answer (`response()->json()`, an array or a model a route returns): laravel-rust's
/// `Json` with the text Laravel's `JsonResponse` writes (`json_encode` with no flags): its
/// floats, `/` and characters outside ASCII ([`PhpJsonText`]). A null is `{}`, as Symfony's
/// constructor puts an empty `ArrayObject` in its place (`JsonResponse::__construct`).
pub struct Json<T>(pub T);

impl Json<Value> {
    /// Check the assembled response before setting its HTTP status. An outer
    /// object or array adds one level to each value returned by a service.
    pub fn checked(self) -> laravel::Result<Self> {
        check_json_depth(&self.0)?;
        Ok(self)
    }
}

/// Laravel's JsonResponse accepts 512 nested arrays or objects, including empty ones.
pub fn check_json_depth(value: &Value) -> laravel::Result<()> {
    check_json_gap()?;
    fn fits(value: &Value, remaining: usize) -> bool {
        match value {
            Value::Array(items) => {
                remaining > 0 && items.iter().all(|item| fits(item, remaining - 1))
            }
            Value::Object(fields) => {
                remaining > 0 && fields.values().all(|item| fits(item, remaining - 1))
            }
            _ => true,
        }
    }

    if !fits(value, 512) {
        return Err(not_translated("PHP's json_encode refuses a response nested deeper than 512 levels"));
    }
    Ok(())
}

impl<T: serde::Serialize> laravel::http::IntoResponse for Json<T> {
    fn into_response(self) -> laravel::http::Response {
        let mut body = Vec::new();
        let mut writer = serde_json::Serializer::with_formatter(&mut body, PhpJsonText);
        match serde::Serialize::serialize(&self.0, &mut writer) {
            Ok(()) => laravel::http::IntoResponse::into_response((
                [(
                    laravel::http::header::CONTENT_TYPE,
                    laravel::http::HeaderValue::from_static("application/json"),
                )],
                if body == b"null" { b"{}".to_vec() } else { body },
            )),
            Err(e) => laravel::http::IntoResponse::into_response(laravel::Error::new(
                laravel::http::StatusCode::INTERNAL_SERVER_ERROR,
                e,
            )),
        }
    }
}

/// A value of a JSON answer, as `serde_json::json!` holds it. A NAN or an INF anywhere in it
/// answers 501 ([`FLOAT_JSON_GAP`]): PHP's `json_encode` refuses it and Laravel's `JsonResponse`
/// throws, where serde_json would write `null`.
pub fn json_finite<T: ?Sized + serde::Serialize>(v: &T) -> laravel::Result<Value> {
    let v = json_leaf(v)?;
    check_json_gap()?;
    serde_json::to_value(v)
        .map_err(|e| laravel::Error::new(laravel::http::StatusCode::INTERNAL_SERVER_ERROR, e))
}

/// A model's JSON, or a list's, with the relations after everything else in the order PHP loaded
/// them (`Model::relationsToArray()`): `paths` are `with()`'s and `load()`'s, in that order.
pub fn load_order(value: Value, paths: &[&str]) -> Value {
    match value {
        Value::Array(rows) => rows.into_iter().map(|row| load_order(row, paths)).collect(),
        Value::Object(row) => {
            let mut firsts: Vec<&str> = Vec::new();
            for path in paths {
                let first = path.split('.').next().unwrap_or_default();
                if !firsts.contains(&first) {
                    firsts.push(first);
                }
            }
            let mut loaded: Vec<Option<(String, Value)>> = vec![None; firsts.len()];
            let mut out = serde_json::Map::new();
            for (key, value) in row {
                let Some(at) = firsts.iter().position(|first| *first == key) else {
                    out.insert(key, value);
                    continue;
                };
                let under: Vec<&str> = paths
                    .iter()
                    .filter_map(|path| path.strip_prefix(firsts[at])?.strip_prefix('.'))
                    .collect();
                let value = if under.is_empty() { value } else { load_order(value, &under) };
                loaded[at] = Some((key, value));
            }
            out.extend(loaded.into_iter().flatten());
            Value::Object(out)
        }
        other => other,
    }
}

/// A created model's JSON: the attributes PHP's model holds, `columns` in their order, without
/// the row's other columns (`left`), then the relations loaded on it.
pub fn json_held<T: ?Sized + serde::Serialize>(
    model: &T,
    columns: &[&str],
    left: &[&str],
) -> laravel::Result<Value> {
    let Value::Object(mut row) = json_finite(model)? else {
        return Err(not_translated("a model whose JSON isn't an object"));
    };
    let mut out = serde_json::Map::new();
    for c in columns {
        if let Some(v) = row.get_mut(*c) {
            out.insert((*c).to_owned(), v.take());
        }
    }
    for (k, v) in row {
        if !columns.contains(&k.as_str()) && !left.contains(&k.as_str()) {
            out.insert(k, v);
        }
    }
    Ok(Value::Object(out))
}

/// PHP's `json_encode($value)` with no flags (v0.11): `/` escaped as `\\/`, every non-ASCII
/// character as `\\uXXXX` (UTF-16), integers as written, floats with `serialize_precision=-1`
/// (the shortest text that reads back the same, no `.0` for a whole number). What Eloquent
/// stores for an `array` cast (`castAttributeAsJson`).
pub fn php_json_encode(v: &Value) -> String {
    php_json_encode_flags(v, 0)
}

/// A JSON column's value under Eloquent's `array` or `json` cast. The column holds
/// [`php_json_encode`]'s text (`castAttributeAsJson`) and the attribute is what
/// `json_decode($text, true)` gives of it (`fromJson`), so a value written reads back as PHP
/// reads it: `{}` is `[]`, keys `0..n` in order are a list, `1.0` is the integer 1. Text
/// `json_decode` refuses is null.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PhpJson {
    value: Value,
    /// The column's own text, where the value doesn't give it back.
    text: Option<String>,
    /// PHP reads INF somewhere in it, which `Value` can't hold: only a use of the value stops.
    infinite: bool,
}

impl PhpJson {
    /// The text PHP writes for it.
    pub fn text(&self) -> String {
        self.text.clone().unwrap_or_else(|| php_json_encode(&self.value))
    }

    /// `json_decode($text, true)`.
    fn read(text: &str) -> Self {
        let (value, infinite) = json_decoded(text).unwrap_or_default();
        let own = infinite || value.is_null();
        Self {
            value,
            text: own.then(|| text.to_owned()),
            infinite,
        }
    }

    fn used(self) -> laravel::Result<Value> {
        if self.infinite {
            return Err(not_translated(JSON_NUMBER_GAP));
        }
        Ok(self.value)
    }
}

/// `json_decode($text, true)`, and whether PHP reads INF for a number of it (0 here). `None` for
/// text it refuses: arrays 512 deep are.
fn json_decoded(text: &str) -> Option<(Value, bool)> {
    let text = json_zeros(text.as_bytes());
    if json_depth(&text) > 511 {
        return None;
    }
    let read = |text: &[u8]| {
        let mut parser = serde_json::Deserializer::from_slice(text);
        parser.disable_recursion_limit();
        let value = <Value as serde::Deserialize>::deserialize(&mut parser)?;
        parser.end()?;
        Ok::<_, serde_json::Error>(php_array(value))
    };
    match read(&text) {
        Ok(value) => Some((value, false)),
        Err(e) if e.to_string().starts_with("number out of range") => {
            read(&json_in_range(&text)).ok().map(|value| (value, true))
        }
        Err(_) => None,
    }
}

/// How deep the arrays and objects of a JSON text are nested.
fn json_depth(text: &[u8]) -> usize {
    let (mut depth, mut most, mut quoted, mut i) = (0_usize, 0, false, 0);
    while let Some(b) = text.get(i) {
        match b {
            b'\\' if quoted => i += 1,
            b'"' => quoted = !quoted,
            b'[' | b'{' if !quoted => {
                depth += 1;
                most = most.max(depth);
            }
            b']' | b'}' if !quoted => depth = depth.saturating_sub(1),
            _ => {}
        }
        i += 1;
    }
    most
}

/// Whether it is a number as JSON writes one: Rust reads `1.`, `.5` and `01` too.
fn is_json_number(text: &[u8]) -> bool {
    let text = text.strip_prefix(b"-").unwrap_or(text);
    let digits = |t: &[u8]| t.iter().take_while(|b| b.is_ascii_digit()).count();
    let whole = digits(text);
    if whole == 0 || (whole > 1 && text[0] == b'0') {
        return false;
    }
    let mut rest = &text[whole..];
    if let Some(after) = rest.strip_prefix(b".") {
        let n = digits(after);
        if n == 0 {
            return false;
        }
        rest = &after[n..];
    }
    if let Some((b'e' | b'E', after)) = rest.split_first() {
        let after = after.strip_prefix(b"+").or_else(|| after.strip_prefix(b"-")).unwrap_or(after);
        let n = digits(after);
        return n > 0 && n == after.len();
    }
    rest.is_empty()
}

/// JSON text with 0 for each number no float holds.
fn json_in_range(text: &[u8]) -> Vec<u8> {
    let mut out = text.to_vec();
    let (mut quoted, mut i) = (false, 0);
    while let Some(b) = text.get(i) {
        match b {
            b'\\' if quoted => i += 1,
            b'"' => quoted = !quoted,
            b'-' | b'0'..=b'9' if !quoted => {
                let number = |b: &u8| matches!(b, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9');
                let end = i + text[i..].iter().take_while(|b| number(b)).count();
                let infinite = std::str::from_utf8(&text[i..end])
                    .is_ok_and(|n| n.parse::<f64>().is_ok_and(f64::is_infinite));
                if infinite && is_json_number(&text[i..end]) {
                    out[i..end].fill(b' ');
                    out[i] = b'0';
                }
                i = end;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// JSON text with each `-0` as ` 0`: `json_decode()` reads it as the integer 0, serde_json as the
/// float `-0.0`, which PHP reads from `-0.0` and `-0e1` alone.
pub fn json_zeros(text: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    let mut out = std::borrow::Cow::Borrowed(text);
    let (mut quoted, mut i) = (false, 0);
    while let Some(b) = text.get(i) {
        match b {
            b'\\' if quoted => i += 1,
            b'"' => quoted = !quoted,
            b'-' if !quoted
                && text.get(i + 1) == Some(&b'0')
                && !matches!(text.get(i + 2), Some(b'.' | b'e' | b'E' | b'0'..=b'9'))
                // `1e-0` is one number, and `1-0` none.
                && !matches!(i.checked_sub(1).map(|p| text[p]), Some(b'e' | b'E' | b'-' | b'0'..=b'9')) =>
            {
                out.to_mut()[i] = b' ';
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// A decoded JSON value as PHP's arrays hold it.
fn php_array(v: Value) -> Value {
    match v {
        Value::Number(n) if n.is_u64() && n.as_i64().is_none() => {
            Value::from(n.as_f64().unwrap_or_default())
        }
        Value::Array(items) => Value::Array(items.into_iter().map(php_array).collect()),
        Value::Object(map) => {
            if map.keys().enumerate().all(|(i, k)| *k == i.to_string()) {
                Value::Array(map.into_iter().map(|(_, x)| php_array(x)).collect())
            } else {
                Value::Object(map.into_iter().map(|(k, x)| (k, php_array(x))).collect())
            }
        }
        other => other,
    }
}

impl From<Value> for PhpJson {
    fn from(v: Value) -> Self {
        let v = php_array(v);
        // As the attribute reads back: null for arrays 512 deep, which the column holds.
        if v.is_null() {
            return Self::default();
        }
        Self::read(&php_json_encode(&v))
    }
}

/// A value given to a nullable column of an `array` cast, which leaves null as it is.
pub fn opt_php_json(v: Value) -> Option<PhpJson> {
    (!v.is_null()).then(|| PhpJson::from(v))
}

/// A model's JSON attribute as translated code holds it: the value, or an optional one.
pub trait JsonOf {
    type Out;
    fn json_of(self) -> laravel::Result<Self::Out>;
}

impl JsonOf for PhpJson {
    type Out = Value;
    fn json_of(self) -> laravel::Result<Value> {
        self.used()
    }
}

impl JsonOf for Option<PhpJson> {
    type Out = Option<Value>;
    fn json_of(self) -> laravel::Result<Option<Value>> {
        self.map(PhpJson::used).transpose()
    }
}

/// [`JsonOf`] as a function.
pub fn json_of<T: JsonOf>(v: T) -> laravel::Result<T::Out> {
    v.json_of()
}

impl laravel::db::Nullable for PhpJson {
    fn null() -> laravel::db::Value<'static> {
        <String as laravel::db::Nullable>::null()
    }
}

impl From<PhpJson> for laravel::db::Value<'_> {
    fn from(v: PhpJson) -> Self {
        (&v).into()
    }
}

impl From<&PhpJson> for laravel::db::Value<'_> {
    fn from(v: &PhpJson) -> Self {
        if v.value.is_null() && v.text.is_none() {
            <String as laravel::db::Nullable>::null()
        } else {
            v.text().into()
        }
    }
}

impl From<&&PhpJson> for laravel::db::Value<'_> {
    fn from(v: &&PhpJson) -> Self {
        (*v).into()
    }
}

impl laravel::db::Decode for PhpJson {
    fn decode(row: &laravel::db::Row, index: usize) -> laravel::Result<Self> {
        // SQLite may hold the text as a blob.
        let text = String::decode(row, index).or_else(|e| {
            Vec::<u8>::decode(row, index)
                .ok()
                .and_then(|b| String::from_utf8(b).ok())
                .ok_or(e)
        })?;
        Ok(Self::read(&text))
    }
}

impl serde::Serialize for PhpJson {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if self.infinite {
            return Err(serde::ser::Error::custom(JSON_NUMBER_GAP));
        }
        self.value.serialize(s)
    }
}

impl<'de> serde::Deserialize<'de> for PhpJson {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Value::deserialize(d).map(Self::from)
    }
}

/// `json_encode`'s flags this encoder follows, with PHP's values (ext/json `php_json.h`).
pub const JSON_HEX_TAG: i64 = 1;
pub const JSON_HEX_AMP: i64 = 2;
pub const JSON_HEX_APOS: i64 = 4;
pub const JSON_HEX_QUOT: i64 = 8;
pub const JSON_FORCE_OBJECT: i64 = 16;
pub const JSON_UNESCAPED_SLASHES: i64 = 64;
pub const JSON_PRETTY_PRINT: i64 = 128;
pub const JSON_UNESCAPED_UNICODE: i64 = 256;
pub const JSON_PRESERVE_ZERO_FRACTION: i64 = 1024;
pub const JSON_UNESCAPED_LINE_TERMINATORS: i64 = 2048;
/// Blade's `@json($x)`: `json_encode($x, 15, 512)` (Laravel 13 `CompilesJson::$encodingOptions`).
pub const JSON_BLADE: i64 = JSON_HEX_TAG | JSON_HEX_APOS | JSON_HEX_AMP | JSON_HEX_QUOT;
/// `Js::from()`'s `REQUIRED_FLAGS` (Laravel 13 `Illuminate/Support/Js.php:26-32`) without
/// `JSON_THROW_ON_ERROR`, which changes nothing for a value that encodes.
pub const JSON_JS: i64 = JSON_BLADE | JSON_UNESCAPED_UNICODE;

/// PHP's `json_encode($value, $flags)` for the flags above (ext/json `json_encoder.c`,
/// `php_json_escape_string` and `php_json_encode_double`): a string's `"` `\` `/` and control
/// characters escaped (lower-case hex), `<` `>` `&` `'` `"` as `\u003C` `\u003E` `\u0026` `\u0027`
/// `\u0022` under the `JSON_HEX_*` flags, characters past ASCII as `\uXXXX` (UTF-16) unless
/// `JSON_UNESCAPED_UNICODE` (U+2028 and U+2029 stay escaped without
/// `JSON_UNESCAPED_LINE_TERMINATORS`); floats as [`float_repr`] writes them, `.0` added to one
/// without a `.` under `JSON_PRESERVE_ZERO_FRACTION`. A Rust string is valid UTF-8, so
/// `JSON_INVALID_UTF8_*` change nothing. `JSON_PRETTY_PRINT` puts each element of a non-empty
/// array or object on its own line, indented four spaces a level, with a space after a key's `:`
/// (`php_json_pretty_print_char` and `php_json_pretty_print_indent`); an empty one stays `[]` or
/// `{}`. `JSON_FORCE_OBJECT` writes a list as an object of its indexes. Other flags
/// (`JSON_NUMERIC_CHECK`) aren't followed: the generator never passes them.
pub fn php_json_encode_flags(v: &Value, flags: i64) -> String {
    let mut out = String::new();
    json_encode_value(v, flags, 0, &mut out);
    out
}

/// Under `JSON_PRETTY_PRINT`, a new line and the indent of `depth` levels.
fn json_pretty_line(flags: i64, depth: usize, out: &mut String) {
    if flags & JSON_PRETTY_PRINT != 0 {
        out.push('\n');
        for _ in 0..depth {
            out.push_str("    ");
        }
    }
}

fn json_encode_value(v: &Value, flags: i64, depth: usize, out: &mut String) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => match (n.as_i64(), n.as_u64()) {
            (Some(i), _) => out.push_str(&i.to_string()),
            (None, Some(u)) => out.push_str(&u.to_string()),
            _ => {
                let text = float_repr(n.as_f64().unwrap_or(0.0));
                let whole = !text.contains('.');
                out.push_str(&text);
                if whole && flags & JSON_PRESERVE_ZERO_FRACTION != 0 {
                    out.push_str(".0");
                }
            }
        },
        Value::String(s) => json_encode_text(s, flags, out),
        Value::Array(items) => {
            let object = flags & JSON_FORCE_OBJECT != 0;
            out.push(if object { '{' } else { '[' });
            for (i, x) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                json_pretty_line(flags, depth + 1, out);
                if object {
                    json_encode_text(&i.to_string(), flags, out);
                    out.push_str(if flags & JSON_PRETTY_PRINT != 0 { ": " } else { ":" });
                }
                json_encode_value(x, flags, depth + 1, out);
            }
            if !items.is_empty() {
                json_pretty_line(flags, depth, out);
            }
            out.push(if object { '}' } else { ']' });
        }
        Value::Object(map) => {
            out.push('{');
            for (i, (k, x)) in map.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                json_pretty_line(flags, depth + 1, out);
                json_encode_text(k, flags, out);
                out.push(':');
                if flags & JSON_PRETTY_PRINT != 0 {
                    out.push(' ');
                }
                json_encode_value(x, flags, depth + 1, out);
            }
            if !map.is_empty() {
                json_pretty_line(flags, depth, out);
            }
            out.push('}');
        }
    }
}

fn json_encode_text(s: &str, flags: i64, out: &mut String) {
    let on = |flag: i64| flags & flag != 0;
    let unicode = on(JSON_UNESCAPED_UNICODE);
    let terminators = unicode && on(JSON_UNESCAPED_LINE_TERMINATORS);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' if on(JSON_HEX_QUOT) => out.push_str("\\u0022"),
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '/' if on(JSON_UNESCAPED_SLASHES) => out.push('/'),
            '/' => out.push_str("\\/"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '<' if on(JSON_HEX_TAG) => out.push_str("\\u003C"),
            '>' if on(JSON_HEX_TAG) => out.push_str("\\u003E"),
            '&' if on(JSON_HEX_AMP) => out.push_str("\\u0026"),
            '\'' if on(JSON_HEX_APOS) => out.push_str("\\u0027"),
            '\u{2028}' | '\u{2029}' if terminators => out.push(c),
            c if unicode && (c as u32) >= 0x80 && c != '\u{2028}' && c != '\u{2029}' => out.push(c),
            c if (c as u32) < 0x20 || (c as u32) >= 0x80 => {
                let mut buf = [0_u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{:04x}", unit));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// `Js::from($value)->toHtml()` (Laravel 13 `Illuminate/Support/Js.php:73-97`, `:133-144`): a
/// string as its JSON between single quotes, `[]` and `{}` as they are, another array as
/// `JSON.parse('..')` of its JSON encoded again (`:140`), a number, a boolean or null as its JSON;
/// every `json_encode` with [`JSON_JS`] (the first one also `JSON_INVALID_UTF8_SUBSTITUTE`,
/// `:121`, which changes nothing for Rust text). Laravel 12 escapes text other than ASCII, so
/// `None` when the text depends on it and the app's `major` isn't known.
pub fn js_from(v: &Value, major: Option<u64>) -> Option<String> {
    let plain = js_from_with(v, JSON_JS);
    if major == Some(13) {
        return Some(plain);
    }
    let escaped = js_from_with(v, JSON_BLADE);
    (major == Some(12) || escaped == plain).then_some(escaped)
}

fn js_from_with(v: &Value, flags: i64) -> String {
    let json = php_json_encode_flags(v, flags);
    match v {
        Value::String(_) => format!("'{}'", &json[1..json.len() - 1]),
        _ if json == "[]" || json == "{}" => json,
        Value::Array(_) | Value::Object(_) => {
            let again = php_json_encode_flags(&Value::String(json), flags);
            format!("JSON.parse('{}')", &again[1..again.len() - 1])
        }
        _ => json,
    }
}

/// A collection's `count()`.
pub fn coll_count(v: &Value) -> laravel::Result<i64> {
    Ok(foreach_entries(v)?.len() as i64)
}

/// A collection's `collapse()` of the values a `flatMap()` callback gave (Laravel 13
/// `Arr::collapse`): the arrays among them, merged as `array_merge([], ...$arrays)` does (integer
/// keys renumbered, a later string key replaces the earlier one's value in its place); a value
/// that isn't an array is left out.
#[allow(dead_code)]
pub fn coll_collapse(items: Vec<Value>) -> laravel::Result<Value> {
    let mut out: Vec<(Value, Value)> = Vec::new();
    let mut next = 0_i64;
    for item in items {
        if !matches!(item, Value::Array(_) | Value::Object(_)) {
            continue;
        }
        for (k, v) in foreach_entries(&item)? {
            match k {
                Value::String(name) => {
                    let key = Value::String(name);
                    match out.iter_mut().find(|(x, _)| *x == key) {
                        Some(slot) => slot.1 = v,
                        None => out.push((key, v)),
                    }
                }
                _ => {
                    out.push((Value::from(next), v));
                    next += 1;
                }
            }
        }
    }
    Ok(keyed_array(out))
}

/// Whether two scalars are equal under PHP 8's `==`, the comparison `array_unique(..,
/// SORT_REGULAR)` makes. Arrays, booleans and null aren't followed.
fn loose_scalar_eq(a: &Value, b: &Value) -> laravel::Result<bool> {
    match (a, b) {
        (Value::String(_) | Value::Number(_), Value::String(_) | Value::Number(_)) => Ok(loosely_equal(a, b) == Some(true)),
        _ => Err(not_translated("unique() of arrays, booleans or null isn't translated")),
    }
}

/// A collection's `unique()` without a key (Laravel 13 `Collection::unique`): `array_unique(
/// $items, SORT_REGULAR)`, the first of each group of equal values keeping its key.
#[allow(dead_code)]
pub fn coll_unique(v: &Value) -> laravel::Result<Value> {
    let mut kept: Vec<(Value, Value)> = Vec::new();
    for (k, x) in foreach_entries(v)? {
        let mut seen = false;
        for (_, y) in &kept {
            if loose_scalar_eq(&x, y)? {
                seen = true;
                break;
            }
        }
        if !seen {
            kept.push((k, x));
        }
    }
    Ok(keyed_array(kept))
}

/// `implode($separator, $array)`: each value as PHP's string conversion gives it (an array is
/// Laravel's `ErrorException` for PHP's "Array to string conversion" warning).
#[allow(dead_code)]
pub fn implode(separator: String, v: Value) -> laravel::Result<String> {
    let mut parts = Vec::new();
    for (_, x) in foreach_entries(&v)? {
        parts.push(json_text(x)?);
    }
    Ok(parts.join(&separator))
}

/// The value under a PHP key of an array value, if the key is there.
fn entry_at<'a>(v: &'a Value, key: &Value) -> laravel::Result<Option<&'a Value>> {
    let key = php_key(key)?;
    Ok(match (v, key) {
        (Value::Array(items), Ok(i)) if i >= 0 => items.get(i as usize),
        (Value::Object(map), Ok(i)) => map.get(&i.to_string()),
        (Value::Object(map), Err(s)) => map.get(&s),
        _ => None,
    })
}

/// `$a[$key] ?? ..`: the value under that PHP key, `null` when it isn't there (or `$a` isn't an
/// array).
pub fn json_get_key(v: Value, key: Value) -> laravel::Result<Value> {
    Ok(entry_at(&v, &key)?.cloned().unwrap_or(Value::Null))
}

/// `$a[$key]`: the value under that PHP key; a missing key is PHP's warning ("Undefined array
/// key"), and so is an offset of `null`, which Laravel turns into an `ErrorException`.
pub fn json_index(v: Value, key: Value) -> laravel::Result<Value> {
    if v.is_null() {
        return Err(error(
            &["ErrorException", "Exception", "Throwable"],
            "Trying to access array offset on null".to_owned(),
        ));
    }
    match entry_at(&v, &key)? {
        Some(x) => Ok(x.clone()),
        None => {
            let shown = match &key {
                Value::String(s) => format!("\"{s}\""),
                other => other.to_string(),
            };
            Err(error(
                &["ErrorException", "Exception", "Throwable"],
                format!("Undefined array key {shown}"),
            ))
        }
    }
}

/// A uniform integer in `0..n` from the operating system's CSPRNG (rejection sampling, so no value
/// is likelier than another), as PHP's `Random\Randomizer` with its default engine
/// (`Random\Engine\Secure`) picks.
fn random_below(n: u64) -> laravel::Result<u64> {
    let zone = u64::MAX - (u64::MAX % n.max(1));
    loop {
        let mut b = [0_u8; 8];
        getrandom(&mut b)?;
        let x = u64::from_le_bytes(b);
        if x < zone {
            return Ok(x % n.max(1));
        }
    }
}

/// A collection's `random()` (Laravel 13 `Collection::random`, `Arr::random`): one item, picked
/// uniformly by `(new Randomizer)->pickArrayKeys($items, 1)`; with no items, "You requested 1
/// items, but there are only 0 items available." (`InvalidArgumentException`).
pub fn random_pick<T: Clone>(items: &[T]) -> laravel::Result<T> {
    if items.is_empty() {
        return Err(error(
            &["InvalidArgumentException", "LogicException", "Exception", "Throwable"],
            "You requested 1 items, but there are only 0 items available.".to_owned(),
        ));
    }
    let i = random_below(items.len() as u64)?;
    Ok(items[i as usize].clone())
}

/// A collection's `groupBy('column')` (Laravel 13 `Collection::groupBy`): the items by the
/// column's value as a PHP array key (a boolean as its integer, null as `""`), each group a list
/// in the items' order, the groups in the order their first item came.
pub fn group_by<T>(items: Vec<T>, key: impl Fn(&T) -> laravel::Result<Value>) -> laravel::Result<Vec<(Value, Vec<T>)>> {
    let mut out: Vec<(Value, Vec<T>)> = Vec::new();
    for item in items {
        let k = match key(&item)? {
            Value::Bool(b) => Value::from(i64::from(b)),
            Value::Null => Value::String(String::new()),
            other => other,
        };
        let k = match php_key(&k)? {
            Ok(i) => Value::from(i),
            Err(s) => Value::String(s),
        };
        match out.iter_mut().find(|(o, _)| *o == k) {
            Some(found) => found.1.push(item),
            None => out.push((k, vec![item])),
        }
    }
    Ok(out)
}

/// A collection's `sortBy('column')` on an integer column (Laravel 13 `Collection::sortBy`,
/// `asort($results, SORT_REGULAR)`): ascending and stable, each item keeping its key.
pub fn sort_by_int<T>(mut pairs: Vec<(Value, T)>, key: impl Fn(&T) -> i64) -> Vec<(Value, T)> {
    pairs.sort_by_key(|(_, item)| key(item));
    pairs
}

/// A list's items with their positions as keys (`0..n`), for a method that keeps keys.
pub fn with_positions<T>(items: Vec<T>) -> Vec<(Value, T)> {
    items.into_iter().enumerate().map(|(i, item)| (Value::from(i as i64), item)).collect()
}

/// What PHP's `password_get_info()` makes of a stored value (`ext/standard/password.c`,
/// `php_password_algo_identify_ex`): the text between the first two `$` names the algorithm.
/// bcrypt (`2y`) also needs 60 bytes and, by the app's PHP versions, a cost
/// (`crate::php_version::bcrypt_cost`); Argon2 (`argon2i`, `argon2id`) has no check. `None`: not a hash PHP knows, `$2b$` and `$2a$` included.
pub fn password_info(v: &str) -> laravel::Result<Option<(&'static str, Option<i64>)>> {
    let ident = v.strip_prefix('$').and_then(|rest| rest.split_once('$'));
    Ok(match ident {
        Some(("2y", _)) => {
            versioned(crate::php_version::bcrypt_cost(v.as_bytes()))?.map(|cost| ("bcrypt", Some(cost)))
        }
        Some(("argon2i", _)) => Some(("argon2i", None)),
        Some(("argon2id", _)) => Some(("argon2id", None)),
        _ => None,
    })
}

/// PHP's `hashed` cast when a value is set (Laravel 13 `HasAttributes::castAttributeAsHashedString`,
/// with the default `bcrypt` hasher): a value `Hash::isHashed()` recognizes is kept as it is once
/// `Hash::verifyConfiguration()` accepts it (bcrypt, a cost no higher than `BCRYPT_ROUNDS`), and is
/// a `RuntimeException` otherwise; any other text is hashed (`Hash::make()`, `$2y$` with the
/// configured rounds, which both apps read from `BCRYPT_ROUNDS`). A NUL byte is PHP 8.4's
/// `ValueError` inside `password_hash()`, which `BcryptHasher::make()` rethrows as "Bcrypt hashing
/// not supported.".
pub async fn hashed_cast(value: &str) -> laravel::Result<laravel::hash::PasswordHash> {
    const RUNTIME: &[&str] = &["RuntimeException", "Exception", "Throwable"];
    match password_info(value)? {
        Some((algo, cost)) => {
            let rounds = i64::from(laravel::config().hashing.rounds);
            if algo == "bcrypt" && cost.is_some_and(|c| c <= rounds) {
                Ok(laravel::hash::PasswordHash::from(value))
            } else {
                Err(error(RUNTIME, "Could not verify the hashed value's configuration.".to_owned()))
            }
        }
        None if value.contains('\0') => Err(error(RUNTIME, "Bcrypt hashing not supported.".to_owned())),
        // PHP's bcrypt hashes a longer value by its first 72 bytes; laravel-rust refuses it (422),
        // so the write answers 501 instead of diverging.
        None if value.len() > 72 => Err(not_translated(
            "a value over 72 bytes for a `hashed` column: PHP's bcrypt hashes its first 72 bytes, the Rust hasher refuses it (see cognate/report.json)",
        )),
        None => laravel::hash::make(value).await,
    }
}

/// Whether [`hashed_cast`] hashes the text or refuses it as PHP does.
pub fn hashed_fits(value: String) -> laravel::Result<()> {
    if value.len() > 72 && !value.contains('\0') && password_info(&value)?.is_none() {
        return Err(not_translated("a value over 72 bytes for a `hashed` column"));
    }
    Ok(())
}

/// [`hashed_fits`] of a value that may be null.
pub fn opt_hashed_fits(value: Option<String>) -> laravel::Result<()> {
    value.map_or(Ok(()), hashed_fits)
}

/// Whether [`hash_make`] hashes the password. A null password raises what it raises there.
pub fn password_fits(value: Value) -> laravel::Result<()> {
    if !value.is_null() && password_text(&value)?.len() > 72 {
        return Err(not_translated("Hash::make() of a password over 72 bytes"));
    }
    Ok(())
}

/// A password as the text PHP's bcrypt reads; a value that isn't text fails closed.
fn password_text(value: &Value) -> laravel::Result<String> {
    match value {
        Value::String(s) if !s.contains('\0') => Ok(s.clone()),
        Value::Number(n) if n.is_i64() => Ok(n.to_string()),
        _ => Err(not_translated(
            "hashing a password that isn't text, or has a NUL byte, isn't translated here",
        )),
    }
}

/// `Hash::make($password)` with Laravel's bcrypt hasher. PHP hashes the first 72 bytes of a longer
/// password; the Rust hasher refuses it, so that answers 501.
pub async fn hash_make(value: Value) -> laravel::Result<String> {
    let value = password_text(&value)?;
    if value.len() > 72 {
        return Err(not_translated(
            "Hash::make() of a password over 72 bytes: PHP's bcrypt hashes its first 72 bytes, the Rust hasher refuses it",
        ));
    }
    Ok(laravel::hash::make(value).await?.into_string())
}

/// `Hash::check($password, $hash)`: false for no hash. PHP raises an exception for a hash that
/// isn't bcrypt's `$2y$`; that answers 501.
pub async fn hash_check(value: Value, hashed: String) -> laravel::Result<bool> {
    let value = password_text(&value)?;
    if hashed.is_empty() {
        return Ok(false);
    }
    if !hashed.starts_with("$2y$") || hashed.len() != 60 {
        return Err(not_translated(
            "a password hash that isn't bcrypt's isn't checked here",
        ));
    }
    Ok(laravel::hash::check(value, hashed).await)
}

// ---------------------------------------------------------------------------------------------
// Cache headers
// ---------------------------------------------------------------------------------------------

/// `Response::prepare` of an answer without a body, 204 or 304, whatever the handler gave it
/// (`response()->json(null, 204)`): no `Content-Type` and no `Content-Length`.
pub fn php_empty_headers(status: u16, headers: &mut laravel::http::HeaderMap) {
    if matches!(status, 204 | 304) {
        headers.remove(laravel::http::header::CONTENT_TYPE);
        headers.remove(laravel::http::header::CONTENT_LENGTH);
    }
}

/// `Set-Cookie` as Symfony's `Cookie::__toString` writes it, the remember cookie last, where
/// Laravel's `AddQueuedCookiesToResponse` adds it: its order and case of the attributes,
/// and `expires` beside `Max-Age`, which Laravel Rust's cookies (the session's, `XSRF-TOKEN`) have
/// alone: `now` (Unix seconds) plus it, or a year and a second ago for a cookie being deleted.
pub fn php_cookies(now: i64, headers: &mut laravel::http::HeaderMap) {
    use laravel::http::{HeaderValue, header::SET_COOKIE};
    let written: Vec<HeaderValue> = headers
        .get_all(SET_COOKIE)
        .iter()
        .map(|cookie| {
            cookie
                .to_str()
                .ok()
                .and_then(|text| php_cookie(now, text))
                .and_then(|text| HeaderValue::from_str(&text).ok())
                .unwrap_or_else(|| cookie.clone())
        })
        .collect();
    headers.remove(SET_COOKIE);
    let (last, first): (Vec<_>, Vec<_>) = written
        .into_iter()
        .partition(|cookie| cookie.as_bytes().starts_with(b"remember_"));
    for cookie in first.into_iter().chain(last) {
        headers.append(SET_COOKIE, cookie);
    }
}

/// `None`: an attribute Symfony doesn't write, or a `Max-Age` that is no number.
fn php_cookie(now: i64, cookie: &str) -> Option<String> {
    const ORDER: [&str; 8] = [
        "expires",
        "Max-Age",
        "path",
        "domain",
        "secure",
        "httponly",
        "samesite",
        "partitioned",
    ];
    let mut parts = cookie.split(';');
    let mut out = parts.next()?.to_owned();
    let mut given: [Option<String>; 8] = Default::default();
    for part in parts {
        let (name, value) = part.split_once('=').unwrap_or((part, ""));
        let at = ORDER
            .iter()
            .position(|known| name.trim().eq_ignore_ascii_case(known))?;
        given[at] = Some(match ORDER[at] {
            "samesite" => value.trim().to_ascii_lowercase(),
            _ => value.trim().to_owned(),
        });
    }
    if let (None, Some(age)) = (&given[0], &given[1]) {
        let seconds: i64 = age.parse().ok()?;
        let at = if seconds > 0 {
            now.checked_add(seconds)?
        } else {
            now.checked_sub(31_536_001)?
        };
        let at = laravel::time::Timestamp::from_second(at).ok()?;
        given[0] = Some(at.strftime("%a, %d %b %Y %H:%M:%S GMT").to_string());
    }
    for (name, value) in ORDER.iter().zip(given) {
        let Some(value) = value else {
            continue;
        };
        out.push_str("; ");
        out.push_str(name);
        if !matches!(*name, "secure" | "httponly" | "partitioned") {
            out.push('=');
            out.push_str(&value);
        }
    }
    Some(out)
}

#[cfg(test)]
mod cookie_tests {
    #[test]
    fn a_cookie_is_written_as_symfony_writes_it() {
        let given = |cookie: &str| super::php_cookie(1_711_792_800, cookie);
        assert_eq!(
            given("a=b; HttpOnly; SameSite=Lax; Secure; Path=/; Domain=a.test; Max-Age=7200").as_deref(),
            Some("a=b; expires=Sat, 30 Mar 2024 12:00:00 GMT; Max-Age=7200; path=/; domain=a.test; secure; httponly; samesite=lax")
        );
        assert_eq!(
            given("a=; Max-Age=0; Path=/").as_deref(),
            Some("a=; expires=Fri, 31 Mar 2023 09:59:59 GMT; Max-Age=0; path=/")
        );
        assert_eq!(given("a=max-age=5; Path=/").as_deref(), Some("a=max-age=5; path=/"));
        assert_eq!(
            given("a=b; Max-Age=1; Expires=Sat, 30 Mar 2024 12:00:00 GMT").as_deref(),
            Some("a=b; expires=Sat, 30 Mar 2024 12:00:00 GMT; Max-Age=1")
        );
        assert_eq!(given("a=b; Priority=High"), None);
    }
}

/// The cache headers every PHP response carries: Symfony 7.4's `ResponseHeaderBag` gives each
/// one a `Cache-Control` (`__construct`, `set`, `computeCacheControlValue`), and
/// `Response::prepare` adds `Pragma: no-cache` and `Expires: -1` to an HTTP/1.0 request's
/// response whose `Cache-Control` has `no-cache` (setting `Expires` computes `Cache-Control`
/// again), and drops `Cache-Control` from an attachment for Internet Explorer before 9 over HTTPS,
/// or makes it `private` (`ensureIEOverSSLCompatibility`, [`ATTACHMENT_STAYS_PRIVATE`]). A cookie changes nothing. Call it once per response: a
/// computed value read back as the app's own isn't always the same value.
pub fn php_cache_headers(
    headers: &mut laravel::http::HeaderMap,
    http10: bool,
    secure: bool,
    user_agent: &str,
) {
    cache_headers_of(headers, http10, secure, user_agent, ATTACHMENT_STAYS_PRIVATE);
}

/// The app's symfony/http-foundation gives an attachment for Internet Explorer before 9 over HTTPS
/// `Cache-Control: private` (7.4.28, 8.1.16, 8.2.3 and later in those branches); before, none.
const ATTACHMENT_STAYS_PRIVATE: bool = false;

/// [`php_cache_headers`] with that rule or without it.
fn cache_headers_of(
    headers: &mut laravel::http::HeaderMap,
    http10: bool,
    secure: bool,
    user_agent: &str,
    stays_private: bool,
) {
    use laravel::http::HeaderValue;
    use laravel::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, EXPIRES, LAST_MODIFIED, PRAGMA};
    let own = headers
        .get_all(CACHE_CONTROL)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .collect::<Vec<_>>()
        .join(", ");
    let dated = headers.contains_key(LAST_MODIFIED) || headers.contains_key(EXPIRES);
    let mut value = cache_control_value(&own, dated);
    if http10 && value.contains("no-cache") {
        headers.insert(PRAGMA, HeaderValue::from_static("no-cache"));
        headers.insert(EXPIRES, HeaderValue::from_static("-1"));
        value = cache_control_value(&own, true);
    }
    match HeaderValue::from_str(&value) {
        Ok(v) => {
            headers.insert(CACHE_CONTROL, v);
        }
        Err(_) => {
            headers.remove(CACHE_CONTROL);
        }
    }
    let attachment = headers
        .get(CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.to_ascii_lowercase().contains("attachment"));
    if attachment && secure && msie_before_9(user_agent) {
        if stays_private {
            headers.insert(CACHE_CONTROL, laravel::http::HeaderValue::from_static("private"));
        } else {
            headers.remove(CACHE_CONTROL);
        }
    }
}

/// The cache headers of an error page PHP's exception handler renders (`prepareResponse`):
/// `toIlluminateResponse` copies the page's headers into a new response, the `Cache-Control` its
/// first header bag computed among them, which from then on is the response's own. So a page's
/// value is computed twice, as PHP computes it: this, then [`php_cache_headers`] for the response
/// (where on HTTP/1.0 a page keeps `no-cache, private` and any other response gets
/// `private, must-revalidate`).
pub fn page_cache_control(headers: &mut laravel::http::HeaderMap) {
    php_cache_headers(headers, false, false, "");
}

/// `computeCacheControlValue` for the app's own `Cache-Control` (`""` when it set none) and
/// whether `Last-Modified` or `Expires` is set: without a directive, `no-cache, private`, or
/// `private, must-revalidate` when dated; with directives, them sorted by name and joined by
/// `, ` (`getCacheControlHeader`, `HeaderUtils::quote`), plus `, private` unless one is `public`,
/// `private` or `s-maxage`.
pub fn cache_control_value(own: &str, dated: bool) -> String {
    let directives = cache_control_directives(own);
    if directives.is_empty() {
        return if dated {
            "private, must-revalidate"
        } else {
            "no-cache, private"
        }
        .to_owned();
    }
    let mut sorted = directives.clone();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let header = sorted
        .iter()
        .map(|(name, value)| match value {
            None => name.clone(),
            Some(value) => format!("{name}={}", header_quote(value)),
        })
        .collect::<Vec<_>>()
        .join(", ");
    let has = |name: &str| directives.iter().any(|(n, _)| n == name);
    if has("public") || has("private") || has("s-maxage") {
        header
    } else {
        format!("{header}, private")
    }
}

/// `HeaderUtils::split($header, ',=')` and `combine`: the directives in the order their names
/// first appear, each name in lower case with its last value (`None`: no `=`), quoted strings
/// unquoted.
fn cache_control_directives(header: &str) -> Vec<(String, Option<String>)> {
    let mut out: Vec<(String, Option<String>)> = Vec::new();
    for part in split_unquoted(header.trim(), ',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let (name, value) = match split_unquoted(part, '=').split_first() {
            Some((name, rest)) if !rest.is_empty() => (
                header_unquote(name.trim()),
                Some(header_unquote(rest.join("=").trim())),
            ),
            _ => (header_unquote(part), None),
        };
        let name = name.to_lowercase();
        if name.is_empty() {
            continue;
        }
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some(found) => found.1 = value,
            None => out.push((name, value)),
        }
    }
    out
}

/// `s` split at `sep` outside double quotes (a backslash escapes the next character in them).
fn split_unquoted(s: &str, sep: char) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut quoted = false;
    let mut escaped = false;
    for c in s.chars() {
        let last = parts.last_mut().expect("one part at least");
        if escaped {
            escaped = false;
            last.push(c);
        } else if quoted && c == '\\' {
            escaped = true;
            last.push(c);
        } else if c == '"' {
            quoted = !quoted;
            last.push(c);
        } else if c == sep && !quoted {
            parts.push(String::new());
        } else {
            last.push(c);
        }
    }
    parts
}

/// `HeaderUtils::unquote`: every `"` dropped, `\x` read as `x`.
fn header_unquote(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            }
            '"' => {}
            c => out.push(c),
        }
    }
    out
}

/// `HeaderUtils::quote`: a token as it is, anything else in double quotes with `"` and `\`
/// escaped (a `Cache-Control` value here, a `Content-Disposition` file name in
/// `src/http/handlers/storage.rs`).
pub fn header_quote(s: &str) -> String {
    let token = !s.is_empty()
        && s.bytes().all(|b| {
            b.is_ascii_alphanumeric() || b"!#$%&'*.^_`|~-".contains(&b)
        });
    if token {
        return s.to_owned();
    }
    let mut out = String::from("\"");
    for c in s.chars() {
        if c == '"' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// `ensureIEOverSSLCompatibility`'s test of the `User-Agent`: `/MSIE (.*?);/i` matches, and the
/// match's version (`preg_replace('/(MSIE )(.*?);/', '$2', ...)`, case-sensitive, so a
/// lower-case `msie` reads as `0`) is below 9 as PHP's `(int)` reads it.
fn msie_before_9(user_agent: &str) -> bool {
    let lower = user_agent.to_ascii_lowercase();
    let Some(at) = lower.find("msie ") else {
        return false;
    };
    let Some(end) = lower[at..].find(';') else {
        return false;
    };
    let matched = &user_agent[at..at + end + 1];
    let version = match matched.strip_prefix("MSIE ") {
        Some(rest) => rest.trim_end_matches(';'),
        None => matched,
    };
    php_int_prefix(version) < 9
}

/// PHP's `(int)` of a text: its leading integer after whitespace, else 0.
fn php_int_prefix(s: &str) -> i64 {
    let s = s.trim_start_matches([' ', '\t', '\n', '\r', '\x0B', '\x0C']);
    let (sign, digits) = match s.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, s.strip_prefix('+').unwrap_or(s)),
    };
    let n: String = digits.chars().take_while(char::is_ascii_digit).collect();
    n.parse::<i64>().map_or(0, |n| sign * n)
}

#[cfg(test)]
mod json_gap_tests {
    use super::*;
    use crate::errors::guard_tests::assert_guard;

    fn assert_gap(error: &laravel::Error) {
        assert_guard("non-finite JSON value", error);
        assert_eq!(Exception::caught(error, &[]).message, FLOAT_JSON_GAP);
    }

    #[tokio::test]
    async fn an_intermediate_array_stops_even_a_text_answer_but_only_in_its_request() {
        let dirty = json_request(async {
            let data = serde_json::json!([json_leaf(f64::NAN).unwrap()]);
            assert!(data[0].is_null());
            tokio::task::yield_now().await;
            assert_gap(&check_json_gap().unwrap_err());
            assert_gap(&check_json_gap().unwrap_err());
            "text"
        });
        let clean = json_request(async {
            tokio::task::yield_now().await;
            check_json_gap().unwrap();
            json_leaf([Some(2.5_f64), None]).unwrap()
        });
        // Interleave both requests on the same thread, then reuse it.
        let (dirty, clean) = tokio::join!(dirty, clean);
        assert_gap(&dirty.unwrap_err());
        assert_eq!(clean.unwrap(), [Some(2.5), None]);
        json_request(async { check_json_gap().unwrap() }).await.unwrap();
        assert_gap(&json_leaf(f32::INFINITY).unwrap_err());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn each_request_keeps_its_flag_across_yields_and_spawn_gets_no_flag() {
        let dirty = tokio::spawn(json_request(async {
            let _ = json_leaf([Some(f64::NEG_INFINITY)]).unwrap();
            for _ in 0..25 {
                tokio::task::yield_now().await;
                assert_gap(&check_json_gap().unwrap_err());
            }
        }));
        let clean = tokio::spawn(json_request(async {
            tokio::spawn(async {
                assert_gap(&json_leaf(f64::INFINITY).unwrap_err());
            })
            .await
            .unwrap();
            for _ in 0..25 {
                tokio::task::yield_now().await;
                check_json_gap().unwrap();
            }
        }));
        assert_gap(&dirty.await.unwrap().unwrap_err());
        clean.await.unwrap().unwrap();
    }

    #[test]
    fn views_check_the_model_before_non_finite_fields_turn_into_null() {
        #[derive(serde::Serialize)]
        struct Row {
            rate: Option<f64>,
        }
        let good = Row { rate: Some(1.25) };
        assert_eq!(view_float(&good).unwrap().rate, Some(1.25));
        for f in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let Err(error) = view_float(&Row { rate: Some(f) }) else {
                panic!("non-finite view data");
            };
            assert_guard("view data", &error);
            assert_eq!(Exception::caught(&error, &[]).message, FLOAT_VIEW_GAP);
        }
    }

    #[test]
    fn outside_http_the_first_conversion_fails_without_a_runtime() {
        assert_gap(&json_leaf(vec![Some(f64::NAN)]).unwrap_err());
        assert_eq!(json_leaf(1.25_f64).unwrap(), 1.25);
        check_json_gap().unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Model::relationsToArray()`: the relations as they were loaded, after the attributes and
    /// the counts, a nested path's under its own relation.
    #[test]
    fn relations_are_in_the_order_they_were_loaded() {
        let row = serde_json::json!({"id": 1, "anchors": [], "crews_count": 2,
            "moorings": [{"id": 3, "barge": {"id": 1}, "chain": null}]});
        let paths = ["moorings.chain", "moorings.barge", "anchors"];
        assert_eq!(
            load_order(serde_json::json!([row]), &paths).to_string(),
            r#"[{"id":1,"crews_count":2,"moorings":[{"id":3,"chain":null,"barge":{"id":1}}],"anchors":[]}]"#
        );
        assert_eq!(load_order(Value::Null, &paths), Value::Null);
    }

    #[test]
    fn database_parameters_use_the_double_read_from_phps_text() {
        // The bound column in float-writes.json, including signed zero and the extremes.
        for (input, bound) in [
            (0.1 + 0.2, "0.3"),
            (1.0 / 3.0, "0.33333333333333"),
            (2.0 / 3.0, "0.66666666666667"),
            (-0.0, "-0"),
            (f64::MAX, "1.7976931348623E+308"),
            (f64::MIN_POSITIVE, "2.2250738585072E-308"),
            (f64::from_bits(1), "4.9406564584125E-324"),
        ] {
            let want = bound.parse::<f64>().unwrap().to_bits();
            assert_eq!(float_param(input).unwrap().to_bits(), want, "{input:e}");
            assert_eq!(sqlite_float_param(input).unwrap().to_bits(), want, "{input:e}");
        }
        for input in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            // From PHP 8.5 NAN as a text throws.
            let bound = crate::php_version::on(&[83, 84], || float_param(input));
            assert_eq!(bound.unwrap().to_bits(), input.to_bits());
            let error = sqlite_float_param(input).unwrap_err();
            crate::errors::guard_tests::assert_guard("SQLite float parameter", &error);
            assert_eq!(
                Exception::caught(&error, &[]).message,
                "PHP stores NAN/INF as text on SQLite"
            );
        }
    }

    /// `json_decode($text, true)` in PHP 8.4: `float(INF)`, or null.
    #[test]
    fn a_json_column_is_read_like_json_decode() {
        let lists = |n: usize| "[".repeat(n) + &"]".repeat(n);
        for depth in [127, 128, 200, 511] {
            let read = PhpJson::read(&lists(depth)).used().unwrap();
            assert_eq!(php_json_encode(&read), lists(depth));
        }
        for text in [
            lists(512),
            lists(600),
            "[1e999".to_owned(),
            "[1.e999]".to_owned(),
            "01e999".to_owned(),
            "[1e999]x".to_owned(),
            "[-]".to_owned(),
        ] {
            let read = PhpJson::read(&text);
            assert!(!read.infinite, "{text}");
            assert_eq!(read.text(), text);
            assert!(read.used().unwrap().is_null(), "{text}");
        }
        assert!(PhpJson::read(r#"["[[\"", "1e999"]"#).used().unwrap().is_array());
        let digits = "9".repeat(400);
        for text in ["1e999", "[1,-1E+999]", r#"{"a":1.5e400}"#, &digits, &format!("{digits}e1")] {
            let read = PhpJson::read(text);
            assert_eq!(read.text(), text, "the column keeps its text");
            assert!(serde_json::to_value(&read).is_err());
            crate::errors::guard_tests::assert_guard(text, &json_finite(&read).unwrap_err());
            crate::errors::guard_tests::assert_guard(text, &json_of(Some(read.clone())).unwrap_err());
            crate::errors::guard_tests::assert_guard(text, &json_of(read).unwrap_err());
        }
    }

    #[test]
    fn json_depth_counts_empty_and_outer_containers() {
        fn nested(mut value: Value, count: usize) -> Value {
            for _ in 0..count {
                value = Value::Array(vec![value]);
            }
            value
        }

        for depth in [511, 512] {
            assert!(Json(nested(Value::Null, depth)).checked().is_ok());
        }
        for value in [
            nested(Value::Null, 513),
            nested(serde_json::json!({}), 512),
            nested(serde_json::json!([]), 512),
            Value::Object([("data".into(), nested(Value::Null, 512))].into_iter().collect()),
        ] {
            let Err(error) = Json(value).checked() else {
                panic!("accepted a response deeper than 512 levels");
            };
            crate::errors::guard_tests::assert_guard("JSON depth", &error);
        }
    }

    #[tokio::test]
    async fn error_callbacks_check_depth_before_setting_the_status() {
        let mut data = serde_json::Value::Null;
        for _ in 0..512 {
            data = serde_json::Value::Array(vec![data]);
        }
        assert_eq!(crate::errors::json(&data, 409).status().as_u16(), 409);
        let deep = serde_json::Value::Array(vec![data]);
        let answer = crate::errors::json(&deep, 201);
        assert_eq!(answer.status().as_u16(), 501);
        let bytes = laravel::axum::body::to_bytes(answer.into_http().into_body(), usize::MAX)
            .await
            .unwrap();
        assert!(!String::from_utf8_lossy(&bytes).contains("json_encode"));
    }

    #[test]
    fn collections_of_values_like_php() {
        use serde_json::json;
        let text = |v: &Value| serde_json::to_string(v).unwrap_or_default();
        // `Arr::collapse`: `array_merge` (integer keys renumbered, a later string key replaces
        // the earlier value in its place), a value that isn't an array left out.
        let merged = coll_collapse(vec![
            json!([1, 2]),
            json!({"a": "x"}),
            json!([3]),
            json!("left out"),
            json!({"a": "y", "b": "z"}),
        ])
        .unwrap();
        assert_eq!(text(&merged), r#"{"0":1,"1":2,"a":"y","2":3,"b":"z"}"#);
        assert_eq!(text(&coll_collapse(vec![json!([1]), json!([2])]).unwrap()), "[1,2]");
        // `array_unique(.., SORT_REGULAR)`: numeric strings compare as numbers.
        let unique = coll_unique(&json!(["a", "b", "a", "1", "01", " 1", "1.0", "1 ", "x1"])).unwrap();
        assert_eq!(text(&unique), r#"{"0":"a","1":"b","3":"1","8":"x1"}"#);
        assert_eq!(text(&coll_unique(&json!([2, "2", 3])).unwrap()), r#"{"0":2,"2":3}"#);
        assert!(coll_unique(&json!([[1], [1]])).is_err());
        // `implode()`: PHP's string conversion of each value.
        assert_eq!(implode(",".to_owned(), json!([1, "a", true, null, 2.5])).unwrap(), "1,a,1,,2.5");
        assert!(implode(",".to_owned(), json!([[1]])).is_err());
        // `json_encode()` without flags: `/` and non-ASCII escaped.
        assert_eq!(
            php_json_encode(&json!({"p": "a/b", "u": "\u{e7}\u{1f600}", "n": [1, 2.5, true, null], "q": "\"\\"})),
            r#"{"p":"a\/b","u":"\u00e7\ud83d\ude00","n":[1,2.5,true,null],"q":"\"\\"}"#
        );
        // Floats as PHP's `json_encode` writes them (`serialize_precision=-1`, no `.0`).
        assert_eq!(php_json_encode(&json!([1.0, 1e25, 0.1, -0.0, 1e-7])), "[1,1.0e+25,0.1,-0,1.0e-7]");
        assert_eq!(float_text(0.1 + 0.2).unwrap(), "0.3");
        assert_eq!(float_export(1e25), "1.0E+25");
    }

    #[test]
    fn values_bind_like_php() {
        use serde_json::json;
        let some = |s: &str| Some(s.to_owned());
        // `Connection::prepareBindings`, then PDO: null stays NULL, a bool is 1 or 0, a number
        // its `(string)` (`precision=14`), text the database reads as an integer or its error.
        assert_eq!(bind_opt_text(json!(false)).unwrap(), some("0"));
        assert_eq!(bind_opt_text(json!(true)).unwrap(), some("1"));
        assert_eq!(bind_opt_text(json!(2.0)).unwrap(), some("2"));
        assert_eq!(bind_opt_text(json!(null)).unwrap(), None);
        assert_eq!(bind_opt_int(json!(false)).unwrap(), Some(0));
        assert_eq!(bind_opt_int(json!(true)).unwrap(), Some(1));
        assert_eq!(bind_opt_int(json!(10.0)).unwrap(), Some(10));
        assert_eq!(bind_opt_int(json!(" 7 ")).unwrap(), Some(7));
        assert!(bind_opt_int(json!(2.5)).is_err());
        assert!(bind_opt_int(json!("x")).is_err());
        assert_eq!(bind_int(json!(false)).unwrap(), 0);
        // `whereIn()` / `whereNotIn()` lists: each value as above.
        assert_eq!(
            text_list(json!(["A", null, true, false, 7, 2.0, 1.5])).unwrap(),
            vec![some("A"), None, some("1"), some("0"), some("7"), some("2"), some("1.5")]
        );
        assert_eq!(text_list(json!([null])).unwrap(), vec![None]);
        assert_eq!(text_list(json!([])).unwrap(), Vec::<Option<String>>::new());
        use laravel::db::Driver::{MySql, Postgres, Sqlite};
        let key = |driver, v, op: &str| int_key_on(driver, v, 64, op).map(|k| k.0);
        let int = |n: i64| laravel::db::Value::BigInteger(Some(n));
        let text = |t: &str| laravel::db::Value::Text(Some(t.to_owned().into()));
        let list = |driver| {
            let keys = int_list_on(driver, json!([6, null, true, false, 10.0, "4"]), 64).unwrap();
            keys.into_iter().map(|k| k.0).collect::<Vec<_>>()
        };
        let null = laravel::db::Value::BigInteger(None);
        assert_eq!(list(Postgres), [int(6), null.clone(), int(1), int(0), int(10), int(4)]);
        assert_eq!(list(Sqlite), [int(6), null.clone(), int(1), int(0), text("10"), text("4")]);
        // Text compared with an integer column: SQLite reads it itself, PostgreSQL's rules are here.
        assert_eq!(key(Sqlite, json!("1.0"), "eq").unwrap(), text("1.0"));
        for (t, n) in [("1", 1), (" 1\n", 1), ("+1", 1), ("-01", -1)] {
            assert_eq!(key(Postgres, json!(t), "eq").unwrap(), int(n), "{t:?}");
        }
        for t in ["", "abc", "1abc", "1.0", "1e1", "+", "- 1", "a_1", "0x", "\u{a0}1", "9223372036854775808"] {
            assert_eq!(key(Postgres, json!(t), "eq").unwrap_err().status().as_u16(), 500, "{t:?}");
        }
        for (driver, t) in [(Postgres, "0x1f"), (Postgres, "1_000"), (MySql, "1abc"), (MySql, "+1")] {
            crate::errors::guard_tests::assert_guard("where() text on an integer", &key(driver, json!(t), "eq").unwrap_err());
        }
        assert_eq!(key(MySql, json!("-12"), "lt").unwrap(), int(-12));
        assert_eq!(key(Sqlite, json!(null), "ne").unwrap(), null);
        assert_eq!(key(Sqlite, json!(null), "lt").unwrap_err().status().as_u16(), 500);
        assert!(int_key_on(Postgres, json!("3000000000"), 32, "eq").is_err());
        assert!(int_key_on(Sqlite, json!(3_000_000_000_i64), 32, "eq").is_ok());
        assert!(int_list_on(Postgres, json!(["x"]), 64).is_err());
        // A list in the list: `InvalidArgumentException` when a one-level flatten changes the
        // count, the array's binding error otherwise; a value that isn't a list is an error too.
        assert!(text_list(json!([["A", "B"]])).is_err());
        assert!(text_list(json!([[]])).is_err());
        assert!(text_list(json!([["A"]])).is_err());
        assert!(text_list(json!("A")).is_err());
        assert!(int_list_on(Sqlite, json!([[6, 10]]), 64).is_err());
        assert!(int_list_on(Sqlite, json!([[6]]), 64).is_err());
        // `where()`: null is `whereNull()`, a scalar binds as above, an array answers 501.
        assert_eq!(where_opt_text(json!(true)).unwrap(), some("1"));
        assert_eq!(where_opt_text(json!(null)).unwrap(), None);
        assert_eq!(where_opt_int(json!(true)).unwrap(), Some(1));
        assert!(where_opt_int(json!("x")).is_err());
        assert!(where_opt_text(json!(["A"])).is_err());
        assert!(where_opt_int(json!([6])).is_err());
    }

    #[test]
    fn only_postgres_numeric_special_values_stop_a_column_decode() {
        use crate::errors::guard_tests::assert_guard;
        use laravel::db::DatabaseError;

        let decode = |message: &str| {
            laravel::Error::new(
                500,
                DatabaseError::ColumnDecode {
                    index: "amount".into(),
                    source: laravel::Error::msg(message).into(),
                },
            )
        };
        for message in [
            "PostgreSQL numeric NaN is not supported",
            "PostgreSQL numeric infinity is not supported",
        ] {
            let error = decode(message);
            let guard = numeric_decode(&error).unwrap();
            assert_guard(message, &guard);
            let caught = Exception::caught(&error, &[]);
            assert_eq!(caught.classes, crate::errors::NOT_TRANSLATED);
            assert_eq!(caught.message, "PHP reads numeric NaN/Infinity as text");
            let response = laravel::http::IntoResponse::into_response(guard);
            assert_eq!(response.status().as_u16(), 501);

            let app = Exception::http(500, error.to_string());
            assert!(numeric_decode(&app).is_none());
            assert!(numeric_decode(&laravel::Error::msg(message)).is_none());
            let protocol = laravel::Error::new(500, DatabaseError::Protocol(message.into()));
            assert!(numeric_decode(&protocol).is_none());
            assert!(numeric_decode(&decode(&format!("{message} (other cause)"))).is_none());
        }
        let last = laravel::time::civil::DateTime::MAX;
        let late = laravel::time::tz::Offset::UTC.to_timestamp(last).unwrap_err();
        for message in [PG_TIME_RANGE.to_owned(), late.to_string()] {
            assert_guard(&message, &numeric_decode(&decode(&message)).unwrap());
            assert!(numeric_decode(&laravel::Error::msg(message)).is_none());
        }
        // The errors of the app's own column types, boxed as the driver boxes them.
        let utc = laravel::time::tz::TimeZone::UTC;
        for own in [
            crate::clock::from_db_text_in("9999-12-31 23:59:59", &utc).unwrap_err(),
            crate::clock::from_db_text_in("tomorrow", &utc).unwrap_err(),
        ] {
            let said = own.to_string();
            let error = laravel::Error::new(
                500,
                DatabaseError::ColumnDecode {
                    index: "at".into(),
                    source: own.into(),
                },
            );
            let guard = numeric_decode(&error).expect(&said);
            assert_guard(&said, &guard);
            assert_eq!(Exception::caught(&error, &[]).message, said);
        }
        for message in [
            "invalid PostgreSQL numeric sign",
            "unexpected null; try decoding as an `Option`",
            "mismatched types",
        ] {
            assert!(numeric_decode(&decode(message)).is_none());
        }
    }

    /// Where PHP goes on and this code can't, the call answers Cognate's 501: no `catch` of the
    /// app takes it, whatever class it names. What PHP throws stays PHP's.
    #[test]
    fn what_isnt_translated_is_a_guard() {
        use crate::errors::guard_tests::assert_guard;
        use serde_json::json;
        let utc = laravel::time::tz::TimeZone::UTC;
        let date = |text: &str| date_from_text_in(text.to_owned(), &utc).unwrap_err();
        assert_guard("in_array() of lists", &in_array_loose(json!([1]), json!([[2]])).unwrap_err());
        assert_guard("unique() of lists", &coll_unique(&json!([[1], [1]])).unwrap_err());
        assert_guard("where() text in a list", &where_opt_text(json!(["A"])).unwrap_err());
        assert_guard("where() integers in a list", &where_opt_int(json!([6])).unwrap_err());
        for text in ["x", "", "+2", " 2", "2.0", "99999999999999999999"] {
            assert_guard("where() text on a one-byte integer", &text_int_key(text.to_owned()).unwrap_err());
            assert_guard("where() text that isn't an integer", &where_opt_int_text(Some(text.to_owned())).unwrap_err());
        }
        assert_eq!(where_opt_int_text(Some("-12".to_owned())).unwrap(), Some(-12));
        assert_eq!(where_opt_int_text(None).unwrap(), None);
        assert_guard("a date only strtotime() reads", &date("tomorrow"));
        assert_guard("a day past the month's end", &date("2030-02-30"));
        let thrown = in_array_loose(json!(1), json!("text")).unwrap_err();
        assert_eq!(thrown.status().as_u16(), 500);
        assert!(Exception::caught(&thrown, &[]).is("TypeError"));
        let refused = date_from_text_in(String::new(), &utc).unwrap_err();
        assert!(Exception::caught(&refused, &[]).is("PDOException"));
    }

    /// PHP 8.4's `==`; php/tests/fixtures/view-comparisons.json has every pair of its values.
    #[test]
    fn a_loose_comparison_is_php_8s() {
        use serde_json::json;
        for (a, b, php) in [
            (json!("01"), json!("1"), true),
            (json!("1e1"), json!("10"), true),
            (json!(" 1"), json!("1"), true),
            (json!("1 "), json!("1"), true),
            (json!("1x"), json!("1"), false),
            (json!("abc"), json!("ABC"), false),
            (json!("1e1000"), json!("1e1001"), false),
            (json!("9223372036854775808"), json!("9223372036854775809"), false),
            (json!("9223372036854775807"), json!("9223372036854775808"), false),
            (json!(9_007_199_254_740_993_i64), json!(9_007_199_254_740_992_i64), false),
            (json!(10), json!("1e1"), true),
            (json!(0), json!("abc"), false),
            (json!(0), json!(""), false),
            (json!(2.5), json!("2.50"), true),
            (json!(1), json!(1.0), true),
            (json!(null), json!(""), true),
            (json!(null), json!("0"), false),
            (json!(null), json!(0), true),
            (json!(null), json!([]), true),
            (json!(false), json!("0"), true),
            (json!(false), json!("0.0"), false),
            (json!(true), json!("a"), true),
            (json!(false), json!([]), true),
            (json!([]), json!(""), false),
            (json!([]), json!(0), false),
            (json!([]), json!([1]), false),
        ] {
            assert_eq!(in_array_loose(a.clone(), json!([b.clone()])).unwrap(), php, "{a} == {b}");
            assert_eq!(in_array_loose(b.clone(), json!([a.clone()])).unwrap(), php, "{b} == {a}");
        }
    }

    #[test]
    fn a_json_negative_zero_is_the_integer_php_reads() {
        for (text, want) in [
            ("-0", "0"),
            ("-0.0", "-0"),
            ("-0e1", "-0"),
            (r#"{"b":-0,"a":[-0,-1,1e-0,-0.5]}"#, r#"{"b":0,"a":[0,-1,1,-0.5]}"#),
            (r#"["-0","\\",-0,"\"-0"]"#, r#"["-0","\\",0,"\"-0"]"#),
            ("1-0", "null"),
            ("--0", "null"),
        ] {
            assert_eq!(php_json_encode(&PhpJson::read(text).used().unwrap()), want, "{text}");
        }
    }

    #[test]
    fn js_from_and_json_encode_flags_print_what_php_prints() {
        use serde_json::json;
        // Expected: PHP 8.4.28 (serialize_precision -1) with Laravel 13's
        // `Illuminate\Support\Js`, on the same values (generators v0.12).
        let cases: Vec<(serde_json::Value, [&str; 6])> = vec![
            (
                json!("a/b <i>&'\"q\"</i> \u{e7}\u{11f} \u{1f600} \u{2028} \u{7f} \t\n"),
                [
                    "'a\\/b \\u003Ci\\u003E\\u0026\\u0027\\u0022q\\u0022\\u003C\\/i\\u003E \u{e7}\u{11f} \u{1f600} \\u2028 \u{7f} \\t\\n'",
                    "\"a\\/b <i>&'\\\"q\\\"<\\/i> \\u00e7\\u011f \\ud83d\\ude00 \\u2028 \u{7f} \\t\\n\"",
                    "\"a\\/b \\u003Ci\\u003E\\u0026\\u0027\\u0022q\\u0022\\u003C\\/i\\u003E \\u00e7\\u011f \\ud83d\\ude00 \\u2028 \u{7f} \\t\\n\"",
                    "\"a\\/b \\u003Ci\\u003E\\u0026\\u0027\\u0022q\\u0022\\u003C\\/i\\u003E \u{e7}\u{11f} \u{1f600} \\u2028 \u{7f} \\t\\n\"",
                    "\"a/b <i>&'\\\"q\\\"</i> \u{e7}\u{11f} \u{1f600} \u{2028} \u{7f} \\t\\n\"",
                    "\"a\\/b <i>&'\\\"q\\\"<\\/i> \\u00e7\\u011f \\ud83d\\ude00 \\u2028 \u{7f} \\t\\n\"",
                ],
            ),
            (
                json!([1, 2.5, 1.0, 1e25, -0.0, 0.1, 1e-7, true, null, "x"]),
                [
                    "JSON.parse('[1,2.5,1,1.0e+25,-0,0.1,1.0e-7,true,null,\\u0022x\\u0022]')",
                    "[1,2.5,1,1.0e+25,-0,0.1,1.0e-7,true,null,\"x\"]",
                    "[1,2.5,1,1.0e+25,-0,0.1,1.0e-7,true,null,\"x\"]",
                    "[1,2.5,1,1.0e+25,-0,0.1,1.0e-7,true,null,\"x\"]",
                    "[1,2.5,1,1.0e+25,-0,0.1,1.0e-7,true,null,\"x\"]",
                    "[1,2.5,1.0,1.0e+25,-0.0,0.1,1.0e-7,true,null,\"x\"]",
                ],
            ),
            (
                json!({"k": "v", "url": "http://h/p?a=1&b=2", "n": [], "o": {}, "deep": {"t": "<b>"}}),
                [
                    "JSON.parse('{\\u0022k\\u0022:\\u0022v\\u0022,\\u0022url\\u0022:\\u0022http:\\\\\\/\\\\\\/h\\\\\\/p?a=1\\\\u0026b=2\\u0022,\\u0022n\\u0022:[],\\u0022o\\u0022:{},\\u0022deep\\u0022:{\\u0022t\\u0022:\\u0022\\\\u003Cb\\\\u003E\\u0022}}')",
                    "{\"k\":\"v\",\"url\":\"http:\\/\\/h\\/p?a=1&b=2\",\"n\":[],\"o\":{},\"deep\":{\"t\":\"<b>\"}}",
                    "{\"k\":\"v\",\"url\":\"http:\\/\\/h\\/p?a=1\\u0026b=2\",\"n\":[],\"o\":{},\"deep\":{\"t\":\"\\u003Cb\\u003E\"}}",
                    "{\"k\":\"v\",\"url\":\"http:\\/\\/h\\/p?a=1\\u0026b=2\",\"n\":[],\"o\":{},\"deep\":{\"t\":\"\\u003Cb\\u003E\"}}",
                    "{\"k\":\"v\",\"url\":\"http://h/p?a=1&b=2\",\"n\":[],\"o\":{},\"deep\":{\"t\":\"<b>\"}}",
                    "{\"k\":\"v\",\"url\":\"http:\\/\\/h\\/p?a=1&b=2\",\"n\":[],\"o\":{},\"deep\":{\"t\":\"<b>\"}}",
                ],
            ),
            (
                json!([]),
                [
                    "[]",
                    "[]",
                    "[]",
                    "[]",
                    "[]",
                    "[]",
                ],
            ),
            (
                json!({}),
                [
                    "{}",
                    "{}",
                    "{}",
                    "{}",
                    "{}",
                    "{}",
                ],
            ),
            (
                json!(42),
                [
                    "42",
                    "42",
                    "42",
                    "42",
                    "42",
                    "42",
                ],
            ),
            (
                json!(0.1),
                [
                    "0.1",
                    "0.1",
                    "0.1",
                    "0.1",
                    "0.1",
                    "0.1",
                ],
            ),
            (
                json!(3.0),
                [
                    "3",
                    "3",
                    "3",
                    "3",
                    "3",
                    "3.0",
                ],
            ),
            (
                json!(true),
                [
                    "true",
                    "true",
                    "true",
                    "true",
                    "true",
                    "true",
                ],
            ),
            (
                json!(null),
                [
                    "null",
                    "null",
                    "null",
                    "null",
                    "null",
                    "null",
                ],
            ),
            (
                json!("it's"),
                [
                    "'it\\u0027s'",
                    "\"it's\"",
                    "\"it\\u0027s\"",
                    "\"it\\u0027s\"",
                    "\"it's\"",
                    "\"it's\"",
                ],
            ),
        ];
        let all = [
            0,
            JSON_BLADE,
            JSON_JS,
            JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_LINE_TERMINATORS,
            JSON_PRESERVE_ZERO_FRACTION,
        ];
        for (value, expected) in &cases {
            assert_eq!(js_from(value, Some(13)).unwrap(), expected[0], "Js::from({value})");
            for (i, f) in all.iter().enumerate() {
                assert_eq!(php_json_encode_flags(value, *f), expected[i + 1], "json_encode({value}, {f})");
            }
        }
    }

    #[test]
    fn json_identical_compares_like_php_arrays() {
        use serde_json::json;
        // A list and an object with the keys 0..n are the same PHP array.
        assert!(json_identical(&json!(["a", "b"]), &json!({"0": "a", "1": "b"})));
        // The keys' order matters, an integer isn't a float, "7" is the key 7.
        assert!(!json_identical(&json!({"x": 1, "y": 2}), &json!({"y": 2, "x": 1})));
        assert!(!json_identical(&json!({"n": 1}), &json!({"n": 1.0})));
        assert!(json_identical(&json!({"7": true}), &json!({"7": true})));
        assert!(!json_identical(&json!({"07": 1}), &json!({"7": 1})));
        assert!(json_identical(&json!({"tiers": [3, {"k": null}]}), &json!({"tiers": [3, {"k": null}]})));
        assert!(!json_identical(&json!("1"), &json!(1)));
        let column = |text: &str| PhpJson::read(text);
        assert!(json_same(&column(r#"{"a": [1]}"#), &PhpJson::from(json!({"a": [1]}))));
        assert!(!json_same(&column(r#"{"a": [1]}"#), &PhpJson::from(json!({"a": [2]}))));
        // The INF of a column is no zero.
        assert!(json_same(&column("[1e999]"), &column("[1e999]")));
        assert!(!json_same(&column("[1e999]"), &column("[0]")));
        assert!(json_same_opt(None, None));
        assert!(!json_same_opt(Some(&column("[]")), None));
    }

    #[test]
    fn locales_canonicalize_like_symfony() {
        assert_eq!(format_locale("en-us"), "en_US");
        assert_eq!(format_locale("zh-hans-tw"), "zh_Hans_TW");
        assert_eq!(format_locale("i-cherokee"), "cherokee");
        let parts = |region: Option<&str>| ("es".to_owned(), None, region.map(str::to_owned));
        assert_eq!(language_components_of("es-419", false), parts(None));
        assert_eq!(language_components_of("es-419", true), parts(Some("419")));
        assert_eq!(language_components_of("es-41", true), parts(None));
        assert_eq!(language_components_of("es-mx", true), parts(Some("MX")));
        assert_eq!(language_combinations("fr_Latn_FR"), vec!["fr_Latn_FR", "fr_Latn", "fr_FR", "fr"]);
    }

    #[test]
    fn int_casts_like_php() {
        // PHP 8.4's (int) of each string: a number that doesn't fit an int saturates to the
        // nearest end, written as an integer or as a float; an infinite one is 0.
        for (text, want) in [
            ("42", 42),
            ("  42abc", 42),
            ("4.9", 4),
            ("-4.9e1", -49),
            ("1e3", 1000),
            ("abc", 0),
            ("", 0),
            ("+7", 7),
            (".5", 0),
            ("9223372036854775807", i64::MAX),
            ("9223372036854775808", i64::MAX),
            ("-9223372036854775808", i64::MIN),
            ("-9223372036854775809", i64::MIN),
            ("99999999999999999999abc", i64::MAX),
            ("1e19", i64::MAX),
            ("-1e19", i64::MIN),
            ("1e30", i64::MAX),
            ("-1e30", i64::MIN),
            ("-1e19abc", i64::MIN),
            ("9.2233720368547758e18", i64::MAX),
            ("-9.2233720368547758e18", i64::MIN),
            ("1e1000", 0),
            ("-1e1000", 0),
            (" 42 ", 42),
            ("\t\n 42", 42),
            ("-0.5", 0),
            ("12.", 12),
            ("-12.", -12),
            ("1.5e3", 1500),
            (" 1e5abc", 100_000),
            ("12abc", 12),
            ("0x1A", 0),
            ("1_000", 1),
            ("1e", 1),
            ("-", 0),
            (".", 0),
            ("0000000000000000000001", 1),
        ] {
            assert_eq!(json_int(Value::String(text.into())).unwrap(), want, "{text}");
        }
        assert_eq!(json_int(serde_json::json!(3.99)).unwrap(), 3);
        assert_eq!(plain_text(serde_json::json!(1.5)), "1.5");
        assert_eq!(plain_text(serde_json::json!(0.1)), "0.1");
        assert_eq!(plain_text(serde_json::json!(1e20)), "1.0E+20");
        assert_eq!(plain_text(serde_json::json!(0.00001)), "1.0E-5");
        assert_eq!(plain_text(serde_json::json!(true)), "1");
        assert_eq!(json_text(serde_json::json!(true)).unwrap(), "1");
        for array in [serde_json::json!([]), serde_json::json!({"a": 1})] {
            let error = json_text(array).unwrap_err();
            let raised = error.downcast_ref::<Exception>().unwrap();
            assert_eq!((raised.classes[0], raised.message.as_str()), ("ErrorException", "Array to string conversion"));
        }
        assert_eq!(json_int(serde_json::json!(true)).unwrap(), 1);
        assert_eq!(json_int(serde_json::json!([])).unwrap(), 0);
        assert_eq!(json_int(serde_json::json!([0])).unwrap(), 1);
    }

    #[test]
    fn groups_and_sorts_like_laravel() {
        let rows = vec![(3_i64, 2_i64), (1, 9), (3, 1), (1, 1)];
        let g = group_by(rows.clone(), |r| json_finite(&r.0)).unwrap();
        assert_eq!(g, vec![(serde_json::json!(3), vec![(3, 2), (3, 1)]), (serde_json::json!(1), vec![(1, 9), (1, 1)])]);
        let g = group_by(vec![Some(1_i64), None, Some(1)], json_finite).unwrap();
        let error = group_by(vec![f64::INFINITY], json_finite).unwrap_err();
        crate::errors::guard_tests::assert_guard("group key", &error);
        assert_eq!(g[1].0, serde_json::json!(""));
        let s = sort_by_int(with_positions(vec![(1, 5_i64), (2, 3), (3, 5), (4, 1)]), |r| r.1);
        let keys: Vec<serde_json::Value> = s.iter().map(|(k, _)| k.clone()).collect();
        assert_eq!(keys, vec![serde_json::json!(3), serde_json::json!(1), serde_json::json!(0), serde_json::json!(2)]);
        assert!(random_pick::<i64>(&[]).is_err());
        for _ in 0..20 {
            assert!([4_i64, 5, 6].contains(&random_pick(&[4_i64, 5, 6]).unwrap()));
        }
    }

    #[test]
    fn password_info_reads_hashes_like_php() {
        let bcrypt = "$2y$12$L6Bc/AlTQHyd9liGgGEZyOFLPHNgyxeEPfgYfBCVxJ7JIlwxyVU3u";
        assert_eq!(password_info(bcrypt).unwrap(), Some(("bcrypt", Some(12))));
        assert_eq!(password_info(&bcrypt.replace("$2y$", "$2b$")).unwrap(), None);
        assert_eq!(password_info(&bcrypt[..59]).unwrap(), None);
        assert_eq!(password_info("$argon2id$v=19$m=65536,t=4,p=1$c2FsdA$aGFzaA").unwrap(), Some(("argon2id", None)));
        assert_eq!(password_info("quiet-please").unwrap(), None);
        assert_eq!(password_info("$").unwrap(), None);
        // PHP 8.3 takes any cost, or none (10); later versions don't call such a text a hash.
        let malformed = bcrypt.replace("$12$", "$xx$");
        let on = |php| crate::php_version::on(php, || password_info(&malformed));
        assert_eq!(on(&[83]).unwrap(), Some(("bcrypt", Some(10))));
        assert_eq!(on(&[84]).unwrap(), None);
        crate::errors::guard_tests::assert_guard("$2y$xx$", &on(&[83, 84]).unwrap_err());
    }

    #[test]
    fn unions_and_empties_like_php() {
        let a = serde_json::json!({"a": 1, "b": 2});
        let b = serde_json::json!({"b": 3, "c": 4});
        assert_eq!(json_union(a, b).unwrap(), serde_json::json!({"a": 1, "b": 2, "c": 4}));
        assert_eq!(json_union(serde_json::json!([1, 2]), serde_json::json!([9, 9, 3])).unwrap(), serde_json::json!([1, 2, 3]));
        assert!(json_union(serde_json::json!("x"), serde_json::json!([])).is_err());
        assert!(json_empty(serde_json::json!("0")));
        assert!(!json_empty(serde_json::json!("0.0")));
        assert!(in_array_strict(serde_json::json!("*"), serde_json::json!(["read", "*"])).unwrap());
        assert!(!in_array_strict(serde_json::json!(1), serde_json::json!([1.0])).unwrap());
        assert!(in_array_strict(serde_json::json!("x"), serde_json::json!("x")).is_err());
    }

    #[test]
    fn nested_array_writes_like_php() {
        let mut out = serde_json::json!([]);
        json_set(&mut out, vec![Some(serde_json::json!("tr")), Some(serde_json::json!("a"))], serde_json::json!(1)).unwrap();
        json_set(&mut out, vec![Some(serde_json::json!("tr")), Some(serde_json::json!("b"))], serde_json::json!(2)).unwrap();
        json_set(&mut out, vec![Some(serde_json::json!("en")), None], serde_json::json!("x")).unwrap();
        json_set(&mut out, vec![Some(serde_json::json!("en")), None], serde_json::json!("y")).unwrap();
        assert_eq!(out, serde_json::json!({"tr": {"a": 1, "b": 2}, "en": ["x", "y"]}));
        let mut list = serde_json::json!([]);
        json_set(&mut list, vec![Some(serde_json::json!("0"))], serde_json::json!("a")).unwrap();
        json_set(&mut list, vec![Some(serde_json::json!(5))], serde_json::json!("b")).unwrap();
        json_set(&mut list, vec![None], serde_json::json!("c")).unwrap();
        assert_eq!(list, serde_json::json!({"0": "a", "5": "b", "6": "c"}));
        let mut scalar = serde_json::json!("text");
        assert!(json_set(&mut scalar, vec![Some(serde_json::json!("k"))], serde_json::json!(1)).is_err());
    }

    #[test]
    fn collections_keep_keys_like_php() {
        let v = serde_json::json!(["a", "", "b", null, "c"]);
        assert_eq!(coll_filter(&v).unwrap(), serde_json::json!({"0": "a", "2": "b", "4": "c"}));
        assert_eq!(coll_values(&coll_filter(&v).unwrap()).unwrap(), serde_json::json!(["a", "b", "c"]));
        assert_eq!(coll_take(&v, 2).unwrap(), serde_json::json!(["a", ""]));
        assert_eq!(coll_take(&v, -2).unwrap(), serde_json::json!({"3": null, "4": "c"}));
        assert_eq!(coll_count(&v).unwrap(), 5);
        let keyed = php_keyed(vec![(serde_json::json!("7"), 1), (serde_json::json!("x"), 2), (serde_json::json!(7), 3)]).unwrap();
        assert_eq!(keyed, vec![(serde_json::json!(7), 3), (serde_json::json!("x"), 2)]);
        assert_eq!(keyed_get(&keyed, serde_json::json!("7")).unwrap(), Some(3));
        assert_eq!(keyed_get(&keyed, serde_json::json!("07")).unwrap(), None);
        assert_eq!(json_get_key(serde_json::json!({"tr": "Ad"}), serde_json::json!("en")).unwrap(), Value::Null);
        assert!(json_index(serde_json::json!({"tr": "Ad"}), serde_json::json!("en")).is_err());
        assert_eq!(json_index(serde_json::json!(["a", "b"]), serde_json::json!("1")).unwrap(), serde_json::json!("b"));
    }

    #[test]
    fn date_texts_like_eloquent() {
        let utc = laravel::time::tz::TimeZone::UTC;
        let at = |t: &str| date_from_text_in(t.to_owned(), &utc).ok().map(|ts| ts.to_string());
        assert_eq!(at("2030-01-02").as_deref(), Some("2030-01-02T00:00:00Z"));
        assert_eq!(at("2030-01-02 03:04:05").as_deref(), Some("2030-01-02T03:04:05Z"));
        assert_eq!(at("2030-01-02T03:04").as_deref(), Some("2030-01-02T03:04:00Z"));
        assert_eq!(at("2030-01-02T03:04:05.123+03:00").as_deref(), Some("2030-01-02T03:04:05Z"));
        for (text, stored) in [
            ("2026-1-5", "2026-01-05T00:00:00Z"),
            ("2026/12/31", "2026-12-31T00:00:00Z"),
            ("12/31/2026", "2026-12-31T00:00:00Z"),
            ("01/02/2026", "2026-01-02T00:00:00Z"),
            ("31.12.2026", "2026-12-31T00:00:00Z"),
            ("31-12-2026", "2026-12-31T00:00:00Z"),
            ("20261231", "1970-08-23T12:07:11Z"),
            ("31 December 2026", "2026-12-31T00:00:00Z"),
            ("December 31, 2026", "2026-12-31T00:00:00Z"),
            ("31 Dec 2026 10:30 PM", "2026-12-31T22:30:00Z"),
            ("Thu, 31 Dec 2026 12:01 AM UTC", "2026-12-31T00:01:00Z"),
            ("Thursday, December 31, 2026", "2026-12-31T00:00:00Z"),
            ("2026-12-31T10:30Z", "2026-12-31T10:30:00Z"),
            ("2026-12-31T10:30:45.123456+03:00", "2026-12-31T10:30:45Z"),
            ("2026-12-31 10:30 UTC", "2026-12-31T10:30:00Z"),
            ("2026-12-31 24:00", "2027-01-01T00:00:00Z"),
            (" 2026-12-31 ", "2026-12-31T00:00:00Z"),
        ] {
            assert_eq!(at(text).as_deref(), Some(stored), "{text}");
        }
        for text in ["2026-12-31 +1 day", "@123", "2026W53", "2026-12-31 10:30 Europe/Berlin", "2026-12-31 10:30 CET", "first day of December 2026", "12/31/26"] {
            assert_eq!(date_from_text_in(text.into(), &utc).unwrap_err().status().as_u16(), 501, "{text}");
        }
        assert_eq!(at("tomorrow"), None);
        assert_eq!(at("2030-02-30"), None);
        assert!(date_from_text_in(String::new(), &utc).is_err());
        assert_eq!(wall_text(date_from_text("2030-01-02 03:04:05".to_owned()).unwrap()), "2030-01-02 03:04:05");
        assert_eq!(wall_text(date_from_text("1969-12-31".to_owned()).unwrap()), "1969-12-31 00:00:00");
    }

    #[test]
    fn mb_substr_like_php() {
        assert_eq!(super::mb_substr("h\u{e9}llo w\u{f6}rld", 0, Some(5)), "h\u{e9}llo");
        assert_eq!(super::mb_substr("abc", -2, None), "bc");
        assert_eq!(super::mb_substr("abc", 1, Some(-1)), "b");
        assert_eq!(super::mb_substr("abc", 5, None), "");
        assert_eq!(super::mb_substr("abc", -5, Some(2)), "ab");
        assert_eq!(super::mb_substr("abc", 0, Some(-5)), "");
        assert_eq!(super::mb_substr("abc", 3, Some(1)), "");
    }

    #[test]
    fn input_filled_like_php() {
        use serde_json::json;
        for (v, filled) in [
            (json!(null), false),
            (json!(""), false),
            (json!(" \t\n\r\u{b}\0"), false),
            (json!("\u{a0}"), true),
            (json!("0"), true),
            (json!(0), true),
            (json!(false), true),
            (json!([]), true),
        ] {
            assert_eq!(super::input_filled(Some(v.clone())), filled, "{v}");
        }
        assert!(!super::input_filled(None));
    }

    #[test]
    fn input_integer_like_php() {
        use serde_json::json;
        let input_integer = |v, default| super::input_integer(v, default).unwrap();
        assert_eq!(input_integer(None, 7), 7);
        assert_eq!(input_integer(Some(json!(null)), 7), 0);
        assert_eq!(input_integer(Some(json!(" 12abc")), 7), 12);
        assert_eq!(input_integer(Some(json!("1e3")), 7), 1000);
        assert_eq!(input_integer(Some(json!("-4.9")), 7), -4);
        assert_eq!(input_integer(Some(json!("-1e30")), 7), i64::MIN);
        assert_eq!(input_integer(Some(json!("1e30")), 7), i64::MAX);
        assert_eq!(input_integer(Some(json!("12.")), 7), 12);
        assert_eq!(input_integer(Some(json!([null])), 7), 1);
        assert_eq!(input_integer(Some(json!(2.7)), 7), 2);
        assert_eq!(input_integer(Some(json!(true)), 7), 1);
    }
}

#[cfg(test)]
pub(crate) mod cache_control_tests {
    use super::*;

    /// php/tests/fixtures/cache-control.json, which PHP wrote (the example app's
    /// `CacheControlTest`): the cache headers Laravel sends, as (case, the headers the app set,
    /// the request's protocol, HTTPS, its `User-Agent`, whether the exception handler rendered an
    /// error page, status, `Cache-Control`, `Pragma`, `Expires`; `""`: none).
    #[allow(clippy::type_complexity)]
    pub(crate) const CACHE_CONTROL_CASES: &[(&str, &[(&str, &str)], &str, bool, &str, bool, u16, &str, &str, &str)] = &[
        ("a page", &[], "HTTP/1.1", false, "", false, 200, "no-cache, private", "", ""),
        ("JSON", &[], "HTTP/1.1", false, "", false, 200, "no-cache, private", "", ""),
        ("a redirect", &[], "HTTP/1.1", false, "", false, 302, "no-cache, private", "", ""),
        ("no content", &[], "HTTP/1.1", false, "", false, 204, "no-cache, private", "", ""),
        ("a HEAD request", &[], "HTTP/1.1", false, "", false, 200, "no-cache, private", "", ""),
        ("a validation error", &[], "HTTP/1.1", false, "", false, 422, "no-cache, private", "", ""),
        ("an unauthenticated request", &[], "HTTP/1.1", false, "", false, 401, "no-cache, private", "", ""),
        ("abort(404), HTML", &[], "HTTP/1.1", false, "", true, 404, "no-cache, private", "", ""),
        ("own Cache-Control 0", &[("Cache-Control", "public, max-age=60")], "HTTP/1.1", false, "", false, 200, "max-age=60, public", "", ""),
        ("own Cache-Control 1", &[("Cache-Control", "max-age=60")], "HTTP/1.1", false, "", false, 200, "max-age=60, private", "", ""),
        ("own Cache-Control 2", &[("Cache-Control", "s-maxage=60")], "HTTP/1.1", false, "", false, 200, "s-maxage=60", "", ""),
        ("own Cache-Control 3", &[("Cache-Control", "no-store")], "HTTP/1.1", false, "", false, 200, "no-store, private", "", ""),
        ("own Cache-Control 4", &[("Cache-Control", "private")], "HTTP/1.1", false, "", false, 200, "private", "", ""),
        ("own Cache-Control 5", &[("Cache-Control", "no-cache")], "HTTP/1.1", false, "", false, 200, "no-cache, private", "", ""),
        ("own Cache-Control 6", &[("Cache-Control", "public")], "HTTP/1.1", false, "", false, 200, "public", "", ""),
        ("own Cache-Control 7", &[("Cache-Control", "MAX-AGE=60, Public")], "HTTP/1.1", false, "", false, 200, "max-age=60, public", "", ""),
        ("own Cache-Control 8", &[("Cache-Control", "must-revalidate, max-age=0")], "HTTP/1.1", false, "", false, 200, "max-age=0, must-revalidate, private", "", ""),
        ("own Cache-Control 9", &[("Cache-Control", "max-age=60, s-maxage=120")], "HTTP/1.1", false, "", false, 200, "max-age=60, s-maxage=120", "", ""),
        ("own Cache-Control 10", &[("Cache-Control", "no-cache=\"Set-Cookie\", max-age=0")], "HTTP/1.1", false, "", false, 200, "max-age=0, no-cache=Set-Cookie, private", "", ""),
        ("own Cache-Control 11", &[("Cache-Control", "  max-age = 60 ,  no-transform  ")], "HTTP/1.1", false, "", false, 200, "max-age=60, no-transform, private", "", ""),
        ("own Cache-Control 12", &[("Cache-Control", "max-age=60, max-age=120")], "HTTP/1.1", false, "", false, 200, "max-age=120, private", "", ""),
        ("own Cache-Control 13", &[("Cache-Control", "")], "HTTP/1.1", false, "", false, 200, "no-cache, private", "", ""),
        ("Expires", &[("Expires", "Thu, 01 Jan 2099 00:00:00 GMT")], "HTTP/1.1", false, "", false, 200, "private, must-revalidate", "", "Thu, 01 Jan 2099 00:00:00 GMT"),
        ("Last-Modified", &[("Last-Modified", "Thu, 01 Jan 2099 00:00:00 GMT")], "HTTP/1.1", false, "", false, 200, "private, must-revalidate", "", ""),
        ("ETag", &[("ETag", "\"v1\"")], "HTTP/1.1", false, "", false, 200, "no-cache, private", "", ""),
        ("max-age and Expires", &[("Cache-Control", "max-age=60"), ("Expires", "Thu, 01 Jan 2099 00:00:00 GMT")], "HTTP/1.1", false, "", false, 200, "max-age=60, private", "", "Thu, 01 Jan 2099 00:00:00 GMT"),
        ("a cookie", &[], "HTTP/1.1", false, "", false, 200, "no-cache, private", "", ""),
        ("the session cookie", &[], "HTTP/1.1", false, "", false, 200, "no-cache, private", "", ""),
        ("HTTP/1.0", &[], "HTTP/1.0", false, "", false, 200, "private, must-revalidate", "no-cache", "-1"),
        ("HTTP/1.0 with own max-age", &[("Cache-Control", "max-age=60")], "HTTP/1.0", false, "", false, 200, "max-age=60, private", "", ""),
        ("HTTP/1.0 with own no-cache", &[("Cache-Control", "no-cache")], "HTTP/1.0", false, "", false, 200, "no-cache, private", "no-cache", "-1"),
        ("an attachment for MSIE 8 over HTTP", &[("Content-Disposition", "attachment; filename=a.txt")], "HTTP/1.1", false, "Mozilla/4.0 (compatible; MSIE 8.0; Windows NT 6.1)", false, 200, "no-cache, private", "", ""),
        ("an attachment for MSIE 8 over HTTPS", &[("Content-Disposition", "attachment; filename=a.txt")], "HTTP/1.1", true, "Mozilla/4.0 (compatible; MSIE 8.0; Windows NT 6.1)", false, 200, "", "", ""),
        ("an attachment for MSIE 9 over HTTPS", &[("Content-Disposition", "attachment; filename=a.txt")], "HTTP/1.1", true, "Mozilla/5.0 (compatible; MSIE 9.0; Windows NT 6.1)", false, 200, "no-cache, private", "", ""),
        ("abort(404), HTML, HTTP/1.0", &[], "HTTP/1.0", false, "", true, 404, "no-cache, private", "no-cache", "-1"),
        ("abort(404), JSON, HTTP/1.0", &[], "HTTP/1.0", false, "", false, 404, "private, must-revalidate", "no-cache", "-1"),
    ];

    /// The case that answers another `Cache-Control` where the app's symfony/http-foundation is one
    /// of [`ATTACHMENT_STAYS_PRIVATE`]'s (the table's `cache_control_since`).
    const CACHE_CONTROL_SINCE: (&str, &str) = ("an attachment for MSIE 8 over HTTPS", "private");

    #[test]
    fn an_empty_answer_has_no_content_type() {
        use laravel::http::header;
        for (status, kept) in [(200, true), (201, true), (204, false), (304, false), (404, true)] {
            let mut headers = laravel::http::HeaderMap::new();
            headers.insert(header::CONTENT_TYPE, "application/json".parse().unwrap());
            php_empty_headers(status, &mut headers);
            assert_eq!(headers.contains_key(header::CONTENT_TYPE), kept, "{status}");
        }
    }

    /// Each case's headers from what the app set: [`cache_headers_of`] gives PHP's
    /// `Cache-Control`, `Pragma` and `Expires`, after [`page_cache_control`] for an error page.
    #[test]
    fn the_cache_headers_are_phps() {
        for stays_private in [false, true] {
            the_cache_headers_are_phps_with(stays_private);
        }
    }

    fn the_cache_headers_are_phps_with(stays_private: bool) {
        for &(name, sets, protocol, https, user_agent, error_page, _, cache_control, pragma, expires) in CACHE_CONTROL_CASES {
            let cache_control = match CACHE_CONTROL_SINCE {
                (case, since) if stays_private && case == name => since,
                _ => cache_control,
            };
            let mut headers = laravel::http::HeaderMap::new();
            for &(header, value) in sets {
                headers.insert(
                    laravel::http::header::HeaderName::from_bytes(header.as_bytes()).unwrap(),
                    laravel::http::HeaderValue::from_str(value).unwrap(),
                );
            }
            if error_page {
                page_cache_control(&mut headers);
            }
            cache_headers_of(&mut headers, protocol == "HTTP/1.0", https, user_agent, stays_private);
            let header = |h: &str| {
                headers
                    .get(h)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_owned()
            };
            assert_eq!(header("cache-control"), cache_control, "{name}");
            assert_eq!(header("pragma"), pragma, "{name}");
            assert_eq!(header("expires"), expires, "{name}");
        }
    }
}

#[cfg(test)]
pub(crate) mod secure_casts_tests {
    use super::*;

    /// php/tests/fixtures/secure-casts.json's app key (a public TEST-ONLY key), which PHP wrote
    /// the rows below with (the example app's `SecureCastsTest`, Laravel 13 and 12).
    pub(crate) const SECURE_CASTS_KEY: &str = "base64:47muhs0NejadnbKusHesu9998NspJaGB54QRh/0QRvo=";

    /// The table's `encrypted` rows: what Eloquent's `encrypted` cast stored in a text column
    /// and what it reads from a stored text: (case, the stored text, the plaintext, or the
    /// message of PHP's `DecryptException`).
    pub(crate) const ENCRYPTED_CASES: &[(&str, &str, &str, &str)] = &[
        ("encrypted: text", "eyJpdiI6IjlUckhFWWluL2c5allRYXRJcjI4QlE9PSIsInZhbHVlIjoicytmcUhvWGpiT3R2SXgwbnYva0F2Zz09IiwibWFjIjoiM2FmOTIwNWQ1OGYwMmM1NzZiNzFmMDViMmRmM2I0YzBkNDliMWMwZGQ0NTVmMDc4OTVmYTg3MGIxZWE0MzZiYiIsInRhZyI6IiJ9", "a secret note", ""),
        ("encrypted: empty text", "eyJpdiI6Ikc5UmxGTEZlMjlxTzhxYUdYZ3NpcEE9PSIsInZhbHVlIjoiSk0xeHJ2eGk3aDNLQnZLOTNaNWFmQT09IiwibWFjIjoiNGRkOTI1YmNkZTgyYTkyODk3YzNkOGY4NWI5NmRlNTdlMTRkMmJhNjNlNjg2N2E0ZjM2NzY3MzJhNGY4ZThjYiIsInRhZyI6IiJ9", "", ""),
        ("encrypted: unicode and slashes", "eyJpdiI6InYxTXVWTmtJREdnOFJUc055Q2NCN1E9PSIsInZhbHVlIjoiQWFYWTlxaUtjNlJZcmFvUlFZcXo4L3dqc25URE5wdzcyOWV3SkhMc214ND0iLCJtYWMiOiI1YWJiYWM5NjY5MTk4OTQ2MjkwZTA3NThlZjk0YTg5OTA3NmJiYjgzYjc1ZjdmNjk2MTllOGRmZDhmYWMxYjgxIiwidGFnIjoiIn0=", "\u{e7}\u{11f}\u{fc} \u{6771}\u{4eac} a/b \u{20ac}", ""),
        ("encrypted: integer", "eyJpdiI6Im45Yk4rOFdncUNkTzk1QjYyb1NkY1E9PSIsInZhbHVlIjoicGw5Zzd0anQxYzQwNFduTlhzR05kZz09IiwibWFjIjoiOWY1NTdiMjlhZDZkYjgxN2ZhMTE0N2FiODE3MjEzNWJjMTEyZGFiZDgwN2M5MzkxOGZiM2JlYTNhYzljOTU3YiIsInRhZyI6IiJ9", "42", ""),
        ("encrypted: another key's payload", "eyJpdiI6IlJhZVRDRWhsWEdsUFlkdWZiMTcyd1E9PSIsInZhbHVlIjoiRWx4OUd3dFpwQ2VTTXg1QmtlVi9CQT09IiwibWFjIjoiNjUyZWQ0MmY4NGVhNWQzMWQ4NGYwMjUyOTgyMTRjNTc5Y2JmZTg2ZjAwNThiZWE3YWI5ZDQ1NzliZGZkODdlZSIsInRhZyI6IiJ9", "", "The MAC is invalid."),
        ("encrypted: plaintext", "{\"a\":1}", "", "The payload is invalid."),
        ("encrypted: a payload of non-JSON text", "eyJpdiI6ImdYSC9ZYTF6R0RhUUs5TnNLR2ZGM2c9PSIsInZhbHVlIjoiWjQ2UFJWR2hTc09YVTNJNCtOcWN3UT09IiwibWFjIjoiMDIwNzZmZTlkNzQ0ZWYwOWU0MWU4ZWUzZGUxMzZlMzc4OThiOTdjZTIyM2IzNDdmYzM3ODk1N2UzOWJjYTc3YiIsInRhZyI6IiJ9", "not json", ""),
        ("encrypted: a payload of a JSON scalar", "eyJpdiI6IlNUTWw5TTI0ejVzN1Y5dm9GQjE0dGc9PSIsInZhbHVlIjoiTHphQ3ZTMzZqOElBbU9vL3JOd3Y3UT09IiwibWFjIjoiMGFmMmE0OGQ4MDc2ZGJmNjdkYzU3NGUxZmFhODU4YjcxZGVmY2Y3N2E4MTkyYjQwMGY4YmU3OTg1ZGNiMWI5ZCIsInRhZyI6IiJ9", "\"one\"", ""),
    ];

    /// The table's `hashed` rows with a text given (`BCRYPT_ROUNDS=4`): (case, the value set,
    /// the text PHP stored, whether it is the value as it was given, the message of PHP's
    /// `RuntimeException`; `""`: none).
    pub(crate) const HASHED_CASES: &[(&str, &str, &str, bool, &str)] = &[
        ("hashed: text", "correct horse", "$2y$04$sYPRp0L75v7aI0Hay8/04./sYjhpyZKFAaT3gJ.nKqoep0PsXlnJe", false, ""),
        ("hashed: empty text", "", "$2y$04$e89PEdgQBrgxp6E7VoeJyOHdOZD6V79E.BJBcw.mAoNNbHoaScMw6", false, ""),
        ("hashed: 73 bytes", "ppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppppp", "$2y$04$.FIrjPq0h8LYfNtAuMZ8cuZD97j6YCvPD79FjgO9xHf1qY1PdyVO2", false, ""),
        ("hashed: NUL byte", "a\u{0}b", "", false, "Bcrypt hashing not supported."),
        ("hashed: bcrypt hash, cost 4", "$2y$04$wmrCuu6ggJnoSX6lICd6GOmmbH/T.bXZcrZHXbZRo6BhWiLbFKTsS", "$2y$04$wmrCuu6ggJnoSX6lICd6GOmmbH/T.bXZcrZHXbZRo6BhWiLbFKTsS", true, ""),
        ("hashed: bcrypt hash, cost 10", "$2y$10$Svd25KCLefezkE9Fgs3mDun2pxsDRgs4zqCFEiYph3yCx1DrfWz5m", "", false, "Could not verify the hashed value's configuration."),
        ("hashed: $2a$ hash", "$2a$04$abcdefghijklmnopqrstuuMBtpUPnyEJQ6cUjzr6DGG8m4LjATsnu", "$2y$04$Yj0Pr/R7BsapmiSsQr9GZum0jnLp/XRpRDgjZ5WHjcXfFRatgeOjS", false, ""),
        ("hashed: argon2id hash", "$argon2id$v=19$m=65536,t=4,p=1$c29tZXNhbHQ$RdescudvJCsgt3ub+b+dWRWJTmaaJObG", "", false, "Could not verify the hashed value's configuration."),
    ];

    fn app() -> laravel::Application {
        crate::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_envs([
                ("APP_KEY", SECURE_CASTS_KEY),
                ("APP_PREVIOUS_KEYS", ""),
                ("APP_CIPHER", "AES-256-CBC"),
                ("BCRYPT_ROUNDS", "4"),
                ("COGNATE_BRIDGE_URL", "http://127.0.0.1:9"),
                ("QUEUE_CONNECTION", "sync"),
                ("CACHE_STORE", "memory"),
                ("SESSION_DRIVER", "memory"),
            ])
            .create()
    }

    /// [`decrypt`] reads what PHP's `encrypted` cast stored: its plaintext, or PHP's
    /// `DecryptException` with PHP's message; [`encrypt`]'s payload reads back as its text.
    #[tokio::test]
    async fn the_encrypted_cast_reads_phps_rows() {
        app()
            .scope(async || {
                for &(name, stored, plain, thrown) in ENCRYPTED_CASES {
                    match decrypt(stored.to_owned()) {
                        Ok(v) => assert!(thrown.is_empty() && v == plain, "{name}: {v:?}"),
                        Err(e) => {
                            let e = crate::errors::Exception::of(&e);
                            assert!(
                                e.is("Illuminate\\Contracts\\Encryption\\DecryptException") && e.message == thrown,
                                "{name}: {e:?}"
                            );
                        }
                    }
                    if thrown.is_empty() {
                        let payload = encrypt(plain.to_owned()).unwrap();
                        assert_ne!(payload, stored, "{name}: a fresh IV each time");
                        assert_eq!(decrypt(payload).unwrap(), plain, "{name}");
                    }
                }
            })
            .await;
    }

    /// [`hashed_cast`] keeps, refuses and hashes each value as PHP's `hashed` cast did; PHP's
    /// hashes check against the value given. A value past bcrypt's 72 bytes, which PHP hashes
    /// (bcrypt reads the first 72) and Laravel Rust's `make()` refuses, answers 501.
    #[tokio::test]
    async fn the_hashed_cast_writes_phps_rows() {
        app()
            .scope(async || {
                for &(name, given, stored, kept, thrown) in HASHED_CASES {
                    let got = hashed_cast(given).await;
                    if given.len() > 72 && password_info(given).unwrap().is_none() {
                        crate::errors::guard_tests::assert_guard(name, &got.unwrap_err());
                        continue;
                    }
                    if !thrown.is_empty() {
                        let e = crate::errors::Exception::of(&got.unwrap_err());
                        assert!(e.is("RuntimeException") && e.message == thrown, "{name}: {e:?}");
                        continue;
                    }
                    let got = got.unwrap();
                    if kept {
                        assert_eq!(got.as_str(), given, "{name}");
                        continue;
                    }
                    assert!(got.as_str().starts_with("$2y$04$"), "{name}");
                    assert!(laravel::hash::check(given, got.as_str()).await, "{name}");
                    assert!(laravel::hash::check(given, stored).await, "{name}: PHP's hash");
                }
            })
            .await;
    }
}

#[cfg(test)]
pub(crate) mod date_changes_tests {
    use super::*;

    /// php/tests/fixtures/date-changes.json's change rows of a `datetime` column, which PHP wrote
    /// (the example app's `DateChangesTest`, Laravel 13 and 12; `update()`, while `save()` and
    /// the `immutable_datetime` and `created_at` columns decide each case the same): (the app's
    /// zone, case, the text the row held (`""`: null), how the value is given (`carbon`, `text`,
    /// `null`, `read`: the value the model read), the value (a Carbon as its point in time),
    /// the zone of a Carbon given, whether PHP wrote the row).
    pub(crate) const DATE_CHANGES_CASES: &[(&str, &str, &str, &str, &str, &str, bool)] = &[
        ("UTC", "the same value", "2026-01-02 03:04:05", "carbon", "2026-01-02T03:04:05.000000+00:00", "UTC", false),
        ("UTC", "the same second, half a second later", "2026-01-02 03:04:05", "carbon", "2026-01-02T03:04:05.500000+00:00", "UTC", false),
        ("UTC", "the same second, 999999 microseconds later", "2026-01-02 03:04:05", "carbon", "2026-01-02T03:04:05.999999+00:00", "UTC", false),
        ("UTC", "the next second", "2026-01-02 03:04:05", "carbon", "2026-01-02T03:04:06.000000+00:00", "UTC", true),
        ("UTC", "the second before", "2026-01-02 03:04:05", "carbon", "2026-01-02T03:04:04.999999+00:00", "UTC", true),
        ("UTC", "null to a value", "", "carbon", "2026-01-02T03:04:05.000000+00:00", "UTC", true),
        ("UTC", "a value to null", "2026-01-02 03:04:05", "null", "", "", true),
        ("UTC", "null to null", "", "null", "", "", false),
        ("UTC", "the same value as Y-m-d H:i:s text", "2026-01-02 03:04:05", "text", "2026-01-02 03:04:05", "", false),
        ("UTC", "the same second as ISO 8601 text", "2026-01-02 03:04:05", "text", "2026-01-02T03:04:05.500000Z", "", false),
        ("UTC", "midnight as Y-m-d text", "2026-01-02 00:00:00", "text", "2026-01-02", "", false),
        ("UTC", "the value the model read", "2026-01-02 03:04:05", "read", "", "", false),
        ("Europe/Berlin", "the same wall time on both sides of the autumn fold", "2026-10-25 02:30:00", "carbon", "2026-10-25T01:30:00.000000+00:00", "Europe/Berlin", false),
        ("Europe/Berlin", "the same point in time as a Carbon in UTC", "2026-01-02 03:04:05", "carbon", "2026-01-02T02:04:05.000000+00:00", "UTC", true),
        ("Europe/Berlin", "the same second in the app's zone, half a second later", "2026-01-02 03:04:05", "carbon", "2026-01-02T02:04:05.500000+00:00", "Europe/Berlin", false),
    ];

    /// The text a row holds as the generated code reads it: the app zone's wall clock.
    fn held(
        text: &str,
        tz: &laravel::time::tz::TimeZone,
    ) -> Option<laravel::time::Timestamp> {
        (!text.is_empty()).then(|| crate::clock::from_db_text_in(text, tz).unwrap().at())
    }

    /// [`time_changed_opt`] (and [`time_changed`] of two times) decides each row as PHP's change
    /// check did, in the row's app zone, for the value as the generated code writes it
    /// (`crate::clock::db_time`) and as it was given, with its fraction. A Carbon given in another
    /// zone than the app's is skipped: no translated path makes one (PHP compares that Carbon's own
    /// wall clock).
    #[test]
    fn the_change_check_of_a_date_is_phps() {
        let (mut checked, mut skipped) = (0, 0);
        for &(zone, name, stored, kind, value, given_zone, written) in DATE_CHANGES_CASES {
            if kind == "carbon" && given_zone != zone {
                skipped += 1;
                continue;
            }
            let tz = laravel::time::tz::TimeZone::get(zone).unwrap();
            let was = held(stored, &tz);
            let given = match kind {
                "carbon" => Some(value.parse::<laravel::time::Timestamp>().unwrap()),
                "text" => Some(date_from_text_in(value.to_owned(), &tz).unwrap()),
                "null" => None,
                _ => was,
            };
            let writes = given.map(|at| crate::clock::db_time(at).at());
            assert_eq!(time_changed_opt_in(writes, was, &tz), written, "{zone} {name}");
            assert_eq!(
                time_changed_opt_in(given, was, &tz),
                written,
                "{zone} {name}: with its fraction"
            );
            if let (Some(given), Some(was)) = (given, was) {
                assert_eq!(time_changed_in(given, was, &tz), written, "{zone} {name}");
            }
            checked += 1;
        }
        assert_eq!((checked, skipped), (14, 1));
    }
}

/// mb-case: `mb_strtolower()` as PHP answers it, on every text of php/tests/fixtures/mb-case.json
/// (PHP wrote and confirmed the table on each version it names): Unicode's full lowercase mapping
/// with no language's rules, and from PHP 8.3 the final-sigma rule, which mbstring applies 64 code
/// points at a time. cognate-gen's tests keep the digests mb-case.json's.
#[cfg(test)]
mod mb_case_tests {
    /// mb-case.json's generated texts: the seed of php/tests/fixtures/mb-case-texts.php's
    /// xorshift32 and how many texts it makes.
    const MB_CASE_SEED: u32 = 2463534242;
    const MB_CASE_COUNT: usize = 300;

    /// The FNV-1a 64 of every text of mb-case.json (its rows, then its generated rows), each
    /// followed by a zero byte: `texts()` rebuilds exactly those texts.
    const MB_CASE_TEXTS_DIGEST: &str = "4c2d9c8ba5b7cd56";

    /// The FNV-1a 64 of PHP's answer to each text, in the same order.
    const MB_CASE_LOWER_DIGESTS: &[&str] = &[
        "1ebcceaeabfb2afe",
        "0acf8507b7236347",
        "0c8245e77cfd65ae",
        "9c381b7f405e04b7",
        "0c7cb345e211ba7e",
        "66e9325d46c8b299",
        "75e3755de0f61c67",
        "867ed83d9a949d0e",
        "60502a3ec1b6fd62",
        "bf8f72664085e216",
        "d85b90f59514b54e",
        "436052181662135e",
        "895512a9997d0a8d",
        "9d7a1ecf4a4c6dfc",
        "a694b57f46b7cc8f",
        "9759fc86e74c95df",
        "4f5c020a71cdade1",
        "a971475ac45a9147",
        "9b77ea929c256bc8",
        "b3c0fa3d0d84731c",
        "950affa1bc633d08",
        "e71fa2190541574b",
        "cbf29ce484222325",
        "66df25f3df0ad5a2",
        "1aa81ec237145c05",
        "85eaf96d1c804b71",
        "11901675d5ab08af",
        "ef2787014550d3bf",
        "69c43989d65722b4",
        "d9680aa6e39c0452",
        "ce97788b69b1bba8",
        "3b35a7f002f15bc8",
        "8bb0927c4d53bbcb",
        "244a82dec7bae999",
        "c0ee78f80ea8b65d",
        "a1cd2d91a2486472",
        "6402d7163acb8b61",
        "8c42bf209e5ff32a",
        "fb7921d697fa1f8a",
        "81650d6baded88be",
        "2c84fec41539abd1",
        "fdc77f814b65caee",
        "017dbc1ded37e68b",
        "c833c699c252cc93",
        "0dd6fb1d20b6ef88",
        "9ab31142ea4cf9b5",
        "4467427633f90b1c",
        "7fee70387dd7f1a4",
        "7762fa0e3fbd5517",
        "5edeef27c2f83596",
        "c7c6aab319c6dd39",
        "91b131a2aff296bd",
        "4118f71268aae2b2",
        "10300e1ca3e5138d",
        "612ac3dc81b1ef3e",
        "7c03793efa98a9f6",
        "1163c4271b28b2be",
        "3b4d7cf00305a498",
        "dce0b5aa0e3d270f",
        "44107eabce91d456",
        "441423abce95228c",
        "b4133abe291eff0b",
        "4f058f326257c39d",
        "a1d68a91a24fa3fe",
        "2aabac13c9adabe1",
        "ddc8e5658ecce6b1",
        "ddc540658ec9987b",
        "82452379b22319fe",
        "dd80b8e726aa0efe",
        "8155426bade1229a",
        "6baf01898257fe01",
        "d78550451a4cb59c",
        "d788f5451a5003d2",
        "b186e77d9a5d1b69",
        "40f7fe8718a7966e",
        "5aaeda6b0eda9881",
        "70e2ce9182fdb0ee",
        "e63b5b3b336f2fb1",
        "cfce311c12805408",
        "d287bd5755d6ed9d",
        "114b34c0989ab0b2",
        "9f5e7e80f3cf3533",
        "fe8043adcef80400",
        "bd4784440dc7720d",
        "e53a17f691d1c0d3",
        "dd255178f2d61d9b",
        "65edb4eee668e20f",
        "f617bd311e1a4051",
        "a2c03ffbc980e6e5",
        "6fed861c657ea8a0",
        "733d34bdfb5afd7f",
        "e8a986f6130232ca",
        "65982434a726342d",
        "cc84d42c04106682",
        "21fdecbf31dfae46",
        "c1ed213b65735656",
        "265d32bceab7d046",
        "29aa39529c844721",
        "f25b0e01090a885e",
        "7cd6161d4cec833e",
        "8e579e65e51e91e1",
        "e50a14ae85d22cb0",
        "31b5efe9a9c42568",
        "b7802f7f0a769034",
        "50a5d302b7383e45",
        "77827424f564ea71",
        "34ba79ab8a4e5e20",
        "5e401999db739424",
        "2e76bc9c34d38dc4",
        "e7ee3b98040bfb88",
        "2f7833786c73b7b6",
        "cc2dd3150a94d889",
        "7309656be64644e2",
        "e84824e94d9cc875",
        "23bc4f2108d38619",
        "68e3e10aa2074be8",
        "f9cc7fa577fb4c41",
        "4853c9bbe995f6f3",
        "6bf17ac8e49b8c5b",
        "2c3e11bc729e400d",
        "4242054b5412693b",
        "df9ffa9dbbd31c29",
        "a3e87c657e78368e",
        "14f4bc3786858351",
        "587c5d852b0b16b0",
        "3447f462593c9647",
        "be864ac030eaed99",
        "6b83e6f4ec9459af",
        "9120a1da40fe3dc8",
        "f6bf5527ab5916fb",
        "c2bb1242c1e7cfc3",
        "eec5299933a50e94",
        "e2bef1aebf611112",
        "6e8942d73949cdb6",
        "75c33dc2f8204e9e",
        "0f703960bd2f50fc",
        "17b6e5b6efbf4f01",
        "57a5f65c07fd0601",
        "80cc1d1c53b251b3",
        "c5ce9f91758820ec",
        "ce6d12927dabeba0",
        "10ec786a9f621ee0",
        "c8909e31c306aec1",
        "de115805c9158759",
        "d512302c8f649c57",
        "77151e4895dbd3d3",
        "6f923631a512c05c",
        "15306d5fef906746",
        "1adb1753689d9088",
        "8f1663702250db93",
        "c34c32f0e47b6df5",
        "916db58841299041",
        "3505e155a145055f",
        "babe2d5be861ff95",
        "4768c788aa246d19",
        "9c0b69e4f3779d4a",
        "5d7282c1338f10cd",
        "a72861c7676224c6",
        "00faf39f00a38412",
        "f756c59602cc89e9",
        "9dbd3f36d728d4c9",
        "38ecc3e15f3f0a0a",
        "df9c033a1e7fd12f",
        "aa32fefb14602d28",
        "6982d7b4300b47b5",
        "56ade07e8783aaad",
        "80e93c13c4b361bc",
        "3243381ce329f8ff",
        "2abafe1f10531b53",
        "a2ac94c48a8e4287",
        "68bb7b33455f4c8c",
        "89cbf22bac927ab6",
        "8880f32a599195e5",
        "2c4dc79244779b55",
        "683ce274e42d3c6f",
        "11dad3e58ba2348b",
        "e95044b17b639f26",
        "176e5f73e6932107",
        "24db5cfc47a1b4b0",
        "7f5998f456b522da",
        "a8666f2eb7be36e2",
        "8e839ed3e805085c",
        "ce61e21020e07be2",
        "60a493ea9c8dbe1f",
        "ad6395500b6ad159",
        "a20c06364970ed6e",
        "772daaaa9da5660c",
        "b35249b00285381a",
        "539be900adc77ac1",
        "513543495562d5b0",
        "8f88f0b5cfcc571c",
        "72a3bee98cfca047",
        "3aa34d8b4f4dda68",
        "e92d3b6965ba0c7b",
        "1fb8bf3b143c63c0",
        "6cd6f26fc9a4c3eb",
        "841c981b6f08fed6",
        "09d7966465c474b8",
        "9c2c3c186267ac88",
        "3aaafc5ff29be0a4",
        "36e8cb266a6d68f7",
        "895ed33377485dcc",
        "b798fc2f4c70b5da",
        "b0afbcfcd5152d50",
        "d23167c50ed30bb2",
        "74cb38266048d3e1",
        "76f49709f8fc9794",
        "4de27d6d8032c9a2",
        "67be7c091043bb6c",
        "dba31c3dc9c061c1",
        "148f957ae27b465d",
        "8fb1e77189de44de",
        "279f3181357f4362",
        "5141b9b5837d88bd",
        "29b2b9b99f3253a7",
        "800b8f2105c4884c",
        "f0f82be3dca69cbe",
        "20c741d1e1515c83",
        "cb561569de758afd",
        "335cf8148822140f",
        "fff22b821f878958",
        "ba52180a00ab654e",
        "6499fee4c2400b36",
        "26a3671c126d0eb0",
        "cb25bbec2e904dbd",
        "ec0969f6336b42ed",
        "fa28db8dc1ab8d24",
        "1f2f1fae6180b11a",
        "459cc957eda20b3a",
        "46909f4ec8e97ca6",
        "844f3d99cc1974a5",
        "0a2b07c6c108aa7b",
        "0c801b800d2f71fa",
        "4c7267b845e2566d",
        "0b7002fb8ce30545",
        "448572eaed505c52",
        "2dc88fe1cd5a1bd6",
        "77ded61d7abd811a",
        "003c7bb2ff62b80c",
        "239b2efb87185c05",
        "24ecbc06eb49e121",
        "cb655a56fce83ecc",
        "b358cb0aa8dc885b",
        "fde6dd410a806195",
        "4842afc13892d745",
        "c3feb0fc53222eeb",
        "fe68b75114e297e6",
        "4c9de1f6669bd092",
        "6cfa403faa2a35b9",
        "e1ece5e769105e0c",
        "231d6daa262a6761",
        "69853590df6a322b",
        "ea2fa18342df4384",
        "a1816caf3c51a9ca",
        "3f2afd0ea7b4b450",
        "0c4b2e18e32d91a8",
        "29ade381049185eb",
        "bbcc5268a7f57dec",
        "f82cc407b08bf716",
        "f69e0428a7d7fde5",
        "5ac9de3294f47f89",
        "5c817746f02f60d9",
        "b563666d5d3fa8c2",
        "3bfc3fb998875412",
        "91b873812d120e21",
        "2e880a3c92285bf0",
        "8aad46f4ca3160a2",
        "6a1c54dbc1209f42",
        "78480cf53d569813",
        "b43a39cb479bb641",
        "38729da9f2d95f05",
        "51d6772ab7af85ff",
        "c813c1da0fa645d9",
        "b3d09d0c5cda9241",
        "68548853e8bcefea",
        "b587f5acb761b8ce",
        "f94f157977811356",
        "f167bb94dbb268f5",
        "87c473e25e110d5e",
        "2420fab44efb0632",
        "4b54fb851a4ac0d6",
        "195c4ce6f2f3a125",
        "4b999108991ea2a0",
        "a48e2f98d1ee7863",
        "80cd429eb5a5bb30",
        "1de43ff3a4d7fb8c",
        "2c5b46e2e1799ff0",
        "fbc8f24be26d05c8",
        "ac5bf3632136aa5c",
        "3251d75484086086",
        "131968ffd4cccb11",
        "bf597939823b9dc1",
        "e6b9d6e34d60f624",
        "b1f810018e8249a9",
        "2b85434179c3f15e",
        "c108a92042515a4f",
        "388d2229e922df5e",
        "dbf0c75fdf90532f",
        "91fef0f15dfe98b0",
        "ce68cbed5806c052",
        "1d8a54980e34b51a",
        "42a5b83b895ab4f8",
        "89dc3d6b870cb3e8",
        "9cb9cfdea1772f5d",
        "b9d24fc4aef3fd57",
        "69ef351e9da887cb",
        "6622248d16da805b",
        "92ac150d42fd8e06",
        "dfbdae29adc80cc4",
        "6aa8f1c9289760e1",
        "dd0e0c60d62583a5",
        "112879f2aa7f97ff",
        "e286384fc684e737",
        "b2856b0d23c71974",
        "c8a264caac190f3a",
        "02474a08c17d25cb",
        "6231801c6b0626bc",
        "93d485ff8847432f",
        "98c56f969e13d06b",
        "ba155d7ad1169dcb",
        "375ece9bf31fd218",
        "644bd71adddcc5c4",
        "a588c7c7b6c6b7f8",
        "ea7b61260648fdfa",
        "63c5b94edccfceae",
        "d4304b2b80f88b29",
        "373bd35d40e43ecc",
        "52276b3962d5e0af",
        "338d42b382a812a4",
        "98915034aafb897a",
        "3ab65b3d7e46f704",
        "bb915658ec401952",
        "2a152eb1e4bb3b41",
        "90f46c76c8eed9a7",
        "182cdd1b4953e938",
        "4a2a586de3e6b2d6",
        "f8f5831a0bbc18f5",
        "347d6c271225574a",
        "b25205841845d9d9",
        "6705f79e96691d00",
        "ef0e91dd7909fefc",
        "d32d8205bcc244d8",
        "d7e0b320dc33df0f",
        "73e320aa5bf36b32",
        "17235da9a7e13ae7",
        "3133422b1e45b1b4",
        "7dee15fa80de8c1c",
        "aced93ecbfa8b987",
        "d09e8775dd4bba49",
        "65b33f748f55046e",
        "e3df5edae3ba0be9",
        "eef693076b0c19dc",
        "1384ecacf23ea6a6",
        "b38d72b2687e082a",
        "cf73de55e67ead19",
        "46cc0d587cf477ff",
        "2952c4fe7846a7c2",
        "4ec3a864ca735dab",
        "04d6156eb8c03b4a",
        "777e487cfc725edf",
        "10472bbeb71eb4c0",
        "17166c1d52a64d60",
        "712d6931892159a3",
        "97188b2dc215a238",
        "2d65fbef85b6223d",
        "e16ef592f0113291",
        "4cb16b94d3e6b4f9",
        "9be132f5d6bc72ac",
        "91592a246d7b16aa",
        "019328e1f55d69f9",
        "037e6429c6253661",
        "45bfc4595d9d9193",
        "4089e6b9a519dfbe",
        "46bb400593639db8",
        "9c6a4bc937152974",
        "700f2f8428441b0f",
        "26c57ab43eae448d",
    ];

    /// The Rust target's translation of `mb_strtolower()`.
    fn lowered(text: &str) -> String {
        super::mb_strtolower(text).unwrap()
    }

    fn fnv(bytes: &[u8], mut h: u64) -> u64 {
        for b in bytes {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h
    }

    const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

    /// xorshift32; `next(n)` is the next state modulo n.
    struct Xorshift(u32);

    impl Xorshift {
        fn next(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            (self.0 % n as u32) as usize
        }

        fn pick(&mut self) -> u32 {
            const LETTERS: [[u32; 4]; 4] = [
                [0x41, 0x5A, 0x61, 0x7A],
                [0x391, 0x3A9, 0xC0, 0xE9],
                [0x1E00, 0x1E01, 0x1E9E, 0x2C00],
                [0x10400, 0x10428, 0x1E900, 0x1E922],
            ];
            let r = self.next(100);
            if r < 60 {
                let pool = LETTERS[self.next(4)];
                pool[self.next(4)]
            } else if r < 72 {
                UNCASED[self.next(UNCASED.len())]
            } else if r < 88 {
                IGNORABLE[self.next(IGNORABLE.len())]
            } else if r < 94 {
                0x130
            } else {
                0x3A3
            }
        }
    }

    const UNCASED: [u32; 5] = [0x31, 0x20, 0x2D, 0x4E2D, 0x1F600];
    const IGNORABLE: [u32; 6] = [0x2B0, 0x301, 0xAD, 0x2019, 0x2E, 0x345];

    /// php/tests/fixtures/mb-case-texts.php's texts: the hand-picked ones, then the generated ones.
    fn texts() -> Vec<String> {
        let mut texts: Vec<String> = [
            "ΟΔΟΣ",
            "Σ",
            "ΣΣ",
            "ΑΣΑ",
            "ΑΣ Α",
            "ΑΣ.",
            "Α.Σ",
            "ΑΣ'Α",
            "ΑΣ\u{2019}Α",
            "Α\u{301}Σ",
            "\u{386}Σ",
            "1Σ",
            "\u{1C5}Σ",
            "\u{AA}Σ",
            "ΑΣ\u{2B0}",
            "ΑΣ\u{2B0} x",
            "ΑΣ\u{2B0}Α",
            "Α\u{2B0}Σ",
            "1\u{2B0}Σ",
            "İSTANBUL",
            "ÇAĞRI Ünal",
            "ABC",
            "",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        for k in 60..68 {
            texts.push("A".repeat(k) + "Σ\u{2B0}");
            texts.push("1".repeat(k) + "\u{2B0}Σ");
            texts.push("A".to_owned() + &"\u{301}".repeat(k) + "Σ");
            texts.push("A".repeat(k) + "Σ" + &"\u{301}".repeat(3) + "a");
        }
        for k in [62, 63, 64] {
            texts.push("\u{1E00}".repeat(k) + "Σ\u{2B0}");
            texts.push("\u{10400}".repeat(k) + "Σ\u{2B0}");
            texts.push("A".repeat(k) + "Σ\u{345}");
            texts.push("1".repeat(k) + "\u{345}Σ");
            texts.push("A".repeat(k) + "Σ ");
            texts.push("A".repeat(k) + "Σa");
        }
        for head in ["İA", "BA", "İİA", "BBA"] {
            texts.push(head.to_owned() + &"\u{301}".repeat(64) + "Σ");
        }
        const EDGES: [usize; 8] = [63, 64, 65, 66, 127, 128, 129, 130];
        let mut rng = Xorshift(MB_CASE_SEED);
        for _ in 0..MB_CASE_COUNT {
            let mut length = 60 + rng.next(141);
            let edge = EDGES[rng.next(EDGES.len())];
            if edge >= length {
                length = edge + 1 + rng.next(8);
            }
            let mut cps: Vec<u32> = (0..length).map(|_| rng.pick()).collect();
            match rng.next(4) {
                1 => {
                    let run = rng.next(70);
                    let mut j = 1;
                    while j <= run && j <= edge {
                        cps[edge - j] = IGNORABLE[rng.next(IGNORABLE.len())];
                        j += 1;
                    }
                }
                2 => {
                    let run = rng.next(8);
                    let mut j = 1;
                    while j <= run && edge + j < length {
                        cps[edge + j] = IGNORABLE[rng.next(IGNORABLE.len())];
                        j += 1;
                    }
                }
                3 => {
                    let at = rng.next(edge);
                    cps[at] = 0x130;
                }
                _ => {}
            }
            cps[edge] = 0x3A3;
            texts.push(cps.iter().map(|c| char::from_u32(*c).unwrap()).collect());
        }
        texts
    }

    /// A character the PHP versions map differently stops with the 501, in a request through
    /// `stop_request` too, and outside one there with its reason.
    #[test]
    fn a_character_the_versions_map_differently_is_a_guard() {
        for error in [
            super::mb_strtolower("A\u{A7DC}").unwrap_err(),
            super::mb_strtoupper("a\u{19B}").unwrap_err(),
        ] {
            assert_eq!(error.status().as_u16(), 501);
            assert_eq!(super::Exception::caught(&error, &[]).message, crate::php_case::GAP);
        }
        assert_eq!(super::mb_strtoupper("straße ŉ").unwrap(), "STRASSE ʼN");
        let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let stopped = runtime.block_on(super::json_request(async {
            super::stop_request(crate::php_case::GAP);
        }));
        assert_eq!(stopped.unwrap_err().status().as_u16(), 501);
        assert!(runtime.block_on(super::json_request(async {})).is_ok());
        assert!(std::panic::catch_unwind(|| super::stop_request(crate::php_case::GAP)).is_err());
    }

    #[test]
    fn mb_strtolower_answers_like_php() {
        let texts = texts();
        let mut h = FNV_OFFSET;
        for text in &texts {
            h = fnv(text.as_bytes(), h);
            h = fnv(&[0], h);
        }
        assert_eq!(format!("{h:016x}"), MB_CASE_TEXTS_DIGEST, "texts() isn't mb-case-texts.php");
        assert_eq!(texts.len(), MB_CASE_LOWER_DIGESTS.len());
        let picked = texts.len() - MB_CASE_COUNT;
        let mut bad = Vec::new();
        for (i, text) in texts.iter().enumerate() {
            let got = lowered(text);
            if format!("{:016x}", fnv(got.as_bytes(), FNV_OFFSET)) == MB_CASE_LOWER_DIGESTS[i] {
                continue;
            }
            let at = if i < picked {
                format!("rows[{i}][1]")
            } else {
                format!("generated.rows[{}][1]", i - picked)
            };
            bad.push(format!(
                "text {i}: mb_strtolower({text:?}) = {got:?}, not PHP's answer (php/tests/fixtures/mb-case.json {at})"
            ));
        }
        assert!(bad.is_empty(), "{} of {}:\n{}", bad.len(), texts.len(), bad.join("\n"));
    }

    /// Laravel's `lowercase` rule is `Str::lower($value) === $value`; laravel-rust's checks
    /// `text.to_lowercase() == text`. They agree on every text and on PHP's answer to it: the
    /// final-sigma rule only chooses between two lowercase sigmas for a capital one, which makes
    /// the text not lowercase either way.
    #[test]
    fn the_lowercase_rule_answers_like_php() {
        for text in texts() {
            let lower = lowered(&text);
            for t in [text.as_str(), lower.as_str()] {
                assert_eq!(t.to_lowercase() == t, lowered(t) == t, "{t:?}");
            }
        }
    }

    /// `case_properties` (Case_Ignorable, Cased) on characters whose properties are known.
    #[test]
    fn case_properties_are_unicodes() {
        for (c, want) in [
            ('A', (false, true)),
            ('a', (false, true)),
            ('1', (false, false)),
            (' ', (false, false)),
            ('Σ', (false, true)),
            ('\u{1C5}', (false, true)),
            ('\u{AA}', (false, true)),
            ('\u{4E2D}', (false, false)),
            ('\u{301}', (true, false)),
            ('\u{AD}', (true, false)),
            ('\u{2019}', (true, false)),
            ('.', (true, false)),
            ('\'', (true, false)),
            (':', (true, false)),
            ('\u{2B0}', (true, true)),
            ('\u{345}', (true, true)),
        ] {
            assert_eq!(super::case_properties(c), want, "{c:?}");
        }
    }
}
