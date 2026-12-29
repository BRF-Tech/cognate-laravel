//! [`FrontRoutes`]: which requests of a generated app are PHP's, decided before its router.
//!
//! A generated app has the routes it could translate, and the PHP app has them all. This app's
//! router can't tell which one PHP would take: a route it doesn't have, or one PHP tries earlier,
//! is unknown to it. So the generator writes PHP's whole list, in PHP's order and with the regexes
//! the connector's table has (docs/connector.md), and says which routes are left to PHP.
//! [`FrontRoutes::choose`] matches a request as the connector does (`go/connector`, `Decide`), and
//! names the PHP route in its [`ForwardRoute`]. Every other request is the app's own.
//!
//! The choice is made once, before any of the app's code runs. PHP's router checks it again.

use std::pin::Pin;
use std::task::{Context, Poll};

use bytes::Bytes;
use http::header::{CONTENT_TYPE, HeaderMap};
use http_body::{Body as _, Frame, SizeHint};
use http_body_util::BodyExt;
use laravel::axum::body::Body;
use laravel::http::Request;
use laravel::validation::regex::Regex;
use percent_encoding::percent_decode_str;
use serde_json::Value;

use crate::error::BridgeError;
use crate::forward::{ForwardRoute, client_of};

/// The most of a body read before the choice: of a `POST`'s to find its `_method`, as the
/// connector's, and of the one [`look_at_body`] gives.
const OVERRIDE_BODY: usize = 1024 * 1024;

/// PHP's `max_input_vars`: it drops the fields after them.
const MAX_INPUT_VARS: usize = 1000;

/// One route of the PHP app, in the order its router tries them.
#[derive(Debug, Clone, Copy)]
pub struct FrontRoute {
    /// Its ID: the methods and the URI as `route:list` shows them (`POST posts`), with
    /// `//domain/` before the URI of a domain route.
    pub id: &'static str,
    /// Its methods (a `GET` route has `HEAD` too).
    pub methods: &'static [&'static str],
    /// `http` or `https` for a route of that scheme only.
    pub scheme: Option<&'static str>,
    /// The regex of its path.
    pub regex: &'static str,
    /// The regex of its host.
    pub host_regex: Option<&'static str>,
    /// The regexes match more than PHP's do.
    pub approx: bool,
    /// The app leaves it to PHP.
    pub php: bool,
    /// The app answers it, but for the requests whose input only PHP can judge.
    pub looked_at: bool,
}

/// The ID of the app's own route a request takes, on one with [`FrontRoute::looked_at`]: the app
/// looks at the input and may still give the request to PHP's route of that name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnRoute(pub &'static str);

#[derive(Debug)]
struct Compiled {
    route: FrontRoute,
    path: Regex,
    host: Option<Regex>,
}

/// PHP's routes, compiled.
#[derive(Debug)]
pub struct FrontRoutes(Vec<Compiled>);

/// What PHP's router makes of a request, as far as it is certain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Match {
    /// It takes this route.
    Route(usize),
    /// No route takes the path with the method.
    Unmatched,
    /// Only PHP can tell: an approximate route, or a method the request hides.
    Doubt,
}

/// What the match reads of a request, next to its body.
struct Head<'a> {
    method: &'a str,
    /// The path and the query as the client sent them.
    target: &'a str,
    host: &'a str,
    secure: bool,
    headers: &'a HeaderMap,
}

/// A body read for its `_method`.
enum Read<'a> {
    /// Not yet: the match asks for it.
    Unread,
    Whole(&'a [u8]),
    TooLarge,
}

impl FrontRoutes {
    /// Compiles the routes, in PHP's router order. A path computed from `APP_KEY` gets this app's
    /// value.
    ///
    /// # Errors
    ///
    /// A regex that doesn't compile.
    pub fn new(routes: &[FrontRoute]) -> Result<Self, BridgeError> {
        let app_key = std::env::var("APP_KEY").unwrap_or_default();
        let compile = |route: &FrontRoute, regex: &str| {
            Regex::new(&crate::forward::keyed(regex, &app_key)).map_err(|error| {
                BridgeError::config(format!("the regex of the route `{}`: {error}", route.id))
            })
        };
        let mut compiled = Vec::with_capacity(routes.len());
        for route in routes {
            compiled.push(Compiled {
                route: *route,
                path: compile(route, route.regex)?,
                host: route
                    .host_regex
                    .map(|regex| compile(route, regex))
                    .transpose()?,
            });
        }
        Ok(Self(compiled))
    }

    /// The request, with a [`ForwardRoute`] in its extensions when it is PHP's, and an
    /// [`OwnRoute`] when it takes a route of the app's that looks at its requests. The body of a
    /// `POST` that may stand for another method is read, and put back.
    ///
    /// # Errors
    ///
    /// `400` when the client's body can't be read.
    pub async fn choose(&self, request: Request) -> laravel::Result<Request> {
        let http = request.into_http();
        let (parts, body) = http.into_parts();
        // PHP answers no route's path to bytes that aren't UTF-8, and a whole address is no path: the
        // check before PHP refuses both, whoever has the route.
        let refused = normalized(parts.uri.path()).is_none()
            || (parts.version < http::Version::HTTP_2 && parts.uri.authority().is_some());
        let probe = Request::from_http(http::Request::from_parts(parts, Body::empty()));
        if refused && self.0.iter().any(|r| r.route.php || r.route.looked_at) {
            return Ok(with_body(
                probe,
                body,
                Some(ForwardRoute::Router("approx")),
                None,
            ));
        }
        let client = client_of(&probe);
        let target = probe
            .uri()
            .path_and_query()
            .map_or_else(|| probe.uri().path().to_owned(), |t| t.as_str().to_owned());
        let head = Head {
            method: probe.method().as_str(),
            target: &target,
            host: &client.host,
            secure: client.secure,
            headers: probe.headers(),
        };
        let Some(path) = self.asks_php(&head) else {
            return Ok(with_body(probe, body, None, None));
        };
        let mut body = body;
        let found = match self.matched(&head, &path, &Read::Unread) {
            Some(found) => found,
            None => {
                let (whole, read) = read(body).await?;
                body = read;
                let read = whole.as_deref().map_or(Read::TooLarge, Read::Whole);
                self.matched(&head, &path, &read).unwrap_or(Match::Doubt)
            }
        };
        let route = self.owner(found, &head, &path);
        let own = match found {
            Match::Route(i) if self.0[i].route.looked_at => Some(OwnRoute(self.0[i].route.id)),
            _ => None,
        };
        Ok(with_body(probe, body, route, own))
    }

    /// The parameter `name` in the path of a request for the route `id`, decoded; `None` when the
    /// path leaves it out.
    pub fn parameter(&self, id: &str, request: &Request, name: &str) -> Option<String> {
        let path = normalized(request.uri().path())?;
        let route = self.0.iter().find(|r| r.route.id == id)?;
        let found = route.path.captures(&path)?;
        found.name(name).map(|text| text.as_str().to_owned())
    }

    /// The path PHP's router matches, when a route PHP gets requests of matches it with any
    /// method.
    fn asks_php(&self, head: &Head<'_>) -> Option<String> {
        let raw = head.target.split('?').next().unwrap_or_default();
        let path = normalized(raw)?;
        self.0
            .iter()
            .any(|r| (r.route.php || r.route.looked_at) && r.takes(&path, head))
            .then_some(path)
    }

    /// Whose the request is: `None` for the app's own.
    fn owner(&self, found: Match, head: &Head<'_>, path: &str) -> Option<ForwardRoute> {
        match found {
            Match::Route(i) => {
                let route = &self.0[i].route;
                route.php.then(|| ForwardRoute::Named(route.id.to_owned()))
            }
            Match::Doubt => Some(ForwardRoute::Router("approx")),
            // PHP's 405, and its answer to OPTIONS, where only its own routes have the path.
            Match::Unmatched => self
                .0
                .iter()
                .all(|r| r.route.php || !r.takes(path, head))
                .then_some(ForwardRoute::Router("unmatched")),
        }
    }

    /// The first route PHP's router finds for a method.
    fn first(&self, method: &str, path: &str, head: &Head<'_>) -> Option<usize> {
        self.0
            .iter()
            .position(|r| r.route.methods.contains(&method) && r.takes(path, head))
    }

    /// `None`: the body says it, and it isn't read yet.
    fn matched(&self, head: &Head<'_>, path: &str, body: &Read<'_>) -> Option<Match> {
        let raw = head.target.split('?').next().unwrap_or_default();
        let first_segment = path.trim_start_matches('/').split('/').next();
        if !raw.starts_with('/')
            || raw.starts_with("//")
            || first_segment == Some("index.php")
            || head.method.bytes().any(|b| b.is_ascii_lowercase())
        {
            return Some(Match::Doubt);
        }
        let method = if head.method == "POST" {
            match self.method(head, path, body)? {
                Some(method) => method,
                None => return Some(Match::Doubt),
            }
        } else {
            head.method.to_owned()
        };
        Some(match self.first(&method, path, head) {
            None => Match::Unmatched,
            Some(i) if self.0[i].route.approx => Match::Doubt,
            Some(i) => Match::Route(i),
        })
    }

    /// Whether every method a `POST` can stand for is PHP's: its body needn't be read then.
    fn php_either_way(&self, path: &str, head: &Head<'_>) -> bool {
        self.0.iter().all(|r| {
            r.route.php
                || r.route.approx
                || r.route
                    .methods
                    .iter()
                    .all(|m| self.first(m, path, head).is_none_or(|i| self.php(i)))
        })
    }

    fn php(&self, i: usize) -> bool {
        self.0[i].route.php || self.0[i].route.approx
    }

    /// The method PHP's router uses for a `POST` (Symfony's `Request::getMethod` with the
    /// override on): the header's, else the body's `_method`, else the query's. `Some(None)`:
    /// it can't be told. `None`: the body isn't read yet.
    fn method(&self, head: &Head<'_>, path: &str, body: &Read<'_>) -> Option<Option<String>> {
        let one = |name: &str| {
            let mut values = head.headers.get_all(name).iter();
            match (values.next(), values.next()) {
                (_, Some(_)) => None,
                (value, None) => Some(value.map(|v| String::from_utf8_lossy(v.as_bytes()))),
            }
        };
        let Some(named) = one("x-http-method-override") else {
            return Some(None);
        };
        if let Some(named) = named.filter(|n| !n.is_empty() && n != "0") {
            return Some(valid(&named));
        }
        let Some(kind) = one(CONTENT_TYPE.as_str()) else {
            return Some(None);
        };
        let kind = kind.unwrap_or_default();
        if let Some(form) = Form::of(&kind) {
            if self.php_either_way(path, head) {
                return Some(None);
            }
            let found = match body {
                Read::Unread => return None,
                Read::TooLarge => Found::Doubt,
                Read::Whole(bytes) => form.method(bytes, &kind),
            };
            match found {
                Found::Doubt => return Some(None),
                Found::NoText => return Some(Some("POST".to_owned())),
                Found::Text(method) => return Some(valid(&method)),
                Found::Nothing => {}
            }
        }
        let query = head.target.split_once('?').map_or("", |(_, query)| query);
        Some(match in_form(query.as_bytes()) {
            Found::Text(method) => valid(&method),
            Found::Nothing | Found::NoText => Some("POST".to_owned()),
            Found::Doubt => None,
        })
    }
}

impl Compiled {
    /// Whether the route takes the path, the scheme and the host.
    fn takes(&self, path: &str, head: &Head<'_>) -> bool {
        self.path.is_match(path)
            && self
                .route
                .scheme
                .is_none_or(|scheme| (scheme == "https") == head.secure)
            && self
                .host
                .as_ref()
                .is_none_or(|host| host.is_match(&routing_host(head.host)))
    }
}

/// `rawurldecode(rtrim($path, '/') ?: '/')`; `None` for a path that isn't UTF-8, which no route
/// of PHP's matches.
fn normalized(raw: &str) -> Option<String> {
    let trimmed = raw.trim_end_matches('/');
    let path = if trimmed.is_empty() { "/" } else { trimmed };
    percent_decode_str(path)
        .decode_utf8()
        .ok()
        .map(|p| p.into_owned())
}

/// Symfony's `getHost()`: in lower case, without the port.
fn routing_host(host: &str) -> String {
    let host = host.trim();
    let host = match host.rsplit_once(':') {
        Some((name, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    };
    host.to_ascii_lowercase()
}

/// An override in upper case; `None` where PHP answers 400.
fn valid(method: &str) -> Option<String> {
    method
        .bytes()
        .all(|b| b.is_ascii_alphabetic())
        .then(|| method.to_ascii_uppercase())
}

/// What a body or a query says of `_method`.
enum Found {
    Nothing,
    Text(String),
    /// A value that isn't text: the method stays `POST`.
    NoText,
    /// PHP may read it in another way, or answer 400.
    Doubt,
}

/// How PHP and Laravel read a `POST`'s body.
enum Form {
    Json,
    Encoded,
    Multipart,
}

impl Form {
    fn of(content_type: &str) -> Option<Self> {
        let kind = content_type.to_ascii_lowercase();
        if kind.contains("/json") || kind.contains("+json") {
            return Some(Self::Json);
        }
        match kind.split([';', ' ', ',']).next() {
            Some("application/x-www-form-urlencoded") => Some(Self::Encoded),
            Some("multipart/form-data") => Some(Self::Multipart),
            _ => None,
        }
    }

    fn method(&self, body: &[u8], content_type: &str) -> Found {
        match self {
            Self::Json => in_json(body),
            Self::Encoded => in_form(body),
            Self::Multipart => in_multipart(body, content_type),
        }
    }
}

/// `json_decode($body, true)['_method']`.
fn in_json(body: &[u8]) -> Found {
    match serde_json::from_slice::<Value>(body) {
        Ok(Value::Object(fields)) => match fields.get("_method") {
            None => Found::Nothing,
            Some(Value::String(method)) => Found::Text(method.clone()),
            Some(Value::Array(_) | Value::Object(_)) => Found::Doubt,
            Some(_) => Found::NoText,
        },
        Ok(_) => Found::Nothing,
        Err(error) => {
            // PHP reads deeper nesting and larger numbers than serde_json.
            let why = error.to_string();
            if why.starts_with("recursion limit") || why.starts_with("number out of range") {
                Found::Doubt
            } else {
                Found::Nothing
            }
        }
    }
}

/// `$_POST['_method']` of a URL-encoded body, or `$_GET`'s: the last one.
fn in_form(body: &[u8]) -> Found {
    let mut found = Found::Nothing;
    let pairs = body.split(|b| *b == b'&').filter(|pair| !pair.is_empty());
    for (i, pair) in pairs.enumerate() {
        if i + 1 >= MAX_INPUT_VARS {
            return Found::Doubt;
        }
        let cut = pair.iter().position(|b| *b == b'=');
        let (name, value) = cut.map_or((pair, &[][..]), |at| (&pair[..at], &pair[at + 1..]));
        match variable(&url_decoded(name)) {
            (name, _) if name != b"_method" => {}
            (_, true) => return Found::Doubt,
            _ => found = Found::Text(String::from_utf8_lossy(&url_decoded(value)).into_owned()),
        }
    }
    found
}

/// `$_POST['_method']` of a multipart body.
fn in_multipart(body: &[u8], content_type: &str) -> Found {
    let Some(boundary) = parameter(content_type, "boundary").filter(|b| !b.is_empty()) else {
        return Found::Doubt;
    };
    // Each part ends with a line end and the boundary. The first has the boundary alone.
    let delimiter = format!("\r\n--{boundary}");
    let body = [&b"\r\n"[..], body].concat();
    let find = |from: usize, what: &[u8]| {
        body[from..]
            .windows(what.len())
            .position(|w| w == what)
            .map(|at| from + at)
    };
    let mut found = Found::Nothing;
    let mut parts = 0;
    let Some(mut at) = find(0, delimiter.as_bytes()) else {
        return Found::Doubt;
    };
    loop {
        at += delimiter.len();
        if body[at..].starts_with(b"--") {
            return found;
        }
        parts += 1;
        let (true, Some(head_end)) = (body[at..].starts_with(b"\r\n"), find(at, b"\r\n\r\n"))
        else {
            return Found::Doubt;
        };
        let Some(end) = find(head_end + 2, delimiter.as_bytes()) else {
            return Found::Doubt;
        };
        if parts >= MAX_INPUT_VARS {
            return Found::Doubt;
        }
        let head = String::from_utf8_lossy(&body[at..head_end]);
        let named = head.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-disposition")
                .then(|| value.trim().to_owned())
        });
        let content = &body[(head_end + 4).min(end)..end];
        at = end;
        let Some(named) = named.filter(|n| n.contains("_method") || n.contains(".method")) else {
            continue;
        };
        if named.contains(['\\', '*']) || !named.to_ascii_lowercase().starts_with("form-data;") {
            return Found::Doubt;
        }
        let Some(field) = parameter(&named, "name") else {
            return Found::Doubt;
        };
        match variable(field.as_bytes()) {
            (name, _) if name != b"_method" => {}
            _ if parameter(&named, "filename").is_some() => {}
            (_, true) => return Found::Doubt,
            _ => found = Found::Text(String::from_utf8_lossy(content).into_owned()),
        }
    }
}

/// A parameter of a header's value (`form-data; name="a"`), without its quotes.
fn parameter(value: &str, name: &str) -> Option<String> {
    let mut rest = value.split_once(';')?.1;
    loop {
        let (key, after) = rest.split_once('=')?;
        let after = after.trim_start();
        let (found, next) = match after.strip_prefix('"') {
            Some(quoted) => quoted.split_once('"')?,
            None => after.split_at(after.find(';').unwrap_or(after.len())),
        };
        if key.trim().eq_ignore_ascii_case(name) {
            return Some(found.trim_end().to_owned());
        }
        rest = next.split_once(';')?.1;
    }
}

/// PHP's name of a variable (`php_register_variable`): to the first NUL, without leading
/// spaces, ` ` and `.` as `_`; and whether it is an array's.
fn variable(name: &[u8]) -> (Vec<u8>, bool) {
    let name = name.split(|b| *b == 0).next().unwrap_or_default();
    let start = name.iter().position(|b| *b != b' ').unwrap_or(name.len());
    let mut out = Vec::new();
    for byte in &name[start..] {
        match byte {
            b'[' => return (out, true),
            b' ' | b'.' => out.push(b'_'),
            byte => out.push(*byte),
        }
    }
    (out, false)
}

/// PHP's `urldecode()`.
fn url_decoded(text: &[u8]) -> Vec<u8> {
    let spaced: Vec<u8> = text
        .iter()
        .map(|b| if *b == b'+' { b' ' } else { *b })
        .collect();
    percent_encoding::percent_decode(&spaced).collect()
}

/// Reads a body of up to [`OVERRIDE_BODY`] bytes: the bytes when they are all of it, and the
/// body to go on with.
async fn read(mut body: Body) -> laravel::Result<(Option<Bytes>, Body)> {
    if body.size_hint().lower() > OVERRIDE_BODY as u64 {
        return Ok((None, body));
    }
    let mut held = Vec::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|_| laravel::abort(400))?;
        if let Ok(data) = frame.into_data() {
            held.extend_from_slice(&data);
        }
        if held.len() > OVERRIDE_BODY {
            let rest = Rest {
                read: Some(held.into()),
                body,
            };
            return Ok((None, Body::new(rest)));
        }
    }
    let held = Bytes::from(held);
    Ok((Some(held.clone()), Body::from(held)))
}

/// A body whose first bytes were read already.
struct Rest {
    read: Option<Bytes>,
    body: Body,
}

impl http_body::Body for Rest {
    type Data = Bytes;
    type Error = laravel::axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        if let Some(read) = self.read.take() {
            return Poll::Ready(Some(Ok(Frame::data(read))));
        }
        Pin::new(&mut self.body).poll_frame(cx)
    }

    fn size_hint(&self) -> SizeHint {
        let read = self.read.as_ref().map_or(0, |r| r.len() as u64);
        let rest = self.body.size_hint();
        let mut hint = SizeHint::new();
        hint.set_lower(read + rest.lower());
        if let Some(upper) = rest.upper() {
            hint.set_upper(read + upper);
        }
        hint
    }
}

/// The request, and its whole body when that is up to 1 MiB. The request keeps every byte.
///
/// # Errors
///
/// `400` when the client's body can't be read.
pub async fn look_at_body(request: Request) -> laravel::Result<(Request, Option<Bytes>)> {
    let (parts, body) = request.into_http().into_parts();
    let (whole, body) = read(body).await?;
    let request = Request::from_http(http::Request::from_parts(parts, body));
    Ok((request, whole))
}

/// The request with its body back, and whose route it takes.
fn with_body(
    probe: Request,
    body: Body,
    route: Option<ForwardRoute>,
    own: Option<OwnRoute>,
) -> Request {
    let (mut parts, _) = probe.into_http().into_parts();
    if let Some(own) = own {
        parts.extensions.insert(own);
    }
    if let Some(route) = route {
        parts.extensions.insert(route);
    }
    Request::from_http(http::Request::from_parts(parts, body))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leak(text: &str) -> &'static str {
        Box::leak(text.to_owned().into_boxed_str())
    }

    fn texts(list: &Value) -> &'static [&'static str] {
        let list = list.as_array().unwrap().iter();
        let list: Vec<&'static str> = list.map(|m| leak(m.as_str().unwrap())).collect();
        list.leak()
    }

    /// The connector's vectors (php/tests/fixtures/connector-vectors.json), whose routes and
    /// answers the PHP suite checks against Laravel's own router.
    fn vectors() -> (Vec<FrontRoute>, Vec<Value>) {
        let file = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../php/tests/fixtures/connector-vectors.json"
        );
        let vectors: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        let matching = &vectors["matching"];
        let routes = matching["routes"].as_array().unwrap().iter().map(|r| {
            let compiled = &r["compiled"];
            FrontRoute {
                id: leak(r["id"].as_str().unwrap()),
                methods: texts(&r["methods"]),
                scheme: r["scheme"].as_str().map(leak),
                regex: leak(compiled["regex"].as_str().unwrap()),
                host_regex: compiled["host_regex"].as_str().map(leak),
                approx: compiled["approx"] == true || r["shared"] == true,
                php: false,
                looked_at: false,
            }
        });
        (
            routes.collect(),
            matching["requests"].as_array().unwrap().clone(),
        )
    }

    #[test]
    fn a_request_gets_the_route_the_connector_gives_it() {
        let (list, requests) = vectors();
        let routes = FrontRoutes::new(&list).unwrap();
        for request in &requests {
            let mut headers = HeaderMap::new();
            for (name, value) in request["headers"].as_object().unwrap() {
                let name = http::HeaderName::from_bytes(name.as_bytes()).unwrap();
                headers.insert(name, value.as_str().unwrap().parse().unwrap());
            }
            if let Some(kind) = request["content_type"].as_str() {
                headers.insert(CONTENT_TYPE, kind.parse().unwrap());
            }
            let target = request["path"].as_str().unwrap();
            let head = Head {
                method: request["method"].as_str().unwrap(),
                target,
                host: request["host"].as_str().unwrap(),
                secure: request["secure"] == true,
                headers: &headers,
            };
            let body = Read::Whole(request["body"].as_str().unwrap().as_bytes());
            let path = normalized(target.split('?').next().unwrap());
            let found = match path.map(|path| routes.matched(&head, &path, &body).unwrap()) {
                Some(Match::Route(i)) => list[i].id,
                Some(Match::Unmatched) | None => "php:unmatched",
                Some(Match::Doubt) => "php:approx",
            };
            assert_eq!(Some(found), request["connector"].as_str(), "{request}");
        }
    }

    const fn route(
        id: &'static str,
        methods: &'static [&'static str],
        regex: &'static str,
        php: bool,
    ) -> FrontRoute {
        FrontRoute {
            id,
            methods,
            scheme: None,
            regex,
            host_regex: None,
            approx: false,
            php,
            looked_at: false,
        }
    }

    const fn looked_at(mut route: FrontRoute) -> FrontRoute {
        route.looked_at = true;
        route
    }

    const POST: &str = "(?s)^/posts/(?:[^/]+)$";
    const ROUTES: &[FrontRoute] = &[
        route("GET|HEAD posts", &["GET", "HEAD"], "(?s)^/posts$", false),
        route("POST posts", &["POST"], "(?s)^/posts$", true),
        route("PUT posts/{post}", &["PUT"], POST, true),
        route("DELETE posts/{post}", &["DELETE"], POST, false),
        route("GET|HEAD keys", &["GET", "HEAD"], "(?s)^/keys$", true),
        looked_at(route("POST notes", &["POST"], "(?s)^/notes$", false)),
    ];

    async fn chosen(method: &str, target: &str, form: Option<Vec<u8>>) -> (String, usize) {
        let mut request = http::Request::builder()
            .method(method)
            .uri(target)
            .header("host", "localhost");
        if form.is_some() {
            request = request.header(CONTENT_TYPE, "application/x-www-form-urlencoded");
        }
        let request = request.body(Body::from(form.unwrap_or_default())).unwrap();
        let routes = FrontRoutes::new(ROUTES).unwrap();
        let request = routes.choose(Request::from_http(request)).await.unwrap();
        let (parts, body) = request.into_http().into_parts();
        let sent = body.collect().await.unwrap().to_bytes().len();
        let owner = match parts.extensions.get::<ForwardRoute>() {
            None => match parts.extensions.get::<OwnRoute>() {
                None => "app".to_owned(),
                Some(OwnRoute(id)) => format!("app: {id}"),
            },
            Some(ForwardRoute::Named(id)) => id.clone(),
            Some(ForwardRoute::Router(why)) => format!("router: {why}"),
        };
        (owner, sent)
    }

    #[test]
    fn a_parameter_is_the_decoded_text_of_the_path() {
        let mut note = route("GET|HEAD notes/{note}/{page?}", &["GET"], "", false);
        note.regex = "(?s)^/notes/(?P<note>[^/]+)(?:/(?P<page>[^/]+))?$";
        let routes = FrontRoutes::new(&[note]).unwrap();
        let read = |target: &str, name: &str| {
            let request = http::Request::builder().uri(target);
            let request = Request::from_http(request.body(Body::empty()).unwrap());
            routes.parameter(note.id, &request, name)
        };
        assert_eq!(
            read("/notes/%200x1F?note=2", "note").as_deref(),
            Some(" 0x1F")
        );
        assert_eq!(read("/notes/7/2/", "page").as_deref(), Some("2"));
        assert_eq!(read("/notes/7", "page"), None);
        assert_eq!(read("/notes/7", "other"), None);
    }

    #[tokio::test]
    async fn one_path_has_two_owners() {
        let form = |text: &str| Some(text.as_bytes().to_vec());
        for (method, target, body, owner) in [
            ("GET", "/posts?page=2", None, "app"),
            ("HEAD", "/posts", None, "app"),
            ("POST", "/posts", None, "POST posts"),
            ("POST", "/posts/", form("title=a"), "POST posts"),
            ("DELETE", "/posts/7", None, "app"),
            ("PUT", "/posts/7", None, "PUT posts/{post}"),
            ("POST", "/posts/7", form("_method=PUT"), "PUT posts/{post}"),
            ("POST", "/posts/7", form("_method=DELETE"), "app"),
            // The app answers its own 405, 404 and OPTIONS. PHP does for a path of its own.
            ("PATCH", "/posts", None, "app"),
            ("GET", "/nothing", None, "app"),
            ("GET", "/keys", None, "GET|HEAD keys"),
            ("DELETE", "/keys", None, "router: unmatched"),
            ("OPTIONS", "/keys", None, "router: unmatched"),
            ("POST", "/notes", form("a=1"), "app: POST notes"),
            ("POST", "/notes", form("_method=%FF"), "router: approx"),
            ("GET", "/notes", None, "app"),
            // Refused before PHP, also where the route is the app's.
            ("GET", "/nothing/%ff", None, "router: approx"),
            ("GET", "/posts/%c0%af", None, "router: approx"),
            ("GET", "http://other.example/posts", None, "router: approx"),
        ] {
            let sent = body.as_ref().map_or(0, Vec::len);
            assert_eq!(
                chosen(method, target, body).await,
                (owner.to_owned(), sent),
                "{method} {target}"
            );
        }
    }

    #[tokio::test]
    async fn a_large_body_is_sent_on_whole() {
        let large = vec![b'a'; OVERRIDE_BODY + 100];
        assert_eq!(
            chosen("POST", "/posts/7", Some(large)).await,
            ("router: approx".to_owned(), OVERRIDE_BODY + 100)
        );
    }

    #[tokio::test]
    async fn a_body_looked_at_stays_whole() {
        for (size, whole) in [(0, true), (OVERRIDE_BODY, true), (OVERRIDE_BODY + 1, false)] {
            let request = http::Request::new(Body::from(vec![b'a'; size]));
            let looked = look_at_body(Request::from_http(request)).await.unwrap();
            assert_eq!(looked.1.map(|b| b.len()), whole.then_some(size));
            let body = looked.0.into_http().into_body().collect().await.unwrap();
            assert_eq!(body.to_bytes().len(), size);
        }
    }
}
