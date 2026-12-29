//! PHP's exceptions in the generated app.
//!
//! Translated code raises PHP's exceptions as [`Exception`]: `abort($status, $message)` as
//! Symfony's `HttpException` (`NotFoundHttpException` for a 404, as Laravel's `abort()` throws),
//! and `throw new X(...)` of an app exception class as that class, with its message and its own
//! properties. [`Exception::of`] gives the PHP view of any error the request ended with, after
//! Laravel's `Handler::prepareException` (`ModelNotFoundException` → `NotFoundHttpException`),
//! so the app's `withExceptions` render callbacks, translated into `src/errors/app.rs` when the
//! app has them, see what PHP's callbacks see.

use laravel::http::middleware::TokenMismatch;
use laravel::http::{Request, Response};

/// Map the native web check before the application's exception callbacks.
/// Laravel Rust adds its own token-mismatch header in the first responder.
/// Remove it here, before the generated JSON and HTML responses copy headers.
pub fn native_csrf(errors: &mut laravel::errors::Errors) {
    errors.status::<TokenMismatch>(419);
    errors.respond(|mut response, error, _| {
        if error.is::<TokenMismatch>()
            && response.headers().get("x-csrf-error").is_some_and(|value| value == "token-mismatch")
        {
            response.headers_mut().remove("x-csrf-error");
        }
        response
    });
}

/// Replace only the driver's error for a column's value this code doesn't read
/// (`crate::php::numeric_decode`), before application callbacks. The diagnostic belongs to the
/// guard, not the body.
fn numeric_response(response: Response, error: &laravel::Error) -> (Response, Option<laravel::Error>) {
    match crate::php::numeric_decode(error) {
        Some(guard) => (
            Response::new("Not Implemented".to_owned()).with_status(guard.status()),
            Some(guard),
        ),
        None => (response, None),
    }
}

/// The answer of an app whose exception handler isn't translated: any other error keeps its own.
pub fn respond_unread(response: Response, error: &laravel::Error, _: &Request) -> Response {
    numeric_response(response, error).0
}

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

/// Symfony's `MethodNotAllowedHttpException`, which Laravel's router throws for a path whose routes
/// take other methods.
pub const METHOD_NOT_ALLOWED_HTTP_EXCEPTION: &[&str] = &[
    "Symfony\\Component\\HttpKernel\\Exception\\MethodNotAllowedHttpException",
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

/// Symfony's `RouteNotFoundException`, which `route($name)` throws for a name no route has.
pub const ROUTE_NOT_FOUND_EXCEPTION: &[&str] = &[
    "Symfony\\Component\\Routing\\Exception\\RouteNotFoundException",
    "Symfony\\Component\\Routing\\Exception\\ExceptionInterface",
    "InvalidArgumentException",
    "LogicException",
    "Exception",
    "Throwable",
];

/// An error PHP would have raised as something this app doesn't name.
pub const ERROR: &[&str] = &["Exception", "Throwable"];
/// What `catch` sees of an error the generated code didn't raise as PHP's: no name PHP has.
const FOREIGN: &[&str] = &["Exception", "Throwable", ""];

/// Where the generated code stops because it doesn't do what PHP does
/// ([`crate::php::not_translated`]): a class PHP doesn't have, so no `catch` names it.
pub const NOT_TRANSLATED: &[&str] = &["Cognate\\NotTranslated"];

/// Eloquent's `ModelNotFoundException`, as a `catch` sees it (before `prepareException`).
pub const MODEL_NOT_FOUND: &[&str] = &[
    "Illuminate\\Database\\Eloquent\\ModelNotFoundException",
    "Illuminate\\Database\\RecordsNotFoundException",
    "RuntimeException",
    "Exception",
    "Throwable",
];

/// Whether the app's Laravel (php-facts) answers a model that isn't found with `Not Found` where
/// `APP_DEBUG` is off: `Handler::prepareException` since 13.50. Before, and in 12, the answer names
/// the model's class and key.
const MISSING_MODEL_HIDDEN: bool = false;

/// The message of the `NotFoundHttpException` `prepareException` makes of a model that isn't found.
/// A `catch` in the app sees the model's own ([`Exception::caught`]).
fn prepared_message(message: String, hidden: bool, debug: bool) -> String {
    if hidden && !debug {
        "Not Found".to_owned()
    } else {
        message
    }
}

/// `ModelNotFoundException::setModel($model, $ids)`'s message (Laravel 13.45
/// `Database/Eloquent/ModelNotFoundException.php:36-51`): `No query results for model [X]`,
/// then a space and the ids joined with `, ` (`implode`), or `.` when there are none.
pub fn model_not_found_message(class: &str, ids: &[String]) -> String {
    if ids.is_empty() {
        format!("No query results for model [{class}].")
    } else {
        format!("No query results for model [{class}] {}", ids.join(", "))
    }
}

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

/// The error of an after-commit callback on its way out of `DB::transaction()`
/// ([`Exception::after_commit`]). laravel-rust's `AfterCommitError` shows only what caused the
/// callback's error (laravel-rust-core 0.1.5 `src/error.rs`, `Boxed::source`), so the error goes in
/// as the cause of this one.
#[derive(Debug)]
struct AfterCommit(Thrown);

/// An error as it was raised, with its status and place.
#[derive(Debug)]
struct Thrown(laravel::Error);

impl std::fmt::Display for AfterCommit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::fmt::Display for Thrown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for AfterCommit {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

impl std::error::Error for Thrown {}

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

    /// Eloquent's `ModelNotFoundException` for `class`, raised as PHP's (a 404 when no catch takes
    /// it): what `findOrFail($id)` throws for a key that matches no row (`ids`: PHP's text of
    /// the key as the app gave it, `crate::php::model_ids`; none for `null`), and
    /// `firstOrFail()` or `refresh()` for no row at all (no ids).
    pub fn model_not_found(class: &str, ids: Vec<String>) -> laravel::Error {
        Self {
            classes: MODEL_NOT_FOUND,
            message: model_not_found_message(class, &ids),
            status: None,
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
        if let Some(guard) = crate::php::numeric_decode(error) {
            return Self::of(&guard);
        }
        if let Some(e) = error.downcast_ref::<Exception>() {
            return e.clone();
        }
        if let Some(missing) = error.downcast_ref::<laravel::model::ModelNotFound>() {
            let class = models
                .iter()
                .find(|(rust, _)| *rust == missing.model)
                .map_or(missing.model, |(_, php)| *php);
            return Self {
                classes: MODEL_NOT_FOUND,
                message: model_not_found_message(class, missing.key.as_slice()),
                status: None,
                props: Vec::new(),
                errors: serde_json::Value::Null,
            };
        }
        let seen = Self::of(error);
        if seen.classes == ERROR {
            return Self {
                classes: FOREIGN,
                ..seen
            };
        }
        seen
    }

    /// `$e->getMessage()`. PHP's text of an error the generated code didn't raise as PHP's is the
    /// driver's: the request stops.
    pub fn text(&self) -> laravel::Result<String> {
        if self.classes == FOREIGN {
            return Err(crate::php::not_translated(
                "getMessage() of an error the generated code doesn't raise as PHP's",
            ));
        }
        Ok(self.message.clone())
    }

    /// Whether the generated code raised `error` (which `caught` gave) as PHP's exception: its
    /// own `Exception`, or one `caught` classifies by its kind (a model that wasn't found, a
    /// failed validation, an HTTP status). False for an error it didn't raise as one, such as a
    /// database error the runtime doesn't model, whose class in PHP (`QueryException`) the
    /// generated code can't tell: `caught` gives it only `Exception` and `Throwable`. A catch that
    /// names `QueryException`, `PDOException` or `RuntimeException` answers 501 for such an error
    /// before its own test (Cognate's `body_try.rs`); `Exception` and `Throwable` take it, as
    /// PHP's do.
    pub fn raised_as_php(error: &laravel::Error, caught: &Exception) -> bool {
        error.downcast_ref::<Exception>().is_some() || caught.classes != FOREIGN
    }

    /// The 501 of a catch that can't tell whether PHP would take an error
    /// ([`Exception::raised_as_php`]).
    pub fn not_raised_as_php() -> laravel::Error {
        crate::php::not_translated("a catch of an error the generated code doesn't raise as PHP's")
    }

    /// An after-commit callback's error, in the form [`Exception::committed`] finds again.
    pub fn after_commit(error: laravel::Error) -> laravel::Error {
        AfterCommit(Thrown(error)).into()
    }

    /// The error `DB::transaction()` ends with. PHP runs the after-commit callbacks inside it
    /// (Laravel 13 `ManagesTransactions::transaction`, past its `try`), so what one throws leaves
    /// it as it was thrown. laravel-rust wraps it in its `AfterCommitError`, a 500 a `catch` of the
    /// error's own class misses and a `catch (\Throwable)` takes, Cognate's 501 included.
    pub fn committed(error: laravel::Error) -> laravel::Error {
        if let Some(AfterCommit(thrown)) = error.downcast_ref::<AfterCommit>() {
            return thrown.0.clone();
        }
        let mut cause = error
            .downcast_ref::<laravel::db::AfterCommitError>()
            .and_then(std::error::Error::source);
        while let Some(e) = cause {
            if let Some(thrown) = e.downcast_ref::<Thrown>() {
                return thrown.0.clone();
            }
            cause = e.source();
        }
        error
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

    /// [`Exception::of`] with the request: PHP's router's own answer
    /// (`crate::route_check::RouterMiss`) names the request's method and path in its message.
    pub fn of_request(error: &laravel::Error, request: &Request) -> Self {
        if let Some(miss) = error.downcast_ref::<crate::route_check::RouterMiss>() {
            return miss.exception(request.method().as_str(), request.uri().path());
        }
        Self::of(error)
    }

    /// The PHP view of the error a request ended with, as the app's render callbacks get it:
    /// after `Handler::prepareException`, which turns a `ModelNotFoundException` into a
    /// `NotFoundHttpException` ([`prepared_message`]).
    pub fn of(error: &laravel::Error) -> Self {
        if let Some(e) = error.downcast_ref::<Exception>() {
            // A caught `ModelNotFoundException` thrown again: `prepareException` makes it a 404.
            if e.is(MODEL_NOT_FOUND[0]) {
                return Self {
                    classes: NOT_FOUND_HTTP_EXCEPTION,
                    message: prepared_message(e.message.clone(), MISSING_MODEL_HIDDEN, app_debug()),
                    status: Some(404),
                    props: Vec::new(),
                    errors: serde_json::Value::Null,
                };
            }
            return e.clone();
        }
        // The HTTP status mapping does not change Error::status(). PHP's
        // render callbacks must see the same HttpException as the response.
        let status = if error.is::<TokenMismatch>() {
            419
        } else {
            error.status().as_u16()
        };
        let message = error.to_string();
        if error.is::<laravel::model::ModelNotFound>() {
            return Self {
                classes: NOT_FOUND_HTTP_EXCEPTION,
                message: prepared_message(message, MISSING_MODEL_HIDDEN, app_debug()),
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
        // Keep the gateway status for the application's 5xx view without
        // disclosing the upstream error in either HTML or JSON.
        if status == 502 {
            return Self {
                classes: ERROR,
                message: "Server Error".to_owned(),
                status: Some(status),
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
    if let Err(error) = crate::php::check_json_depth(data) {
        return laravel::http::IntoResponse::into_response(error);
    }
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

/// A value from a PHP array as a text key (`Model::find($value)`): `None` for null. A list finds
/// a collection in PHP, which the app doesn't take for a model: 501.
pub fn json_key_text(value: &serde_json::Value) -> laravel::Result<Option<String>> {
    match value {
        serde_json::Value::String(s) => Ok(Some(s.clone())),
        serde_json::Value::Number(n) => Ok(Some(n.to_string())),
        serde_json::Value::Bool(true) => Ok(Some("1".to_owned())),
        serde_json::Value::Array(_) | serde_json::Value::Object(_) => {
            Err(crate::php::not_translated("`find()` of a list"))
        }
        _ => Ok(None),
    }
}

#[cfg(test)]
mod framework_class_tests {
    use super::*;

    const MNF: &str = "Illuminate\\Database\\Eloquent\\ModelNotFoundException";
    const RNF: &str = "Illuminate\\Database\\RecordsNotFoundException";
    const HE: &str = "Symfony\\Component\\HttpKernel\\Exception\\HttpException";
    const NFHE: &str = "Symfony\\Component\\HttpKernel\\Exception\\NotFoundHttpException";
    const HEI: &str = "Symfony\\Component\\HttpKernel\\Exception\\HttpExceptionInterface";
    const QE: &str = "Illuminate\\Database\\QueryException";
    const PDO: &str = "PDOException";
    const VE: &str = "Illuminate\\Validation\\ValidationException";
    const AE: &str = "Illuminate\\Auth\\AuthenticationException";
    const RT: &str = "RuntimeException";

    /// The framework classes a catch may name (Cognate's `exceptions.rs` `FRAMEWORK_CATCHABLE`):
    /// what `Exception::caught` gives for each error that raises one is that class and its
    /// parents, PHP's chain, and none of the others. An error the generated code didn't raise as
    /// PHP's (a database driver's) is only `Exception` and `Throwable`, and
    /// `Exception::raised_as_php` (the generated catch's guard) is false for it alone.
    #[test]
    fn caught_tells_the_framework_classes_apart() {
        let every = [MNF, RNF, HE, NFHE, HEI, QE, PDO, VE, AE, RT, "Exception", "Throwable"];
        let cases: Vec<(&str, laravel::Error, Vec<&str>, bool)> = vec![
            (
                "findOrFail",
                laravel::Error::new(
                    404,
                    laravel::model::ModelNotFound {
                        model: "Packet",
                        key: Some("9".to_owned()),
                    },
                ),
                vec![MNF, RNF, RT, "Exception", "Throwable"],
                false,
            ),
            (
                "abort(403)",
                Exception::http(403, "Too far."),
                vec![HE, HEI, RT, "Exception", "Throwable"],
                false,
            ),
            (
                "abort(404)",
                Exception::http(404, ""),
                vec![NFHE, HE, HEI, RT, "Exception", "Throwable"],
                false,
            ),
            (
                "Laravel Rust's 404",
                laravel::abort(404),
                vec![NFHE, HE, HEI, RT, "Exception", "Throwable"],
                false,
            ),
            (
                "a database error the runtime models",
                Exception::app(
                    &[QE, PDO, RT, "Exception", "Throwable"],
                    "SQLSTATE[22P02]: Invalid text representation: 7 ERROR:  invalid input syntax for type bigint: \"abc\"",
                    Vec::new(),
                ),
                vec![QE, PDO, RT, "Exception", "Throwable"],
                false,
            ),
            (
                "a failed validation",
                laravel::Error::new(
                    422,
                    laravel::validation::InvalidInput::new()
                        .with("code", "The code field is required."),
                ),
                vec![VE, "Exception", "Throwable"],
                false,
            ),
            (
                "a missing login",
                laravel::abort(401),
                vec![AE, "Exception", "Throwable"],
                false,
            ),
            (
                "an error the generated code didn't raise as PHP's",
                laravel::Error::msg("connection reset by peer"),
                vec!["Exception", "Throwable"],
                true,
            ),
        ];
        for (name, error, is, foreign) in cases {
            let e = Exception::caught(&error, &[("Packet", "App\\Models\\Packet")]);
            for class in every {
                assert_eq!(e.is(class), is.contains(&class), "{name}: instanceof {class}");
            }
            assert_eq!(
                Exception::raised_as_php(&error, &e),
                !foreign,
                "{name}: raised as PHP's"
            );
            // PHP's text of a driver's error isn't known.
            assert_eq!(e.text().is_err(), foreign, "{name}: getMessage()");
        }
        let missing = laravel::Error::new(
            404,
            laravel::model::ModelNotFound {
                model: "Packet",
                key: Some("9".to_owned()),
            },
        );
        assert_eq!(
            Exception::caught(&missing, &[("Packet", "App\\Models\\Packet")]).message,
            "No query results for model [App\\Models\\Packet] 9"
        );
    }

    /// The guard a generated catch of `QueryException`, `PDOException` or `RuntimeException` runs
    /// before its own test: `raised_as_php` is false for an error the generated code didn't raise
    /// as PHP's (the 501), true for a database error the runtime models (the catch takes it as
    /// PHP's does) and for an app exception.
    #[test]
    fn raised_as_php_is_the_generated_catchs_guard() {
        let cases: Vec<(&str, laravel::Error, bool)> = vec![
            (
                "an error Laravel Rust reports (a database driver's)",
                laravel::Error::msg("connection reset by peer"),
                false,
            ),
            (
                "a database error the runtime models (22P02)",
                Exception::app(
                    &[QE, PDO, RT, "Exception", "Throwable"],
                    "SQLSTATE[22P02]: Invalid text representation: 7 ERROR:  invalid input syntax for type bigint: \"abc\"",
                    Vec::new(),
                ),
                true,
            ),
            (
                "an app exception",
                Exception::app(
                    &["App\\Exceptions\\PacketGone", RT, "Exception", "Throwable"],
                    "The packet is gone.",
                    Vec::new(),
                ),
                true,
            ),
        ];
        for (name, error, want) in cases {
            let caught = Exception::caught(&error, &[]);
            assert_eq!(Exception::raised_as_php(&error, &caught), want, "{name}");
        }
        // The 501 it answers is an error no catch takes.
        let refused = Exception::not_raised_as_php();
        let caught = Exception::caught(&refused, &[]);
        assert!(!caught.is("Throwable") && !caught.is(RT), "{:?}", caught.classes);
        assert_eq!(refused.status().as_u16(), 501);
    }
}

/// What Cognate's own stop is (a guard), for the tests of every file that raises one.
#[cfg(test)]
pub(crate) mod guard_tests {
    use super::*;

    #[test]
    fn only_the_postgres_numeric_decode_changes_the_response() {
        let cause = laravel::db::DatabaseError::ColumnDecode {
            index: "amount".into(),
            source: laravel::Error::msg("PostgreSQL numeric NaN is not supported").into(),
        };
        let response = || Response::new(String::new())
            .with_status(laravel::http::StatusCode::INTERNAL_SERVER_ERROR);
        let original = laravel::Error::new(500, cause);
        let (answer, guard) = numeric_response(response(), &original);
        assert_eq!(answer.status().as_u16(), 501);
        assert_guard("numeric read", &guard.unwrap());

        let app = Exception::http(500, original.to_string());
        let (answer, guard) = numeric_response(response(), &app);
        assert_eq!(answer.status().as_u16(), 500);
        assert!(guard.is_none());
    }

    /// `error` is Cognate's 501: no class a PHP `catch` can name takes it, and it says why.
    pub(crate) fn assert_guard(name: &str, error: &laravel::Error) {
        let caught = Exception::caught(error, &[]);
        for class in [
            "Throwable",
            "Exception",
            "Error",
            "ErrorException",
            "RuntimeException",
            "LogicException",
            "ArithmeticError",
            "TypeError",
            "ValueError",
            HTTP_EXCEPTION[0],
            HTTP_EXCEPTION[1],
        ] {
            assert!(!caught.is(class), "{name}: a catch of {class} takes it: {caught:?}");
        }
        assert_eq!(caught.classes, ["Cognate\\NotTranslated"], "{name}");
        assert_eq!(error.status().as_u16(), 501, "{name}");
        assert!(
            !caught.message.is_empty() && caught.message != "Not Implemented",
            "{name}: no reason"
        );
    }

    #[test]
    fn a_catch_that_cant_tell_is_a_guard() {
        assert_guard("a catch that can't tell", &Exception::not_raised_as_php());
    }
}

// ---------------------------------------------------------------------------------------------
// The JSON PHP's exception handler sends
// ---------------------------------------------------------------------------------------------

/// `Handler::prepareJsonResponse`'s `json_encode` flags (Laravel 13.45
/// `Foundation/Exceptions/Handler.php:1120-1128`): `JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES`,
/// a four-space indent, `/` as it is, characters past ASCII as `\uXXXX`.
pub const ERROR_JSON_FLAGS: i64 = crate::php::JSON_PRETTY_PRINT | crate::php::JSON_UNESCAPED_SLASHES;

/// The status and the body `prepareJsonResponse` sends for the PHP view of an error, with
/// `APP_DEBUG` off: `convertExceptionToArray` (`:1136-1147`) is `['message' => ...]`, an HTTP
/// exception's message with its status, else "Server Error" with a `500`.
pub fn error_json_body(e: &Exception) -> (u16, String) {
    let (status, message) = match e.status {
        Some(status) => (status, e.message.as_str()),
        None => (500, "Server Error"),
    };
    let body = crate::php::php_json_encode_flags(&serde_json::json!({ "message": message }), ERROR_JSON_FLAGS);
    (status, body)
}

#[cfg(test)]
mod model_not_found_tests {
    use super::*;

    /// php/tests/fixtures/model-not-found.json, which PHP wrote (the example app's
    /// `ModelNotFoundTest`): what Eloquent throws when `findOrFail($key)`, `firstOrFail()` or
    /// `refresh()` finds no row, as (call, model class, the key's PHP type, the key, message).
    const MODEL_NOT_FOUND_CASES: &[(&str, &str, &str, &str, &str)] = &[
        (r"findOrFail", r"Tests\Feature\MissingPacket", r"int", r"9", r"No query results for model [Tests\Feature\MissingPacket] 9"),
        (r"findOrFail", r"Tests\Feature\MissingPacket", r"int", r"-9", r"No query results for model [Tests\Feature\MissingPacket] -9"),
        (r"findOrFail", r"Tests\Feature\MissingPacket", r"string", r"9", r"No query results for model [Tests\Feature\MissingPacket] 9"),
        (r"findOrFail", r"Tests\Feature\MissingPacket", r"string", r"09", r"No query results for model [Tests\Feature\MissingPacket] 09"),
        (r"findOrFail", r"Tests\Feature\MissingPacket", r"string", r" 9", r"No query results for model [Tests\Feature\MissingPacket]  9"),
        (r"findOrFail", r"Tests\Feature\MissingPacket", r"string", r"9 ", r"No query results for model [Tests\Feature\MissingPacket] 9 "),
        (r"findOrFail", r"Tests\Feature\MissingPacket", r"string", r"+9", r"No query results for model [Tests\Feature\MissingPacket] +9"),
        (r"findOrFail", r"Tests\Feature\MissingPacket", r"string", r"abc", r"No query results for model [Tests\Feature\MissingPacket] abc"),
        (r"findOrFail", r"Tests\Feature\MissingPacket", r"string", r"", r"No query results for model [Tests\Feature\MissingPacket] "),
        (r"findOrFail", r"Tests\Feature\MissingPacket", r"null", r"", r"No query results for model [Tests\Feature\MissingPacket]."),
        (r"findOrFail", r"Tests\Feature\MissingPacket", r"bool", r"true", r"No query results for model [Tests\Feature\MissingPacket] 1"),
        (r"findOrFail", r"Tests\Feature\MissingPacket", r"bool", r"false", r"No query results for model [Tests\Feature\MissingPacket] "),
        (r"findOrFail", r"Tests\Feature\MissingPacket", r"float", r"9.5", r"No query results for model [Tests\Feature\MissingPacket] 9.5"),
        (r"findOrFail", r"Tests\Feature\MissingPacket", r"float", r"0.30000000000000004", r"No query results for model [Tests\Feature\MissingPacket] 0.3"),
        (r"findOrFail", r"Tests\Feature\MissingPacket", r"float", r"1.0e+25", r"No query results for model [Tests\Feature\MissingPacket] 1.0E+25"),
        (r"findOrFail", r"Tests\Feature\MissingLabel", r"string", r"abc", r"No query results for model [Tests\Feature\MissingLabel] abc"),
        (r"findOrFail", r"Tests\Feature\MissingLabel", r"string", r"05", r"No query results for model [Tests\Feature\MissingLabel] 05"),
        (r"findOrFail", r"Tests\Feature\MissingLabel", r"int", r"5", r"No query results for model [Tests\Feature\MissingLabel] 5"),
        (r"firstOrFail", r"Tests\Feature\MissingPacket", r"null", r"", r"No query results for model [Tests\Feature\MissingPacket]."),
        (r"refresh", r"Tests\Feature\MissingPacket", r"null", r"", r"No query results for model [Tests\Feature\MissingPacket]."),
    ];

    /// Each case's exception, as the generated code raises it (`Exception::model_not_found` with
    /// `crate::php::model_ids` of the key as the app gave it; no ids for `firstOrFail()` and
    /// `refresh()`): PHP's message; a 404 whose text (what Laravel Rust renders when nothing
    /// catches it) is that message; a catch of `ModelNotFoundException` takes it, the `null`
    /// key's included; the render callbacks see Laravel's `NotFoundHttpException` with it.
    #[test]
    fn a_missing_model_is_phps_model_not_found_exception() {
        for &(call, class, kind, key, message) in MODEL_NOT_FOUND_CASES {
            let value = match kind {
                "int" => serde_json::Value::from(key.parse::<i64>().unwrap()),
                "string" => serde_json::Value::from(key),
                "null" => serde_json::Value::Null,
                "bool" => serde_json::Value::Bool(key == "true"),
                "float" => serde_json::Value::from(key.parse::<f64>().unwrap()),
                other => panic!("a key of type {other}"),
            };
            let ids = if call == "findOrFail" {
                crate::php::model_ids(&value)
            } else {
                Vec::new()
            };
            match kind {
                "int" => assert_eq!(crate::php::model_ids(&key.parse::<i64>().unwrap()), ids),
                "string" => {
                    assert_eq!(crate::php::model_ids(&key.to_owned()), ids);
                    assert_eq!(crate::php::model_ids(&Some(key.to_owned())), ids);
                }
                "null" => assert_eq!(crate::php::model_ids(&None::<i64>), ids),
                _ => {}
            }
            let case = format!("{call}({kind} {key:?})");
            assert_eq!(model_not_found_message(class, &ids), message, "{case}");
            let error = Exception::model_not_found(class, ids);
            assert_eq!(error.status().as_u16(), 404, "{case}");
            assert_eq!(error.to_string(), message, "{case}");
            let caught = Exception::caught(&error, &[]);
            assert!(
                caught.is("Illuminate\\Database\\Eloquent\\ModelNotFoundException"),
                "{case}"
            );
            assert_eq!(caught.message, message, "{case}");
            let seen = Exception::of(&error);
            assert_eq!(seen.classes, NOT_FOUND_HTTP_EXCEPTION, "{case}");
            let answered = prepared_message(message.to_owned(), MISSING_MODEL_HIDDEN, app_debug());
            assert_eq!((seen.message, seen.status), (answered, Some(404)), "{case}");
        }
    }

    /// Laravel 13.50 hides the model's class and key where `APP_DEBUG` is off; earlier ones don't.
    #[test]
    fn a_missing_model_is_hidden_since_laravel_13_50() {
        let named = "No query results for model [App\\Models\\Packet] 9";
        for (hidden, debug, answer) in [
            (false, false, named),
            (false, true, named),
            (true, false, "Not Found"),
            (true, true, named),
        ] {
            assert_eq!(prepared_message(named.to_owned(), hidden, debug), answer, "{hidden} {debug}");
        }
    }

    /// Laravel Rust's own `ModelNotFound` (a model's `find_or_fail`), as a catch sees it: the same
    /// message, with the PHP class of the model.
    #[test]
    fn laravel_rusts_model_not_found_has_phps_message() {
        let models = [("Packet", "App\\Models\\Packet")];
        for (key, message) in [
            (Some("9"), "No query results for model [App\\Models\\Packet] 9"),
            (None, "No query results for model [App\\Models\\Packet]."),
        ] {
            let missing = laravel::Error::new(
                404,
                laravel::model::ModelNotFound {
                    model: "Packet",
                    key: key.map(str::to_owned),
                },
            );
            assert_eq!(Exception::caught(&missing, &models).message, message);
        }
    }
}

#[cfg(test)]
mod error_json_tests {
    use super::*;

    #[test]
    fn gateway_errors_keep_their_status_and_hide_the_transport_message() {
        let error = laravel::Error::new(502, std::io::Error::other("private transport details"));
        let e = Exception::of(&error);
        assert_eq!(e.status, Some(502));
        assert_eq!(error_json_body(&e), (502, "{\n    \"message\": \"Server Error\"\n}".to_owned()));
    }

    /// php/tests/fixtures/error-json.json, which PHP wrote (the example app's `ErrorJsonTest`):
    /// what Laravel's exception handler sends, with `APP_DEBUG` off, for an error a JSON request
    /// ends with, as (case, the handler's render, status, `Content-Type`, `Cache-Control`, body).
    pub(super) const ERROR_JSON_CASES: &[(&str, &str, u16, &str, &str, &str)] = &[
        ("abort 403 with a message", "prepareJsonResponse", 403, "application/json", "no-cache, private", "{\n    \"message\": \"Eri\\u015fim yok: /y\\u00f6netim/ayarlar \\ud83e\\uded6\"\n}"),
        ("abort 404 without a message", "prepareJsonResponse", 404, "application/json", "no-cache, private", "{\n    \"message\": \"\"\n}"),
        ("abort 418 with quotes and a backslash", "prepareJsonResponse", 418, "application/json", "no-cache, private", "{\n    \"message\": \"\\u00c7ay/kahve \\\"demli\\\" \\\\ \\u2615\"\n}"),
        ("abort 500 with a message", "prepareJsonResponse", 500, "application/json", "no-cache, private", "{\n    \"message\": \"\\u0130\\u00e7/hata\"\n}"),
        ("abort 503 with a message", "prepareJsonResponse", 503, "application/json", "no-cache, private", "{\n    \"message\": \"Bak\\u0131m/\\u00e7al\\u0131\\u015fma\"\n}"),
        ("a model that is not found", "prepareJsonResponse", 404, "application/json", "no-cache, private", "{\n    \"message\": \"No query results for model [App\\\\Models\\\\\\u00dcr\\u00fcn] a/\\u00e7\"\n}"),
        ("the router 404, an encoded path", "prepareJsonResponse", 404, "application/json", "no-cache, private", "{\n    \"message\": \"The route error-json/yok/%C3%BC/x could not be found.\"\n}"),
        ("the router 404, a raw UTF-8 path", "prepareJsonResponse", 404, "application/json", "no-cache, private", "{\n    \"message\": \"The route error-json/yok/\\u00fc/x could not be found.\"\n}"),
        ("the router 405, a raw UTF-8 path", "prepareJsonResponse", 405, "application/json", "no-cache, private", "{\n    \"message\": \"The POST method is not supported for route error-json/\\u00e7ay/1. Supported methods: GET, HEAD.\"\n}"),
        ("the production 500", "prepareJsonResponse", 500, "application/json", "no-cache, private", "{\n    \"message\": \"Server Error\"\n}"),
        ("a validation error", "invalidJson", 422, "application/json", "no-cache, private", "{\"message\":\"The ad\\/soyad field is required.\",\"errors\":{\"ad\\/soyad\":[\"The ad\\/soyad field is required.\"]}}"),
        ("an unauthenticated request", "unauthenticated", 401, "application/json", "no-cache, private", "{\"message\":\"Oturum\\/\\u015f a\\u00e7\\u0131lmad\\u0131\"}"),
    ];

    fn case(name: &str) -> (u16, &'static str) {
        let (_, _, status, _, _, body) = ERROR_JSON_CASES
            .iter()
            .find(|c| c.0 == name)
            .unwrap_or_else(|| panic!("no case {name:?}"));
        (*status, body)
    }

    /// Every body `prepareJsonResponse` sent is PHP's `json_encode` of `['message' => ...]` with
    /// its flags, byte for byte: the indent, `/`, `"`, `\` and characters past ASCII (a surrogate
    /// pair's included).
    #[test]
    fn prepare_json_response_bodies_are_phps_bytes() {
        for &(name, render, _, _, _, body) in ERROR_JSON_CASES {
            if render != "prepareJsonResponse" {
                continue;
            }
            let message = serde_json::from_str::<serde_json::Value>(body).unwrap()["message"]
                .as_str()
                .unwrap()
                .to_owned();
            // `JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES` (ext/json `php_json.h`: 128 and 64).
            let encoded = crate::php::php_json_encode_flags(&serde_json::json!({ "message": message }), 128 | 64);
            assert_eq!(encoded, body, "{name}");
        }
    }

    /// The errors the generated code raises (`abort()`, a model that isn't found, any other error)
    /// answer PHP's status and bytes.
    #[test]
    fn the_generated_codes_errors_answer_phps_json() {
        let raised = [
            ("abort 403 with a message", Exception::http(403, "Erişim yok: /yönetim/ayarlar 🫖")),
            ("abort 404 without a message", Exception::http(404, String::new())),
            ("abort 418 with quotes and a backslash", Exception::http(418, "Çay/kahve \"demli\" \\ ☕")),
            ("abort 500 with a message", Exception::http(500, "İç/hata")),
            ("abort 503 with a message", Exception::http(503, "Bakım/çalışma")),
            (
                "a model that is not found",
                Exception::model_not_found("App\\Models\\Ürün", vec!["a/ç".to_owned()]),
            ),
            ("the production 500", laravel::Error::msg("gizli/ş")),
        ];
        for (name, error) in raised {
            let (status, mut body) = case(name);
            // The table is Laravel 13.49's.
            if name == "a model that is not found" && MISSING_MODEL_HIDDEN {
                body = "{\n    \"message\": \"Not Found\"\n}";
            }
            assert_eq!(error_json_body(&Exception::of(&error)), (status, body.to_owned()), "{name}");
        }
        assert_eq!(ERROR_JSON_FLAGS, 128 | 64);
    }
}
