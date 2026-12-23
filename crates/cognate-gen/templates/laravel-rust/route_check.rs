//! The connector's route check (docs/connector.md). The connector names the route it chose for
//! every request it sends this app in `X-Cognate-Route` (the PHP route's ID, as [`route_header`]
//! writes it). This app's own match must be that route:
//!
//! - [`route_claim`], global, runs before routing. Behind the connector ([`behind_connector`]:
//!   `TRUSTED_PROXIES` is set, the same switch that makes src/app.rs trust only the connector) it
//!   refuses every request without the header, whatever it would match: the request didn't come
//!   through the connector, or the connector lost the header. The connector's health probe names
//!   its route like every other request. After routing it refuses a request that names a route but
//!   met no route check: no route of this app matches its path, or only another method's, or a
//!   route outside the check. Outside the connector's mode, no header means no check.
//! - [`route_check`] runs first in the `web` and `api` groups (before sessions, CSRF and PHP's
//!   session touch) and on every route outside them. It finds this app's route for the request
//!   ([`ROUTES`]; a dispatcher's choice among the PHP routes on one pattern comes from the
//!   dispatcher's own selection function, before the dispatcher runs) and answers an empty `409`
//!   with a signed `route_mismatch` when it isn't the named one.
//!
//! The answer is signed with this app's peer key (HMAC-SHA256 of
//! `cognate-bridge/v1/peer/laravel-rust` under the `APP_KEY` bytes), bound to the connector's nonce
//! (`""` when the request carried none), so the connector answers `502` and never replays it.

#![allow(dead_code)]

use std::sync::LazyLock;

use base64::Engine as _;
use hmac::{Hmac, KeyInit, Mac};
use laravel::axum::http::HeaderName;
use laravel::http::{HeaderValue, Next, Request, Response, middleware};
use sha2::{Digest as _, Sha256};

const HEADER_ROUTE: &str = "x-cognate-route";
const HEADER_NONCE: &str = "x-cognate-nonce";
const HEADER_DIRECTIVE: &str = "x-cognate-directive";
const HEADER_DIRECTIVE_SIGNATURE: &str = "x-cognate-directive-signature";
const DIRECTIVE_CONTEXT: &str = "cognate-connector/v1/directive";
/// The peer audience this app signs as.
const AUDIENCE: &str = "laravel-rust";

/// Behind the connector: `TRUSTED_PROXIES` is set (and not blank).
pub fn behind_connector() -> bool {
    static BEHIND: LazyLock<bool> = LazyLock::new(|| {
        std::env::var("TRUSTED_PROXIES").is_ok_and(|v| !v.trim().is_empty())
    });
    *BEHIND
}

/// What a route of this app answers: one PHP route, or the dispatcher's choice among several
/// (method, a route parameter's value by name).
pub enum Owner {
    Route(&'static str),
    Dispatched(fn(&str, &dyn Fn(&str) -> String) -> Option<&'static str>),
}

/// A response the route check let through or refused itself.
#[derive(Debug, Clone, Copy)]
struct Checked;

/// Whether [`route_claim`] refuses a request before routing: behind the connector, every request
/// that names no route. No route is known yet, so the answer's `matched` is `""`.
fn refused_before_routing(claim: Option<&str>, behind: bool) -> bool {
    claim.is_none() && behind
}

/// Whether the route check refuses a request: the named route isn't this app's match, or
/// (behind the connector, should a request without the header get this far) no route is named.
fn refuses(claim: Option<&str>, matched: &str, behind: bool) -> bool {
    match claim {
        Some(expected) => expected != matched,
        None => behind,
    }
}

/// The route check ([`ROUTES`]).
#[middleware]
pub async fn route_check(request: Request, next: Next) -> laravel::Result<Response> {
    let claim = claim(&request);
    let matched = own(&request).map(route_header).unwrap_or_default();
    if refuses(claim.as_deref(), &matched, behind_connector()) {
        let expected = claim.unwrap_or_default();
        eprintln!(
            "cognate: {} {} answered 409 route_mismatch: the connector named {expected:?}, this app matched {matched:?} (src/route_check.rs)",
            request.method(),
            request.uri().path()
        );
        return answer(&nonce(&request), &expected, &matched);
    }
    let mut response = next.run(request).await;
    response.extensions_mut().insert(Checked);
    Ok(response)
}

/// The global half: behind the connector, a request that names no route, before routing; then
/// a request that names a route but met no route check. A request no route check met that Laravel
/// Rust's router answered itself gets PHP's router's answer instead ([`router_answer`]). Every
/// response a route answered, and the router's `OPTIONS` answers, get PHP's cache headers here
/// ([`cache_headers`]); a router miss gets them from the error handler ([`miss_cache_headers`]).
#[middleware]
pub async fn route_claim(request: Request, next: Next) -> laravel::Result<Response> {
    let claim = claim(&request);
    let nonce = nonce(&request);
    if refused_before_routing(claim.as_deref(), behind_connector()) {
        eprintln!(
            "cognate: {} {} answered 409 route_mismatch: no X-Cognate-Route behind the connector (src/route_check.rs)",
            request.method(),
            request.uri().path()
        );
        return answer(&nonce, "", "");
    }
    let (request, facts) = request_facts(request);
    let path = request.uri().path().to_owned();
    // Include the handler's rendered errors, regardless of the response type.
    let mut response = crate::php::json_request(next.run(request)).await?;
    let checked = response.extensions_mut().remove::<Checked>().is_some();
    if !checked {
        if let Some(expected) = claim {
            return answer(&nonce, &expected, "");
        }
        // A router miss is an error the error handler renders after this middleware, with
        // PHP's cache headers (`miss_cache_headers`).
        response = router_answer(&facts, &path, response)?;
    }
    cache_headers(&facts, checked, &mut response);
    Ok(response)
}

/// What PHP's `Response::prepare` reads of the request: the HTTP version, HTTPS and the
/// `User-Agent`. The version is only on the request as http has it, so the route claim leaves the
/// facts on the request (an extension) for the error handler ([`miss_cache_headers`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestFacts {
    pub method: String,
    pub http10: bool,
    pub secure: bool,
    pub user_agent: String,
}

fn request_facts(request: Request) -> (Request, RequestFacts) {
    let secure = request.is_secure();
    let user_agent = request.header("user-agent").unwrap_or("").to_owned();
    let method = request.method().as_str().to_owned();
    let mut http = request.into_http();
    let http10 = http.version() == laravel::axum::http::Version::HTTP_10;
    let facts = RequestFacts {
        method,
        http10,
        secure,
        user_agent,
    };
    http.extensions_mut().insert(facts.clone());
    (Request::from_http(http), facts)
}

/// PHP's cache headers (`crate::php::php_cache_headers`), once per response: every response a
/// route answered (an error's too, which the error handler rendered before), and the router's
/// `OPTIONS` answer ([`router_answer`]) that carries no `Cache-Control` yet. A response the error
/// handler gave them already (a router miss, [`miss_cache_headers`]) keeps them, and anything
/// else (a file from `public/`, which a web server sends without PHP, or PHP's own answer to a
/// forwarded path) stays.
fn cache_headers(facts: &RequestFacts, checked: bool, response: &mut Response) {
    if response.extensions_mut().remove::<CacheHeadersDone>().is_some() {
        return;
    }
    let headers = response.headers();
    let options = facts.method == "OPTIONS"
        && response.status().as_u16() == 200
        && headers.contains_key(laravel::http::header::ALLOW);
    if checked || (options && !headers.contains_key(laravel::http::header::CACHE_CONTROL)) {
        crate::php::php_cache_headers(
            response.headers_mut(),
            facts.http10,
            facts.secure,
            &facts.user_agent,
        );
    }
}

/// Laravel 13's `Router::$verbs` (`Routing/Router.php:136`): the order PHP lists the methods a
/// path's routes take in. Laravel 12's has no `QUERY`, which no route of a Laravel 12 app takes.
pub const VERBS: [&str; 8] = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS", "QUERY"];

/// PHP's router's own answer where no route takes the request (Laravel 13.45
/// `Routing/RouteCollection.php` `match`, `Routing/AbstractRouteCollection.php`
/// `checkForAlternateVerbs`, `getRouteForMethods` and `requestMethodNotAllowed`): no route matches
/// the path, a `NotFoundHttpException`; routes match it but none takes the method, a
/// `MethodNotAllowedHttpException` with the methods they take. The error handler gives it its
/// message, which names the request's method and path (`Exception::of_request`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouterMiss {
    /// The methods routes matching the path take, in [`VERBS`] order; none for a `404`.
    pub allowed: Vec<&'static str>,
    /// The request's facts, on an answer of the route claim's ([`router_answer`]): the error
    /// handler renders it after the route claim, for a request without them.
    pub facts: Option<RequestFacts>,
}

impl std::fmt::Display for RouterMiss {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.allowed.is_empty() {
            "Not Found"
        } else {
            "Method Not Allowed"
        })
    }
}

impl std::error::Error for RouterMiss {}

impl RouterMiss {
    /// The exception PHP's router throws for a request with this method and path: "The route
    /// {path} could not be found.", or "The {method} method is not supported for route {path}.
    /// Supported methods: {methods}." with the methods joined by `, ` (`sprintf` in
    /// `RouteCollection::match` and `requestMethodNotAllowed`), where `{path}` is
    /// [`php_path`].
    pub fn exception(&self, method: &str, path: &str) -> crate::errors::Exception {
        let path = php_path(path);
        let (classes, message, status) = if self.allowed.is_empty() {
            (
                crate::errors::NOT_FOUND_HTTP_EXCEPTION,
                format!("The route {path} could not be found."),
                404,
            )
        } else {
            (
                crate::errors::METHOD_NOT_ALLOWED_HTTP_EXCEPTION,
                format!(
                    "The {method} method is not supported for route {path}. Supported methods: {}.",
                    self.allowed.join(", ")
                ),
                405,
            )
        };
        crate::errors::Exception {
            classes,
            message,
            status: Some(status),
            props: Vec::new(),
            errors: serde_json::Value::Null,
        }
    }
}

/// `NotFoundHttpException`: no route matches the request's path.
pub fn not_found() -> laravel::Error {
    miss(Vec::new(), None)
}

/// `MethodNotAllowedHttpException`: routes match the path but take other `methods` (in any
/// order). Its `Allow` header is them in [`VERBS`] order, joined by `, `
/// (`MethodNotAllowedHttpException::__construct`).
pub fn not_allowed(methods: &[&str]) -> laravel::Error {
    miss(php_order(methods), None)
}

/// The router's exception where routes matching the path take `allowed`; none
/// (`checkForAlternateVerbs` found none) is the path's `NotFoundHttpException`.
fn miss(allowed: Vec<&'static str>, facts: Option<RequestFacts>) -> laravel::Error {
    if allowed.is_empty() {
        return laravel::Error::new(404, RouterMiss { allowed, facts });
    }
    let allow = allowed.join(", ");
    laravel::Error::new(405, RouterMiss { allowed, facts }).with_header("allow", allow)
}

/// What PHP answers a request whose path routes match with other `methods`
/// (`getRouteForMethods`): an `OPTIONS` request a `200` with them in `Allow`, any other method the
/// `405`. The request's own method is left out (`checkForAlternateVerbs` asks every other verb).
pub fn methods_elsewhere(method: &str, methods: &[&str]) -> laravel::Result<Response> {
    methods_elsewhere_for(method, methods, None)
}

/// [`methods_elsewhere`], with the request's facts on the error.
fn methods_elsewhere_for(
    method: &str,
    methods: &[&str],
    facts: Option<&RequestFacts>,
) -> laravel::Result<Response> {
    let others: Vec<&str> = methods.iter().copied().filter(|m| *m != method).collect();
    if method == "OPTIONS" && !php_order(&others).is_empty() {
        return Ok(options_response(&others));
    }
    Err(miss(php_order(&others), facts.cloned()))
}

/// The error handler's response to a router miss, which has PHP's cache headers already
/// ([`miss_cache_headers`]): the route claim leaves them.
#[derive(Debug, Clone, Copy)]
pub struct CacheHeadersDone;

/// PHP's cache headers on the error handler's response to a router miss ([`RouterMiss`]), once.
/// PHP's router throws it before any route runs (`Router::dispatchToRoute` calls `findRoute`
/// before `runRoute`, whose `prepareResponse` prepares a route's response), so only the handler's
/// `prepareResponse` (an error page: `prepared`) prepares the response; the JSON
/// `prepareJsonResponse` sends and a render callback's response go out unprepared, without
/// HTTP/1.0's `Pragma` and `Expires`. The request's facts are the error's (an answer of the route
/// claim's, which the error handler renders after it) or else the request's (a dispatcher's).
/// The route claim leaves the response alone after this ([`CacheHeadersDone`]). Any other
/// error's response stays.
pub fn miss_cache_headers(
    error: &laravel::Error,
    request: &Request,
    prepared: bool,
    mut response: Response,
) -> Response {
    let Some(miss) = error.downcast_ref::<RouterMiss>() else {
        return response;
    };
    let http10 = miss
        .facts
        .as_ref()
        .or_else(|| request.extension::<RequestFacts>())
        .is_some_and(|facts| facts.http10);
    crate::php::php_cache_headers(
        response.headers_mut(),
        prepared && http10,
        request.is_secure(),
        request.header("user-agent").unwrap_or(""),
    );
    response.extensions_mut().insert(CacheHeadersDone);
    response
}

/// The methods in [`VERBS`] order, each once; one that isn't a verb PHP routes by is left out.
fn php_order(methods: &[&str]) -> Vec<&'static str> {
    VERBS
        .into_iter()
        .filter(|verb| methods.iter().any(|m| m.eq_ignore_ascii_case(verb)))
        .collect()
}

/// PHP's `200` to an `OPTIONS` request routes take with other methods only:
/// `new Response('', 200, ['Allow' => implode(',', $methods)])`, which Symfony sends as
/// `text/html; charset=utf-8`. Its cache headers are every response's ([`cache_headers`]).
fn options_response(methods: &[&str]) -> Response {
    let mut response = Response::new(String::new());
    let headers = response.headers_mut();
    if let Ok(allow) = HeaderValue::from_str(&php_order(methods).join(",")) {
        headers.insert(laravel::http::header::ALLOW, allow);
    }
    headers.insert(
        laravel::http::header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    response
}

/// `$request->path()`: the path as the request sent it (`getPathInfo()`, not decoded), without its
/// leading and trailing `/`; the root is `/`.
pub fn php_path(path: &str) -> String {
    let path = path.trim_matches('/');
    if path.is_empty() {
        "/".to_owned()
    } else {
        path.to_owned()
    }
}

/// A response no route check met: one of Laravel Rust's router's own answers gets PHP's router's
/// instead. A `404` is [`not_found`], unless the bridge forwards the path to PHP, which answers it
/// itself ([`forwarded`]); a `405` is [`not_allowed`] with the methods of Laravel Rust's `Allow`;
/// an `OPTIONS` request's `200` with an `Allow` is PHP's ([`methods_elsewhere`]). Anything else
/// (the health page, a file from `public/`, a forwarded answer) stays. An error carries the
/// request's `facts` for its cache headers ([`miss_cache_headers`]). PHP's `HandleCors` runs around
/// its router, so the answer in the place of Laravel Rust's keeps the CORS headers that one has.
fn router_answer(facts: &RequestFacts, path: &str, response: Response) -> laravel::Result<Response> {
    let method = facts.method.as_str();
    let status = response.status().as_u16();
    let allow: Vec<String> = response
        .headers()
        .get_all(laravel::http::header::ALLOW)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(|m| m.trim().to_ascii_uppercase())
        .filter(|m| !m.is_empty())
        .collect();
    let methods: Vec<&str> = allow.iter().map(String::as_str).collect();
    let answer = match status {
        404 if !forwarded(path, true) => Err(miss(Vec::new(), Some(facts.clone()))),
        405 if !forwarded(path, false) => methods_elsewhere_for(method, &methods, Some(facts)),
        200 if method == "OPTIONS" && !methods.is_empty() && !forwarded(path, false) => {
            methods_elsewhere_for(method, &methods, Some(facts))
        }
        _ => return Ok(response),
    };
    let cors = response.headers().iter().filter(|(name, _)| {
        name.as_str().starts_with("access-control-") || **name == laravel::http::header::VARY
    });
    match answer {
        Ok(mut answer) => {
            for (name, value) in cors {
                answer.headers_mut().append(name.clone(), value.clone());
            }
            Ok(answer)
        }
        Err(error) => Err(cors.fold(error, |error, (name, value)| {
            error.with_header(name.clone(), value.clone())
        })),
    }
}

/// The `X-Cognate-Route` value: one header, or none. Several can't name a route.
fn claim(request: &Request) -> Option<String> {
    let mut values = request.headers().get_all(HEADER_ROUTE).iter();
    let first = values.next()?;
    if values.next().is_some() {
        return Some("%00".to_owned());
    }
    Some(first.to_str().unwrap_or("%00").to_owned())
}

fn nonce(request: &Request) -> String {
    let value = request
        .headers()
        .get(HEADER_NONCE)
        .and_then(|v| v.to_str().ok());
    connector_nonce(value).to_owned()
}

/// The connector's nonce: 32 lowercase hex digits, or `""`.
fn connector_nonce(value: Option<&str>) -> &str {
    match value {
        Some(n) if n.len() == 32 && n.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) => n,
        _ => "",
    }
}

/// The PHP route this app answers the request with, or none.
fn own(request: &Request) -> Option<&'static str> {
    let route = request.current_route()?;
    let method = request.method().as_str();
    let (_, _, _, owner) = ROUTES.iter().find(|(methods, uri, domain, _)| {
        *uri == route.uri() && *domain == route.domain() && methods.contains(&method)
    })?;
    match owner {
        Owner::Route(id) => Some(*id),
        Owner::Dispatched(select) => {
            select(method, &|name| route.param(name).unwrap_or("").to_owned())
        }
    }
}

/// A route ID as the `X-Cognate-Route` value: each byte of its UTF-8 that is `%`, below 0x20 or
/// above 0x7e becomes `%XX` (upper-case hex), every other byte stays.
pub fn route_header(id: &str) -> String {
    let mut out = String::with_capacity(id.len());
    for b in id.bytes() {
        if b == b'%' || !(0x20..=0x7e).contains(&b) {
            out.push_str(&format!("%{b:02X}"));
        } else {
            out.push(char::from(b));
        }
    }
    out
}

/// The `409` with the signed `route_mismatch`.
fn answer(nonce: &str, expected: &str, matched: &str) -> laravel::Result<Response> {
    let app_key = laravel::config().app.key.clone().unwrap_or_default();
    let mut response = mismatch(&app_key, nonce, expected, matched)?;
    response.extensions_mut().insert(Checked);
    Ok(response)
}

fn mismatch(app_key: &str, nonce: &str, expected: &str, matched: &str) -> laravel::Result<Response> {
    let (directive, signature) =
        route_mismatch_directive(app_key, AUDIENCE, nonce, expected, matched).ok_or_else(|| {
            laravel::abort_with(500, "APP_KEY can't sign the route check's answer")
        })?;
    let mut response =
        Response::new(String::new()).with_status(laravel::http::StatusCode::CONFLICT);
    for (name, value) in [
        (HEADER_DIRECTIVE, directive),
        (HEADER_DIRECTIVE_SIGNATURE, signature),
    ] {
        let value = HeaderValue::from_str(&value)
            .map_err(|_| laravel::abort_with(500, "the route check's answer isn't a valid header"))?;
        response.headers_mut().insert(HeaderName::from_static(name), value);
    }
    Ok(response)
}

/// The `X-Cognate-Directive` value and its signature for a `route_mismatch`: both texts always
/// present (serde_json's map is sorted: the keys are in the connector's order), signed for a
/// `409` with the peer key of `audience` (HMAC-SHA256 of `cognate-bridge/v1/peer/<audience>` under
/// the `APP_KEY` bytes), bound to `nonce`. `None` when `APP_KEY` is empty or its `base64:` part
/// isn't base64. The same signing as the cognate crate's and the connector's, which a generated
/// app can't depend on; the shared vectors pin all three.
fn route_mismatch_directive(
    app_key: &str,
    audience: &str,
    nonce: &str,
    expected: &str,
    matched: &str,
) -> Option<(String, String)> {
    let raw = match app_key.strip_prefix("base64:") {
        Some(encoded) => base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .ok()?,
        None => app_key.as_bytes().to_vec(),
    };
    if raw.is_empty() {
        return None;
    }
    let key = hmac_sha256(&raw, format!("cognate-bridge/v1/peer/{audience}").as_bytes());
    let json = serde_json::json!({
        "code": "route_mismatch",
        "expected": expected,
        "kind": "error",
        "matched": matched,
        "v": 1,
    });
    let header = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(json.to_string());
    let payload = format!(
        "{DIRECTIVE_CONTEXT}\n{nonce}\n409\n{}",
        hex::encode(Sha256::digest(header.as_bytes()))
    );
    let signature = hex::encode(hmac_sha256(&key, payload.as_bytes()));
    Some((header, signature))
}

fn hmac_sha256(key: &[u8], message: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts keys of any length");
    mac.update(message);
    mac.finalize().into_bytes().to_vec()
}

#[cfg(test)]
mod cognate_tests {
    use super::*;

    #[test]
    fn the_route_check_refuses_by_mode() {
        let id = "GET|HEAD things/{thing}";
        // Outside the connector: no header, no check; a header is checked.
        assert!(!refuses(None, id, false));
        assert!(!refuses(Some(id), id, false));
        assert!(refuses(Some("GET|HEAD things/create"), id, false));
        // Behind it: a missing header is refused too, on every route, the health page included.
        assert!(refuses(None, id, true));
        assert!(refuses(None, "GET|HEAD up", true));
        assert!(!refuses(Some("GET|HEAD up"), "GET|HEAD up", true));
        assert!(!refuses(Some(id), id, true));
        assert!(refuses(Some(id), "", true));
        assert!(refuses(Some("%00"), id, true));
        // Before routing: behind the connector every request without the header (a matched
        // route, an unmatched path, the health page alike); outside it none.
        assert!(refused_before_routing(None, true));
        assert!(!refused_before_routing(None, false));
        assert!(!refused_before_routing(Some(id), true));
        assert!(!refused_before_routing(Some(""), true));
    }

    /// The `app_key`, `directive.route_mismatch` and `route_header` parts of Cognate's shared
    /// connector vectors (php/tests/fixtures/connector-vectors.json), which cognate-gen's tests
    /// keep equal to that file. The keys are public test values.
    const SHARED_VECTORS: &str = r#"{
"app_key": "base64:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=",
"route_mismatch": [
{"audience": "laravel-rust", "header": "eyJjb2RlIjoicm91dGVfbWlzbWF0Y2giLCJleHBlY3RlZCI6IkdFVHxIRUFEIHRoaW5ncy97dGhpbmd9Iiwia2luZCI6ImVycm9yIiwibWF0Y2hlZCI6IkdFVHxIRUFEIHRoaW5ncy9jcmVhdGUiLCJ2IjoxfQ", "json": "{\"code\":\"route_mismatch\",\"expected\":\"GET|HEAD things/{thing}\",\"kind\":\"error\",\"matched\":\"GET|HEAD things/create\",\"v\":1}", "key": "fee85dcceea155b986091a7e3fdd6147a58537143ed26e734cca1484ad62cea3", "nonce": "00112233445566778899aabbccddeeff", "signature": "f1b84b27345a6e217dc3ec56f7c1c99803763f971096a969a45868a94e5d5493", "status": 409},
{"audience": "laravel-go", "header": "eyJjb2RlIjoicm91dGVfbWlzbWF0Y2giLCJleHBlY3RlZCI6IkdFVHxIRUFEIHRoaW5ncy97dGhpbmd9Iiwia2luZCI6ImVycm9yIiwibWF0Y2hlZCI6IkdFVHxIRUFEIHRoaW5ncy9jcmVhdGUiLCJ2IjoxfQ", "json": "{\"code\":\"route_mismatch\",\"expected\":\"GET|HEAD things/{thing}\",\"kind\":\"error\",\"matched\":\"GET|HEAD things/create\",\"v\":1}", "key": "1b1ea17d1c31c3326e5fb2052ee4786ab4b884fd78bc4d5a9147825c13a6cf6f", "nonce": "00112233445566778899aabbccddeeff", "signature": "7ffd3e4f2ba1c9ee3a98eb7b7a6fd708494719b09b32a4c30135d06508f8aefb", "status": 409},
{"audience": "laravel-rust", "header": "eyJjb2RlIjoicm91dGVfbWlzbWF0Y2giLCJleHBlY3RlZCI6IiIsImtpbmQiOiJlcnJvciIsIm1hdGNoZWQiOiJHRVR8SEVBRCB0aGluZ3MvY3JlYXRlIiwidiI6MX0", "json": "{\"code\":\"route_mismatch\",\"expected\":\"\",\"kind\":\"error\",\"matched\":\"GET|HEAD things/create\",\"v\":1}", "key": "fee85dcceea155b986091a7e3fdd6147a58537143ed26e734cca1484ad62cea3", "nonce": "", "signature": "dfe508e4691aba40e1332f6e3ceec809d92138f8d190023eb7f3f3b6553dc8b9", "status": 409},
{"audience": "laravel-go", "header": "eyJjb2RlIjoicm91dGVfbWlzbWF0Y2giLCJleHBlY3RlZCI6IkdFVHxIRUFEIGNhZiVDMyVBOS97eH0iLCJraW5kIjoiZXJyb3IiLCJtYXRjaGVkIjoiIiwidiI6MX0", "json": "{\"code\":\"route_mismatch\",\"expected\":\"GET|HEAD caf%C3%A9/{x}\",\"kind\":\"error\",\"matched\":\"\",\"v\":1}", "key": "1b1ea17d1c31c3326e5fb2052ee4786ab4b884fd78bc4d5a9147825c13a6cf6f", "nonce": "00112233445566778899aabbccddeeff", "signature": "96c7ff543f01986149316d0ffc87f6ce9f4adfd0f52a83991bebb8f661644210", "status": 409},
{"audience": "laravel-go", "header": "eyJjb2RlIjoicm91dGVfbWlzbWF0Y2giLCJleHBlY3RlZCI6IiIsImtpbmQiOiJlcnJvciIsIm1hdGNoZWQiOiJHRVR8SEVBRCB0aGluZ3MvY3JlYXRlIiwidiI6MX0", "json": "{\"code\":\"route_mismatch\",\"expected\":\"\",\"kind\":\"error\",\"matched\":\"GET|HEAD things/create\",\"v\":1}", "key": "1b1ea17d1c31c3326e5fb2052ee4786ab4b884fd78bc4d5a9147825c13a6cf6f", "nonce": "", "signature": "08693a0682ca21f9cbc4df6e91a843489b0db2f7d7095469633ec2a6c5f1d15e", "status": 409}
],
"route_header": [
{"header": "GET|HEAD things/{thing}", "id": "GET|HEAD things/{thing}"},
{"header": "GET|HEAD //{account}.example.com/dashboard", "id": "GET|HEAD //{account}.example.com/dashboard"},
{"header": "GET|HEAD caf%C3%A9/{x}", "id": "GET|HEAD caf\u00e9/{x}"},
{"header": "GET|HEAD 100%25/{x}", "id": "GET|HEAD 100%/{x}"},
{"header": "GET|HEAD //b%C3%BCcher.example/{id}", "id": "GET|HEAD //b\u00fccher.example/{id}"},
{"header": "POST notes%E2%80%A8{note}", "id": "POST notes\u2028{note}"}
]
}"#;

    fn text(value: &serde_json::Value, key: &str) -> String {
        value[key].as_str().unwrap_or_default().to_owned()
    }

    #[test]
    fn the_answer_and_the_header_match_the_shared_vectors() {
        let vectors: serde_json::Value = serde_json::from_str(SHARED_VECTORS).unwrap();
        let app_key = text(&vectors, "app_key");
        let mut own = 0;
        for d in vectors["route_mismatch"].as_array().unwrap() {
            let json: serde_json::Value = serde_json::from_str(&text(d, "json")).unwrap();
            let (expected, matched) = (text(&json, "expected"), text(&json, "matched"));
            assert_eq!(d["status"], 409);
            assert_eq!(
                route_mismatch_directive(&app_key, &text(d, "audience"), &text(d, "nonce"), &expected, &matched),
                Some((text(d, "header"), text(d, "signature"))),
                "{d}"
            );
            if text(d, "audience") != AUDIENCE {
                continue;
            }
            own += 1;
            // This app's answer: an empty 409 carrying them.
            let response = mismatch(&app_key, &text(d, "nonce"), &expected, &matched).unwrap();
            assert_eq!(response.status(), laravel::http::StatusCode::CONFLICT);
            assert_eq!(response.headers()[HEADER_DIRECTIVE].to_str().unwrap(), text(d, "header"));
            assert_eq!(
                response.headers()[HEADER_DIRECTIVE_SIGNATURE].to_str().unwrap(),
                text(d, "signature")
            );
        }
        assert!(own >= 2, "{own} {AUDIENCE} vectors");
        for r in vectors["route_header"].as_array().unwrap() {
            assert_eq!(route_header(&text(r, "id")), text(r, "header"));
        }
        assert!(route_mismatch_directive("", AUDIENCE, "", "a", "b").is_none());
        assert!(route_mismatch_directive("base64:%%", AUDIENCE, "", "a", "b").is_none());
        let nonce = "00112233445566778899aabbccddeeff";
        assert_eq!(connector_nonce(Some(nonce)), nonce);
        assert_eq!(connector_nonce(Some("forged")), "");
        assert_eq!(connector_nonce(None), "");
    }

    #[test]
    fn every_route_names_a_php_route_or_a_dispatcher() {
        for (methods, uri, _, owner) in ROUTES {
            assert!(!methods.is_empty() && uri.starts_with('/'), "{uri}");
            if let Owner::Route(id) = owner {
                assert!(id.contains(' '), "{id}");
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod router_errors_tests {
    use super::*;

    /// php/tests/fixtures/router-errors.json, which PHP wrote (the example app's `RouterErrorsTest`):
    /// what Laravel answers, with `APP_DEBUG` off, a request no route takes, as (method, path,
    /// `Accept`, protocol, status, `Allow` (`""`: none), `Content-Type`, `Cache-Control`, `Pragma`,
    /// `Expires`, the JSON body (`""` for HTML), the HTML page's `<title>` (`""` for JSON)). The
    /// routes, in PHP's order: `GET`
    /// `router-errors/items/{item}`, `POST` `router-errors/items/new`, `PUT` and `DELETE`
    /// `router-errors/items/{item}`, `PATCH` and `POST` `router-errors/notes`, `GET`
    /// `router-errors/only-get`.
    #[allow(clippy::type_complexity)]
    pub(crate) const ROUTER_ERRORS_CASES: &[(&str, &str, &str, &str, u16, &str, &str, &str, &str, &str, &str, &str)] = &[
        ("GET", "/router-errors/missing", "json", "HTTP/1.1", 404, "", "application/json", "no-cache, private", "", "", "{\n    \"message\": \"The route router-errors/missing could not be found.\"\n}", ""),
        ("GET", "/router-errors/missing", "html", "HTTP/1.1", 404, "", "text/html; charset=utf-8", "no-cache, private", "", "", "", "Not Found"),
        ("POST", "/router-errors/missing", "json", "HTTP/1.1", 404, "", "application/json", "no-cache, private", "", "", "{\n    \"message\": \"The route router-errors/missing could not be found.\"\n}", ""),
        ("GET", "/router-errors/missing/", "json", "HTTP/1.1", 404, "", "application/json", "no-cache, private", "", "", "{\n    \"message\": \"The route router-errors/missing could not be found.\"\n}", ""),
        ("GET", "/router-errors/items", "json", "HTTP/1.1", 404, "", "application/json", "no-cache, private", "", "", "{\n    \"message\": \"The route router-errors/items could not be found.\"\n}", ""),
        ("GET", "/router-errors/a%20b", "json", "HTTP/1.1", 404, "", "application/json", "no-cache, private", "", "", "{\n    \"message\": \"The route router-errors/a%20b could not be found.\"\n}", ""),
        ("GET", "/router-errors/caf%C3%A9", "json", "HTTP/1.1", 404, "", "application/json", "no-cache, private", "", "", "{\n    \"message\": \"The route router-errors/caf%C3%A9 could not be found.\"\n}", ""),
        ("POST", "/router-errors/items/5", "json", "HTTP/1.1", 405, "GET, HEAD, PUT, DELETE", "application/json", "no-cache, private", "", "", "{\n    \"message\": \"The POST method is not supported for route router-errors/items/5. Supported methods: GET, HEAD, PUT, DELETE.\"\n}", ""),
        ("POST", "/router-errors/items/5", "html", "HTTP/1.1", 405, "GET, HEAD, PUT, DELETE", "text/html; charset=utf-8", "no-cache, private", "", "", "", "An Error Occurred: Method Not Allowed"),
        ("PATCH", "/router-errors/items/new", "json", "HTTP/1.1", 405, "GET, HEAD, POST, PUT, DELETE", "application/json", "no-cache, private", "", "", "{\n    \"message\": \"The PATCH method is not supported for route router-errors/items/new. Supported methods: GET, HEAD, POST, PUT, DELETE.\"\n}", ""),
        ("GET", "/router-errors/notes", "json", "HTTP/1.1", 405, "POST, PATCH", "application/json", "no-cache, private", "", "", "{\n    \"message\": \"The GET method is not supported for route router-errors/notes. Supported methods: POST, PATCH.\"\n}", ""),
        ("GET", "/router-errors/notes", "html", "HTTP/1.1", 405, "POST, PATCH", "text/html; charset=utf-8", "no-cache, private", "", "", "", "An Error Occurred: Method Not Allowed"),
        ("DELETE", "/router-errors/notes", "json", "HTTP/1.1", 405, "POST, PATCH", "application/json", "no-cache, private", "", "", "{\n    \"message\": \"The DELETE method is not supported for route router-errors/notes. Supported methods: POST, PATCH.\"\n}", ""),
        ("HEAD", "/router-errors/notes", "json", "HTTP/1.1", 405, "POST, PATCH", "application/json", "no-cache, private", "", "", "{\n    \"message\": \"The HEAD method is not supported for route router-errors/notes. Supported methods: POST, PATCH.\"\n}", ""),
        ("PUT", "/router-errors/only-get", "json", "HTTP/1.1", 405, "GET, HEAD", "application/json", "no-cache, private", "", "", "{\n    \"message\": \"The PUT method is not supported for route router-errors/only-get. Supported methods: GET, HEAD.\"\n}", ""),
        ("PUT", "/router-errors/only-get", "html", "HTTP/1.1", 405, "GET, HEAD", "text/html; charset=utf-8", "no-cache, private", "", "", "", "An Error Occurred: Method Not Allowed"),
        ("OPTIONS", "/router-errors/notes", "json", "HTTP/1.1", 200, "POST,PATCH", "text/html; charset=utf-8", "no-cache, private", "", "", "", ""),
        ("OPTIONS", "/router-errors/items/5", "html", "HTTP/1.1", 200, "GET,HEAD,PUT,DELETE", "text/html; charset=utf-8", "no-cache, private", "", "", "", ""),
        ("GET", "/router-errors/missing", "json", "HTTP/1.0", 404, "", "application/json", "no-cache, private", "", "", "{\n    \"message\": \"The route router-errors/missing could not be found.\"\n}", ""),
        ("GET", "/router-errors/missing", "html", "HTTP/1.0", 404, "", "text/html; charset=utf-8", "no-cache, private", "no-cache", "-1", "", "Not Found"),
        ("GET", "/router-errors/notes", "json", "HTTP/1.0", 405, "POST, PATCH", "application/json", "no-cache, private", "", "", "{\n    \"message\": \"The GET method is not supported for route router-errors/notes. Supported methods: POST, PATCH.\"\n}", ""),
        ("GET", "/router-errors/notes", "html", "HTTP/1.0", 405, "POST, PATCH", "text/html; charset=utf-8", "no-cache, private", "no-cache", "-1", "", "An Error Occurred: Method Not Allowed"),
        ("OPTIONS", "/router-errors/notes", "json", "HTTP/1.0", 200, "POST,PATCH", "text/html; charset=utf-8", "private, must-revalidate", "no-cache", "-1", "", ""),
    ];

    /// Each answer from the methods Laravel Rust's router lists (sorted, as it sorts them): the
    /// status, `Allow` in `Router::$verbs` order and PHP's JSON body; an `OPTIONS` request's `200`
    /// with `Allow` joined by `,`, PHP's `Content-Type` and no body.
    #[test]
    fn the_routers_answers_are_phps() {
        for &(method, path, accept, _, status, allow, content_type, _, _, _, body, _) in
            ROUTER_ERRORS_CASES
        {
            let case = format!("{method} {path} {accept}");
            let mut methods: Vec<&str> = allow
                .split(',')
                .map(str::trim)
                .filter(|m| !m.is_empty())
                .collect();
            methods.sort_unstable();
            let answer = if status == 404 {
                Err(not_found())
            } else {
                methods_elsewhere(method, &methods)
            };
            match answer {
                Ok(response) => {
                    let header = |name| {
                        response
                            .headers()
                            .get(name)
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("")
                            .to_owned()
                    };
                    assert_eq!(response.status().as_u16(), status, "{case}");
                    assert_eq!(header(laravel::http::header::ALLOW), allow, "{case}");
                    assert_eq!(header(laravel::http::header::CONTENT_TYPE), content_type, "{case}");
                    assert!(body.is_empty(), "{case}");
                }
                Err(error) => {
                    assert_eq!(error.status().as_u16(), status, "{case}");
                    let miss = error.downcast_ref::<RouterMiss>().expect("the router's answer");
                    assert_eq!(miss.allowed.join(", "), allow, "{case}");
                    if accept == "json" {
                        let e = miss.exception(method, path);
                        assert_eq!(
                            crate::errors::error_json_body(&e),
                            (status, body.to_owned()),
                            "{case}"
                        );
                    }
                }
            }
        }
    }

    /// A `405` with no other method left is the path's `404` (`checkForAlternateVerbs` found
    /// none), and so is an `OPTIONS` request's.
    #[test]
    fn no_other_method_is_the_404() {
        for method in ["GET", "OPTIONS"] {
            let error = methods_elsewhere(method, &[method]).unwrap_err();
            assert_eq!(error.status().as_u16(), 404, "{method}");
        }
        assert_eq!(php_path("/"), "/");
        assert_eq!(php_path("//a/b/"), "a/b");
    }

    /// Each answer's cache headers, on both protocols, for an answer of the route claim's (the
    /// request's facts on the error, [`router_answer`]) and of a dispatcher's (the facts on the
    /// request): a miss the error handler answers with JSON goes out unprepared, an error page
    /// takes its computed `Cache-Control` as its own (`crate::php::page_cache_control`) and is
    /// prepared ([`miss_cache_headers`], as `respond` in `src/errors.rs` calls it); an `OPTIONS`
    /// answer gets every response's ([`cache_headers`]).
    #[test]
    fn the_routers_answers_have_phps_cache_headers() {
        for &(method, path, accept, protocol, status, allow, _, cache_control, pragma, expires, _, _) in
            ROUTER_ERRORS_CASES
        {
            if forwarded(path, status == 404) {
                continue;
            }
            let facts = RequestFacts {
                method: method.to_owned(),
                http10: protocol == "HTTP/1.0",
                secure: false,
                user_agent: String::new(),
            };
            let mut methods: Vec<&str> = allow
                .split(',')
                .map(str::trim)
                .filter(|m| !m.is_empty())
                .collect();
            methods.sort_unstable();
            for dispatcher in [false, true] {
                let case = format!("{method} {path} {accept} {protocol} dispatcher={dispatcher}");
                let mut http = laravel::axum::http::Request::builder()
                    .method(method)
                    .uri(path)
                    .body(laravel::axum::body::Body::empty())
                    .unwrap();
                let answer = if dispatcher {
                    http.extensions_mut().insert(facts.clone());
                    if status == 404 {
                        Err(not_found())
                    } else {
                        methods_elsewhere(method, &methods)
                    }
                } else {
                    // Laravel Rust's router's own answer, `Allow` sorted.
                    let own = if method == "OPTIONS" { 200 } else { status };
                    let mut response = Response::new(String::new())
                        .with_status(laravel::http::StatusCode::from_u16(own).unwrap());
                    if !methods.is_empty() {
                        response.headers_mut().insert(
                            laravel::http::header::ALLOW,
                            HeaderValue::from_str(&methods.join(", ")).unwrap(),
                        );
                    }
                    router_answer(&facts, path, response)
                };
                let request = Request::from_http(http);
                let mut response = match answer {
                    Ok(response) => response,
                    Err(error) if accept == "json" => {
                        miss_cache_headers(&error, &request, false, Response::new(String::new()))
                    }
                    Err(error) => {
                        let mut page = Response::new(String::new());
                        crate::php::page_cache_control(page.headers_mut());
                        miss_cache_headers(&error, &request, true, page)
                    }
                };
                cache_headers(&facts, dispatcher, &mut response);
                let header = |name| {
                    response
                        .headers()
                        .get(name)
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("")
                        .to_owned()
                };
                assert_eq!(header(laravel::http::header::CACHE_CONTROL), cache_control, "{case}");
                assert_eq!(header(laravel::http::header::PRAGMA), pragma, "{case}");
                assert_eq!(header(laravel::http::header::EXPIRES), expires, "{case}");
            }
        }
    }
}
