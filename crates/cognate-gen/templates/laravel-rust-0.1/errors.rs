//! PHP's exceptions in the generated app.
//!
//! Translated code raises PHP's exceptions as [`Exception`]: `abort($status, $message)` as
//! Symfony's `HttpException` (`NotFoundHttpException` for a 404, as Laravel's `abort()` throws),
//! and `throw new X(...)` of an app exception class as that class, with its message and its own
//! properties. [`Exception::of`] gives the PHP view of any error the request ended with, after
//! Laravel's `Handler::prepareException` (`ModelNotFoundException` → `NotFoundHttpException`),
//! so the app's `withExceptions` render callbacks, translated into `src/errors/app.rs` when the
//! app has them, see what PHP's callbacks see.

use laravel::http::{Request, Response};

/// Symfony's `HttpException`, and what it extends and implements.
pub const HTTP_EXCEPTION: &[&str] = &[
    "Symfony\\Component\\HttpKernel\\Exception\\HttpException",
    "Symfony\\Component\\HttpKernel\\Exception\\HttpExceptionInterface",
    "RuntimeException",
    "Exception",
    "Throwable",
];

/// Symfony's `NotFoundHttpException`, which Laravel's `abort(404)` throws.
pub const NOT_FOUND_HTTP_EXCEPTION: &[&str] = &[
    "Symfony\\Component\\HttpKernel\\Exception\\NotFoundHttpException",
    "Symfony\\Component\\HttpKernel\\Exception\\HttpException",
    "Symfony\\Component\\HttpKernel\\Exception\\HttpExceptionInterface",
    "RuntimeException",
    "Exception",
    "Throwable",
];

/// Laravel's `ValidationException`.
pub const VALIDATION_EXCEPTION: &[&str] = &["Illuminate\\Validation\\ValidationException", "Exception", "Throwable"];

/// Laravel's `AuthenticationException`.
pub const AUTHENTICATION_EXCEPTION: &[&str] = &["Illuminate\\Auth\\AuthenticationException", "Exception", "Throwable"];

/// An error PHP would have raised as something this app doesn't name.
pub const ERROR: &[&str] = &["Exception", "Throwable"];

/// Eloquent's `ModelNotFoundException`, as a `catch` sees it (before `prepareException`).
pub const MODEL_NOT_FOUND: &[&str] = &[
    "Illuminate\\Database\\Eloquent\\ModelNotFoundException",
    "Illuminate\\Database\\RecordsNotFoundException",
    "RuntimeException",
    "Exception",
    "Throwable",
];

/// A PHP exception: its class and every class and interface it extends or implements (for
/// `instanceof`), its message, and what its class adds.
#[derive(Debug, Clone, PartialEq)]
pub struct Exception {
    pub classes: &'static [&'static str],
    pub message: String,
    /// An `HttpException`'s status (`getStatusCode()`).
    pub status: Option<u16>,
    /// An app exception class's own properties, by PHP name (`errorCode`, `status`, ...).
    pub props: Vec<(&'static str, serde_json::Value)>,
    /// A `ValidationException`'s messages by field (`errors()`).
    pub errors: serde_json::Value,
}

impl std::fmt::Display for Exception {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Exception {}

impl Exception {
    /// `abort($status, $message)`: what Laravel's `abort()` throws.
    pub fn http(status: u16, message: impl Into<String>) -> laravel::Error {
        let classes = if status == 404 {
            NOT_FOUND_HTTP_EXCEPTION
        } else {
            HTTP_EXCEPTION
        };
        Self {
            classes,
            message: message.into(),
            status: Some(status),
            props: Vec::new(),
            errors: serde_json::Value::Null,
        }
        .raise()
    }

    /// `throw new X(...)` of an app exception class.
    pub fn app(
        classes: &'static [&'static str],
        message: impl Into<String>,
        props: Vec<(&'static str, serde_json::Value)>,
    ) -> laravel::Error {
        Self {
            classes,
            message: message.into(),
            status: None,
            props,
            errors: serde_json::Value::Null,
        }
        .raise()
    }

    /// `new X(...)` of an exception class, as a value (not thrown yet).
    pub fn value(
        classes: &'static [&'static str],
        message: impl Into<String>,
        props: Vec<(&'static str, serde_json::Value)>,
    ) -> Self {
        Self {
            classes,
            message: message.into(),
            status: None,
            props,
            errors: serde_json::Value::Null,
        }
    }

    /// The error: an `HttpException` with its status, a model that wasn't found as PHP's `404`,
    /// anything else as PHP's `500`.
    pub fn raise(self) -> laravel::Error {
        let status = self
            .status
            .unwrap_or(if self.is(MODEL_NOT_FOUND[0]) { 404 } else { 500 });
        laravel::Error::new(status, self)
    }

    /// What a `catch` sees of an error: the exception as it was thrown, before Laravel's
    /// `prepareException` turns it into another (a model that wasn't found is still Eloquent's
    /// `ModelNotFoundException`, with its message: `ModelNotFoundException::setModel`).
    /// `models` maps the generated models to their PHP classes.
    pub fn caught(error: &laravel::Error, models: &[(&str, &str)]) -> Self {
        if let Some(e) = error.downcast_ref::<Exception>() {
            return e.clone();
        }
        if let Some(missing) = error.downcast_ref::<laravel::model::ModelNotFound>() {
            let class = models
                .iter()
                .find(|(rust, _)| *rust == missing.model)
                .map_or(missing.model, |(_, php)| *php);
            let message = match &missing.key {
                Some(key) => format!("No query results for model [{class}] {key}"),
                None => format!("No query results for model [{class}]."),
            };
            return Self {
                classes: MODEL_NOT_FOUND,
                message,
                status: None,
                props: Vec::new(),
                errors: serde_json::Value::Null,
            };
        }
        Self::of(error)
    }

    /// `$e instanceof $class`.
    pub fn is(&self, class: &str) -> bool {
        self.classes.iter().any(|c| c.eq_ignore_ascii_case(class))
    }

    /// An app exception's property, as text (PHP's `(string)`; missing is `""`).
    pub fn prop_str(&self, name: &str) -> String {
        match self.prop(name) {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Number(n) => n.to_string(),
            serde_json::Value::Bool(true) => "1".to_owned(),
            _ => String::new(),
        }
    }

    /// An app exception's property, as an integer (PHP's `(int)`; missing is `0`).
    pub fn prop_int(&self, name: &str) -> i64 {
        match self.prop(name) {
            serde_json::Value::Number(n) => n.as_i64().unwrap_or_default(),
            serde_json::Value::String(s) => s.trim().parse().unwrap_or_default(),
            serde_json::Value::Bool(b) => i64::from(*b),
            _ => 0,
        }
    }

    fn prop(&self, name: &str) -> &serde_json::Value {
        self.props
            .iter()
            .find(|(n, _)| *n == name)
            .map_or(&serde_json::Value::Null, |(_, v)| v)
    }

    /// `getStatusCode()` of an `HttpException`.
    pub fn status_code(&self) -> i64 {
        i64::from(self.status.unwrap_or(500))
    }

    /// The PHP view of the error a request ended with, as the app's render callbacks get it:
    /// after `Handler::prepareException`, which turns a `ModelNotFoundException` into a
    /// `NotFoundHttpException` with its message.
    pub fn of(error: &laravel::Error) -> Self {
        if let Some(e) = error.downcast_ref::<Exception>() {
            // A caught `ModelNotFoundException` thrown again: `prepareException` makes it a 404.
            if e.is(MODEL_NOT_FOUND[0]) {
                return Self {
                    classes: NOT_FOUND_HTTP_EXCEPTION,
                    message: e.message.clone(),
                    status: Some(404),
                    props: Vec::new(),
                    errors: serde_json::Value::Null,
                };
            }
            return e.clone();
        }
        let status = error.status().as_u16();
        let message = error.to_string();
        if error.is::<laravel::model::ModelNotFound>() {
            return Self {
                classes: NOT_FOUND_HTTP_EXCEPTION,
                message,
                status: Some(404),
                props: Vec::new(),
                errors: serde_json::Value::Null,
            };
        }
        if let Some(invalid) = error.downcast_ref::<laravel::validation::InvalidInput>() {
            return Self {
                classes: VALIDATION_EXCEPTION,
                message,
                status: None,
                props: Vec::new(),
                errors: serde_json::to_value(invalid).unwrap_or_default(),
            };
        }
        if status == 401 {
            return Self {
                classes: AUTHENTICATION_EXCEPTION,
                message: "Unauthenticated.".to_owned(),
                status: None,
                props: Vec::new(),
                errors: serde_json::Value::Null,
            };
        }
        if (400..500).contains(&status) || status == 501 || status == 503 {
            return Self {
                classes: if status == 404 {
                    NOT_FOUND_HTTP_EXCEPTION
                } else {
                    HTTP_EXCEPTION
                },
                message,
                status: Some(status),
                props: Vec::new(),
                errors: serde_json::Value::Null,
            };
        }
        Self {
            classes: ERROR,
            message,
            status: None,
            props: Vec::new(),
            errors: serde_json::Value::Null,
        }
    }
}

/// `$request->is(...$patterns)`: `Str::is()` on the decoded path without its slashes (`/` for
/// the root).
pub fn request_is(request: &Request, patterns: &[&str]) -> bool {
    let raw = request.uri().path().trim_matches('/');
    let path = if raw.is_empty() {
        "/".to_owned()
    } else {
        percent_decode(raw)
    };
    patterns.iter().any(|pattern| str_is(pattern, &path))
}

/// `Str::is($pattern, $value)`: `*` matches anything, the rest literally, the whole value.
pub fn str_is(pattern: &str, value: &str) -> bool {
    if pattern == value {
        return true;
    }
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return false;
    }
    let mut rest = value;
    for (i, part) in parts.iter().enumerate() {
        if i == 0 {
            match rest.strip_prefix(part) {
                Some(r) => rest = r,
                None => return false,
            }
        } else if i == parts.len() - 1 {
            return rest.ends_with(part);
        } else {
            match rest.find(part) {
                Some(at) => rest = &rest[at + part.len()..],
                None => return false,
            }
        }
    }
    true
}

/// `rawurldecode()`.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push(h * 16 + l);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// `$request->expectsJson()` (Laravel 13.45 `Http/Concerns/InteractsWithContentTypes.php:24-27`):
/// an AJAX request that isn't PJAX and accepts anything, or one that wants JSON.
pub fn expects_json(request: &Request) -> bool {
    let acceptable = acceptable_content_types(request);
    let accepts_any = acceptable
        .first()
        .is_none_or(|first| first == "*/*" || first == "*");
    (is_ajax(request) && !is_pjax(request) && accepts_any) || wants_json_of(&acceptable)
}

/// `$request->wantsJson()` (`InteractsWithContentTypes.php:34-39`): the first acceptable type
/// contains `/json` or `+json`.
pub fn wants_json(request: &Request) -> bool {
    wants_json_of(&acceptable_content_types(request))
}

fn wants_json_of(acceptable: &[String]) -> bool {
    acceptable.first().is_some_and(|first| {
        let first = first.to_lowercase();
        first.contains("/json") || first.contains("+json")
    })
}

/// `$request->ajax()` (Laravel `Http/Request.php:299-302`, Symfony's `isXmlHttpRequest`):
/// `X-Requested-With` is `XMLHttpRequest`.
pub fn is_ajax(request: &Request) -> bool {
    header_text(request, "x-requested-with").as_deref() == Some("XMLHttpRequest")
}

/// `$request->pjax()` (`Http/Request.php:309-312`): `X-PJAX` is truthy (not empty, not `0`).
pub fn is_pjax(request: &Request) -> bool {
    header_text(request, "x-pjax").is_some_and(|v| truthy(&v))
}

/// A request header as PHP's `$_SERVER` holds it: the values joined with `, `.
fn header_text(request: &Request, name: &str) -> Option<String> {
    let values: Vec<&str> = request
        .headers()
        .get_all(name)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .collect();
    (!values.is_empty()).then(|| values.join(", "))
}

/// `$request->getAcceptableContentTypes()`: the keys of Symfony's
/// `AcceptHeader::fromString($accept)->all()` (symfony/http-foundation 7.4 `AcceptHeader.php`:
/// `fromString` 47-58, `add` 108-114, `sort` 151-158, `getCanonicalKey` 163-187,
/// `getMediaParams` 297-303; `HeaderUtils::split`/`combine`/`unquote`), in quality order.
pub fn acceptable_content_types(request: &Request) -> Vec<String> {
    let accept = header_text(request, "accept").unwrap_or_default();
    // (canonical key, quality, index), in insertion order; a repeated key keeps its place.
    let mut items: Vec<(String, f64, usize)> = Vec::new();
    for (index, item) in split_header(accept.trim(), ',').into_iter().enumerate() {
        let mut parts = split_header(&item, ';').into_iter();
        let Some(first) = parts.next() else {
            continue;
        };
        let value = unquote(split_pair(&first).0);
        let mut quality = 1.0;
        let mut params: Vec<(String, String)> = Vec::new();
        for part in parts {
            let (name, value) = split_pair(&part);
            let name = unquote(name).to_lowercase();
            let value = value.map_or_else(|| "1".to_owned(), unquote);
            if name == "q" {
                quality = php_float(&value);
            } else {
                params.retain(|(n, _)| *n != name);
                params.push((name, value));
            }
        }
        params.sort_by(|a, b| a.0.cmp(&b.0));
        let mut key = value;
        for (name, value) in params {
            let quoted = if value.contains(|c: char| c.is_whitespace() || matches!(c, ';' | ',' | '=')) {
                format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
            } else {
                value
            };
            key.push(';');
            key.push_str(&name);
            key.push('=');
            key.push_str(&quoted);
        }
        match items.iter_mut().find(|(k, _, _)| *k == key) {
            Some(existing) => *existing = (key, quality, index),
            None => items.push((key, quality, index)),
        }
    }
    items.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.2.cmp(&b.2)));
    items.into_iter().map(|(key, _, _)| key).collect()
}

/// `HeaderUtils::split` at one level: the parts between `sep`s outside quoted strings, trimmed,
/// empty parts dropped.
fn split_header(s: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut escaped = false;
    for c in s.chars() {
        if quoted {
            current.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                quoted = false;
            }
        } else if c == '"' {
            quoted = true;
            current.push(c);
        } else if c == sep {
            let part = current.trim();
            if !part.is_empty() {
                out.push(part.to_owned());
            }
            current.clear();
        } else {
            current.push(c);
        }
    }
    let part = current.trim();
    if !part.is_empty() {
        out.push(part.to_owned());
    }
    out
}

/// `name=value` (outside quotes): the name and the value, trimmed.
fn split_pair(s: &str) -> (&str, Option<&str>) {
    let mut quoted = false;
    for (i, c) in s.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '=' if !quoted => return (s[..i].trim(), Some(s[i + 1..].trim())),
            _ => {}
        }
    }
    (s.trim(), None)
}

/// `HeaderUtils::unquote`: quotes dropped, `\x` is `x`.
fn unquote(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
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

/// PHP's `(float)` of text: its leading number, `0` without one.
fn php_float(s: &str) -> f64 {
    let s = s.trim_start();
    let mut end = 0;
    let mut seen_digit = false;
    let mut seen_dot = false;
    for (i, c) in s.char_indices() {
        match c {
            '+' | '-' if i == 0 => {}
            '0'..='9' => seen_digit = true,
            '.' if !seen_dot => seen_dot = true,
            _ => break,
        }
        end = i + c.len_utf8();
    }
    if !seen_digit {
        return 0.0;
    }
    s[..end].parse().unwrap_or(0.0)
}

/// `config('app.debug')`: `(bool) env('APP_DEBUG', false)`, with `env()`'s `true`/`false`/
/// `null`/`empty` words.
pub fn app_debug() -> bool {
    // `config('app.debug')` as a replayed request's test set it (`X-Cognate-Replay-Config`): Laravel's
    // handler reads the config when it renders.
    if let Some(value) = crate::replay::config_override("app.debug") {
        return json_truthy(&value);
    }
    match std::env::var("APP_DEBUG") {
        Ok(v) => match v.to_ascii_lowercase().as_str() {
            "true" | "(true)" => true,
            "false" | "(false)" | "null" | "(null)" | "empty" | "(empty)" | "" | "0" => false,
            _ => true,
        },
        Err(_) => false,
    }
}

/// PHP's text truthiness: `""` and `"0"` are false.
pub fn truthy(s: &str) -> bool {
    !(s.is_empty() || s == "0")
}

/// `response()->json($data, $status)`: the body `json_encode` writes with Laravel's default
/// flags (`/` and non-ASCII escaped), and `Content-Type: application/json`.
pub fn json(data: &serde_json::Value, status: i64) -> Response {
    let mut body = String::new();
    encode(data, &mut body);
    let status = u16::try_from(status).ok().and_then(|s| laravel::http::StatusCode::from_u16(s).ok());
    let mut response = Response::new(body).with_status(status.unwrap_or(laravel::http::StatusCode::INTERNAL_SERVER_ERROR));
    response.headers_mut().insert(
        laravel::http::header::CONTENT_TYPE,
        laravel::http::HeaderValue::from_static("application/json"),
    );
    response
}

/// `json_encode($value)` with PHP's default flags.
pub fn encode(value: &serde_json::Value, out: &mut String) {
    match value {
        serde_json::Value::Null => out.push_str("null"),
        serde_json::Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        serde_json::Value::Number(n) => out.push_str(&n.to_string()),
        serde_json::Value::String(s) => encode_str(s, out),
        serde_json::Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                encode(item, out);
            }
            out.push(']');
        }
        serde_json::Value::Object(map) => {
            out.push('{');
            for (i, (k, v)) in map.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                encode_str(k, out);
                out.push(':');
                encode(v, out);
            }
            out.push('}');
        }
    }
}

fn encode_str(s: &str, out: &mut String) {
    use std::fmt::Write as _;
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '/' => out.push_str("\\/"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || (c as u32) > 0x7e => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// PHP's spread of an array into an array literal (`[...$a]`): string keys overwrite, others
/// append.
pub fn spread(into: &mut serde_json::Map<String, serde_json::Value>, value: serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                into.insert(k, v);
            }
        }
        serde_json::Value::Array(items) => {
            let mut next = into.keys().filter_map(|k| k.parse::<i64>().ok()).max().map_or(0, |m| m + 1);
            for item in items {
                into.insert(next.to_string(), item);
                next += 1;
            }
        }
        _ => {}
    }
}

/// PHP's `ErrorException`, which Laravel turns PHP's warnings into.
pub const ERROR_EXCEPTION: &[&str] = &["ErrorException", "Exception", "Throwable"];

/// PHP's truthiness of a value from a PHP array: `null`, `false`, `0`, `0.0`, `""`, `"0"` and an
/// empty array are false.
pub fn json_truthy(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => false,
        serde_json::Value::Bool(b) => *b,
        serde_json::Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        serde_json::Value::String(s) => truthy(s),
        serde_json::Value::Array(a) => !a.is_empty(),
        serde_json::Value::Object(o) => !o.is_empty(),
    }
}

/// `$array['key']`: the element, `null` when there is none; `strict` (no `??`): a missing key
/// is PHP's "Undefined array key" warning, an `ErrorException` under Laravel.
pub fn json_get(value: &serde_json::Value, key: &str, strict: bool) -> laravel::Result<serde_json::Value> {
    let found = match value {
        serde_json::Value::Object(map) => map.get(key).cloned(),
        serde_json::Value::Array(items) => key.parse::<usize>().ok().and_then(|i| items.get(i).cloned()),
        _ => None,
    };
    match found {
        Some(v) => Ok(v),
        None if !strict => Ok(serde_json::Value::Null),
        None => Err(Exception {
            classes: ERROR_EXCEPTION,
            message: format!("Undefined array key \"{key}\""),
            status: None,
            props: Vec::new(),
            errors: serde_json::Value::Null,
        }
        .raise()),
    }
}

/// A value from a PHP array as a text key (`Model::find($value)`): `None` for null.
pub fn json_key_text(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        serde_json::Value::Bool(true) => Some("1".to_owned()),
        _ => None,
    }
}

/// A value from a PHP array as an integer key: `None` for null and for text that isn't one.
pub fn json_key_int(value: &serde_json::Value) -> Option<i64> {
    match value {
        serde_json::Value::Number(n) => n.as_i64(),
        serde_json::Value::String(s) => s.trim().parse().ok(),
        serde_json::Value::Bool(b) => Some(i64::from(*b)),
        _ => None,
    }
}
