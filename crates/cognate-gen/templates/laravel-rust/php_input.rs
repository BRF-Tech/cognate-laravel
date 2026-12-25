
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

use std::sync::{Arc, Mutex, OnceLock, PoisonError};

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

thread_local! {
    /// Whether the input a transform is given is the query's ([`read_query`]), not the body's.
    static READS_QUERY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The query as `T`, the request's transforms applied. The framework reads the URI synchronously:
/// the poll stays local, so a middleware never holds a request borrow across a suspension point.
/// `None` when it doesn't read it at once.
pub fn read_query<T: laravel::http::QueryInput + serde::de::DeserializeOwned + Send>(request: &Request) -> Option<laravel::Result<T>> {
    /// Puts the mark back however the read ends.
    struct Mark(bool);
    impl Drop for Mark {
        fn drop(&mut self) {
            READS_QUERY.set(self.0);
        }
    }
    let _mark = Mark(READS_QUERY.replace(true));
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut probe = std::pin::pin!(request.query::<T>());
    match std::future::Future::poll(probe.as_mut(), &mut cx) {
        std::task::Poll::Ready(query) => Some(query),
        std::task::Poll::Pending => None,
    }
}

fn query_values(request: &Request) -> laravel::Result<Map<String, Value>> {
    if request.uri().query().is_none() {
        return Ok(Map::new());
    }
    match read_query::<QueryValues>(request) {
        Some(Ok(query)) => Ok(query.fields),
        Some(Err(_)) => Err(not_here(request, "a query laravel-rust cannot decode")),
        None => Err(not_here(request, "a query laravel-rust doesn't read at once")),
    }
}

/// A multipart form, the only body with uploaded files.
pub fn multipart(request: &Request) -> bool {
    rust_kind(request.header(header::CONTENT_TYPE)) == RustKind::Multipart
}

/// Whether laravel-rust's own input has the query's keys, once validating merged them.
pub fn merges_query(request: &Request) -> bool {
    has_form(request) || json_object(request) || request.uri().query().is_none_or(str::is_empty)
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

/// Remember which keys came only from the query before the framework combined the bags.
/// A later merge() inserts new body fields ahead of these keys, even after validation.
#[derive(Clone, Default)]
struct QueryOnly(Arc<OnceLock<Vec<String>>>);

/// A repeated query read presents the same map. Keep the transform armed until
/// a different map (the body) arrives, then leave every subsequent read alone.
fn merge_once(request: &mut Request, source: Source, query: Map<String, Value>) {
    let only = if query.is_empty() || source == Source::Query {
        None
    } else {
        let keys = request.extension::<QueryOnly>().cloned().unwrap_or_default();
        request.extensions_mut().insert(keys.clone());
        Some(keys)
    };
    let pending = Mutex::new(Some(query));
    request.transform_input(move |input| {
        // A read of the query alone.
        if READS_QUERY.get() {
            return;
        }
        let mut slot = pending.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.as_ref().is_some_and(|query| *query == *input) {
            return;
        }
        if let Some(query) = slot.take() {
            if source == Source::Query {
                *input = query;
            } else {
                if let Some(keys) = &only {
                    keys.0.get_or_init(|| query.keys().filter(|k| !input.contains_key(*k)).cloned().collect());
                }
                add_missing(input, query);
            }
        }
    });
}

/// Only forms have a body input tree separate from the JSON reader.
pub fn arm(request: &mut Request) {
    let mut source = php_source(request.method(), request.headers(), LARAVEL_MAJOR);
    if !matches!(source, Source::NotHere(_)) {
        let names = request.extension::<PhpNames>().cloned().or_else(|| php_names(request, source));
        if let Some(names) = names {
            request.transform_input(move |input| {
                if let Some(names) = names.read() {
                    *input = names;
                }
            });
        }
        if has_form(request) {
            match query_values(request) {
                Ok(query) => merge_once(request, source, query),
                Err(_) => source = Source::NotHere("the request query could not be read"),
            }
        }
    }
    request.extensions_mut().insert(InputSource(source));
}

/// The query's and a form's names as PHP reads them ([`php_form`]), before any other transform.
/// laravel-rust keeps an array as a list or a map, whichever its last name makes, and drops the
/// values the other kind had. A form is read again from its own bytes, kept as they arrive.
#[derive(Clone)]
struct PhpNames {
    query: Option<Map<String, Value>>,
    form: Option<Arc<Mutex<Form>>>,
}

impl PhpNames {
    /// The fields of the read under way; `None` leaves the framework's own.
    fn read(&self) -> Option<Map<String, Value>> {
        if READS_QUERY.get() {
            return self.query.clone();
        }
        self.form.as_ref()?.lock().unwrap_or_else(PoisonError::into_inner).names()
    }

    /// Whether [`Self::read`] has them.
    fn ready(&self) -> bool {
        if READS_QUERY.get() {
            return self.query.is_some();
        }
        self.form.as_ref().is_some_and(|form| form.lock().unwrap_or_else(PoisonError::into_inner).whole())
    }
}

fn php_names(request: &mut Request, source: Source) -> Option<PhpNames> {
    let query = request.uri().query().map(|query| php_form(query.as_bytes()));
    let form = (source == Source::Body).then(|| record(request));
    if query.is_none() && form.is_none() {
        return None;
    }
    Some(PhpNames { query, form })
}

/// A form's bytes as the framework reads them: a multipart form's text fields alone.
enum Form {
    Encoded(Vec<u8>),
    Parts(Parts),
}

impl Form {
    fn push(&mut self, bytes: &[u8]) {
        match self {
            Form::Encoded(body) => body.extend_from_slice(bytes),
            Form::Parts(parts) => parts.push(bytes),
        }
    }

    fn whole(&self) -> bool {
        match self {
            Form::Encoded(_) => true,
            Form::Parts(parts) => parts.done,
        }
    }

    /// The form's fields; `None` when a multipart form isn't read to its end, which the framework
    /// refuses.
    fn names(&self) -> Option<Map<String, Value>> {
        match self {
            Form::Encoded(body) => Some(php_form(body)),
            Form::Parts(parts) => parts.done.then(|| php_fields(parts.fields.iter().cloned())),
        }
    }
}

/// An empty form of this `Content-Type`.
fn form_of(content_type: &str) -> Form {
    if rust_kind(Some(content_type)) == RustKind::Multipart {
        Form::Parts(Parts::new(&boundary(content_type)))
    } else {
        Form::Encoded(Vec::new())
    }
}

/// Keeps the form's bytes while the framework reads them, under its own limits.
fn record(request: &mut Request) -> Arc<Mutex<Form>> {
    let mut form = form_of(request.header(header::CONTENT_TYPE).unwrap_or_default());
    // A body an earlier reader loaded is kept whole.
    if let Some(body) = request.content() {
        form.push(body);
        return Arc::new(Mutex::new(form));
    }
    let form = Arc::new(Mutex::new(form));
    let kept = Arc::clone(&form);
    let taken = std::mem::replace(
        request,
        Request::from_http(laravel::axum::http::Request::new(laravel::axum::body::Body::empty())),
    );
    let mut http = taken.into_http();
    let body = std::mem::take(http.body_mut());
    *http.body_mut() = laravel::axum::body::Body::new(http_body_util::BodyExt::map_frame(body, move |frame| {
        if let Some(bytes) = frame.data_ref() {
            kept.lock().unwrap_or_else(PoisonError::into_inner).push(bytes);
        }
        frame
    }));
    *request = Request::from_http(http);
    form
}

/// The `boundary` of a multipart `Content-Type`.
fn boundary(content_type: &str) -> String {
    let value = content_type.split(';').skip(1).find_map(|part| {
        let (name, value) = part.split_once('=')?;
        name.trim().eq_ignore_ascii_case("boundary").then(|| value.trim())
    });
    value.unwrap_or_default().trim_matches('"').to_owned()
}

/// A multipart form read as it arrives: its text fields, in order. A file's bytes are passed over.
struct Parts {
    /// A line end and the boundary's line.
    line: Vec<u8>,
    left: Vec<u8>,
    at: At,
    fields: Vec<(Vec<u8>, Vec<u8>)>,
    uploads: UploadNames,
    done: bool,
}

/// Where a [`Parts`] is.
enum At {
    /// In a part's headers, or behind the last part.
    Headers,
    /// In a part's content: a text field's name and what came of its value, or a part to pass over.
    Content(Option<(Vec<u8>, Vec<u8>)>),
    End,
}

impl Parts {
    fn new(boundary: &str) -> Self {
        // The first boundary needs no line end before it.
        Parts {
            line: format!("\r\n--{boundary}").into_bytes(),
            left: b"\r\n".to_vec(),
            at: At::Content(None),
            fields: Vec::new(),
            uploads: UploadNames::default(),
            done: false,
        }
    }

    fn push(&mut self, bytes: &[u8]) {
        if matches!(self.at, At::End) {
            return;
        }
        self.left.extend_from_slice(bytes);
        loop {
            match &mut self.at {
                At::Content(field) => {
                    let end = find(&self.left, &self.line);
                    // What may start a boundary waits for the rest of it.
                    let sure = end.unwrap_or_else(|| self.left.len().saturating_sub(self.line.len() - 1));
                    if let Some((_, value)) = field {
                        value.extend_from_slice(&self.left[..sure]);
                    }
                    if end.is_none() {
                        self.left.drain(..sure);
                        return;
                    }
                    self.left.drain(..sure + self.line.len());
                    self.fields.extend(field.take());
                    self.at = At::Headers;
                }
                At::Headers => {
                    if self.left.starts_with(b"--") {
                        self.done = true;
                        self.at = At::End;
                        self.left = Vec::new();
                        return;
                    }
                    let Some(end) = find(&self.left, b"\r\n\r\n") else {
                        return;
                    };
                    let name = field_name(&self.left[..end], &mut self.uploads);
                    self.left.drain(..end + 4);
                    self.at = At::Content(name.map(|name| (name, Vec::new())));
                }
                At::End => return,
            }
        }
    }
}

fn find(bytes: &[u8], what: &[u8]) -> Option<usize> {
    bytes.windows(what.len()).position(|w| w == what)
}

/// Laravel Rust inserts the first file under a key, before PHP's name
/// normalization. Do not let application middleware act on a different file.
#[derive(Default)]
struct UploadNames {
    roots: std::collections::BTreeMap<Vec<u8>, bool>,
    unsupported: bool,
}

impl UploadNames {
    fn record(&mut self, name: &[u8]) {
        let open = name.iter().position(|b| *b == b'[').unwrap_or(name.len());
        let (base, mut rest) = name.split_at(open);
        if base.is_empty() {
            return;
        }
        let scalar = rest.is_empty();
        self.unsupported |= base.iter().any(|b| matches!(b, b' ' | b'.' | 0));
        if let Some(previous_scalar) = self.roots.insert(base.to_vec(), scalar) {
            self.unsupported |= scalar || previous_scalar;
        }
        while !rest.is_empty() {
            let Some(end) = rest.iter().position(|b| *b == b']') else {
                self.unsupported = true;
                return;
            };
            if !rest.starts_with(b"[") || rest[1..end].contains(&b'[') {
                self.unsupported = true;
                return;
            }
            rest = &rest[end + 1..];
        }
    }
}

/// A text field's name in its part's headers; `None` for a file and for a part without a name.
fn field_name(headers: &[u8], uploads: &mut UploadNames) -> Option<Vec<u8>> {
    let line = headers.split(|b| *b == b'\n').find(|line| {
        line.split(|b| *b == b':').next().is_some_and(|name| name.trim_ascii().eq_ignore_ascii_case(b"content-disposition"))
    })?;
    let (mut name, mut rest) = (None, line);
    let mut file = false;
    while let Some(at) = rest.iter().position(|b| *b == b';') {
        rest = rest[at + 1..].trim_ascii_start();
        let Some(equals) = rest.iter().position(|b| *b == b'=') else {
            break;
        };
        let key = rest[..equals].trim_ascii();
        let mut value = Vec::new();
        let mut i = equals + 1;
        if rest.get(i) == Some(&b'"') {
            i += 1;
            while let Some(b) = rest.get(i).filter(|b| **b != b'"') {
                // A quote inside the name is written `\"`.
                if *b == b'\\' && rest.get(i + 1) == Some(&b'"') {
                    i += 1;
                }
                value.push(rest[i]);
                i += 1;
            }
        } else {
            while let Some(b) = rest.get(i).filter(|b| !matches!(**b, b';' | b'\r')) {
                value.push(*b);
                i += 1;
            }
        }
        if key.eq_ignore_ascii_case(b"filename") || key.eq_ignore_ascii_case(b"filename*") {
            file = true;
        }
        if key.eq_ignore_ascii_case(b"name") {
            name = Some(value);
        }
        rest = &rest[i.min(rest.len())..];
    }
    if file {
        uploads.record(name.as_deref().unwrap_or_default());
        return None;
    }
    name
}

/// `parse_str()` of a query or an urlencoded form (`php_default_treat_data`,
/// main/php_variables.c): a name without `=` has an empty value.
pub fn php_form(text: &[u8]) -> Map<String, Value> {
    php_fields(text.split(|b| *b == b'&').filter(|pair| !pair.is_empty()).map(|pair| {
        let at = pair.iter().position(|b| *b == b'=').unwrap_or(pair.len());
        (url_decoded(&pair[..at]), url_decoded(pair.get(at + 1..).unwrap_or_default()))
    }))
}

/// PHP's array of the fields a request sends, in their order: an array whose keys are 0, 1, .. in
/// order is a list, any other an object.
fn php_fields(fields: impl Iterator<Item = (Vec<u8>, Vec<u8>)>) -> Map<String, Value> {
    let mut top = Fields::default();
    for (name, value) in fields {
        if let Some((base, path)) = php_name(&name) {
            top.set(base, path, String::from_utf8_lossy(&value).into_owned());
        }
    }
    top.entries.into_iter().map(|(key, field)| (key, field.value())).collect()
}

/// A field: its text, or the array its brackets made.
enum Field {
    Text(String),
    Array(Fields),
}

#[derive(Default)]
struct Fields {
    entries: Vec<(String, Field)>,
    /// Where a key is in `entries`.
    at: std::collections::HashMap<String, usize>,
    /// The greatest integer key.
    greatest: Option<i64>,
}

impl Field {
    fn value(self) -> Value {
        match self {
            Field::Text(text) => Value::String(text),
            Field::Array(Fields { entries, .. }) => {
                if entries.iter().enumerate().all(|(i, (key, _))| *key == i.to_string()) {
                    Value::Array(entries.into_iter().map(|(_, field)| field.value()).collect())
                } else {
                    Value::Object(entries.into_iter().map(|(key, field)| (key, field.value())).collect())
                }
            }
        }
    }
}

impl Fields {
    fn set(&mut self, key: String, path: Vec<Option<String>>, value: String) {
        let mut array = self;
        let mut key = key;
        for next in path {
            let field = array.entry(key);
            if let Field::Text(_) = field {
                *field = Field::Array(Fields::default());
            }
            let Field::Array(inner) = field else {
                return;
            };
            // `[]`: one past the greatest integer key; PHP drops the value when there is none.
            let Some(next) = next.or_else(|| inner.next_key()) else {
                return;
            };
            (array, key) = (inner, next);
        }
        *array.entry(key) = Field::Text(value);
    }

    fn entry(&mut self, key: String) -> &mut Field {
        if let Some(n) = integer_key(&key) {
            self.greatest = Some(self.greatest.map_or(n, |greatest| greatest.max(n)));
        }
        let at = *self.at.entry(key).or_insert_with_key(|key| {
            self.entries.push((key.clone(), Field::Text(String::new())));
            self.entries.len() - 1
        });
        &mut self.entries[at].1
    }

    fn next_key(&self) -> Option<String> {
        self.greatest.map_or(Some(0), |greatest| greatest.checked_add(1)).map(|key| key.to_string())
    }
}

/// A key PHP's arrays hold as an integer: decimal, without a plus sign or a leading zero.
fn integer_key(key: &str) -> Option<i64> {
    key.parse::<i64>().ok().filter(|n| n.to_string() == key)
}

/// A field's name as `php_register_variable_ex` (main/php_variables.c) reads it: the text before
/// the first `[`, with `_` for each dot and blank, and the keys in brackets, `None` for `[]`. A
/// first bracket that isn't closed and any further opening brackets become `_` too. A broken
/// bracket after a complete key ends the keys. `None` for a name PHP
/// drops.
fn php_name(name: &[u8]) -> Option<(String, Vec<Option<String>>)> {
    let name = &name[..name.iter().position(|b| *b == 0).unwrap_or(name.len())];
    let name = &name[name.iter().position(|b| *b != b' ').unwrap_or(name.len())..];
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let plain = |bytes: &[u8]| bytes.iter().map(|b| if matches!(b, b' ' | b'.' | b'[') { b'_' } else { *b }).collect::<Vec<u8>>();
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
        // One blank after the bracket is passed over to find `[ ]`.
        let blank = usize::from(inside.first().is_some_and(|b| matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')));
        let Some(end) = inside[blank..].iter().position(|b| *b == b']') else {
            if path.is_empty() {
                return Some((text(&[&plain(base)[..], b"_", &plain(inside)[..]].concat()), path));
            }
            break;
        };
        path.push((end > 0).then(|| text(&inside[..blank + end])));
        rest = &inside[blank + end + 1..];
    }
    Some((text(&plain(base)), path))
}

/// `urldecode()`: `+` is a space, `%XX` a byte, any other `%` itself.
fn url_decoded(text: &[u8]) -> Vec<u8> {
    let hex = |b: Option<&u8>| b.and_then(|b| char::from(*b).to_digit(16)).and_then(|d| u8::try_from(d).ok());
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    while let Some(b) = text.get(i) {
        match (b, hex(text.get(i + 1)), hex(text.get(i + 2))) {
            (b'%', Some(high), Some(low)) => {
                out.push(high * 16 + low);
                i += 2;
            }
            (b'+', ..) => out.push(b' '),
            _ => out.push(*b),
        }
        i += 1;
    }
    out
}

/// The global middleware before [`merge_input`]: takes the framework's own fields out where
/// [`arm`] puts PHP's in. A transform that changes a map leaves the keys it already had where they
/// were, so `a[]=x&a[k]=y` would come out with `k` first. Transforms added one after the other
/// also count as one change; one of `TrimStrings`, which trims nothing here, stands between them.
#[middleware]
pub async fn clear_names(mut request: Request, next: Next) -> laravel::Result<Response> {
    let source = php_source(request.method(), request.headers(), LARAVEL_MAJOR);
    if matches!(source, Source::NotHere(_)) {
        return Ok(next.run(request).await);
    }
    let Some(names) = php_names(&mut request, source) else {
        return Ok(next.run(request).await);
    };
    request.extensions_mut().insert(names.clone());
    request.transform_input(move |input| {
        if names.ready() {
            input.clear();
        }
    });
    let between = laravel::http::middleware::TrimStrings::except(["*"]);
    laravel::http::Middleware::handle(&between, request, next).await
}

/// The global middleware, first of all but [`clear_names`]: [`arm`].
#[middleware]
pub async fn merge_input(mut request: Request, next: Next) -> laravel::Result<Response> {
    arm(&mut request);
    Ok(next.run(request).await)
}

/// Whether the request's route reads its input ([`INPUT_ROUTES`]).
fn reads_input(request: &Request) -> bool {
    listed(request, INPUT_ROUTES)
}

type InputRoute = (&'static [&'static str], &'static str, Option<&'static str>);

const FILE_ROUTES: &[InputRoute] = &[];

fn listed(request: &Request, routes: &[InputRoute]) -> bool {
    let Some(route) = request.current_route() else {
        return false;
    };
    let method = request.method().as_str();
    routes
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

/// Load only on file-reading routes. The normal streaming reader still owns
/// the bytes, temporary files and limits. The observer keeps header names only.
async fn check_upload_names(request: &mut Request) -> laravel::Result<()> {
    request.load_input().await?;
    let form = request.extension::<PhpNames>().and_then(|names| names.form.as_ref());
    if let Some(form) = form
        && let Form::Parts(parts) = &*form.lock().unwrap_or_else(PoisonError::into_inner)
        && parts.uploads.unsupported
    {
        return Err(not_here(request, "an upload name normalized or replaced differently by PHP"));
    }
    Ok(())
}

/// The check before anything reads the body, on a route that reads its input; any other route
/// goes on untouched.
#[middleware]
pub async fn input_check(mut request: Request, next: Next) -> laravel::Result<Response> {
    if !reads_input(&request) {
        return Ok(next.run(request).await);
    }
    here(&request)?;
    if multipart(&request) && listed(&request, FILE_ROUTES) {
        check_upload_names(&mut request).await?;
    }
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

/// Before `$request->validate([...])` (src/http/rules.rs): the body read and the query merged into
/// it, and `501` for a JSON body that is a non-empty list or a scalar when a rule key is a number or
/// starts with `*` (`odd`): PHP's input then has keys `0`, `1`, ..; laravel-rust's none.
pub async fn before_validate(request: &mut Request, odd: bool) -> laravel::Result<()> {
    here(request)?;
    request.load_input().await?;
    if odd && request.extension::<NonObjectJson>().is_some() {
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

/// PHP merges into the input source after global middleware. Keep these values separate
/// so validation and repeated reads do not trim them or convert empty strings to null.
#[derive(Clone, Default)]
struct Merged(Map<String, Value>);

pub fn merged(request: &Request, key: &str) -> Option<Value> {
    request.extension::<Merged>()?.0.get(key).cloned()
}

pub fn merge(request: &mut Request, values: Value) -> laravel::Result<()> {
    here(request)?;
    if multipart(request) {
        return Err(not_here(request, "merge() with uploaded files"));
    }
    let Value::Object(values) = values else {
        return Err(not_here(request, "merge() without a named array"));
    };
    if values.values().any(|v| v.is_array() || v.is_object()) {
        return Err(not_here(request, "merge() with a non-scalar input value"));
    }
    let mut changes = request.extension::<Merged>().cloned().unwrap_or_default();
    changes.0.extend(values);
    if matches!(request.extension::<InputSource>(), Some(InputSource(Source::Query))) {
        let query = crate::http::middleware::MergedQuery(changes.0.clone());
        request.extensions_mut().insert(query);
    }
    request.extensions_mut().insert(changes);
    Ok(())
}

/// Return the top-level values without guessing the keys of uploaded files or bracketed forms.
pub async fn all(request: &mut Request) -> laravel::Result<Value> {
    before_validate(request, true).await?;
    if multipart(request) {
        return Err(not_here(request, "all() with uploaded files"));
    }
    let mut tree = input_tree(request).await?;
    for (key, v) in &mut tree {
        if key.contains(['[', ']']) || key.parse::<i64>().is_ok() || v.is_object() || v.is_array() {
            return Err(not_here(request, "all() with nested or numeric input"));
        }
        if merged(request, key).is_none() {
            *v = crate::php::cleaned(key, v.take());
        }
    }
    Ok(if tree.is_empty() { Value::Array(Vec::new()) } else { Value::Object(tree) })
}

/// PHP's `$request->input()`: add the transformed query when there was no form merge.
/// A text body, an empty body and a JSON list have no framework input object to transform.
pub async fn input_tree(request: &mut Request) -> laravel::Result<Map<String, Value>> {
    here(request)?;
    request.load_input().await?;
    let mut input = request.parse::<Map<String, Value>>()?;
    if let Some(changes) = request.extension::<Merged>() {
        if matches!(request.extension::<InputSource>(), Some(InputSource(Source::Query))) {
            input = query_values(request)?;
        } else if let Some(keys) = request.extension::<QueryOnly>().and_then(|only| only.0.get()) {
            for key in keys {
                input.shift_remove(key);
            }
        }
        input.extend(changes.0.clone());
        add_missing(&mut input, query_values(request)?);
        return Ok(input);
    }
    if !has_form(request) {
        add_missing(&mut input, query_values(request)?);
    }
    Ok(input)
}
