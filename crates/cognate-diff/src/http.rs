//! Sending a recorded request to a target.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use ureq::config::AutoHeaderValue;

use crate::Result;
use crate::recording::{RecordedRequest, Recording};

/// The replay contract headers (see `docs/diff.md`).
pub const TOKEN_HEADER: &str = "x-cognate-replay-token";
pub const ACT_AS_HEADER: &str = "x-cognate-replay-act-as";
pub const NOW_HEADER: &str = "x-cognate-replay-now";
/// The config keys the recorded test changed before the request, as a JSON object (the targets'
/// replay shims apply them for that request only).
pub const CONFIG_HEADER: &str = "x-cognate-replay-config";
/// The answers the recording faked for the request's HTTP client calls (base64 of a JSON list):
/// both sides answer the same calls with them, and refuse any other (docs/diff.md).
pub const HTTP_FAKES_HEADER: &str = "x-cognate-replay-http-fakes";
/// Sent with the first request after the harness rebuilt the target's database: a target that
/// keeps database connections open between requests (a pooled Laravel Rust app) closes them, so
/// none of them points at the database the reset dropped.
pub const RECONNECT_HEADER: &str = "x-cognate-replay-reconnect";

/// Recorded headers the harness never forwards: it sets them itself, or they describe the
/// test client's connection rather than the request.
const NOT_FORWARDED: &[&str] = &[
    "host",
    "content-length",
    "cookie",
    "transfer-encoding",
    "connection",
    "accept-encoding",
    "expect",
];

/// A request ready to send to any target.
#[derive(Debug, Clone)]
pub struct Prepared {
    pub method: String,
    pub uri: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Percent-encodes a cookie value: PHP url-decodes cookie values (`+` becomes a space).
fn cookie_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn prepare(
    recording: &Recording,
    request: &RecordedRequest,
    act_as: bool,
    recorded_clock: bool,
) -> Result<Prepared> {
    let mut headers: Vec<(String, String)> = Vec::new();
    let body = match &request.body {
        Some(b) => recording.body_bytes(b)?,
        None => Vec::new(),
    };
    let body_type = request.body.as_ref().and_then(|b| b.content_type.clone());
    for (name, values) in &request.headers {
        let lower = name.to_ascii_lowercase();
        if NOT_FORWARDED.contains(&lower.as_str()) || lower.starts_with("x-cognate-") {
            continue;
        }
        if lower == "content-type" && body_type.is_some() {
            continue;
        }
        for v in values {
            headers.push((lower.clone(), v.clone()));
        }
    }
    if let Some(ct) = body_type {
        headers.push(("content-type".to_owned(), ct));
    }
    if let Some(host) = request.host.as_deref().filter(|h| !h.is_empty()) {
        headers.push(("host".to_owned(), host.to_owned()));
    }
    let cookies: Vec<String> = request
        .cookies
        .iter()
        .filter_map(|(k, v)| v.as_str().map(|v| format!("{k}={}", cookie_value(v))))
        .collect();
    if !cookies.is_empty() {
        headers.push(("cookie".to_owned(), cookies.join("; ")));
    }
    if act_as && let Some(auth) = &request.auth {
        headers.push((ACT_AS_HEADER.to_owned(), auth.header()));
    }
    if recorded_clock && let Some(now) = &request.now {
        headers.push((NOW_HEADER.to_owned(), now.clone()));
    }
    if act_as && let Some(set) = request.config_overrides() {
        // A JSON object in the recorded order.
        let entries: Vec<String> = set
            .iter()
            .map(|(key, value)| {
                format!(
                    "{}:{}",
                    serde_json::Value::from(key.as_str()),
                    serde_json::to_string(value).unwrap_or_else(|_| "null".to_owned())
                )
            })
            .collect();
        headers.push((
            CONFIG_HEADER.to_owned(),
            ascii_json(&format!("{{{}}}", entries.join(","))),
        ));
    }
    if act_as && let Some(fakes) = request.http_fakes_header() {
        headers.push((HTTP_FAKES_HEADER.to_owned(), fakes));
    }
    Ok(Prepared {
        method: request.method.clone(),
        uri: request.uri.clone(),
        headers,
        body,
    })
}

/// JSON with every character outside printable ASCII written as `\uXXXX`, so it fits in a
/// header value; JSON readers decode it back.
fn ascii_json(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if (' '..='~').contains(&c) {
            out.push(c);
        } else {
            let mut units = [0u16; 2];
            for unit in c.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

/// What a target answered.
#[derive(Debug, Clone, Default)]
pub struct Answer {
    pub status: u16,
    pub headers: BTreeMap<String, Vec<String>>,
    pub body: Vec<u8>,
    pub ms: u64,
}

pub struct Client {
    agent: ureq::Agent,
}

impl Client {
    pub fn new(timeout: Duration) -> Self {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_global(Some(timeout))
            .user_agent(AutoHeaderValue::None)
            .accept_encoding(AutoHeaderValue::None)
            .allow_non_standard_methods(true)
            .build();
        Client {
            agent: config.into(),
        }
    }

    /// Sends `request` to `base` (`http://127.0.0.1:8001`), with the replay token if given, and
    /// with `X-Cognate-Replay-Reconnect` (which needs the token) when `reconnect` is set.
    pub fn send(
        &self,
        base: &str,
        request: &Prepared,
        token: Option<&str>,
        reconnect: bool,
    ) -> std::result::Result<Answer, String> {
        let url = format!("{}{}", base.trim_end_matches('/'), request.uri);
        let mut builder = ureq::http::Request::builder()
            .method(request.method.as_str())
            .uri(&url);
        for (k, v) in &request.headers {
            builder = builder.header(k.as_str(), v.as_str());
        }
        if let Some(t) = token {
            builder = builder.header(TOKEN_HEADER, t);
            if reconnect {
                builder = builder.header(RECONNECT_HEADER, "1");
            }
        }
        let started = Instant::now();
        let result = if request.body.is_empty() {
            builder
                .body(())
                .map_err(|e| e.to_string())
                .and_then(|r| self.agent.run(r).map_err(|e| e.to_string()))
        } else {
            builder
                .body(request.body.clone())
                .map_err(|e| e.to_string())
                .and_then(|r| self.agent.run(r).map_err(|e| e.to_string()))
        };
        let mut response = result?;
        let mut headers: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (name, value) in response.headers() {
            headers
                .entry(name.as_str().to_ascii_lowercase())
                .or_default()
                .push(String::from_utf8_lossy(value.as_bytes()).into_owned());
        }
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .with_config()
            .limit(256 * 1024 * 1024)
            .read_to_vec()
            .map_err(|e| format!("reading the response body: {e}"))?;
        Ok(Answer {
            status,
            headers,
            body,
            ms: started.elapsed().as_millis() as u64,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_overrides_travel_as_ascii_json() {
        assert_eq!(
            ascii_json(r#"{"a":"çay ☕ 𝄞"}"#),
            r#"{"a":"\u00e7ay \u2615 \ud834\udd1e"}"#
        );
        let back: serde_json::Value =
            serde_json::from_str(&ascii_json(r#"{"a":"çay ☕ 𝄞"}"#)).unwrap();
        assert_eq!(back["a"], "çay ☕ 𝄞");
    }

    #[test]
    fn a_request_that_made_http_client_calls_carries_their_answers() {
        use base64::Engine as _;
        let r: RecordedRequest = serde_json::from_value(serde_json::json!({
            "method": "POST",
            "uri": "/orders",
            "http_client": [
                {
                    "method": "POST",
                    "url": "https://hooks.test/in",
                    "request_headers": { "x-event": ["order.paid"] },
                    "request_body": { "text": "{}" },
                    "status": 202,
                    "headers": { "content-type": ["text/plain"] },
                    "body": { "text": "queued" }
                },
                { "method": "GET", "url": "https://down.test/", "connection_failed": "cURL error 6" }
            ]
        }))
        .unwrap();
        let header = r.http_fakes_header().expect("a header");
        let json = base64::engine::general_purpose::STANDARD
            .decode(header)
            .unwrap();
        let answers: serde_json::Value = serde_json::from_slice(&json).unwrap();
        // What answered the calls, not what was sent.
        assert_eq!(
            answers,
            serde_json::json!([
                {
                    "method": "POST",
                    "url": "https://hooks.test/in",
                    "status": 202,
                    "headers": { "content-type": ["text/plain"] },
                    "body": { "text": "queued" }
                },
                { "method": "GET", "url": "https://down.test/", "connection_failed": "cURL error 6" }
            ])
        );
        let none: RecordedRequest =
            serde_json::from_value(serde_json::json!({ "method": "GET", "uri": "/" })).unwrap();
        assert_eq!(none.http_fakes_header(), None);
    }

    #[test]
    fn encodes_cookie_values() {
        assert_eq!(cookie_value("eyJ+a/b=="), "eyJ%2Ba%2Fb%3D%3D");
        assert_eq!(cookie_value("plain-1.2_~"), "plain-1.2_~");
    }
}
