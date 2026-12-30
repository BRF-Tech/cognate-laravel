//! Laravel's `HandleCors` with the app's `config/cors.php` ([`SETTINGS`]), in the place of Laravel
//! Rust's own, which answers a preflight request `200` instead of `204` and names the credentials
//! and the exposed headers to an origin it doesn't allow. The rules are those of
//! `Illuminate/Http/Middleware/HandleCors.php` and `Fruitcake\Cors\CorsService`.

#![allow(dead_code)]

use laravel::http::header::HeaderMap;
use laravel::http::{HeaderValue, Next, Request, Response, middleware};

const ORIGIN: &str = "origin";
const REQUEST_METHOD: &str = "access-control-request-method";
const REQUEST_HEADERS: &str = "access-control-request-headers";
const ALLOW_ORIGIN: &str = "access-control-allow-origin";

/// `config/cors.php`. A list that is `None` allows everything (`['*']`).
struct Settings {
    paths: &'static [&'static str],
    /// One `*` in an entry stands for any characters.
    origins: Option<&'static [&'static str]>,
    methods: Option<&'static [&'static str]>,
    headers: Option<&'static [&'static str]>,
    exposed: &'static [&'static str],
    max_age: Option<u32>,
    credentials: bool,
    /// Why the settings aren't known: `paths` are then those they may reach, whose routes answer
    /// `501`, and so does what the router would answer there itself.
    unknown: Option<&'static str>,
}

/// The CORS headers of a request.
struct Asked {
    options: bool,
    origin: Option<HeaderValue>,
    method: Option<HeaderValue>,
    headers: Option<HeaderValue>,
}

impl Asked {
    fn of(request: &Request) -> Self {
        let header = |name| request.headers().get(name).cloned();
        Self {
            options: request.method().as_str() == "OPTIONS",
            origin: header(ORIGIN),
            method: header(REQUEST_METHOD),
            headers: header(REQUEST_HEADERS),
        }
    }

    /// `CorsService::isPreflightRequest`.
    fn preflight(&self) -> bool {
        self.options && self.method.is_some()
    }
}

/// `HandleCors::handle`.
#[middleware]
pub async fn handle_cors(request: Request, next: Next) -> laravel::Result<Response> {
    if !SETTINGS.paths.iter().any(|path| request.resembles(path)) {
        return Ok(next.run(request).await);
    }
    if let Some(why) = SETTINGS.unknown {
        let response = next.run(request).await;
        return if of_the_router(&response) {
            Err(crate::php::not_translated(why))
        } else {
            Ok(response)
        };
    }
    let asked = Asked::of(&request);
    if asked.preflight() {
        let mut response =
            Response::new(String::new()).with_status(laravel::http::StatusCode::NO_CONTENT);
        let headers = response.headers_mut();
        headers.remove(laravel::http::header::CONTENT_TYPE);
        headers.insert(
            laravel::http::header::CACHE_CONTROL,
            HeaderValue::from_static("no-cache, private"),
        );
        SETTINGS.preflight(&asked, headers);
        return Ok(crate::route_check::answered(response));
    }
    let mut response = next.run(request).await;
    SETTINGS.actual(&asked, response.headers_mut());
    Ok(response)
}

/// Whether Laravel Rust's router answered itself: no route takes the request.
fn of_the_router(response: &Response) -> bool {
    match response.status().as_u16() {
        404 | 405 => true,
        200 => response.headers().contains_key(laravel::http::header::ALLOW),
        _ => false,
    }
}

impl Settings {
    /// `CorsService::handlePreflightRequest`, and the `Vary` of `HandleCors`.
    fn preflight(&self, asked: &Asked, headers: &mut HeaderMap) {
        self.allow_origin(asked, headers);
        if headers.contains_key(ALLOW_ORIGIN) {
            self.allow_credentials(headers);
            let method = asked.method.as_ref().and_then(|m| m.to_str().ok());
            let methods = match self.methods {
                Some(list) => list.join(", "),
                None => {
                    vary(headers, "Access-Control-Request-Method");
                    method.unwrap_or("").to_ascii_uppercase()
                }
            };
            set(headers, "access-control-allow-methods", &methods);
            match self.headers {
                Some(list) => {
                    let list = list.join(", ").to_ascii_lowercase();
                    set(headers, "access-control-allow-headers", &list);
                }
                None => {
                    vary(headers, "Access-Control-Request-Headers");
                    let asked = asked.headers.clone();
                    headers.insert(
                        "access-control-allow-headers",
                        asked.unwrap_or(HeaderValue::from_static("")),
                    );
                }
            }
            if let Some(seconds) = self.max_age {
                headers.insert("access-control-max-age", HeaderValue::from(seconds));
            }
        }
        vary(headers, "Access-Control-Request-Method");
    }

    /// `CorsService::addActualRequestHeaders`, and the `Vary` of `HandleCors`.
    fn actual(&self, asked: &Asked, headers: &mut HeaderMap) {
        if asked.options {
            vary(headers, "Access-Control-Request-Method");
        }
        self.allow_origin(asked, headers);
        if headers.contains_key(ALLOW_ORIGIN) {
            self.allow_credentials(headers);
            if !self.exposed.is_empty() {
                set(headers, "access-control-expose-headers", &self.exposed.join(", "));
            }
        }
    }

    /// `CorsService::configureAllowedOrigin`: one origin without a `*` is named to every request.
    fn allow_origin(&self, asked: &Asked, headers: &mut HeaderMap) {
        match self.origins {
            None if !self.credentials => {
                headers.insert(ALLOW_ORIGIN, HeaderValue::from_static("*"));
            }
            Some([one]) if !one.contains('*') => set(headers, ALLOW_ORIGIN, one),
            _ => {
                if let Some(origin) = &asked.origin
                    && self.allows(origin)
                {
                    headers.insert(ALLOW_ORIGIN, origin.clone());
                }
                vary(headers, "Origin");
            }
        }
    }

    /// `CorsService::isOriginAllowed`.
    fn allows(&self, origin: &HeaderValue) -> bool {
        let Some(list) = self.origins else {
            return true;
        };
        let Ok(origin) = origin.to_str() else {
            return false;
        };
        list.iter().any(|allowed| {
            *allowed == origin
                || allowed.split_once('*').is_some_and(|(before, after)| {
                    origin.len() >= before.len() + after.len()
                        && origin.starts_with(before)
                        && origin.ends_with(after)
                })
        })
    }

    fn allow_credentials(&self, headers: &mut HeaderMap) {
        if self.credentials {
            set(headers, "access-control-allow-credentials", "true");
        }
    }
}

fn set(headers: &mut HeaderMap, name: &'static str, value: &str) {
    if let Ok(value) = HeaderValue::from_str(value) {
        headers.insert(name, value);
    }
}

/// `CorsService::varyHeader`: the name, once, behind the ones the response has.
fn vary(headers: &mut HeaderMap, name: &'static str) {
    let vary = laravel::http::header::VARY;
    let has: Vec<String> = headers
        .get_all(&vary)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .map(str::to_owned)
        .collect();
    let named = has
        .iter()
        .flat_map(|v| v.split([',', ' ']))
        .any(|v| v == name);
    match has.as_slice() {
        _ if named => {}
        [one] => set(headers, "vary", &format!("{one}, {name}")),
        _ => {
            headers.append(vary, HeaderValue::from_static(name));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPEN: Settings = Settings {
        paths: &["api/*"],
        origins: None,
        methods: None,
        headers: None,
        exposed: &[],
        max_age: Some(0),
        credentials: false,
        unknown: None,
    };
    const NAMED: Settings = Settings {
        origins: Some(&["https://quay.example", "https://*.pier.example"]),
        methods: Some(&["GET", "POST"]),
        headers: Some(&["X-Tide", "Accept"]),
        exposed: &["X-Tide", "X-Moon"],
        max_age: Some(600),
        credentials: true,
        ..OPEN
    };
    const ONE: Settings = Settings {
        origins: Some(&["https://quay.example"]),
        ..OPEN
    };
    const MIRROR: Settings = Settings {
        credentials: true,
        max_age: None,
        ..OPEN
    };

    /// The headers `HandleCors` gives a request with this `Origin`, as sorted `name: value` lines.
    fn answer(settings: &Settings, preflight: bool, origin: Option<&'static str>) -> Vec<String> {
        let asked = Asked {
            options: preflight,
            origin: origin.map(HeaderValue::from_static),
            method: preflight.then_some(HeaderValue::from_static("post")),
            headers: preflight.then_some(HeaderValue::from_static("x-Tide")),
        };
        let mut headers = HeaderMap::new();
        if preflight {
            settings.preflight(&asked, &mut headers);
        } else {
            settings.actual(&asked, &mut headers);
        }
        let mut lines: Vec<String> = headers
            .iter()
            .map(|(name, value)| {
                let name = name.as_str().trim_start_matches("access-control-");
                format!("{name}: {}", value.to_str().unwrap())
            })
            .collect();
        lines.sort();
        lines
    }

    #[test]
    fn a_request_gets_phps_cors_headers() {
        let quay = Some("https://quay.example");
        let any = ["allow-origin: *"];
        assert_eq!(answer(&OPEN, false, None), any);
        assert_eq!(answer(&OPEN, false, quay), any);
        // The only origin is named to every request.
        for origin in [None, quay, Some("https://other.example")] {
            assert_eq!(answer(&ONE, false, origin), ["allow-origin: https://quay.example"]);
        }
        let named = |origin: &str| {
            vec![
                "allow-credentials: true".to_owned(),
                format!("allow-origin: {origin}"),
                "expose-headers: X-Tide, X-Moon".to_owned(),
                "vary: Origin".to_owned(),
            ]
        };
        for origin in ["https://quay.example", "https://north.pier.example"] {
            assert_eq!(answer(&NAMED, false, Some(origin)), named(origin));
        }
        for origin in [None, Some("https://other.example"), Some("https://pier.example")] {
            assert_eq!(answer(&NAMED, false, origin), ["vary: Origin"]);
        }
        assert_eq!(
            answer(&MIRROR, false, quay),
            ["allow-credentials: true", "allow-origin: https://quay.example", "vary: Origin"]
        );
        assert_eq!(answer(&MIRROR, false, None), ["vary: Origin"]);
    }

    #[test]
    fn a_preflight_request_gets_phps_cors_headers() {
        let quay = Some("https://quay.example");
        assert_eq!(
            answer(&OPEN, true, quay),
            [
                "allow-headers: x-Tide",
                "allow-methods: POST",
                "allow-origin: *",
                "max-age: 0",
                "vary: Access-Control-Request-Method, Access-Control-Request-Headers",
            ]
        );
        assert_eq!(
            answer(&NAMED, true, quay),
            [
                "allow-credentials: true",
                "allow-headers: x-tide, accept",
                "allow-methods: GET, POST",
                "allow-origin: https://quay.example",
                "max-age: 600",
                "vary: Origin, Access-Control-Request-Method",
            ]
        );
        assert_eq!(
            answer(&NAMED, true, Some("https://other.example")),
            ["vary: Origin, Access-Control-Request-Method"]
        );
    }

    #[test]
    fn vary_keeps_what_the_response_has() {
        let mut headers = HeaderMap::new();
        headers.insert("vary", HeaderValue::from_static("X-Inertia"));
        vary(&mut headers, "Origin");
        vary(&mut headers, "Origin");
        assert_eq!(headers["vary"], "X-Inertia, Origin");
    }
}
