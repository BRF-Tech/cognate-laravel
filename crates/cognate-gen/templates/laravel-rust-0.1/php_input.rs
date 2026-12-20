
//! PHP's request input on laravel-rust. Laravel reads `$request->input()` as
//! `getInputSource()->all() + query->all()` (`Http/Concerns/InteractsWithInput.php` `input`):
//! the JSON body for a request PHP calls JSON, the query for a real `GET`/`HEAD`, else the request
//! bag, then the query's keys the source lacks. laravel-rust reads the body alone. Here:
//!
//! - [`php_source`] is the one rule of which source PHP reads, for the app's Laravel major
//!   ([`LARAVEL_MAJOR`]); a request whose source isn't the same on every PHP version this app may
//!   run on is [`Source::NotHere`].
//! - [`merge_input`] (global, first) makes laravel-rust's input tree PHP's `input()`: a transform
//!   that keeps the query as laravel-rust parses it, and adds it to the body's input when the body is
//!   read (PHP's `+`: the body's key wins), once. It reads nothing itself, so the raw body
//!   (`content()`), the JSON body (`json()`) and the query (`query()`) keep their own sources.
//! - [`input_check`] (on the routes that read input: [`INPUT_ROUTES`]) answers `501` for a
//!   request whose source is `NotHere` and for a JSON body laravel-rust can't read (its `400`), and
//!   marks a JSON body that is a non-empty list or a scalar, before the session, CSRF and the
//!   handler's extractor read the body. The same bytes go on; a body over its limit still gets
//!   laravel-rust's own `413`.

use std::sync::{Arc, Mutex, PoisonError};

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

/// The query as laravel-rust parses it, for [`merge_input`]'s transform to keep.
#[laravel::query]
struct QueryProbe {
    cognate_probe: Option<String>,
}

/// What the transform has done so far.
enum Merge {
    /// It hasn't seen the query yet.
    Capturing,
    /// It holds the query, until the body's input comes.
    Armed(Map<String, Value>),
    /// It added the query to the body's input; it does nothing more.
    Disarmed,
}

/// The transform: first the query (kept), then the body's input, once: PHP's `source + query`
/// (the source alone's keys first, the query's keys it lacks after), or the query alone for
/// [`Source::Query`]. A map equal to the query it holds is the query read again (or a body that
/// is the query): left as it is, still armed.
fn merge(state: &Mutex<Merge>, source: Source, map: &mut Map<String, Value>) {
    let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
    match std::mem::replace(&mut *state, Merge::Disarmed) {
        Merge::Capturing => *state = Merge::Armed(map.clone()),
        Merge::Armed(query) if *map == query => *state = Merge::Armed(query),
        Merge::Armed(query) => {
            if source == Source::Query {
                *map = query;
            } else {
                for (key, value) in query {
                    map.entry(key).or_insert(value);
                }
            }
        }
        Merge::Disarmed => {}
    }
}

/// Sets the request's [`InputSource`] and, for a source read here, arms the merge: the query is
/// read once, through the transform, here. `query()` reads the URI only and never waits, so it
/// is polled here to its end, holding no borrow of the request across an `.await` (a middleware's
/// future must be `Send`); were it ever to wait, the request's input is not read here (`501`).
pub fn arm(request: &mut Request) {
    let source = php_source(request.method(), request.headers(), LARAVEL_MAJOR);
    request.extensions_mut().insert(InputSource(source));
    if matches!(source, Source::NotHere(_)) {
        return;
    }
    let state = Arc::new(Mutex::new(Merge::Capturing));
    let held = Arc::clone(&state);
    request.transform_input(move |map| merge(&held, source, map));
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    let ready = {
        let mut probe = std::pin::pin!(request.query::<QueryProbe>());
        std::future::Future::poll(probe.as_mut(), &mut context).is_ready()
    };
    if !ready {
        request
            .extensions_mut()
            .insert(InputSource(Source::NotHere("a query laravel-rust doesn't read at once")));
    }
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
    let bytes = match laravel::axum::body::to_bytes(body, BODY_LIMIT).await {
        Ok(bytes) => bytes,
        Err(error) if is_over_limit(&error) => {
            *http.body_mut() = laravel::axum::body::Body::from(vec![b' '; BODY_LIMIT + 1]);
            return Ok(Request::from_http(http));
        }
        Err(error) => return Err(laravel::Error::new(laravel::http::StatusCode::BAD_REQUEST, error)),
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
        non_object = matches!(
            serde_json::from_slice::<Value>(&bytes),
            Ok(Value::String(_) | Value::Number(_) | Value::Bool(_))
        ) || matches!(serde_json::from_slice::<Value>(&bytes), Ok(Value::Array(list)) if !list.is_empty());
    }
    *http.body_mut() = laravel::axum::body::Body::from(bytes);
    if non_object {
        http.extensions_mut().insert(NonObjectJson);
    }
    Ok(Request::from_http(http))
}

/// laravel-rust's own test for a body read past its limit (http/request.rs `is_over_limit`).
fn is_over_limit(error: &(dyn std::error::Error + 'static)) -> bool {
    std::iter::successors(Some(error), |&error| error.source())
        .any(<dyn std::error::Error>::is::<http_body_util::LengthLimitError>)
}

/// Before `$request->validate([...])`: the body read, and `501` when a rule key is all digits or
/// starts with `*` (`odd_keys`) and the JSON body is a non-empty list or a scalar (PHP's input
/// then has keys `0`, `1`, ..; laravel-rust's none).
pub async fn before_validate(request: &mut Request, odd_keys: bool) -> laravel::Result<()> {
    here(request)?;
    request.load_input().await?;
    if odd_keys && request.extension::<NonObjectJson>().is_some() {
        return Err(not_here(
            request,
            "a JSON body that is a list or a scalar, validated with a rule key that is a number or starts with `*`",
        ));
    }
    Ok(())
}

/// PHP's `$request->input()`: laravel-rust's input tree after the body is read, files left out.
pub async fn input_tree(request: &mut Request) -> laravel::Result<Map<String, Value>> {
    here(request)?;
    request.load_input().await?;
    request.parse::<Map<String, Value>>()
}
