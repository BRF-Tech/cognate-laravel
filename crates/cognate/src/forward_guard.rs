//! Checks applied only on the PHP hop, after selecting the owner.

use std::collections::HashSet;
use std::io;
use std::pin::Pin;
use std::sync::{Mutex, OnceLock};
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use http::HeaderMap;
use http::HeaderValue;
use http::request::Parts;
use http_body::{Body, Frame};
use http_body_util::BodyExt;
use percent_encoding::percent_decode_str;
use tokio::fs::File;
use tokio::io::{AsyncRead, AsyncSeekExt, AsyncWriteExt, ReadBuf};
use tokio::sync::OwnedSemaphorePermit;
use tokio::time::Instant;

use crate::BridgeError;
use crate::transport::BridgeBody;

/// Configuration for requests sent to PHP.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForwardGuard {
    /// Disable extra checks, retaining the original transport and size restrictions.
    pub disabled: bool,
    /// The path of a permission list to use in the place of `embedded`.
    pub policy: Option<String>,
    /// The permission list a generated app was built with (`cognate/forward-guard.json`).
    pub embedded: Option<String>,
    /// Maximum bytes in JSON, forms and field-only multipart.
    pub form_max_body: usize,
    /// Maximum nested JSON containers.
    pub json_depth: usize,
    /// Additional literal field names.
    pub headers: Vec<String>,
    /// Methods and paths allowed to accept opaque bodies.
    pub raw: Vec<String>,
    /// Methods and paths allowed to accept files.
    pub uploads: Vec<String>,
    /// An explicit list, even if empty, restricts opaque and file bodies.
    pub restrict_unlisted: bool,
    /// Generated permissions keyed by the connector's route IDs.
    pub generated: RoutePolicy,
}

#[derive(Clone, Debug)]
struct Pattern(regex::Regex);

impl PartialEq for Pattern {
    fn eq(&self, other: &Self) -> bool {
        self.0.as_str() == other.0.as_str()
    }
}

impl Eq for Pattern {}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Route {
    id: String,
    methods: Vec<String>,
    scheme: Option<String>,
    path: Pattern,
    host: Option<Pattern>,
    approx: bool,
}

/// The connector compiler's route patterns, in PHP order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoutePolicy {
    raw: Vec<String>,
    uploads: Vec<String>,
    routes: Vec<Route>,
}

impl RoutePolicy {
    /// Whether the route PHP's router takes for the request is one of `ids`. A route whose pattern
    /// is only an approximation doesn't settle it: the ones after it count as well.
    fn takes(&self, ids: &[String], method: &str, host: &str, path: &str, secure: bool) -> bool {
        let host = host.trim().to_ascii_lowercase();
        let host = host
            .rsplit_once(':')
            .filter(|(_, port)| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()))
            .map_or(host.as_str(), |(name, _)| name);
        let scheme = if secure { "https" } else { "http" };
        let path = path.trim_end_matches('/');
        let path = if path.is_empty() { "/" } else { path };
        let Ok(path) = percent_decode_str(path).decode_utf8() else {
            return false;
        };
        for route in &self.routes {
            if route.methods.iter().any(|m| m == method)
                && route.scheme.as_deref().is_none_or(|s| s == scheme)
                && route.path.0.is_match(&path)
                && route.host.as_ref().is_none_or(|p| p.0.is_match(host))
            {
                if ids.contains(&route.id) {
                    return true;
                }
                if !route.approx {
                    return false;
                }
            }
        }
        false
    }
}

impl Default for ForwardGuard {
    fn default() -> Self {
        Self {
            disabled: false,
            policy: None,
            embedded: None,
            form_max_body: 2 << 20,
            json_depth: 64,
            headers: Vec::new(),
            raw: Vec::new(),
            uploads: Vec::new(),
            restrict_unlisted: false,
            generated: RoutePolicy::default(),
        }
    }
}

const FIELDS: &[&str] = &[
    "accept",
    "accept-encoding",
    "accept-language",
    "authorization",
    "cache-control",
    "content-type",
    "cookie",
    "dnt",
    "origin",
    "pragma",
    "referer",
    "user-agent",
    "if-match",
    "if-modified-since",
    "if-none-match",
    "if-range",
    "if-unmodified-since",
    "range",
    "sec-fetch-dest",
    "sec-fetch-mode",
    "sec-fetch-site",
    "sec-fetch-user",
    "sec-ch-ua",
    "sec-ch-ua-mobile",
    "sec-ch-ua-platform",
    "access-control-request-headers",
    "access-control-request-method",
    "x-requested-with",
    "x-csrf-token",
    "x-xsrf-token",
    "x-http-method-override",
    "x-socket-id",
    "x-livewire",
    "x-livewire-navigate",
    "x-inertia",
    "x-inertia-version",
    "x-inertia-partial-component",
    "x-inertia-partial-data",
    "x-inertia-partial-except",
    "x-inertia-reset",
    "x-inertia-error-bag",
    "x-inertia-infinite-scroll-merge-intent",
    "purpose",
    "last-event-id",
];

/// The methods every PHP app knows. A route list adds the ones its routes name.
const METHODS: &[&str] = &["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"];

/// The headers that have one value. A web server in front of PHP refuses some of them given twice.
const SINGLE: &[&str] = &[
    "host",
    "content-type",
    "content-length",
    "content-encoding",
    "authorization",
    "if-modified-since",
    "if-range",
    "if-unmodified-since",
    "origin",
    "range",
    "referer",
    "user-agent",
];

/// The bytes of one part's header lines, with their line breaks and without the empty line.
const PART_HEADERS: usize = 16384;

fn dropped(name: &str) {
    static REPORTED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    if let Ok(mut seen) = REPORTED.get_or_init(Mutex::default).lock()
        && seen.len() < 1024
        && seen.insert(name.to_owned())
    {
        eprintln!("PHP forward header dropped name={name}");
    }
}

fn bad(rule: &'static str) -> BridgeError {
    BridgeError::refused(400, rule)
}

fn too_large() -> BridgeError {
    BridgeError::refused(413, "body_limit")
}

fn escapes(text: &str) -> bool {
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%'
            && !(bytes.next().is_some_and(|c| c.is_ascii_hexdigit())
                && bytes.next().is_some_and(|c| c.is_ascii_hexdigit()))
        {
            return false;
        }
    }
    true
}

fn allowed(grants: &[String], method: &str, host: &str, path: &str) -> bool {
    grants.iter().any(|grant| {
        let Some((verb, target)) = grant.split_once(' ') else {
            return false;
        };
        let Some((domain, pattern)) = target.split_once('/') else {
            return false;
        };
        // A route's path and the same path with a slash at the end are one route.
        let mut values = path.trim_matches('/').split('/');
        verb == method
            && (domain.is_empty() || domain.eq_ignore_ascii_case(host))
            && pattern.trim_matches('/').split('/').all(|part| {
                values.next().is_some_and(|value| {
                    value == part
                        || (part.starts_with('{') && part.ends_with('}') && !value.is_empty())
                })
            })
            && values.next().is_none()
    })
}

impl ForwardGuard {
    /// Says once, when the app starts, that there is no permission list. An app that worked before
    /// this check keeps its uploads.
    pub(crate) fn warn_unlisted(&self) {
        static WARN: std::sync::Once = std::sync::Once::new();
        if !self.disabled && !self.restrict_unlisted {
            WARN.call_once(|| {
                eprintln!(
                    "cognate: no list says which PHP routes take files or raw bodies, so every forwarded route may. Run cognate-facts and generate again, or set COGNATE_BRIDGE_FORWARD_UPLOADS and COGNATE_BRIDGE_FORWARD_RAW."
                );
            });
        }
    }

    pub(crate) fn load(&mut self, app_key: &str) -> Result<(), BridgeError> {
        #[derive(Default, serde::Deserialize)]
        #[serde(default)]
        struct Policy {
            headers: Vec<String>,
            raw: Vec<String>,
            uploads: Vec<String>,
            routes: Vec<Entry>,
        }
        #[derive(serde::Deserialize)]
        struct Entry {
            id: String,
            methods: Vec<String>,
            scheme: Option<String>,
            regex: String,
            host_regex: Option<String>,
            #[serde(default)]
            approx: bool,
        }
        if self.disabled {
            return Ok(());
        }
        self.restrict_unlisted |= !self.raw.is_empty() || !self.uploads.is_empty();
        let data = match (&self.policy, self.embedded.take()) {
            (Some(path), _) => std::fs::read(path).map_err(|error| {
                BridgeError::config(format!(
                    "the permission list `{path}` (COGNATE_BRIDGE_FORWARD_POLICY) can't be read: {error}"
                ))
            })?,
            (None, Some(embedded)) => embedded.into_bytes(),
            (None, None) => return Ok(()),
        };
        let policy: Policy = serde_json::from_slice(&data).map_err(|error| {
            BridgeError::config(format!("the permission list for PHP: {error}"))
        })?;
        self.headers.extend(policy.headers);
        self.restrict_unlisted = true;
        self.generated.raw = policy.raw;
        self.generated.uploads = policy.uploads;
        let compile = |s: &str| {
            regex::Regex::new(&crate::forward::keyed(s, app_key))
                .map(Pattern)
                .map_err(|_| BridgeError::config("invalid forward route pattern"))
        };
        for r in policy.routes {
            if r.id.is_empty() || r.regex.is_empty() {
                return Err(BridgeError::config("invalid forward route"));
            }
            self.generated.routes.push(Route {
                id: r.id,
                methods: r.methods,
                scheme: r.scheme,
                path: compile(&r.regex)?,
                host: r.host_regex.as_deref().map(compile).transpose()?,
                approx: r.approx,
            });
        }
        Ok(())
    }

    pub(crate) fn keep(&self, name: &str) -> bool {
        if self.disabled {
            return true;
        }
        if name.starts_with("x-forwarded-") || name.contains(['_', '.']) || name == "expect" {
            return false;
        }
        if FIELDS.contains(&name) || self.headers.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            return true;
        }
        dropped(name);
        false
    }

    /// A method PHP has no route for. A web server in front of PHP can refuse it by itself, with an
    /// answer the bridge can't verify.
    pub(crate) fn check_method(&self, method: &str) -> Result<(), BridgeError> {
        let known = |m: &String| m == method;
        if self.disabled
            || METHODS.contains(&method)
            || self
                .generated
                .routes
                .iter()
                .any(|r| r.methods.iter().any(known))
        {
            return Ok(());
        }
        Err(BridgeError::refused(405, "method"))
    }

    /// `host` is the client's, as the envelope names it.
    pub(crate) fn check_headers(&self, h: &HeaderMap, host: &str) -> Result<(), BridgeError> {
        if self.disabled {
            return Ok(());
        }
        for (name, value) in h {
            if name.as_str().len() > 128
                || value.len() > 8192
                || value.as_bytes().iter().any(u8::is_ascii_control)
            {
                return Err(bad("header"));
            }
        }
        for name in SINGLE {
            if h.get_all(*name).iter().count() > 1 {
                return Err(bad("duplicate_header"));
            }
        }
        // The proxy in front may name an upstream (`php_app`) here, and the client's host elsewhere.
        let field = h.get("host").map_or(&b"a"[..], HeaderValue::as_bytes);
        let named = |b: &u8| b.is_ascii_alphanumeric() || b"._-:[]".contains(b);
        if !field.iter().all(named) || !is_host(host) {
            return Err(bad("host"));
        }
        let mut codings = h.get_all("transfer-encoding").iter();
        if let Some(coding) = codings.next()
            && (codings.next().is_some()
                || !coding
                    .as_bytes()
                    .trim_ascii()
                    .eq_ignore_ascii_case(b"chunked"))
        {
            return Err(BridgeError::refused(501, "transfer_encoding"));
        }
        if let Some(length) = h.get("content-length")
            && (h.contains_key("transfer-encoding")
                || !length.as_bytes().iter().all(u8::is_ascii_digit)
                || length
                    .to_str()
                    .ok()
                    .and_then(|v| v.parse::<i64>().ok())
                    .is_none())
        {
            return Err(bad("length"));
        }
        Ok(())
    }

    pub(crate) async fn check_body(
        &self,
        parts: &Parts,
        client: &crate::forward::ForwardClient,
        matched: Option<&str>,
        (mut body, declared): (BridgeBody, Option<u64>),
        max: usize,
        permit: &mut Option<OwnedSemaphorePermit>,
    ) -> Result<(BridgeBody, Option<u64>), BridgeError> {
        let encoded = parts.uri.path();
        let decoded = percent_decode_str(encoded)
            .decode_utf8()
            .map_err(|_| bad("path"))?;
        if !escapes(encoded)
            || decoded.contains('\0')
            || decoded.to_ascii_lowercase().ends_with(".php")
            || decoded.split('/').any(|s| matches!(s, "." | ".."))
        {
            return Err(bad("path"));
        }
        let method = parts.method.as_str();
        let host = client.host.as_str();
        // A form sent as a POST can name another method (`_method`), so the routes of those methods
        // count as well.
        let every = [method, "PUT", "PATCH", "DELETE"];
        let methods = if method == "POST" {
            &every[..]
        } else {
            &every[..1]
        };
        let granted = |configured: &[String], ids: &[String]| {
            methods
                .iter()
                .any(|m| allowed(configured, m, host, &decoded))
                || match matched {
                    Some(id) => ids.iter().any(|listed| listed == id),
                    None => methods
                        .iter()
                        .any(|m| self.generated.takes(ids, m, host, encoded, client.secure)),
                }
        };
        let value = |name: &str| parts.headers.get(name).map_or(Ok(""), HeaderValue::to_str);
        let content_type = value("content-type");
        let parsed = content_type.as_ref().ok().and_then(|text| media_type(text));
        let media = parsed.as_ref().map_or("", |(media, _)| media.as_str());
        let json = media == "application/json"
            || (media.starts_with("application/") && media.ends_with("+json"));
        let form = media == "application/x-www-form-urlencoded";
        let multi = media == "multipart/form-data";
        let raw = granted(&self.raw, &self.generated.raw);
        let limit = if (json || form) && !raw {
            max.min(self.form_max_body)
        } else {
            max
        };
        if declared.is_some_and(|n| n > limit as u64) {
            return Err(too_large());
        }
        let mut bytes = Vec::new();
        let mut file = None;
        let mut size = 0;
        while let Some(frame) = body.frame().await {
            let Ok(chunk) = frame.map_err(|_| bad("body_read"))?.into_data() else {
                continue;
            };
            if chunk.len() > limit - size {
                return Err(too_large());
            }
            if chunk.is_empty() {
                continue;
            }
            if size == 0 {
                let encoding = value("content-encoding").unwrap_or("?");
                let refused = if matches!(method, "GET" | "HEAD" | "OPTIONS" | "TRACE") {
                    Some(bad("method_body"))
                } else if !encoding.is_empty() && !encoding.eq_ignore_ascii_case("identity") {
                    Some(BridgeError::refused(415, "content_encoding"))
                } else if let Some((_, params)) = &parsed {
                    let other = |(k, v): &(String, String)| {
                        k == "charset" && !v.eq_ignore_ascii_case("utf-8")
                    };
                    ((json || form) && params.iter().any(other))
                        .then(|| BridgeError::refused(415, "charset"))
                } else {
                    Some(bad("media_parameters"))
                };
                if let Some(refused) = refused {
                    // PHP won't get this one, so the next request needn't wait for its client.
                    drop(permit.take());
                    read_rest(&mut body, limit - chunk.len()).await;
                    return Err(refused);
                }
                if multi {
                    file = Some(temporary_file()?);
                }
            }
            size += chunk.len();
            if let Some(f) = &mut file {
                f.write_all(&chunk).await.map_err(spool_error)?;
            } else {
                bytes.extend_from_slice(&chunk);
            }
        }
        if declared.is_some_and(|n| n != size as u64) {
            return Err(bad("length"));
        }
        if size == 0 {
            let framed = declared.is_some() || parts.headers.contains_key("transfer-encoding");
            return Ok((crate::forward::full(Bytes::new()), framed.then_some(0)));
        }
        let length = Some(size as u64);
        if let Some(mut file) = file {
            let boundary = boundary(
                content_type.unwrap_or(""),
                parsed.as_ref().map_or(&[][..], |(_, params)| params),
            )
            .ok_or_else(|| bad("boundary"))?;
            file.rewind().await.map_err(spool_error)?;
            let has_file = multipart(&mut file, boundary).await?;
            if has_file
                && self.restrict_unlisted
                && !granted(&self.uploads, &self.generated.uploads)
            {
                return Err(BridgeError::refused(415, "upload_route"));
            }
            if !has_file && size > self.form_max_body {
                return Err(too_large());
            }
            file.rewind().await.map_err(spool_error)?;
            return Ok((crate::forward::body(Upload(file)), length));
        }
        if json {
            validate_json(&bytes, self.json_depth)?;
        } else if form {
            let text = std::str::from_utf8(&bytes).map_err(|_| bad("form"))?;
            if !escapes(text)
                || percent_decode_str(text)
                    .decode_utf8()
                    .map_or(true, |s| s.contains('\0'))
            {
                return Err(bad("form"));
            }
        } else if self.restrict_unlisted && !raw {
            return Err(BridgeError::refused(415, "media_type"));
        }
        Ok((crate::forward::full(Bytes::from(bytes)), length))
    }
}

/// How long [`read_rest`] waits for a slow client.
const REST_WITHIN: Duration = Duration::from_secs(2);

/// Reads what is left of a body that is refused, up to the size an accepted one may have and no longer
/// than [`REST_WITHIN`], and keeps none of it. The server closes a connection whose body it hasn't read,
/// and a client still sending may then see it break and never get the answer.
async fn read_rest(body: &mut BridgeBody, mut left: usize) {
    // A body that always has a frame ready never lets `timeout_at` look at the clock.
    let end = Instant::now() + REST_WITHIN;
    while left > 0 && Instant::now() < end {
        let Ok(Some(Ok(frame))) = tokio::time::timeout_at(end, body.frame()).await else {
            return;
        };
        let size = frame.data_ref().map_or(0, Bytes::len);
        left = left.saturating_sub(size);
    }
}

fn validate_json(bytes: &[u8], limit: usize) -> Result<(), BridgeError> {
    // IgnoredAny validates syntax without rounding numbers or building a tree.
    let text = std::str::from_utf8(bytes).map_err(|_| bad("json"))?;
    serde_json::from_str::<serde::de::IgnoredAny>(text).map_err(|_| bad("json"))?;
    let mut depth = 0usize;
    let mut start = None;
    let mut escaped = false;
    for (i, &b) in bytes.iter().enumerate() {
        if let Some(at) = start {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                // Check escapes as Unicode scalars, including surrogate pairs.
                serde_json::from_slice::<String>(&bytes[at..=i]).map_err(|_| bad("json"))?;
                start = None;
            }
        } else {
            match b {
                b'"' => start = Some(i),
                b'[' | b'{' => {
                    depth += 1;
                    if depth > limit {
                        return Err(bad("json_depth"));
                    }
                }
                b']' | b'}' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }
    Ok(())
}

fn spool_error(_: io::Error) -> BridgeError {
    BridgeError::Transport("PHP upload spool failed".into())
}

// No persistent filename. Dropping the handle on cancellation releases the file.
fn temporary_file() -> Result<File, BridgeError> {
    let name = format!("cognate-{}", crate::protocol::nonce()?);
    let path = std::env::temp_dir().join(name);
    let mut opts = std::fs::OpenOptions::new();
    opts.create_new(true).write(true).read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(0x04000000); // FILE_FLAG_DELETE_ON_CLOSE
    }
    let file = opts.open(&path).map_err(spool_error)?;
    #[cfg(not(windows))]
    std::fs::remove_file(path).map_err(spool_error)?;
    Ok(File::from_std(file))
}

/// The host PHP accepts in the envelope (`ForwardedRequests::envelope()`): a host name or a
/// bracketed IPv6 address, with an optional port.
fn is_host(host: &str) -> bool {
    let digits = |p: &str| (1..=5).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit());
    if let Some(rest) = host.strip_prefix('[') {
        return rest.split_once(']').is_some_and(|(address, port)| {
            !address.is_empty()
                && address
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.')
                && (port.is_empty() || port.strip_prefix(':').is_some_and(digits))
        });
    }
    let (name, port) = host.split_once(':').unwrap_or((host, "80"));
    digits(port)
        && name.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn is_token(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

type Parameters = Vec<(String, String)>;

/// A header's value before its parameters, in lower case, and the parameters, each at most once.
/// Quoted text is read as PHP reads it: a backslash escapes a quote and nothing else. PHP also
/// takes `'` for a quote in a part's header, so `apostrophe` says whether plain text may have one.
fn parameters(text: &str, apostrophe: bool) -> Option<(String, Parameters)> {
    let blank = |c: char| c == ' ' || c == '\t';
    let (first, mut rest) = text.split_once(';').unwrap_or((text, ""));
    let mut found = Parameters::new();
    loop {
        rest = rest.trim_start_matches(blank);
        if rest.is_empty() {
            return Some((first.trim_matches(blank).to_ascii_lowercase(), found));
        }
        let (key, after) = rest.split_once('=')?;
        let key = key.to_ascii_lowercase();
        if !is_token(&key) || found.iter().any(|(k, _)| *k == key) {
            return None;
        }
        let mut value = String::new();
        if let Some(quoted) = after.strip_prefix('"') {
            let mut chars = quoted.chars();
            loop {
                match chars.next()? {
                    '"' => break,
                    '\\' if chars.as_str().starts_with('"') => {
                        chars.next();
                        value.push('"');
                    }
                    c => value.push(c),
                }
            }
            rest = chars.as_str();
        } else {
            let end = after.find([' ', '\t', ';']).unwrap_or(after.len());
            value.push_str(&after[..end]);
            if value.is_empty()
                || value.contains(['"', ',', '\\'])
                || (!apostrophe && key != "filename*" && value.contains('\''))
            {
                return None;
            }
            rest = &after[end..];
        }
        found.push((key, value));
        rest = rest.trim_start_matches(blank);
        if !rest.is_empty() {
            rest = rest.strip_prefix(';')?;
        }
    }
}

/// The media type and its parameters. No type at all is an empty one.
fn media_type(text: &str) -> Option<(String, Parameters)> {
    let (media, params) = parameters(text, true)?;
    let named = match media.split_once('/') {
        Some((kind, sub)) => is_token(kind) && is_token(sub),
        None => media.is_empty() && params.is_empty(),
    };
    named.then_some((media, params))
}

/// The boundary of a multipart body. PHP takes the first `boundary` anywhere in the header for the
/// parameter's name.
fn boundary<'a>(content_type: &str, params: &'a [(String, String)]) -> Option<&'a str> {
    let lower = content_type.to_ascii_lowercase();
    let (before, after) = lower.split_once("boundary")?;
    if !after.starts_with('=') || !before.trim_end_matches([' ', '\t']).ends_with(';') {
        return None;
    }
    let (_, value) = params.iter().find(|(key, _)| key == "boundary")?;
    (!value.is_empty()
        && value.len() <= 70
        && !value.ends_with(' ')
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"'()+_,-./:=? ".contains(&c)))
    .then_some(value)
}

/// Whether a `Content-Disposition` names a file: `None` when it isn't one of a form's part.
fn disposition(value: &str) -> Option<Option<bool>> {
    let (kind, params) = parameters(value, false)?;
    let get = |name: &str| params.iter().find(|(k, _)| k == name).map(|(_, v)| v);
    if kind != "form-data" || get("name").is_none_or(String::is_empty) {
        return None;
    }
    let names = [get("filename"), get("filename*")];
    Some(
        names
            .iter()
            .any(Option::is_some)
            .then(|| names.iter().flatten().any(|name| !name.is_empty())),
    )
}

/// Whether the body has a file. It is read in lines of a bounded length, even for files that contain
/// no line break.
///
/// PHP ends a part at any line that starts with the delimiter, takes a lone line feed for a line
/// break, joins folded header lines and reads on after the closing delimiter. A body where that
/// makes a difference is refused, so that PHP can't find a file this didn't.
async fn multipart(file: &mut File, boundary: &str) -> Result<bool, BridgeError> {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};

    let delimiter = format!("--{boundary}");
    let mut reader = BufReader::new(file);
    let mut line = Vec::new();
    let mut any_file = false;
    // The part being read: whether it names a file, its bytes with the final line break, and the
    // last two of them. None before the first one.
    let mut part: Option<(Option<bool>, usize, [u8; 2])> = None;
    let mut at_start = true;
    loop {
        line.clear();
        let n = (&mut reader)
            .take(8192)
            .read_until(b'\n', &mut line)
            .await
            .map_err(spool_error)?;
        if n == 0 {
            return Err(bad("multipart"));
        }
        let start = at_start;
        at_start = line.ends_with(b"\n");
        let Some(rest) = line.strip_prefix(delimiter.as_bytes()).filter(|_| start) else {
            let Some((_, size, tail)) = &mut part else {
                // Only line breaks may come before the first part.
                if line.iter().all(|b| b"\r\n".contains(b)) {
                    continue;
                }
                return Err(bad("multipart"));
            };
            *size += n;
            *tail = [if n > 1 { line[n - 2] } else { tail[1] }, line[n - 1]];
            continue;
        };
        if let Some((filename, size, tail)) = part {
            if tail != *b"\r\n" {
                return Err(bad("multipart"));
            }
            any_file |= filename.is_some_and(|named| named || size > 2);
        }
        if rest == b"--" || rest == b"--\r\n" {
            break;
        }
        if rest != b"\r\n" {
            return Err(bad("multipart"));
        }

        let mut left = PART_HEADERS;
        let mut found = None;
        loop {
            line.clear();
            let n = (&mut reader)
                .take(left as u64 + 2)
                .read_until(b'\n', &mut line)
                .await
                .map_err(spool_error)?;
            if line == b"\r\n" {
                break;
            }
            let text = line
                .strip_suffix(b"\r\n")
                .filter(|text| n <= left && !text.contains(&0) && !text.contains(&b'\r'))
                .and_then(|text| std::str::from_utf8(text).ok())
                .ok_or_else(|| bad("part_header"))?;
            left -= n;
            let (name, value) = text
                .split_once(':')
                .filter(|(name, _)| is_token(name))
                .ok_or_else(|| bad("part_header"))?;
            if name.eq_ignore_ascii_case("content-disposition") {
                let file = disposition(value).ok_or_else(|| bad("disposition"))?;
                if found.replace(file).is_some() {
                    return Err(bad("disposition"));
                }
            }
        }
        part = Some((found.ok_or_else(|| bad("disposition"))?, 0, [0; 2]));
    }
    // Only line breaks may follow.
    loop {
        let rest = reader.fill_buf().await.map_err(spool_error)?;
        if rest.is_empty() {
            return Ok(any_file);
        }
        if rest.iter().any(|b| !b"\r\n".contains(b)) {
            return Err(bad("multipart"));
        }
        let n = rest.len();
        reader.consume(n);
    }
}

struct Upload(File);

impl Body for Upload {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, io::Error>>> {
        let mut storage = vec![0; 32768];
        let mut buf = ReadBuf::new(&mut storage);
        std::task::ready!(Pin::new(&mut self.0).poll_read(cx, &mut buf))?;
        let n = buf.filled().len();
        storage.truncate(n);
        Poll::Ready((n != 0).then(|| Ok(Frame::data(Bytes::from(storage)))))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_path_computed_from_the_app_key_is_this_apps_only() {
        let id = "POST livewire-@livewire_key@/files";
        let mut guard = super::ForwardGuard {
            embedded: Some(format!(
                r#"{{"uploads":["{id}"],"routes":[{{"id":"{id}","methods":["POST"],"regex":"^/livewire\\-@livewire_key@/files$"}}]}}"#
            )),
            ..super::ForwardGuard::default()
        };
        guard
            .load("base64:c3ludGhldGljLWtleS1mb3ItdGhlLXRlc3QtMDAwMDA=")
            .unwrap();
        let takes = |path: &str| {
            guard
                .generated
                .takes(&guard.generated.uploads, "POST", "a.example", path, false)
        };
        assert!(takes("/livewire-b457d691/files"));
        assert!(!takes("/livewire-00000000/files"));
    }
}
