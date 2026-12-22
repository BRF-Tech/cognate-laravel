
//! PHP's request input on laravel-rust. Laravel reads `$request->input()` as
//! `getInputSource()->all() + query->all()` (`Http/Concerns/InteractsWithInput.php` `input`):
//! the JSON body for a request PHP calls JSON, the query for a real `GET`/`HEAD`, else the request
//! bag, then the query's keys the source lacks. laravel-rust reads the body alone. Here:
//!
//! - [`php_source`] is the one rule of which source PHP reads, for the app's Laravel major
//!   ([`LARAVEL_MAJOR`]); a request whose source isn't the same on every PHP version this app may
//!   run on is [`Source::NotHere`].
//! - [`merge_input`] records the source and arms the merge on forms. For other requests,
//!   [`input_tree`] adds the query to a copy of the body input. Laravel Rust shares a JSON
//!   object's tree with `json()` and has no input tree for some bodies.
//! - [`input_check`] (on the routes that read input: [`INPUT_ROUTES`]) answers `501` for a
//!   request whose source is `NotHere` and for a JSON body laravel-rust can't read (its `400`), and
//!   marks a JSON body that is a non-empty list or a scalar, before the session, CSRF and the
//!   handler's extractor read the body. The same bytes go on; a body over its limit still gets
//!   laravel-rust's own `413`.

use std::sync::{Mutex, PoisonError};

use laravel::axum::http::{HeaderMap, Method, header};
use laravel::http::{Next, Request, Response, middleware};
use serde_json::{Map, Value};

/// The largest body laravel-rust reads into memory on a route: its `LimitBody` default (2 MB),
/// which the app never changes.
pub const BODY_LIMIT: usize = 2 * 1024 * 1024;

/// Where PHP's `input()` takes its values from, before the query's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// `json()`: the JSON body's object, as laravel-rust reads it.
    Json,
    /// The request bag laravel-rust reads too: a form, or a multipart form's text fields.
    Body,
    /// An empty request bag (a body of another type): the query alone.
    Empty,
    /// A real `GET` or `HEAD` that isn't JSON: the query alone, whatever the body holds.
    Query,
    /// Not translated here: PHP's source depends on what this rule names.
    NotHere(&'static str),
}

/// The source on a request, set by [`merge_input`].
#[derive(Debug, Clone, Copy)]
pub struct InputSource(pub Source);

/// A JSON body that is a non-empty list or a scalar: laravel-rust's input is empty, PHP's has the
/// list's keys (`0`, `1`, ..) or `0` for the scalar. Set by [`input_check`].
#[derive(Debug, Clone, Copy)]
pub struct NonObjectJson;

/// How laravel-rust reads a body by its `Content-Type` (laravel-rust-http 0.1.5
/// `BodyKind::of`, http/request.rs:116-133: the media type before `;`, trimmed, lowercased).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RustKind {
    Json,
    Form,
    Multipart,
    Other,
}

/// laravel-rust's reading of a `Content-Type` (none, or not text: `Other`).
pub fn rust_kind(content_type: Option<&str>) -> RustKind {
    let media = content_type
        .and_then(|value| value.split(';').next())
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    match media.as_str() {
        "application/json" => RustKind::Json,
        "application/x-www-form-urlencoded" => RustKind::Form,
        "multipart/form-data" => RustKind::Multipart,
        json if json.ends_with("+json") => RustKind::Json,
        _ => RustKind::Other,
    }
}

/// PHP's `$request->isJson()` (`Http/Concerns/InteractsWithContentTypes.php` `isJson`): the
/// `Content-Type` contains `/json` or `+json`, any letter case on Laravel 13
/// (`Str::contains(.., ignoreCase: true)`), exact case on Laravel 12. `None` when the answer
/// depends on the major and the app's is unknown.
pub fn php_is_json(content_type: &str, major: Option<u64>) -> Option<bool> {
    let exact = content_type.contains("/json") || content_type.contains("+json");
    let lower = content_type.to_ascii_lowercase();
    let any_case = lower.contains("/json") || lower.contains("+json");
    match major {
        Some(13) => Some(any_case),
        Some(12) => Some(exact),
        _ if exact == any_case => Some(exact),
        _ => None,
    }
}

/// Where PHP's `input()` reads from, for a request's real method and headers.
///
/// - JSON (`isJson`): `json()`; laravel-rust must read the same body as JSON.
/// - `GET`/`HEAD` otherwise: the query (`Http/Request.php` `getInputSource`).
/// - `POST`: `$_POST`, which PHP's SAPI fills for a form and a multipart form, the media type in
///   any letter case.
/// - `PUT`, `PATCH`, `DELETE`, `QUERY` (Symfony `Request::createFromGlobals`, Request.php:300-323):
///   PHP 8.3 parses the body as a form only when there is no `Content-Type` or it starts with
///   lowercase `application/x-www-form-urlencoded`; PHP 8.4 calls `request_parse_body()`, which
///   reads any letter case and multipart too, and nothing without a type. Same on both: a lowercase
///   form type, a body of another type (empty bag), no body.
/// - Any other method: an empty bag.
pub fn php_source(method: &Method, headers: &HeaderMap, major: Option<u64>) -> Source {
    let content_type = match headers.get(header::CONTENT_TYPE) {
        None => None,
        Some(value) => match value.to_str() {
            Ok(text) => Some(text),
            Err(_) => return Source::NotHere("a Content-Type that isn't plain text"),
        },
    };
    let media = content_type
        .and_then(|value| value.split(';').next())
        .unwrap_or_default()
        .trim();
    if media.contains([',', ' ', '\t']) {
        return Source::NotHere("a Content-Type PHP's SAPI cuts at a comma or a space");
    }
    let kind = rust_kind(content_type);
    let Some(json) = php_is_json(content_type.unwrap_or_default(), major) else {
        return Source::NotHere("a JSON Content-Type in mixed case, with the app's Laravel major unknown");
    };
    if json {
        return if kind == RustKind::Json {
            Source::Json
        } else {
            Source::NotHere("a Content-Type PHP reads as JSON and laravel-rust doesn't")
        };
    }
    if kind == RustKind::Json {
        return Source::NotHere("a Content-Type laravel-rust reads as JSON and PHP doesn't");
    }
    if method == Method::GET || method == Method::HEAD {
        return Source::Query;
    }
    if method == Method::POST {
        return match kind {
            RustKind::Form | RustKind::Multipart => Source::Body,
            _ => Source::Empty,
        };
    }
    let parses = matches!(method.as_str(), "PUT" | "PATCH" | "DELETE" | "QUERY");
    match (content_type, kind) {
        (None, _) if parses && has_body(headers) => {
            Source::NotHere("a non-POST body without a Content-Type (PHP 8.3 reads a form, 8.4 nothing)")
        }
        (None, _) => Source::Empty,
        (Some(t), RustKind::Form) if parses && t.starts_with("application/x-www-form-urlencoded") => Source::Body,
        (Some(_), RustKind::Form) if parses => {
            Source::NotHere("a non-POST form whose Content-Type isn't lowercase (PHP 8.4 reads it, 8.3 doesn't)")
        }
        (Some(_), RustKind::Multipart) if parses => {
            Source::NotHere("a non-POST multipart form (PHP 8.4 reads it, 8.3 doesn't)")
        }
        (Some(_), RustKind::Form | RustKind::Multipart) => {
            Source::NotHere("a form on a method PHP reads no body for (laravel-rust reads it)")
        }
        (Some(_), _) => Source::Empty,
    }
}

/// Whether the request says it has a body: a `Content-Length` over 0, or a `Transfer-Encoding`.
fn has_body(headers: &HeaderMap) -> bool {
    if headers.contains_key(header::TRANSFER_ENCODING) {
        return true;
    }
    match headers.get(header::CONTENT_LENGTH) {
        None => false,
        Some(value) => value.to_str().map_or(true, |length| length.trim() != "0"),
    }
}

/// Read all query keys through the framework, including bracketed and repeated keys.
/// The map represents the whole input. There is no individual field to validate.
#[derive(laravel::validation::Validate)]
struct QueryValues {
    #[serde(skip)]
    fields: Map<String, Value>,
}

impl laravel::http::QueryInput for QueryValues {}

impl<'de> serde::Deserialize<'de> for QueryValues {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self { fields: serde::Deserialize::deserialize(deserializer)? })
    }
}

/// The framework reads the URI synchronously. Keep the poll local so a middleware
/// never holds a request borrow across a suspension point.
fn query_values(request: &Request) -> laravel::Result<Map<String, Value>> {
    if request.uri().query().is_none() {
        return Ok(Map::new());
    }
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut probe = std::pin::pin!(request.query::<QueryValues>());
    match std::future::Future::poll(probe.as_mut(), &mut cx) {
        std::task::Poll::Ready(Ok(query)) => Ok(query.fields),
        std::task::Poll::Ready(Err(_)) => Err(not_here(request, "a query laravel-rust cannot decode")),
        std::task::Poll::Pending => Err(not_here(request, "a query laravel-rust doesn't read at once")),
    }
}

fn has_form(request: &Request) -> bool {
    matches!(rust_kind(request.header(header::CONTENT_TYPE)), RustKind::Form | RustKind::Multipart)
}

/// PHP's array union leaves the body's keys intact, including an explicit null.
fn add_missing(input: &mut Map<String, Value>, query: Map<String, Value>) {
    for (key, value) in query {
        input.entry(key).or_insert(value);
    }
}

/// A repeated query read presents the same map. Keep the transform armed until
/// a different map (the body) arrives, then leave every subsequent read alone.
fn merge_once(request: &mut Request, source: Source, query: Map<String, Value>) {
    let pending = Mutex::new(Some(query));
    request.transform_input(move |input| {
        let mut slot = pending.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.as_ref().is_some_and(|query| *query == *input) {
            return;
        }
        if let Some(query) = slot.take() {
            if source == Source::Query {
                *input = query;
            } else {
                add_missing(input, query);
            }
        }
    });
}

/// Only forms have a body input tree separate from the JSON reader.
pub fn arm(request: &mut Request) {
    let mut source = php_source(request.method(), request.headers(), LARAVEL_MAJOR);
    if !matches!(source, Source::NotHere(_)) && has_form(request) {
        match query_values(request) {
            Ok(query) => merge_once(request, source, query),
            Err(_) => source = Source::NotHere("the request query could not be read"),
        }
    }
    request.extensions_mut().insert(InputSource(source));
}

/// The global middleware, first of all: [`arm`].
#[middleware]
pub async fn merge_input(mut request: Request, next: Next) -> laravel::Result<Response> {
    arm(&mut request);
    Ok(next.run(request).await)
}

/// Whether the request's route reads its input ([`INPUT_ROUTES`]).
fn reads_input(request: &Request) -> bool {
    let Some(route) = request.current_route() else {
        return false;
    };
    let method = request.method().as_str();
    INPUT_ROUTES
        .iter()
        .any(|(methods, uri, domain)| *uri == route.uri() && *domain == route.domain() && methods.contains(&method))
}

/// Cognate's `501` (`crate::php::not_translated`): the log names the request and what of its
/// input isn't translated here.
pub fn not_here(request: &Request, why: &str) -> laravel::Error {
    crate::php::not_translated(format!(
        "{} {}: the request's input isn't translated here: {why} (src/http/php_input.rs)",
        request.method(),
        request.uri().path()
    ))
}

/// `Err(501)` for a request whose source isn't read here.
pub fn here(request: &Request) -> laravel::Result<()> {
    match request.extension::<InputSource>() {
        Some(InputSource(Source::NotHere(why))) => Err(not_here(request, why)),
        _ => Ok(()),
    }
}

/// The check before anything reads the body, on a route that reads its input; any other route
/// goes on untouched.
#[middleware]
pub async fn input_check(request: Request, next: Next) -> laravel::Result<Response> {
    if !reads_input(&request) {
        return Ok(next.run(request).await);
    }
    here(&request)?;
    if !matches!(request.extension::<InputSource>(), Some(InputSource(Source::Json))) {
        return Ok(next.run(request).await);
    }
    let request = check_json(request).await?;
    Ok(next.run(request).await)
}

/// A JSON body, read under [`BODY_LIMIT`] and put back byte for byte: `501` when laravel-rust's
/// own reading of these bytes fails (invalid JSON, only whitespace: its `400`), marked
/// [`NonObjectJson`] when it is a non-empty list or a scalar. A body over the limit goes on as a
/// body over the same limit, so reading it gives laravel-rust's own `413`.
pub async fn check_json(request: Request) -> laravel::Result<Request> {
    let mut http = request.into_http();
    let body = std::mem::take(http.body_mut());
    // Read the transport through Laravel Rust. Without a content type this
    // reads only bytes and preserves the framework's distinction between
    // a stalled body (408) and a broken stream (400). Check the JSON below.
    let limited = http_body_util::Limited::new(body, BODY_LIMIT);
    let mut raw = Request::from_http(laravel::axum::http::Request::new(
        laravel::axum::body::Body::new(limited),
    ));
    let bytes = match raw.load_input().await {
        Ok(()) => raw.content().cloned().ok_or_else(|| laravel::abort(400))?,
        Err(error) if error.status().as_u16() == 413 => {
            *http.body_mut() = laravel::axum::body::Body::from(vec![b' '; BODY_LIMIT + 1]);
            return Ok(Request::from_http(http));
        }
        Err(error) => return Err(error),
    };
    let mut non_object = false;
    if !bytes.is_empty() {
        let mut probe = laravel::axum::http::Request::new(laravel::axum::body::Body::from(bytes.clone()));
        if let Some(content_type) = http.headers().get(header::CONTENT_TYPE) {
            probe.headers_mut().insert(header::CONTENT_TYPE, content_type.clone());
        }
        let mut probe = Request::from_http(probe);
        if probe.load_input().await.is_err() {
            let request = Request::from_http(http);
            return Err(not_here(
                &request,
                "a JSON body laravel-rust can't read (invalid JSON, or only whitespace)",
            ));
        }
        // The framework's fast syntax scan skips string values. A lone
        // UTF-16 surrogate can pass it and then lose the whole input object.
        non_object = match serde_json::from_slice::<Value>(&bytes) {
            Ok(Value::String(_) | Value::Number(_) | Value::Bool(_)) => true,
            Ok(Value::Array(list)) => !list.is_empty(),
            Ok(_) => false,
            Err(_) => return Err(not_here(
                &Request::from_http(http),
                "a JSON body whose values cannot be decoded",
            )),
        };
    }
    *http.body_mut() = laravel::axum::body::Body::from(bytes);
    if non_object {
        http.extensions_mut().insert(NonObjectJson);
    }
    Ok(Request::from_http(http))
}

/// The framework creates an input object for a JSON body only if it starts with
/// an opening brace after whitespace. The body has already passed its JSON check.
fn json_object(request: &Request) -> bool {
    matches!(request.extension::<InputSource>(), Some(InputSource(Source::Json)))
        && request.content().is_some_and(|body| body.trim_ascii_start().starts_with(b"{"))
}

/// What [`before_validate`] asks of an input's rules.
#[derive(Debug, Clone, Copy, Default)]
pub struct RuleKeys {
    /// A rule key is a number or starts with `*`.
    pub odd: bool,
    /// The keys with a `lowercase` rule, and those with an `uppercase` one.
    pub lowercase: &'static [&'static str],
    pub uppercase: &'static [&'static str],
}

impl From<bool> for RuleKeys {
    fn from(odd: bool) -> Self {
        Self {
            odd,
            ..Self::default()
        }
    }
}

/// Before `$request->validate([...])`: the body read, and `501` where laravel-rust's validation
/// would answer otherwise than PHP's:
///
/// - a rule key is all digits or starts with `*` and the JSON body is a non-empty list or a scalar
///   (PHP's input then has keys `0`, `1`, ..; laravel-rust's none);
/// - a `lowercase` or `uppercase` rule of a value that isn't text (PHP compares `mb_strtolower()`'s
///   text with the value by `===`, laravel-rust with the value's text), or of a text PHP 8.3 to 8.6
///   don't all map alike (`crate::php_case`).
pub async fn before_validate(request: &mut Request, rules: impl Into<RuleKeys>) -> laravel::Result<()> {
    let rules = rules.into();
    here(request)?;
    request.load_input().await?;
    if !rules.lowercase.is_empty() || !rules.uppercase.is_empty() {
        let tree = request.parse::<Map<String, Value>>()?;
        let settled: [(&[&str], fn(&str) -> bool); 2] = [
            (rules.lowercase, crate::php_case::lower_settled),
            (rules.uppercase, crate::php_case::upper_settled),
        ];
        for (keys, settled) in settled {
            for value in keys.iter().filter_map(|key| tree.get(*key)) {
                match value {
                    Value::Null => {}
                    Value::String(text) if settled(text) => {}
                    Value::String(_) => return Err(not_here(request, crate::php_case::GAP)),
                    _ => return Err(not_here(request, "a value that isn't text under a `lowercase` or `uppercase` rule")),
                }
            }
        }
    }
    if rules.odd && request.extension::<NonObjectJson>().is_some() {
        return Err(not_here(
            request,
            "a JSON body that is a list or a scalar, validated with a rule key that is a number or starts with `*`",
        ));
    }
    // The validator reads the request itself. Delay the JSON merge until this point
    // so ordinary input reads never change what the JSON extractor returns.
    if json_object(request) && request.uri().query().is_some() {
        let query = query_values(request)?;
        if !query.is_empty() {
            merge_once(request, Source::Json, query);
        }
    }
    Ok(())
}

/// Keep authorization and rule selection on the original request. Only
/// generated text validators with request-independent rules can validate
/// a query when the framework has no body input object to transform.
pub async fn validate<T>(
    request: &mut Request,
    rules: impl Into<RuleKeys>,
    keys: &[&str],
    query_text: bool,
) -> laravel::Result<T>
where
    T: serde::de::DeserializeOwned + laravel::validation::ValidatesRequest + Send,
{
    before_validate(request, rules).await?;
    let query = (!has_form(request) && !json_object(request) && !keys.is_empty() && request.uri().query().is_some())
        .then(|| query_values(request));
    if query_text && let Some(Ok(query)) = &query && keys.iter().any(|key| query.contains_key(*key)) {
        if !T::authorize(request).await? {
            return Err(laravel::abort_with(403, "This action is unauthorized."));
        }
        let mut value: T = serde_json::from_value(Value::Object(query.clone()))
            .map_err(|_| not_here(request, "query fields that do not decode as plain text"))?;
        value.transform();
        let rules = value.rules(request, T::declared_rules()).await?;
        match rules.validate(query).await {
            // Standalone validation cannot flash old input for a browser redirect.
            Err(laravel::validation::ValidationError::Invalid(_)) if !request.wants_json() => {
                return Err(not_here(request, "a validation redirect with old query input"));
            }
            result => result?,
        }
        return Ok(value);
    }

    // Even on an unsupported query, honor authorization failures first.
    let result = match request.validate::<T>().await {
        Err(laravel::validation::ValidationError::Failed(error)) => return Err(error),
        result => result,
    };
    if let Some(query) = query {
        let query = query?;
        if let Some(key) = keys.iter().copied().find(|key| query.contains_key(*key)) {
            return Err(not_here(request, &format!(
                "validation cannot read query field `{key}` without a body input object"
            )));
        }
    }
    Ok(result?)
}

/// PHP's `$request->input()`: add the transformed query when there was no form merge.
/// A text body, an empty body and a JSON list have no framework input object to transform.
pub async fn input_tree(request: &mut Request) -> laravel::Result<Map<String, Value>> {
    here(request)?;
    request.load_input().await?;
    let mut input = request.parse::<Map<String, Value>>()?;
    if !has_form(request) {
        add_missing(&mut input, query_values(request)?);
    }
    Ok(input)
}
