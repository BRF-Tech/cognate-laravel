// Laravel's served local disks, as PHP answers them. For each local disk with `'serve' => true`,
// `Illuminate\Filesystem\FilesystemServiceProvider::serveFiles()` registers `GET {uri}/{path}`
// (`ServeFile`: the file, for a temporary signed URL) and `PUT {uri}/{path}` (`ReceiveFile`: a
// temporary signed upload URL), with `where('path', '.*')`. laravel-rust 0.1.4 serves a disk from
// a mount with its own signature scheme and headers, so these handlers follow the PHP code line
// by line instead (docs/generate.md, "Served disks"):
//
// - the signature: `UrlGenerator::hasValidRelativeSignature()`, HMAC-SHA256 of `/` + the raw path
//   + `?` + the raw query string without `signature`, under the raw `app.key` string or one of
//   `app.previous_keys`, and `expires` compared to the time the way PHP compares an int to a
//   string; a disk whose `visibility` is `public` serves without one;
// - `upload` read like `$request->boolean('upload')` (the query, or a JSON or form body);
// - a bad or expired signature answers 404 in production and 403 elsewhere;
// - the path normalized like Flysystem's `WhitespacePathNormalizer`: `..` past the root answers
//   404, a control or format character 500 (`CorruptedPathDetected` isn't caught);
// - a missing path 404, a directory 500 (`fileSize()` throws);
// - the headers of `ServeFile` and `FilesystemAdapter::response()` as Symfony sends them;
// - `ReceiveFile`: writes the body, creating directories, and answers 204 even when the write
//   fails (`put()` reports and returns false).

#[allow(unused_imports)]
use std::path::{Path, PathBuf};

use laravel::axum::body::Body;
use laravel::axum::extract::Request;
use laravel::axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use laravel::axum::response::Response;

/// A disk Laravel serves.
pub struct ServedDisk {
    /// The disk's name in `config/filesystems.php`.
    #[allow(dead_code)]
    pub name: &'static str,
    /// The URI it is served under (`/storage`).
    pub uri: &'static str,
    /// Its root, relative to the base path when it isn't absolute (`storage/app/private`).
    pub root: &'static str,
    /// `'visibility' => 'public'`: files are served without a signature.
    pub public: bool,
    /// The app's Laravel reads `upload` with `$request->boolean()` (the JSON or form body, then
    /// the query string); later 13.x releases read the query string only.
    pub upload_from_input: bool,
    /// The app's Laravel reads `expires` from the raw query string when the cleaned query has
    /// none (later 13.x releases).
    pub expires_fallback: bool,
    /// The app's Laravel refuses a `signature` that isn't a string (an array); earlier releases
    /// cast it, and PHP's warning about it answers 500.
    pub signature_must_be_text: bool,
    /// The app's Laravel refuses an `expires` that isn't a string; earlier releases compare it to
    /// the time, which PHP says is never past an array.
    pub expires_must_be_text: bool,
    /// The app's Laravel takes one `expires` in the raw query string, of digits alone, and refuses
    /// any other (since 13.50, and on Laravel's 12.x branch after 12.78).
    pub expires_once: bool,
}

/// `ServeFile::__invoke()`.
pub async fn serve_file(disk: &ServedDisk, request: Request) -> laravel::Result<Response> {
    let (parts, body) = request.into_parts();
    let raw_path = parts.uri.path().to_owned();
    let query = parts.uri.query().unwrap_or_default().to_owned();
    let Some(path) = route_parameter(disk.uri, &raw_path) else {
        return Err(laravel::abort(404));
    };
    let body = if disk.upload_from_input {
        read_body(&parts.headers, body).await?
    } else {
        Vec::new()
    };
    let upload = upload(disk, &Input::new(&parts.method, &parts.headers, &query, &body));
    let config = laravel::config();
    let valid = !upload
        && (disk.public || has_valid_relative_signature(disk, &config.app, &raw_path, &query)?);
    if !valid {
        return Err(laravel::abort(denied(&config.app)));
    }
    let normalized = match normalize(&path) {
        Ok(p) => p,
        Err(Bad::Traversal) => return Err(laravel::abort(404)),
        Err(Bad::Corrupted) => return Err(laravel::abort(500)),
    };
    let location = root(&config.app, disk).join(&normalized);
    let Ok(metadata) = std::fs::metadata(&location) else {
        return Err(laravel::abort(404));
    };
    if !metadata.is_file() {
        // `FilesystemAdapter::size()` throws `UnableToRetrieveMetadata` for anything but a file.
        return Err(laravel::abort(500));
    }
    let Some(disposition) = disposition(php_basename(&path)) else {
        // Symfony's `makeDisposition()` throws `InvalidArgumentException`.
        return Err(laravel::abort(500));
    };
    let head = parts.method == Method::HEAD;
    let contents = if head {
        None
    } else {
        Some(std::fs::read(&location).map_err(|_| laravel::abort(500))?)
    };
    let sample = match &contents {
        Some(c) => c.clone(),
        None => std::fs::read(&location).unwrap_or_default(),
    };
    let mut response = Response::new(match contents {
        Some(c) => Body::from(c),
        None => Body::empty(),
    });
    let headers = response.headers_mut();
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("max-age=0, must-revalidate, no-cache, no-store, private"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; sandbox"),
    );
    let content_type = match mime_type(&normalized, &sample) {
        Some(t) if t.starts_with("text/") => format!("{t}; charset=utf-8"),
        Some(t) => t.to_owned(),
        None => String::new(),
    };
    headers.insert(header::CONTENT_TYPE, HeaderValue::try_from(content_type)?);
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(metadata.len()));
    headers.insert(header::CONTENT_DISPOSITION, HeaderValue::try_from(disposition)?);
    Ok(response)
}

/// `ReceiveFile::__invoke()`.
pub async fn receive_file(disk: &ServedDisk, request: Request) -> laravel::Result<Response> {
    let (parts, body) = request.into_parts();
    let raw_path = parts.uri.path().to_owned();
    let query = parts.uri.query().unwrap_or_default().to_owned();
    let Some(path) = route_parameter(disk.uri, &raw_path) else {
        return Err(laravel::abort(404));
    };
    let body = laravel::axum::body::to_bytes(body, usize::MAX)
        .await
        .map_err(|_| laravel::abort(400))?;
    let upload = upload(disk, &Input::new(&parts.method, &parts.headers, &query, &body));
    let config = laravel::config();
    if !(upload && has_valid_relative_signature(disk, &config.app, &raw_path, &query)?) {
        return Err(laravel::abort(denied(&config.app)));
    }
    let normalized = match normalize(&path) {
        Ok(p) => p,
        Err(Bad::Traversal) => return Err(laravel::abort(404)),
        Err(Bad::Corrupted) => return Err(laravel::abort(500)),
    };
    let location = root(&config.app, disk).join(&normalized);
    // `put()` catches `UnableToWriteFile`, reports it and returns false: the answer is 204 either way.
    if let Some(parent) = location.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&location, &body);
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::NO_CONTENT;
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache, private"),
    );
    Ok(response)
}

/// `$request->boolean('upload')`, or `filter_var($request->query('upload', false),
/// FILTER_VALIDATE_BOOLEAN)` in later 13.x releases.
fn upload(disk: &ServedDisk, input: &Input) -> bool {
    if disk.upload_from_input {
        input.boolean("upload")
    } else {
        matches!(query_value(&input.query, "upload"), Some(Value::Str(s)) if filter_bool(&s))
    }
}

/// `$this->isProduction ? 404 : 403`.
fn denied(app: &laravel::config::app::App) -> u16 {
    if app.env.is_production() { 404 } else { 403 }
}

fn root(app: &laravel::config::app::App, disk: &ServedDisk) -> PathBuf {
    let root = Path::new(disk.root);
    if root.is_absolute() {
        root.to_path_buf()
    } else {
        app.base_path.join(root)
    }
}

/// A GET body is read only when PHP would read it: a JSON request (`$request->json()`).
async fn read_body(headers: &HeaderMap, body: Body) -> laravel::Result<Vec<u8>> {
    if !is_json(headers) {
        return Ok(Vec::new());
    }
    Ok(laravel::axum::body::to_bytes(body, usize::MAX)
        .await
        .map_err(|_| laravel::abort(400))?
        .to_vec())
}

/// The route's `{path}`: Laravel matches `rawurldecode()` of the path, trimmed of `/`, against
/// `^/{uri}/(?P<path>.*)$` with the `u` flag (a path that isn't UTF-8 matches no route).
fn route_parameter(uri: &str, raw_path: &str) -> Option<String> {
    let trimmed = raw_path.trim_matches('/');
    let decoded = String::from_utf8(rawurldecode(trimmed)).ok()?;
    let full = format!("/{}", decoded.trim_start_matches('/'));
    full.strip_prefix(uri)?.strip_prefix('/').map(str::to_owned)
}

/// PHP's `rawurldecode()`: `%XX` with two hex digits is a byte, everything else stays.
fn rawurldecode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push(h * 16 + l);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// PHP's `urldecode()`: `rawurldecode()` that also reads `+` as a space.
fn urldecode(s: &str) -> String {
    String::from_utf8_lossy(&rawurldecode(&s.replace('+', " "))).into_owned()
}

fn hex(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// `UrlGenerator::hasValidSignature($request, absolute: false)`.
fn has_valid_relative_signature(
    disk: &ServedDisk,
    app: &laravel::config::app::App,
    raw_path: &str,
    query: &str,
) -> laravel::Result<bool> {
    Ok(has_correct_signature(disk, app, raw_path, query)? && signature_has_not_expired(disk, query))
}

fn has_correct_signature(
    disk: &ServedDisk,
    app: &laravel::config::app::App,
    raw_path: &str,
    query: &str,
) -> laravel::Result<bool> {
    // `'/'.$request->path()`: the raw path, trimmed of `/` (`/` itself stays `/`).
    let trimmed = raw_path.trim_matches('/');
    let url = format!("/{}", if trimmed.is_empty() { "/" } else { trimmed });
    let kept: Vec<&str> = query
        .split('&')
        .filter(|p| p.split('=').next().unwrap_or_default() != "signature")
        .collect();
    let original = format!("{url}?{}", kept.join("&"));
    let original = original.trim_end_matches('?');
    let signature = match query_value(query, "signature") {
        Some(Value::Str(signature)) => signature,
        // `(string)` of an array: PHP's "Array to string conversion", an ErrorException.
        Some(Value::Array) if !disk.signature_must_be_text => return Err(laravel::abort(500)),
        _ => return Ok(false),
    };
    // `[app.key, ...app.previous_keys]`: the raw strings, `base64:` prefix included.
    let mut keys = vec![app.key.clone().unwrap_or_default()];
    keys.extend(app.previous_keys.iter().filter(|k| !k.is_empty()).cloned());
    Ok(keys
        .iter()
        .any(|key| hash_equals(&hmac_sha256_hex(key.as_bytes(), original.as_bytes()), &signature)))
}

/// `! ($expires && Carbon::now()->getTimestamp() > $expires)`. An array `expires` fails since
/// Laravel 13.7; before, it is never past: PHP orders an array after any number.
fn signature_has_not_expired(disk: &ServedDisk, query: &str) -> bool {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    if disk.expires_once {
        return expires_once(query, now);
    }
    let mut expires = query_value(query, "expires");
    if expires.is_none() && disk.expires_fallback {
        // `HeaderUtils::parseQuery($request->getQueryString())`: the value as sent, untrimmed.
        expires = raw_query_value(query, "expires");
    }
    let expires = match expires {
        None => return true,
        Some(Value::Array) => return !disk.expires_must_be_text,
        Some(Value::Str(s)) => s,
    };
    if expires.is_empty() || expires == "0" {
        return true;
    }
    !php_int_greater_than_string(now, &expires)
}

/// `signatureHasNotExpired()` since Laravel 13.50: `parse_str()` of each part of the raw query
/// string finds `expires` never, or once and as digits (`ctype_digit()`) that aren't past. `(int)`
/// of more digits than an int has is the largest one.
fn expires_once(query: &str, now: i64) -> bool {
    let mut sent = query.split('&').filter_map(parameter).filter(|p| p.name == "expires");
    match (sent.next(), sent.next()) {
        (None, _) => true,
        (Some(only), None) => {
            !only.array
                && !only.value.is_empty()
                && only.value.bytes().all(|b| b.is_ascii_digit())
                && now <= only.value.parse().unwrap_or(i64::MAX)
        }
        _ => false,
    }
}

/// PHP 8's `$int > $string`: numeric strings compare as numbers, others as strings.
fn php_int_greater_than_string(now: i64, s: &str) -> bool {
    let t = s
        .trim_start_matches([' ', '\t', '\n', '\r', '\x0B', '\x0C'])
        .trim_end_matches([' ', '\t', '\n', '\r', '\x0B', '\x0C']);
    let integer = {
        let digits = t.strip_prefix(['+', '-']).unwrap_or(t);
        !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
    };
    if integer && let Ok(n) = t.parse::<i128>() {
        return i128::from(now) > n;
    }
    let float_like = !t.is_empty()
        && t.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b'e' | b'E'))
        && t.bytes().any(|b| b.is_ascii_digit());
    if float_like && let Ok(f) = t.parse::<f64>() {
        return (now as f64) > f;
    }
    now.to_string().as_str() > s
}

fn hmac_sha256_hex(key: &[u8], message: &[u8]) -> String {
    use hmac::{Hmac, KeyInit, Mac};
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(key).expect("HMAC accepts keys of any length");
    mac.update(message);
    hex::encode(mac.finalize().into_bytes())
}

/// PHP's `hash_equals()`.
fn hash_equals(known: &str, user: &str) -> bool {
    let (a, b) = (known.as_bytes(), user.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A request value: a string, or an array (`name[]=...`).
#[derive(Debug, Clone, PartialEq)]
enum Value {
    Str(String),
    Array,
}

/// One part of a query string as `parse_str()` reads it.
struct Parameter {
    /// Before a `[`.
    name: String,
    array: bool,
    value: String,
}

/// `+` and `%XX` decoded, spaces and dots in names read as `_`; none for an empty part.
fn parameter(pair: &str) -> Option<Parameter> {
    if pair.is_empty() {
        return None;
    }
    let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
    let key = urldecode(k);
    let key = key.trim_start_matches(' ');
    let (base, array) = match key.find('[') {
        Some(i) if key[i..].contains(']') => (&key[..i], true),
        _ => (key, false),
    };
    Some(Parameter {
        name: base.chars().map(|c| if c == ' ' || c == '.' { '_' } else { c }).collect(),
        array,
        value: urldecode(v),
    })
}

/// `$request->query($name)` as PHP fills `$_GET` from the raw query string ([`parameter`], the
/// last value winning), after Laravel's
/// global `TrimStrings` and `ConvertEmptyStringsToNull` middleware.
fn query_value(query: &str, name: &str) -> Option<Value> {
    let mut found = None;
    for sent in query.split('&').filter_map(parameter).filter(|p| p.name == name) {
        found = if sent.array {
            Some(Value::Array)
        } else {
            let value = crate::php::trimmed(name, &sent.value).to_owned();
            (!value.is_empty()).then_some(Value::Str(value))
        };
    }
    found
}

/// The last `name=` value of the raw query string, decoded but not cleaned.
fn raw_query_value(query: &str, name: &str) -> Option<Value> {
    let mut found = None;
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let key = urldecode(k);
        if key == name {
            found = Some(Value::Str(urldecode(v)));
        } else if key.starts_with(&format!("{name}[")) {
            found = Some(Value::Array);
        }
    }
    found
}

fn is_json(headers: &HeaderMap) -> bool {
    let t = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    t.contains("/json") || t.contains("+json")
}

/// The request's input as `$request->input()` sees it: the JSON body for a JSON request, the
/// form body for a form `PUT`/`PATCH`/`DELETE` (Symfony parses it), the query string for the rest,
/// with the body's keys first.
struct Input {
    json: Option<serde_json::Value>,
    form: Option<String>,
    query: String,
}

impl Input {
    fn new(method: &Method, headers: &HeaderMap, query: &str, body: &[u8]) -> Self {
        let json = is_json(headers).then(|| serde_json::from_slice(body).unwrap_or(serde_json::Value::Null));
        let form_type = headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .starts_with("application/x-www-form-urlencoded");
        let form = (json.is_none()
            && form_type
            && (*method == Method::PUT || *method == Method::PATCH || *method == Method::DELETE))
        .then(|| String::from_utf8_lossy(body).into_owned());
        Self {
            json,
            form,
            query: query.to_owned(),
        }
    }

    /// `$request->boolean($key)`: `filter_var($value, FILTER_VALIDATE_BOOLEAN)`.
    fn boolean(&self, key: &str) -> bool {
        if let Some(serde_json::Value::Object(map)) = &self.json
            && let Some(v) = map.get(key)
        {
            return match v {
                serde_json::Value::Bool(b) => *b,
                serde_json::Value::Number(n) => filter_bool(&n.to_string()),
                serde_json::Value::String(s) => filter_bool(crate::php::trimmed(key, s)),
                _ => false,
            };
        }
        let value = self
            .form
            .as_deref()
            .and_then(|f| query_value(f, key))
            .or_else(|| query_value(&self.query, key));
        match value {
            Some(Value::Str(s)) => filter_bool(&s),
            _ => false,
        }
    }
}

/// `FILTER_VALIDATE_BOOLEAN` without `FILTER_NULL_ON_FAILURE`: true only for these words.
fn filter_bool(s: &str) -> bool {
    let t = s.trim_matches([' ', '\t', '\r', '\n', '\x0B']).to_ascii_lowercase();
    matches!(t.as_str(), "1" | "true" | "on" | "yes")
}

/// Why Flysystem refuses a path.
enum Bad {
    /// `PathTraversalDetected`: ServeFile and ReceiveFile answer 404.
    Traversal,
    /// `CorruptedPathDetected` (`\p{C}`): not caught, so 500.
    Corrupted,
}

/// `WhitespacePathNormalizer::normalizePath()`.
fn normalize(path: &str) -> Result<String, Bad> {
    let path = path.replace('\\', "/");
    if path.chars().any(is_other) {
        return Err(Bad::Corrupted);
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(Bad::Traversal);
                }
            }
            p => parts.push(p),
        }
    }
    Ok(parts.join("/"))
}

/// Unicode's "Other" categories that `\p{C}` matches: controls, format characters, surrogates,
/// private use and unassigned code points (the common ones).
fn is_other(c: char) -> bool {
    let u = c as u32;
    c.is_control()
        || matches!(u, 0xAD | 0x600..=0x605 | 0x61C | 0x6DD | 0x70F | 0x180E | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2064 | 0x2066..=0x206F | 0xFEFF | 0xFFF9..=0xFFFB)
        || (0xE000..=0xF8FF).contains(&u)
        || (0xF0000..=0x10FFFF).contains(&u)
        || matches!(u, 0xFFFE | 0xFFFF)
}

/// PHP's `basename()` on Linux: the part after the last `/`, trailing slashes ignored.
fn php_basename(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    trimmed.rsplit('/').next().unwrap_or(trimmed)
}

/// `HeaderUtils::makeDisposition('inline', $name, str_replace('%', '', Str::ascii($name)))`;
/// `None` where Symfony throws.
fn disposition(name: &str) -> Option<String> {
    let mut fallback: String = ascii(name).replace('%', "");
    if fallback.is_empty() {
        fallback = name.to_owned();
    }
    if !fallback.bytes().all(|b| (0x20..=0x7e).contains(&b))
        || fallback.contains('%')
        || name.contains(['/', '\\'])
        || fallback.contains(['/', '\\'])
    {
        return None;
    }
    let mut out = format!("inline; filename={}", crate::php::header_quote(&fallback));
    if name != fallback {
        out.push_str("; filename*=");
        out.push_str(&crate::php::header_quote(&format!("utf-8''{}", rawurlencode(name))));
    }
    Some(out)
}
/// PHP's `rawurlencode()`.
fn rawurlencode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `Str::ascii()` (voku/portable-ascii, language `en`) for Latin letters; other non-ASCII
/// characters are dropped, as voku drops characters it has no transliteration for.
fn ascii(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii() {
            out.push(c);
            continue;
        }
        let t = match c {
            'À'..='Å' | 'Ā' | 'Ă' | 'Ą' => "A",
            'à'..='å' | 'ā' | 'ă' | 'ą' => "a",
            'Æ' => "AE",
            'æ' => "ae",
            'Ç' | 'Ć' | 'Ĉ' | 'Ċ' | 'Č' => "C",
            'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
            'Ð' | 'Ď' | 'Đ' => "D",
            'ð' | 'ď' | 'đ' => "d",
            'È'..='Ë' | 'Ē' | 'Ĕ' | 'Ė' | 'Ę' | 'Ě' => "E",
            'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => "e",
            'Ĝ' | 'Ğ' | 'Ġ' | 'Ģ' => "G",
            'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
            'Ĥ' | 'Ħ' => "H",
            'ĥ' | 'ħ' => "h",
            'Ì'..='Ï' | 'Ĩ' | 'Ī' | 'Ĭ' | 'Į' | 'İ' => "I",
            'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => "i",
            'Ĵ' => "J",
            'ĵ' => "j",
            'Ķ' => "K",
            'ķ' => "k",
            'Ĺ' | 'Ļ' | 'Ľ' | 'Ŀ' | 'Ł' => "L",
            'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => "l",
            'Ñ' | 'Ń' | 'Ņ' | 'Ň' => "N",
            'ñ' | 'ń' | 'ņ' | 'ň' => "n",
            'Ò'..='Ö' | 'Ø' | 'Ō' | 'Ŏ' | 'Ő' => "O",
            'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => "o",
            'Œ' => "OE",
            'œ' => "oe",
            'Ŕ' | 'Ŗ' | 'Ř' => "R",
            'ŕ' | 'ŗ' | 'ř' => "r",
            'Ś' | 'Ŝ' | 'Ş' | 'Š' => "S",
            'ś' | 'ŝ' | 'ş' | 'š' => "s",
            'ß' => "ss",
            'Ţ' | 'Ť' | 'Ŧ' => "T",
            'ţ' | 'ť' | 'ŧ' => "t",
            'Þ' => "TH",
            'þ' => "th",
            'Ù'..='Ü' | 'Ũ' | 'Ū' | 'Ŭ' | 'Ů' | 'Ű' | 'Ų' => "U",
            'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => "u",
            'Ŵ' => "W",
            'ŵ' => "w",
            'Ý' | 'Ÿ' | 'Ŷ' => "Y",
            'ý' | 'ÿ' | 'ŷ' => "y",
            'Ź' | 'Ż' | 'Ž' => "Z",
            'ź' | 'ż' | 'ž' => "z",
            _ => "",
        };
        out.push_str(t);
    }
    out
}

/// The type Flysystem reports: libmagic's answer when it is conclusive, else League's
/// extension map (`FallbackMimeTypeDetector`). libmagic is approximated by the signatures of
/// common formats; `None` is PHP's `false` (no type found).
fn mime_type(path: &str, contents: &[u8]) -> Option<&'static str> {
    if let Some(t) = sniff(contents) {
        return Some(t);
    }
    let extension = match path.rsplit_once('/').map_or(path, |(_, n)| n).rsplit_once('.') {
        Some((_, e)) => e.to_ascii_lowercase(),
        None => String::new(),
    };
    extension_type(&extension)
}

/// libmagic's conclusive answers for common formats.
fn sniff(c: &[u8]) -> Option<&'static str> {
    let starts = |p: &[u8]| c.starts_with(p);
    if starts(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    if starts(b"\xFF\xD8\xFF") {
        return Some("image/jpeg");
    }
    if starts(b"GIF87a") || starts(b"GIF89a") {
        return Some("image/gif");
    }
    if c.len() >= 12 && &c[..4] == b"RIFF" && &c[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if starts(b"%PDF-") {
        return Some("application/pdf");
    }
    if starts(b"\x1f\x8b") {
        return Some("application/gzip");
    }
    let text = std::str::from_utf8(c).ok()?;
    let t = text.trim_start();
    let lower = t.get(..t.len().min(256)).unwrap_or_default().to_ascii_lowercase();
    if lower.starts_with("<?php") {
        return Some("text/x-php");
    }
    if lower.starts_with("<svg") || (lower.starts_with("<?xml") && lower.contains("<svg")) {
        return Some("image/svg+xml");
    }
    if lower.starts_with("<?xml") {
        return Some("text/xml");
    }
    if lower.starts_with("<!doctype html") || lower.starts_with("<html") {
        return Some("text/html");
    }
    if (t.starts_with('{') || t.starts_with('['))
        && serde_json::from_str::<serde_json::Value>(text).is_ok()
    {
        return Some("application/json");
    }
    None
}

/// League's `GeneratedExtensionToMimeTypeMap` (league/mime-type-detection 1.16), for common
/// extensions.
fn extension_type(extension: &str) -> Option<&'static str> {
    Some(match extension {
        "txt" => "text/plain",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" => "application/javascript",
        "mjs" => "text/javascript",
        "json" | "map" => "application/json",
        "jsonld" => "application/ld+json",
        "xml" => "application/xml",
        "csv" => "text/csv",
        "md" => "text/markdown",
        "yaml" | "yml" => "text/yaml",
        "rtf" => "text/rtf",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "heic" => "image/heic",
        "ico" => "image/x-icon",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "gz" => "application/gzip",
        "tar" => "application/x-tar",
        "wasm" => "application/wasm",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/x-wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "php" => "application/x-httpd-php",
        _ => return None,
    })
}

#[cfg(test)]
mod expires_tests {
    use super::*;

    /// `signatureHasNotExpired()` of Laravel 13.50 at the second 1700000000.
    #[test]
    fn a_signed_url_expires_once_and_in_digits() {
        for (query, valid) in [
            ("", true),
            ("a=1&&b", true),
            ("expires=1700000000", true),
            ("expires=1700000000&signature=x", true),
            ("expires=1699999999", false),
            ("expires=99999999999999999999", true),
            ("expires=1700000001&expires=1700000001", false),
            ("expires=1700000001&%65xpires=1700000001", false),
            ("expires[]=1700000001", false),
            ("expires[a]=1700000001&expires=1700000001", false),
            ("expires=", false),
            ("expires", false),
            ("expires=0", false),
            ("expires=%201700000001", false),
            ("expires=1700000001.5", false),
            ("expires=%2B1700000001", false),
            ("expires=never", false),
        ] {
            assert_eq!(expires_once(query, 1_700_000_000), valid, "{query}");
        }
    }
}
