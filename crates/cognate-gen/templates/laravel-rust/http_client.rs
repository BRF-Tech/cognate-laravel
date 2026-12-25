//! Laravel's `Http` client for the translated bodies (`body_http.rs` in cognate-gen):
//! `Http::withHeaders([..])->withBody($body, $type)->post($url)` is
//! `Pending::new("POST", url).header(..).body(..).send().await?`.
//!
//! Laravel's semantics: a request returns its response whatever its status (no `throw()`),
//! [`Response::successful`] is a 2xx status, a connection that fails is
//! `Illuminate\Http\Client\ConnectionException`. Headers keep the order PHP gave them;
//! `withBody()` replaces a `Content-Type` `withHeaders()` set; Guzzle's `User-Agent:
//! GuzzleHttp/<major>` (the PHP app's Guzzle) is sent unless the code sets one.
//!
//! Inside a differential replay (`src/replay.rs`, `X-Cognate-Replay-Http-Fakes`) a request never reaches
//! the network: the responses the recording faked for the replayed request answer it, in order
//! (the next one, when its method and URL are the request's), and any other request is refused
//! with `Illuminate\Http\Client\StrayRequestException`, as PHP's shim refuses it with
//! `Http::preventStrayRequests()`. The answers are a Tokio task-local value of that request's
//! future; work the request doesn't await (a spawned task) finds none, and a process that is a
//! replay copy refuses its requests too. Outside a replay copy the request goes to laravel-rust
//! 0.1.5's client (`laravel::http::client`), whose own `client::fake()` answers it in tests.
//!
//! The request options (Laravel 13.45 `PendingRequest`, Guzzle 8 `Client::applyOptions`):
//! `asForm()` sends the data as `http_build_query($data, '', '&')` writes it, a query
//! (`get($url, $query)`) replaces the URL's own with `http_build_query($query, '', '&',
//! PHP_QUERY_RFC3986)`, `timeout()` limits each attempt, and `retry()` runs `send()`'s loop
//! over Laravel's `retry()` helper ([`Pending::send`]).

#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::Arc;

use crate::errors::Exception;

/// `Illuminate\Http\Client\ConnectionException`.
pub const CONNECTION_EXCEPTION: &[&str] = &[
    "Illuminate\\Http\\Client\\ConnectionException",
    "Illuminate\\Http\\Client\\HttpClientException",
    "Exception",
    "Throwable",
];

/// `Illuminate\Http\Client\RequestException`: a failed response `retry()` throws.
pub const REQUEST_EXCEPTION: &[&str] = &[
    "Illuminate\\Http\\Client\\RequestException",
    "Illuminate\\Http\\Client\\HttpClientException",
    "Exception",
    "Throwable",
];

/// `Illuminate\Http\Client\StrayRequestException`.
pub const STRAY_REQUEST: &[&str] = &[
    "Illuminate\\Http\\Client\\StrayRequestException",
    "RuntimeException",
    "Exception",
    "Throwable",
];

/// One answer the recording faked for a replayed request.
#[derive(Debug, Clone, PartialEq)]
pub struct Fake {
    pub method: String,
    pub url: String,
    pub answer: Answer,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Response(Response),
    /// The connection failed, with PHP's message.
    ConnectionFailed(String),
}

tokio::task_local! {
    static FAKES: RefCell<VecDeque<Fake>>;
}

/// Runs a replayed request's future with the answers its recording faked (`fakes`: the
/// decoded `X-Cognate-Replay-Http-Fakes`, a list). Only the replay shim calls it.
pub async fn replayed<F: std::future::Future>(fakes: serde_json::Value, future: F) -> F::Output {
    FAKES.scope(RefCell::new(parse(&fakes)), future).await
}

/// The recording's entries: `{"method", "url", "status", "headers", "body"}` or
/// `{"method", "url", "connection_failed"}`.
pub fn parse(fakes: &serde_json::Value) -> VecDeque<Fake> {
    let mut out = VecDeque::new();
    for f in fakes.as_array().into_iter().flatten() {
        let method = f["method"].as_str().unwrap_or("").to_ascii_uppercase();
        let url = f["url"].as_str().unwrap_or("").to_owned();
        let answer = match f["connection_failed"].as_str() {
            Some(message) => Answer::ConnectionFailed(message.to_owned()),
            None => {
                let mut headers = Vec::new();
                if let Some(map) = f["headers"].as_object() {
                    for (name, values) in map {
                        match values {
                            serde_json::Value::Array(list) => {
                                for v in list {
                                    headers.push((name.to_ascii_lowercase(), v.as_str().unwrap_or("").to_owned()));
                                }
                            }
                            other => headers.push((name.to_ascii_lowercase(), other.as_str().unwrap_or("").to_owned())),
                        }
                    }
                }
                let body = match (f["body"]["text"].as_str(), f["body"]["base64"].as_str()) {
                    (Some(text), _) => text.as_bytes().to_vec(),
                    (None, Some(b64)) => crate::replay::base64_decode(b64).unwrap_or_default(),
                    _ => Vec::new(),
                };
                Answer::Response(Response {
                    status: f["status"].as_u64().and_then(|s| u16::try_from(s).ok()).unwrap_or(200),
                    headers,
                    body,
                })
            }
        };
        out.push_back(Fake { method, url, answer });
    }
    out
}

/// `retry()`'s `$when`: whether an exception is retried.
#[derive(Clone)]
pub struct When(Arc<dyn Fn(&Exception) -> bool + Send + Sync>);

impl When {
    pub fn new(f: impl Fn(&Exception) -> bool + Send + Sync + 'static) -> Self {
        When(Arc::new(f))
    }

    fn retries(&self, error: &laravel::Error) -> bool {
        (self.0)(&Exception::caught(error, &[]))
    }
}

impl std::fmt::Debug for When {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("When")
    }
}

/// `retry($times, $sleepMilliseconds, $when, $throw)`.
#[derive(Debug, Clone)]
struct Retry {
    times: i64,
    waits: Option<Vec<i64>>,
    sleep: i64,
    when: Option<When>,
    throw: bool,
}

/// What `post($url, $data)` makes of `$data` (`bodyFormat`).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Format {
    Json,
    Form,
}

/// A request being built: Laravel's `PendingRequest`.
#[derive(Debug, Clone)]
pub struct Pending {
    method: &'static str,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
    format: Format,
    /// The query that replaces the URL's (`get($url, $query)`).
    query: Option<String>,
    /// Seconds per attempt (`timeout()`); Laravel's default is 30.
    timeout: Option<f64>,
    retry: Option<Retry>,
}

impl Pending {
    pub fn new(method: &'static str, url: String) -> Self {
        Pending {
            method,
            url,
            headers: Vec::new(),
            body: None,
            format: Format::Json,
            query: None,
            timeout: None,
            retry: None,
        }
    }

    /// `withHeaders(['Name' => $value])`; `filtered`: the array went through `array_filter()`,
    /// which drops a value PHP calls false (null, `""`, `"0"`). The same name given again adds
    /// a value (`array_merge_recursive`).
    pub fn header(mut self, name: &str, value: Option<String>, filtered: bool) -> Self {
        let Some(value) = value else {
            return self;
        };
        if filtered && (value.is_empty() || value == "0") {
            return self;
        }
        self.headers.push((name.to_owned(), value));
        self
    }

    /// A header PHP assigns (`contentType()`, `withToken()`): it replaces the one of the same name.
    fn set(mut self, name: &str, value: String) -> Self {
        match self.headers.iter_mut().find(|(n, _)| n == name) {
            Some(slot) => slot.1 = value,
            None => self.headers.push((name.to_owned(), value)),
        }
        self.headers.retain({
            let mut seen = false;
            move |(n, _)| {
                if n != name {
                    return true;
                }
                let keep = !seen;
                seen = true;
                keep
            }
        });
        self
    }

    /// `withBody($content, $type)`.
    pub fn body(mut self, content: String, content_type: String) -> Self {
        self.body = Some(content.into_bytes());
        self.set("Content-Type", content_type)
    }

    /// `withToken($token)`.
    pub fn token(self, token: String) -> Self {
        let value = format!("Bearer {token}").trim().to_owned();
        self.set("Authorization", value)
    }

    /// `acceptJson()`.
    pub fn accept_json(self) -> Self {
        self.header("Accept", Some("application/json".to_owned()), false)
    }

    /// `asJson()`.
    pub fn as_json(mut self) -> Self {
        self.format = Format::Json;
        self.set("Content-Type", "application/json".to_owned())
    }

    /// `asForm()`.
    pub fn as_form(mut self) -> Self {
        self.format = Format::Form;
        self.set("Content-Type", "application/x-www-form-urlencoded".to_owned())
    }

    /// `timeout($seconds)`.
    pub fn timeout(mut self, seconds: f64) -> Self {
        self.timeout = Some(seconds);
        self
    }

    /// `retry($times, $sleepMilliseconds, $when, $throw)`; `waits`: `$times` was a list of waits.
    pub fn retry(mut self, times: i64, waits: Option<Vec<i64>>, sleep: i64, when: Option<When>, throw: bool) -> Self {
        self.retry = Some(Retry {
            times,
            waits,
            sleep,
            when,
            throw,
        });
        self
    }

    /// `get($url, $query)` with an array: Guzzle's `query` option.
    pub fn query(mut self, query: serde_json::Value) -> laravel::Result<Self> {
        self.query = Some(http_build_query(&query, true)?);
        Ok(self)
    }

    /// `get($url, $query)` with text: the query as it is.
    pub fn query_text(mut self, query: String) -> Self {
        self.query = Some(query);
        self
    }

    /// `post($url, $data)` / `put` / `patch`: the data as JSON (`json_encode`), or as a form
    /// after `asForm()`.
    pub fn data(mut self, data: serde_json::Value) -> laravel::Result<Self> {
        let text = match self.format {
            Format::Json => {
                let mut text = String::new();
                crate::errors::encode(&data, &mut text);
                text
            }
            Format::Form => http_build_query(&data, false)?,
        };
        self.body = Some(text.into_bytes());
        if !self.headers.iter().any(|(n, _)| n.eq_ignore_ascii_case("content-type")) {
            let content_type = match self.format {
                Format::Json => "application/json",
                Format::Form => "application/x-www-form-urlencoded",
            };
            self = self.set("Content-Type", content_type.to_owned());
        }
        Ok(self)
    }

    /// The URL the request goes to: its query replaced by Guzzle's `query` option.
    fn target(&self) -> String {
        let Some(query) = &self.query else {
            return self.url.clone();
        };
        let (rest, fragment) = match self.url.split_once('#') {
            Some((r, f)) => (r, Some(f)),
            None => (self.url.as_str(), None),
        };
        let base = rest.split_once('?').map_or(rest, |(b, _)| b);
        let mut out = base.to_owned();
        if !query.is_empty() {
            out.push('?');
            out.push_str(query);
        }
        if let Some(f) = fragment {
            out.push('#');
            out.push_str(f);
        }
        out
    }

    /// Sends the request, as `PendingRequest::send` does over Laravel's `retry()` helper: each
    /// attempt returns a successful response; a failed one (4xx, 5xx) is thrown as a
    /// `RequestException` when an attempt is left and `when` (on that exception) retries it, or
    /// when it is the last attempt of a retried request and `throw` is on; any other response is
    /// returned. A thrown exception (a connection that failed included) is retried while attempts
    /// are left and `when` agrees, after the wait: the list's entry for the attempt, else the
    /// fixed wait.
    pub async fn send(self) -> laravel::Result<Response> {
        crate::php::check_json_gap()?;
        let url = self.target();
        let Some(retry) = self.retry.clone() else {
            return self.send_once(&url).await;
        };
        // `retry([..])`: one attempt more than waits.
        let tries = match &retry.waits {
            Some(w) => w.len() as i64 + 1,
            None => retry.times,
        };
        let mut left = tries;
        let mut attempt: i64 = 0;
        loop {
            attempt += 1;
            left -= 1;
            crate::php::check_json_gap()?;
            let (error, decided) = match self.send_once(&url).await {
                Ok(r) if r.successful() || !r.failed() => return Ok(r),
                Ok(r) => {
                    let error = request_exception(&r);
                    let should = retry.when.as_ref().is_none_or(|w| w.retries(&error));
                    if (attempt < tries && should) || (tries > 1 && retry.throw) {
                        (error, Some(should))
                    } else {
                        return Ok(r);
                    }
                }
                Err(e) => (e, None),
            };
            if left < 1 {
                return Err(error);
            }
            let go = match decided {
                Some(d) => d,
                None => retry.when.as_ref().is_none_or(|w| w.retries(&error)),
            };
            if !go {
                return Err(error);
            }
            let wait = retry
                .waits
                .as_ref()
                .and_then(|w| w.get(usize::try_from(attempt - 1).unwrap_or(usize::MAX)).copied())
                .unwrap_or(retry.sleep);
            if wait != 0 {
                laravel::task::sleep(laravel::time::SignedDuration::from_millis(wait)).await;
            }
        }
    }

    /// One attempt: from the replay's answers inside a replayed request, never to the network in
    /// a replay copy, else with laravel-rust's client.
    async fn send_once(&self, url: &str) -> laravel::Result<Response> {
        if let Ok(answer) = FAKES.try_with(|fakes| {
            let mut fakes = fakes.borrow_mut();
            let next = fakes.pop_front();
            match next {
                Some(f) if f.method == self.method && f.url == url => Some(f.answer),
                _ => None,
            }
        }) {
            return match answer {
                Some(Answer::Response(r)) => Ok(r),
                Some(Answer::ConnectionFailed(message)) => {
                    Err(Exception::app(CONNECTION_EXCEPTION, message, Vec::new()))
                }
                None => Err(stray(url)),
            };
        }
        if crate::replay::is_replay_copy() {
            return Err(stray(url));
        }
        self.clone().send_live(url).await
    }

    async fn send_live(self, url: &str) -> laravel::Result<Response> {
        let method = laravel::http::Method::from_bytes(self.method.as_bytes())
            .map_err(|e| Exception::app(crate::errors::ERROR, e.to_string(), Vec::new()))?;
        let mut request = laravel::http::client::request(method, url.to_owned());
        if let Some(seconds) = self.timeout {
            let millis = (seconds * 1000.0).round() as i64;
            request = request.timeout(laravel::time::SignedDuration::from_millis(millis));
        }
        let mut merged: Vec<(String, String)> = Vec::new();
        for (name, value) in &self.headers {
            match merged.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
                Some(slot) => {
                    slot.1.push_str(", ");
                    slot.1.push_str(value);
                }
                None => merged.push((name.clone(), value.clone())),
            }
        }
        if !merged.iter().any(|(n, _)| n.eq_ignore_ascii_case("user-agent")) {
            merged.push(("User-Agent".to_owned(), GUZZLE_USER_AGENT.to_owned()));
        }
        let content_type = merged
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case("content-type"))
            .map(|(_, v)| v.clone());
        for (name, value) in &merged {
            request = request.header(name, value);
        }
        if let Some(body) = self.body {
            request = request.body(body, content_type.unwrap_or_else(|| "application/octet-stream".to_owned()));
        }
        match request.send().await {
            Ok(r) => Ok(Response {
                status: r.status().as_u16(),
                headers: r
                    .headers()
                    .iter()
                    .map(|(n, v)| (n.as_str().to_owned(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
                    .collect(),
                body: r.bytes().to_vec(),
            }),
            Err(laravel::http::client::Error::Connection(e)) => {
                Err(Exception::app(CONNECTION_EXCEPTION, e.to_string(), Vec::new()))
            }
            Err(other) => Err(Exception::app(crate::errors::ERROR, other.to_string(), Vec::new())),
        }
    }
}

/// A header value that is a PHP value, as `array_filter([..])` and Guzzle leave it: null, false,
/// `""`, `"0"`, `0` and an empty array are dropped (`None`), text and numbers are sent as PHP
/// prints them, `true` as `"1"`, a list as its values joined (Guzzle sends each).
pub fn json_header(value: serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::Array(items) => {
            let parts: Vec<String> = items.into_iter().filter_map(json_header).collect();
            (!parts.is_empty()).then(|| parts.join(", "))
        }
        serde_json::Value::Object(_) => None,
        other => {
            let text = crate::php::plain_text(other);
            (!text.is_empty() && text != "0").then_some(text)
        }
    }
}

/// A request's key in `Http::pool()`: its place among the pool's unnamed requests, or its
/// `as()` name.
#[derive(Debug, Clone, PartialEq)]
pub enum Key {
    Index(i64),
    Name(&'static str),
}

/// What `Http::pool()` returns: each request's response, or the exception PHP keeps in its place
/// (a failed connection is a value there, not thrown).
#[derive(Debug, Clone)]
pub struct Pooled(Vec<(Key, Result<Response, Exception>)>);

/// `Http::pool(fn (Pool $pool) => [..])`: every request at once (Laravel 13.45
/// `PendingRequest::pool` with its default concurrency, the pool's size), in this task, so a
/// replay's answers reach each of them in the pool's order.
pub async fn pool(requests: Vec<(Key, Pending)>) -> Pooled {
    type Sending = std::pin::Pin<Box<dyn std::future::Future<Output = laravel::Result<Response>> + Send>>;
    let mut keys = Vec::new();
    let mut sending: Vec<Sending> = Vec::new();
    for (k, p) in requests {
        keys.push(k);
        sending.push(Box::pin(p.send()));
    }
    let mut done: Vec<Option<laravel::Result<Response>>> = sending.iter().map(|_| None).collect();
    std::future::poll_fn(|cx| {
        let mut waiting = false;
        for (i, f) in sending.iter_mut().enumerate() {
            if done[i].is_none() {
                match f.as_mut().poll(cx) {
                    std::task::Poll::Ready(r) => done[i] = Some(r),
                    std::task::Poll::Pending => waiting = true,
                }
            }
        }
        if waiting {
            std::task::Poll::Pending
        } else {
            std::task::Poll::Ready(())
        }
    })
    .await;
    Pooled(
        keys.into_iter()
            .zip(done)
            .map(|(k, r)| {
                let r = match r {
                    Some(Ok(response)) => Ok(response),
                    Some(Err(e)) => Err(Exception::caught(&e, &[])),
                    None => Err(Exception::caught(&stray(""), &[])),
                };
                (k, r)
            })
            .collect(),
    )
}

impl Pooled {
    /// `$responses[$key]->method()`: the response; PHP's `Error` when an exception stands in its
    /// place, PHP's warning (an `ErrorException`) for a key the pool doesn't hold.
    pub fn response(&self, key: &Key, method: &str) -> laravel::Result<Response> {
        match self.0.iter().find(|(k, _)| k == key) {
            Some((_, Ok(r))) => Ok(r.clone()),
            Some((_, Err(e))) => {
                let php = match method {
                    "client_error" => "clientError",
                    "server_error" => "serverError",
                    other => other,
                };
                Err(Exception::app(
                    &["Error", "Throwable"],
                    format!(
                        "Call to undefined method {}::{php}()",
                        e.classes.first().copied().unwrap_or("Exception")
                    ),
                    Vec::new(),
                ))
            }
            None => Err(Exception::app(
                &["ErrorException", "Exception", "Throwable"],
                match key {
                    Key::Index(n) => format!("Undefined array key {n}"),
                    Key::Name(s) => format!("Undefined array key \"{s}\""),
                },
                Vec::new(),
            )),
        }
    }
}

/// `$response->toException()`: a `RequestException` whose message is
/// `RequestException::prepareMessage`'s (the status, then Guzzle's `Message::bodySummary` of
/// at most 120 bytes).
fn request_exception(r: &Response) -> laravel::Error {
    let mut message = format!("HTTP request returned status code {}", r.status);
    if let Some(summary) = body_summary(&r.body, 120) {
        message.push_str(":\n");
        message.push_str(&summary);
        message.push('\n');
    }
    Exception::app(REQUEST_EXCEPTION, message, Vec::new())
}

/// Guzzle 8's `Message::bodySummary`: the body's first `limit` bytes, with ` (truncated...)`
/// when it is longer (an incomplete UTF-8 character at the cut dropped), or `None` for an empty
/// body or one with a character outside letters, marks, numbers, punctuation, symbols,
/// separators, `\n`, `\r` and `\t` (`/[^\pL\pM\pN\pP\pS\pZ\n\r\t]/u`; invalid UTF-8 too).
pub fn body_summary(body: &[u8], limit: usize) -> Option<String> {
    if body.is_empty() {
        return None;
    }
    let mut summary = body[..body.len().min(limit)].to_vec();
    if body.len() > limit {
        if std::str::from_utf8(&summary).is_err() {
            trim_incomplete_utf8(&mut summary, &body[limit..]);
        }
        summary.extend_from_slice(b" (truncated...)");
    }
    let text = String::from_utf8(summary).ok()?;
    if text.chars().any(|c| !printable(c)) {
        return None;
    }
    Some(text)
}

/// `Message::trimTrailingIncompleteUtf8Character`: drops a character the cut split.
fn trim_incomplete_utf8(summary: &mut Vec<u8>, lookahead: &[u8]) {
    let mut start = summary.len();
    while start > 0 && (0x80..=0xBF).contains(&summary[start - 1]) {
        start -= 1;
    }
    if start == 0 {
        return;
    }
    start -= 1;
    let expected = match summary[start] {
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => return,
    };
    let available = summary.len() - start;
    if available >= expected {
        return;
    }
    let mut sequence = summary[start..].to_vec();
    sequence.extend(lookahead.iter().take(expected - available));
    if sequence.len() != expected || std::str::from_utf8(&sequence).is_err() {
        return;
    }
    summary.truncate(start);
}

/// A character PCRE's `[\pL\pM\pN\pP\pS\pZ\n\r\t]` takes: anything but the control characters
/// (`Cc`), the format characters (`Cf`), private use (`Co`) and the code points Unicode doesn't
/// assign (`Cn`; the noncharacters here).
fn printable(c: char) -> bool {
    if matches!(c, '\n' | '\r' | '\t') {
        return true;
    }
    let n = c as u32;
    let format = matches!(n, 0xAD | 0x600..=0x605 | 0x61C | 0x6DD | 0x70F | 0x890 | 0x891 | 0x8E2 | 0x180E
        | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2064 | 0x2066..=0x206F | 0xFEFF
        | 0xFFF9..=0xFFFB | 0x110BD | 0x110CD | 0x13430..=0x1343F | 0x1BCA0..=0x1BCA3
        | 0x1D173..=0x1D17A | 0xE0001 | 0xE0020..=0xE007F);
    let private = matches!(n, 0xE000..=0xF8FF | 0xF0000..=0xFFFFD | 0x100000..=0x10FFFD);
    let nonchar = matches!(n, 0xFDD0..=0xFDEF) || (n & 0xFFFE) == 0xFFFE;
    !(c.is_control() || format || private || nonchar)
}

/// PHP's `http_build_query($data, '', '&', $encoding)`: `key=value` pairs in the array's order,
/// nested arrays as `key%5Bsub%5D=value`, `null` left out, `true`/`false` as `1`/`0`, floats as
/// PHP prints them; `rfc3986` encodes as `rawurlencode` (`%20`), else as `urlencode` (`+`).
pub fn http_build_query(data: &serde_json::Value, rfc3986: bool) -> laravel::Result<String> {
    fn encode(text: &str, rfc3986: bool) -> String {
        let mut out = String::new();
        for b in text.bytes() {
            match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => out.push(b as char),
                b'~' if rfc3986 => out.push('~'),
                b' ' if !rfc3986 => out.push('+'),
                other => out.push_str(&format!("%{other:02X}")),
            }
        }
        out
    }
    fn entries(v: &serde_json::Value) -> Option<Vec<(String, &serde_json::Value)>> {
        match v {
            serde_json::Value::Array(items) => Some(items.iter().enumerate().map(|(i, x)| (i.to_string(), x)).collect()),
            serde_json::Value::Object(map) => Some(map.iter().map(|(k, x)| (k.clone(), x)).collect()),
            _ => None,
        }
    }
    fn walk(prefix: Option<&str>, v: &serde_json::Value, rfc3986: bool, out: &mut Vec<String>) {
        for (k, x) in entries(v).unwrap_or_default() {
            let key = match prefix {
                Some(p) => format!("{p}%5B{}%5D", encode(&k, rfc3986)),
                None => encode(&k, rfc3986),
            };
            let value = match x {
                serde_json::Value::Null => continue,
                serde_json::Value::Array(_) | serde_json::Value::Object(_) => {
                    walk(Some(&key), x, rfc3986, out);
                    continue;
                }
                serde_json::Value::Bool(b) => if *b { "1".to_owned() } else { "0".to_owned() },
                serde_json::Value::Number(n) => match n.as_i64() {
                    Some(i) => i.to_string(),
                    // A float as PHP prints it (`precision` 14), then encoded: PHP 8's
                    // `http_build_query(['b' => 1e20])` is `b=1.0E%2B20`.
                    None => encode(&crate::php::float_to_string(n.as_f64().unwrap_or(0.0)), rfc3986),
                },
                serde_json::Value::String(s) => encode(s, rfc3986),
            };
            out.push(format!("{key}={value}"));
        }
    }
    if entries(data).is_none() {
        return Err(Exception::app(
            &["TypeError", "Error", "Throwable"],
            format!(
                "http_build_query(): Argument #1 ($data) must be of type array, {} given",
                crate::php::php_type(data)
            ),
            Vec::new(),
        ));
    }
    let mut out = Vec::new();
    walk(None, data, rfc3986, &mut out);
    Ok(out.join("&"))
}

fn stray(url: &str) -> laravel::Error {
    Exception::app(
        STRAY_REQUEST,
        format!("Attempted request to [{url}] without a matching fake."),
        Vec::new(),
    )
}

/// Laravel's `Illuminate\Http\Client\Response`.
#[derive(Debug, Clone, PartialEq)]
pub struct Response {
    status: u16,
    /// Lower-case names, in the order they came.
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Response {
    pub fn status(&self) -> i64 {
        i64::from(self.status)
    }

    /// `successful()`: a 2xx status.
    pub fn successful(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// `ok()`: 200.
    pub fn ok(&self) -> bool {
        self.status == 200
    }

    /// `failed()`: a client or server error.
    pub fn failed(&self) -> bool {
        self.client_error() || self.server_error()
    }

    pub fn client_error(&self) -> bool {
        (400..500).contains(&self.status)
    }

    pub fn server_error(&self) -> bool {
        self.status >= 500
    }

    /// `body()`: the body as text (PHP's string is its bytes).
    pub fn body(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// `json()`: the body decoded as an array, `null` when it isn't JSON.
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&crate::php::json_zeros(&self.body)).unwrap_or(serde_json::Value::Null)
    }

    /// `header($name)`: the first value, `""` when there is none.
    pub fn header(&self, name: &str) -> String {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fakes() -> serde_json::Value {
        serde_json::json!([
            { "method": "POST", "url": "https://hooks.test/in", "status": 202, "headers": { "X-Seen": ["yes"] }, "body": { "text": "queued" } },
            { "method": "GET", "url": "https://down.test/", "connection_failed": "cURL error 6: Could not resolve host: down.test" },
        ])
    }

    #[test]
    fn an_answer_s_negative_zero_is_the_integer_php_reads() {
        let answer = Response {
            status: 200,
            headers: Vec::new(),
            body: br#"{"v":-0,"f":-0.0}"#.to_vec(),
        };
        assert_eq!(crate::php::php_json_encode(&answer.json()), r#"{"v":0,"f":-0}"#);
    }

    #[tokio::test]
    async fn a_non_finite_leaf_stops_the_request_before_the_first_attempt() {
        replayed(fakes(), async {
            let rejected = crate::php::json_request(async {
                let _ = crate::php::json_leaf(f64::INFINITY).unwrap();
                let error = Pending::new("POST", "https://hooks.test/in".to_owned())
                    .send()
                    .await
                    .unwrap_err();
                crate::errors::guard_tests::assert_guard("before HTTP", &error);
            })
            .await
            .unwrap_err();
            crate::errors::guard_tests::assert_guard("HTTP outcome", &rejected);
            // A clean request can still consume the first recorded answer.
            let answer = Pending::new("POST", "https://hooks.test/in".to_owned())
                .send()
                .await
                .unwrap();
            assert_eq!(answer.status(), 202);
        })
        .await;
    }

    #[tokio::test]
    async fn a_replayed_request_gets_the_recorded_answers_in_order() {
        replayed(fakes(), async {
            let r = Pending::new("POST", "https://hooks.test/in".to_owned())
                .header("X-Event", Some("order.paid".to_owned()), true)
                .header("X-Signature", None, true)
                .body("{}".to_owned(), "application/json".to_owned())
                .send()
                .await
                .expect("the recorded answer");
            assert_eq!(r.status(), 202);
            assert!(r.successful());
            assert_eq!(r.body(), "queued");
            assert_eq!(r.header("x-seen"), "yes");
            let failed = Pending::new("GET", "https://down.test/".to_owned()).send().await.unwrap_err();
            let e = Exception::caught(&failed, &[]);
            assert!(e.is("Illuminate\\Http\\Client\\ConnectionException"));
            assert_eq!(e.message, "cURL error 6: Could not resolve host: down.test");
            // Every answer is used: one more request is a stray one.
            let stray = Pending::new("POST", "https://hooks.test/in".to_owned()).send().await.unwrap_err();
            let e = Exception::caught(&stray, &[]);
            assert!(e.is("Illuminate\\Http\\Client\\StrayRequestException"));
            assert_eq!(e.message, "Attempted request to [https://hooks.test/in] without a matching fake.");
        })
        .await;
    }

    #[test]
    fn queries_and_forms_are_built_like_php() {
        let data = serde_json::json!({
            "station": "north 1", "tags": ["a b", "c~d"], "skip": null, "on": true, "off": false,
            "n": 7, "f": 21.5, "nested": {"x y": "z"}, "empty": []
        });
        // What PHP 8 printed for floats on the e2e's PHP (`a=0.3&b=1.0E%2B20&c=21.5&d=-0`).
        assert_eq!(
            http_build_query(&serde_json::json!({"a": 0.1 + 0.2, "b": 1e20, "c": 21.5, "d": -0.0}), false).unwrap(),
            "a=0.3&b=1.0E%2B20&c=21.5&d=-0"
        );
        assert_eq!(
            http_build_query(&data, false).unwrap(),
            "station=north+1&tags%5B0%5D=a+b&tags%5B1%5D=c%7Ed&on=1&off=0&n=7&f=21.5&nested%5Bx+y%5D=z"
        );
        assert_eq!(
            http_build_query(&data, true).unwrap(),
            "station=north%201&tags%5B0%5D=a%20b&tags%5B1%5D=c~d&on=1&off=0&n=7&f=21.5&nested%5Bx%20y%5D=z"
        );
        assert!(http_build_query(&serde_json::json!("text"), true).is_err());
        let p = Pending::new("GET", "https://w.test/api?old=1#top".to_owned())
            .query(serde_json::json!({"q": "a b"}))
            .unwrap();
        assert_eq!(p.target(), "https://w.test/api?q=a%20b#top");
        let p = Pending::new("GET", "https://w.test/api?old=1".to_owned()).query(serde_json::json!([])).unwrap();
        assert_eq!(p.target(), "https://w.test/api");
    }

    #[test]
    fn a_failed_response_is_summarized_like_guzzle() {
        assert_eq!(body_summary(b"", 120), None);
        assert_eq!(body_summary(b"busy", 120).as_deref(), Some("busy"));
        let long = "x".repeat(130);
        assert_eq!(body_summary(long.as_bytes(), 120).unwrap(), format!("{} (truncated...)", "x".repeat(120)));
        // A character the cut splits is dropped.
        let mut cut = "y".repeat(119).into_bytes();
        cut.extend("é".as_bytes());
        cut.extend(b"zz");
        assert_eq!(body_summary(&cut, 120).unwrap(), format!("{} (truncated...)", "y".repeat(119)));
        assert_eq!(body_summary(b"a\x01b", 120), None);
        assert_eq!(body_summary(b"a\nb\tc", 120).as_deref(), Some("a\nb\tc"));
    }

    #[tokio::test]
    async fn retry_follows_laravels_loop() {
        let down = |n: usize| {
            (0..n)
                .map(|_| serde_json::json!({ "method": "GET", "url": "https://w.test/down", "status": 500, "body": { "text": "broken" } }))
                .collect::<Vec<_>>()
        };
        let mut fakes = vec![
            serde_json::json!({ "method": "GET", "url": "https://w.test/flaky", "status": 503, "body": { "text": "wait" } }),
            serde_json::json!({ "method": "GET", "url": "https://w.test/flaky", "connection_failed": "cURL error 7: Failed to connect" }),
            serde_json::json!({ "method": "GET", "url": "https://w.test/flaky", "status": 200, "body": { "text": "ok" } }),
        ];
        fakes.extend(down(5));
        replayed(serde_json::Value::Array(fakes), async {
            // A failed response and a failed connection are retried; the third attempt answers.
            let r = Pending::new("GET", "https://w.test/flaky".to_owned())
                .retry(3, None, 0, None, true)
                .send()
                .await
                .expect("the third answer");
            assert_eq!(r.status(), 200);
            // The last failed response throws.
            let e = Pending::new("GET", "https://w.test/down".to_owned())
                .retry(2, None, 0, None, true)
                .send()
                .await
                .unwrap_err();
            let e = Exception::caught(&e, &[]);
            assert!(e.is("Illuminate\\Http\\Client\\RequestException"));
            assert_eq!(e.message, "HTTP request returned status code 500:\nbroken\n");
            // `throw: false` returns it.
            let r = Pending::new("GET", "https://w.test/down".to_owned())
                .retry(2, None, 0, None, false)
                .send()
                .await
                .expect("the response");
            assert_eq!(r.status(), 500);
            // `when` refuses a failed response: it throws at once, one attempt.
            let only_connections = When::new(|e: &Exception| e.is("Illuminate\\Http\\Client\\ConnectionException"));
            let e = Pending::new("GET", "https://w.test/down".to_owned())
                .retry(3, None, 0, Some(only_connections), true)
                .send()
                .await
                .unwrap_err();
            assert!(Exception::caught(&e, &[]).is("Illuminate\\Http\\Client\\RequestException"));
        })
        .await;
    }

    #[tokio::test]
    async fn a_pool_sends_every_request_and_keeps_failures_as_values() {
        let fakes = serde_json::json!([
            { "method": "GET", "url": "https://w.test/one", "status": 200, "body": { "text": "1" } },
            { "method": "POST", "url": "https://w.test/two", "connection_failed": "cURL error 7: refused" },
            { "method": "GET", "url": "https://w.test/three", "status": 404, "body": { "text": "" } },
        ]);
        replayed(fakes, async {
            let results = pool(vec![
                (Key::Index(0), Pending::new("GET", "https://w.test/one".to_owned())),
                (Key::Name("two"), Pending::new("POST", "https://w.test/two".to_owned())),
                (Key::Index(1), Pending::new("GET", "https://w.test/three".to_owned())),
            ])
            .await;
            assert_eq!(results.response(&Key::Index(0), "body").unwrap().body(), "1");
            assert_eq!(results.response(&Key::Index(1), "status").unwrap().status(), 404);
            let e = Exception::caught(&results.response(&Key::Name("two"), "ok").unwrap_err(), &[]);
            assert_eq!(e.message, "Call to undefined method Illuminate\\Http\\Client\\ConnectionException::ok()");
            let e = Exception::caught(&results.response(&Key::Index(7), "ok").unwrap_err(), &[]);
            assert_eq!(e.message, "Undefined array key 7");
        })
        .await;
    }

    #[tokio::test]
    async fn a_request_the_recording_didnt_make_is_refused() {
        replayed(fakes(), async {
            let other = Pending::new("POST", "https://elsewhere.test/".to_owned()).send().await.unwrap_err();
            assert!(Exception::caught(&other, &[]).is("Illuminate\\Http\\Client\\StrayRequestException"));
        })
        .await;
    }

    /// An application without the test database: these tests send requests, nothing else.
    fn client_app() -> laravel::Application {
        let file = std::env::temp_dir().join(format!("cognate-http-client-{}.sqlite", std::process::id()));
        crate::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_envs([
                ("DATABASE_URL", format!("sqlite://{}?mode=rwc", file.display()).as_str()),
                ("QUEUE_CONNECTION", "sync"),
                ("CACHE_STORE", "memory"),
                ("SESSION_DRIVER", "memory"),
            ])
            .create()
    }

    #[laravel::test(app = client_app)]
    async fn outside_a_replay_laravel_rusts_client_sends_it() -> laravel::Result<()> {
        let http = laravel::http::client::fake()
            .with("hooks.test/*", laravel::http::client::response().status(503_u16).body("busy"));
        let r = Pending::new("POST", "https://hooks.test/in".to_owned())
            .header("X-Event", Some("order.paid".to_owned()), false)
            .body("{\"id\":1}".to_owned(), "application/json".to_owned())
            .send()
            .await?;
        assert_eq!(r.status(), 503);
        assert!(!r.successful() && r.failed() && r.server_error());
        assert_eq!(r.body(), "busy");
        http.assert_sent(|request| {
            request.header("x-event") == Some("order.paid")
                && request.header("user-agent") == Some(GUZZLE_USER_AGENT)
                && request.header("content-type") == Some("application/json")
                && request.body() == b"{\"id\":1}"
        });
        // Inside a replayed request laravel-rust's client isn't reached.
        let replay = replayed(serde_json::json!([]), async {
            Pending::new("POST", "https://hooks.test/in".to_owned()).send().await
        })
        .await;
        assert!(replay.is_err());
        http.assert_sent_count(1);
        Ok(())
    }
}
