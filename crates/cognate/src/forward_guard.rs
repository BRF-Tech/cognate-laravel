//! Checks applied only on the PHP hop, after selecting the owner.

use std::collections::HashSet;
use std::io;
use std::pin::Pin;
use std::sync::{Mutex, OnceLock};
use std::task::{Context, Poll};

use bytes::Bytes;
use http::HeaderMap;
use http::request::Parts;
use http_body::{Body, Frame};
use http_body_util::BodyExt;
use percent_encoding::percent_decode_str;
use tokio::fs::File;
use tokio::io::{AsyncRead, AsyncSeekExt, AsyncWriteExt, ReadBuf};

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

    pub(crate) fn check_headers(&self, h: &HeaderMap) -> Result<(), BridgeError> {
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
        for name in ["host", "content-type", "content-length", "content-encoding"] {
            if h.get_all(name).iter().count() > 1 {
                return Err(bad("duplicate_header"));
            }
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
        mut body: BridgeBody,
        declared: Option<u64>,
        max: usize,
    ) -> Result<(BridgeBody, Option<u64>), BridgeError> {
        let encoded = parts.uri.path();
        let decoded = percent_decode_str(encoded).decode_utf8_lossy();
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
        let value = |name: &str| {
            parts
                .headers
                .get(name)
                .map_or(Ok(""), |v| v.to_str().map_err(|_| bad("media_parameters")))
        };
        let content_type = value("content-type")?;
        let mut params = content_type.split(';');
        let media = params
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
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
                if matches!(method, "GET" | "HEAD" | "OPTIONS" | "TRACE") {
                    return Err(bad("method_body"));
                }
                let encoding = value("content-encoding")?;
                if !encoding.is_empty() && !encoding.eq_ignore_ascii_case("identity") {
                    return Err(BridgeError::refused(415, "content_encoding"));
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
        let mut boundary = None;
        for p in params {
            let (key, val) = p
                .trim()
                .split_once('=')
                .ok_or_else(|| bad("media_parameters"))?;
            let val = val.trim().trim_matches('"');
            if key.trim().eq_ignore_ascii_case("boundary") && boundary.replace(val).is_some() {
                return Err(bad("boundary"));
            }
            if (json || form)
                && key.trim().eq_ignore_ascii_case("charset")
                && !val.eq_ignore_ascii_case("utf-8")
            {
                return Err(BridgeError::refused(415, "charset"));
            }
        }
        let length = Some(size as u64);
        if let Some(mut file) = file {
            let boundary = boundary.ok_or_else(|| bad("boundary"))?;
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

// Read a bounded prefix of each line, even for files containing no newlines.
async fn multipart(file: &mut File, boundary: &str) -> Result<bool, BridgeError> {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};

    if boundary.is_empty()
        || boundary.len() > 70
        || boundary.ends_with(' ')
        || !boundary
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"'()+_,-./:=? ".contains(&c))
    {
        return Err(bad("boundary"));
    }
    let marker = format!("--{boundary}\r\n");
    let end = format!("--{boundary}--");
    let mut reader = BufReader::new(file);
    let mut line = Vec::new();
    let mut first = true;
    let mut headers = false;
    let mut remaining = 0;
    let mut disposition = false;
    let mut filename = None;
    let mut any_file = false;
    let mut payload = 0usize;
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
        if headers {
            if n > remaining || !line.ends_with(b"\r\n") {
                return Err(bad("part_header"));
            }
            remaining -= n;
            if line == b"\r\n" {
                if !disposition {
                    return Err(bad("disposition"));
                }
                headers = false;
                continue;
            }
            let text = std::str::from_utf8(&line).map_err(|_| bad("part_header"))?;
            let (k, v) = text.split_once(':').ok_or_else(|| bad("part_header"))?;
            if k.eq_ignore_ascii_case("content-disposition") {
                if disposition {
                    return Err(bad("disposition"));
                }
                let mut attrs = v.trim().split(';');
                if !attrs
                    .next()
                    .unwrap_or("")
                    .trim()
                    .eq_ignore_ascii_case("form-data")
                {
                    return Err(bad("disposition"));
                }
                for attr in attrs {
                    if let Some((key, value)) = attr.trim().split_once('=') {
                        match key.trim().to_ascii_lowercase().as_str() {
                            "name" => disposition = !value.trim().trim_matches('"').is_empty(),
                            "filename" | "filename*" => {
                                if filename.replace(value.trim() != "\"\"").is_some() {
                                    return Err(bad("disposition"));
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            continue;
        }
        let last = line.strip_suffix(b"\r\n").unwrap_or(&line) == end.as_bytes();
        if start && (line == marker.as_bytes() || last) {
            if !first {
                if payload < 2 {
                    return Err(bad("multipart"));
                }
                any_file |= filename.is_some_and(|named| named || payload > 2);
            }
            if last {
                return Ok(any_file);
            }
            first = false;
            headers = true;
            remaining = 16384;
            disposition = false;
            filename = None;
            payload = 0;
        } else if first {
            return Err(bad("multipart"));
        } else {
            payload += n;
        }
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
