
//! The differential test's replay shim (`cargo cognate diff`, docs/diff.md, "The contract a
//! candidate meets"): the Rust side of `Cognate\Diff\ActAs`, with the same switch and checks.
//!
//! It does nothing unless all of these hold when the app starts, so it never runs in a real
//! installation:
//!
//! 1. `COGNATE_DIFF_REPLAY` is exactly `1`;
//! 2. `APP_ENV` isn't empty and isn't `production`;
//! 3. the app's directory holds `.cognate-diff-replay`, a regular file (not a symlink) with a
//!    64-hex-digit `token`, `app` (this directory's real path) and `workspace` (a directory that
//!    contains it and holds `.cognate-diff-workdir`).
//!
//! Then a request that carries a replay or bridge header (`X-Cognate-Replay-*`, `X-Cognate-Bridge-*`;
//! never the connector's own) must come from a loopback peer (the TCP
//! peer, never a header), carry no forwarding header, and carry the marker's token in
//! `X-Cognate-Replay-Token` (compared in constant time), or it is answered `403` with
//! `X-Cognate-Replay-Diff-Error` and never reaches the app. The headers are removed before the app sees
//! the request. `X-Cognate-Replay-Act-As: <guard>:<id>` logs that user in for the request; on a path the
//! PHP app answers (`http_forward`), the replay goes on to PHP in the signed envelope instead,
//! where PHP's shim checks and applies it; on a session guard only PHP logs users in to (one the
//! generated code asks about through the bridge, `Auth::guard('x')`), it goes to PHP in the
//! bridge's signed body (`cognate::ReplayActAs`), where PHP's shim answers for that guard. `X-Cognate-Replay-Now` freezes the generated code's clock
//! (`src/clock.rs`) for that request only, as PHP's shim freezes Carbon's; laravel-rust's own clock
//! can't be moved by an application and stays on the system time.
//!
//! `X-Cognate-Replay-Config: <JSON object>` carries the config keys the recorded test changed before the
//! request (`config(['app.env' => 'demo'])`): the generated code's config reads see them for that
//! request only (a Tokio task-local value, like the clock), through [`config_overrides`] and
//! [`config_override`]. A secret key (`app.key`, `app.previous_keys`, a key whose last segment is
//! or ends with `password`, `secret`, `key`, `token`, ..., the same list as PHP's
//! `ReplayGuard::SECRET_CONFIG_NAMES`) refuses the whole request, like any failed check. The
//! recording carries the app's own paths as `{storage_path}` and `{base_path}` tokens, which take
//! this app's storage and base path; an absolute path in a value refuses the request.
//! `X-Cognate-Replay-Http-Fakes` (base64 of a JSON list) carries the answers the recording faked for the
//! request's outgoing HTTP client calls, in order: the generated client answers from them for
//! that request only and refuses any other call (`src/http_client.rs`), as PHP's shim installs
//! them with `Http::fake()` and `Http::preventStrayRequests()`. A replay copy never sends a
//! request to the network.
//!
//! `X-Cognate-Replay-Reconnect: 1` comes with the first request after the harness rebuilt the database
//! (`DROP DATABASE ... WITH (FORCE)` on PostgreSQL, which kills every open connection). The shim
//! then closes every pool of the database manager (`DatabaseManager::disconnect`, which also
//! drops the connections laravel-rust parks outside SQLx, `db/pools.rs` `Parking::close`), so the
//! request's queries open fresh connections to the new database.

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use laravel::axum::extract::ConnectInfo;
use laravel::http::{HeaderValue, Next, Request, Response, StatusCode, middleware};

use crate::php::Json;

const ACT_AS: &str = "x-cognate-replay-act-as";
const NOW: &str = "x-cognate-replay-now";
const CONFIG: &str = "x-cognate-replay-config";
const RECONNECT: &str = "x-cognate-replay-reconnect";
const HTTP_FAKES: &str = "x-cognate-replay-http-fakes";
const TOKEN: &str = "x-cognate-replay-token";
const ERROR: &str = "x-cognate-replay-diff-error";
const MARKER: &str = ".cognate-diff-replay";
/// The replay headers the harness sends and the bridge's own: a request that carries one of them
/// is a replay request, checked below, and they are removed before the app sees it. The
/// connector's headers (`x-cognate-route`, `x-cognate-nonce`, ...) aren't among them: they reach the
/// route check. Cognate's shared vectors (`headers`) pin both lists.
const REPLAY_HEADERS: &[&str] = &[
    "x-cognate-replay-config",
    "x-cognate-replay-now",
    "x-cognate-replay-http-fakes",
    "x-cognate-replay-act-as",
    "x-cognate-replay-acting-as",
    "x-cognate-replay-reconnect",
    "x-cognate-replay-token",
    "x-cognate-replay-diff-error",
    "x-cognate-replay-debug",
];
const BRIDGE_HEADERS: &[&str] = &[
    "x-cognate-bridge-signature",
    "x-cognate-bridge-nonce",
    "x-cognate-bridge-timestamp",
    "x-cognate-bridge-forward",
    "x-cognate-bridge-download",
    "x-cognate-bridge-schema",
    "x-cognate-bridge-callback-id",
];

/// Whether a (lowercase) header name is a replay or a bridge header.
fn replay_header(name: &str) -> bool {
    REPLAY_HEADERS.contains(&name) || BRIDGE_HEADERS.contains(&name)
}
const WORKDIR_MARKER: &str = ".cognate-diff-workdir";

/// The headers that say a proxy stands between the client and the app (PHP's
/// `ReplayGuard::FORWARDING_HEADERS`).
const FORWARDING: &[&str] = &[
    "forwarded",
    "x-forwarded-for",
    "x-forwarded-host",
    "x-forwarded-proto",
    "x-forwarded-port",
    "x-forwarded-prefix",
    "x-forwarded-server",
    "x-real-ip",
    "x-client-ip",
    "x-cluster-client-ip",
    "true-client-ip",
    "cf-connecting-ip",
    "fastly-client-ip",
    "x-original-forwarded-for",
    "via",
];

/// Config keys whose values are secrets, with everything under them (PHP's
/// `ReplayGuard::SECRET_CONFIG_KEYS`).
const SECRET_CONFIG_KEYS: &[&str] = &["app.key", "app.previous_keys"];

/// A key is secret, too, when its last segment that isn't a list index is one of these or ends
/// with one, in any letter case (PHP's `ReplayGuard::SECRET_CONFIG_NAMES`).
const SECRET_CONFIG_NAMES: &[&str] = &[
    "password",
    "passwords",
    "secret",
    "secrets",
    "key",
    "keys",
    "token",
    "tokens",
    "credentials",
    "passphrase",
    "dsn",
    "salt",
];

tokio::task_local! {
    static CONFIG_OVERRIDES: Arc<Vec<(String, serde_json::Value)>>;
}

/// Whether a config key holds a secret (PHP's `ReplayGuard::isSecretConfigKey`).
pub fn is_secret_config_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    if SECRET_CONFIG_KEYS
        .iter()
        .any(|secret| key == *secret || key.starts_with(&format!("{secret}.")))
    {
        return true;
    }
    let mut segments: Vec<&str> = key.split('.').collect();
    let mut last = segments.pop().unwrap_or_default();
    while !segments.is_empty() && !last.is_empty() && last.bytes().all(|b| b.is_ascii_digit()) {
        last = segments.pop().unwrap_or_default();
    }
    SECRET_CONFIG_NAMES.iter().any(|name| last.ends_with(name))
}

/// The first secret key a config value sets: the key, or a key inside an object or list value.
fn secret_config_key_in(key: &str, value: &serde_json::Value) -> Option<String> {
    if is_secret_config_key(key) {
        return Some(key.to_owned());
    }
    match value {
        serde_json::Value::Object(map) => map
            .iter()
            .find_map(|(inner, item)| secret_config_key_in(&format!("{key}.{inner}"), item)),
        serde_json::Value::Array(items) => items
            .iter()
            .enumerate()
            .find_map(|(i, item)| secret_config_key_in(&format!("{key}.{i}"), item)),
        _ => None,
    }
}

/// A JSON object's entries in their order (`config([...])` applies them in order).
struct OrderedEntries(Vec<(String, serde_json::Value)>);

impl<'de> serde::Deserialize<'de> for OrderedEntries {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Entries;
        impl<'de> serde::de::Visitor<'de> for Entries {
            type Value = OrderedEntries;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a JSON object of config keys")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<OrderedEntries, A::Error> {
                let mut out = Vec::new();
                while let Some((key, value)) = map.next_entry::<String, serde_json::Value>()? {
                    out.push((key, value));
                }
                Ok(OrderedEntries(out))
            }
        }
        deserializer.deserialize_map(Entries)
    }
}

/// A recorded config value's path in the recording copy's storage directory starts with this
/// token instead (PHP's `ReplayGuard::STORAGE_PATH_TOKEN`); this app puts its own back.
const STORAGE_PATH_TOKEN: &str = "{storage_path}";

/// The same for a path elsewhere in the recording copy's base path (`ReplayGuard::BASE_PATH_TOKEN`).
const BASE_PATH_TOKEN: &str = "{base_path}";

/// Whether a string is an absolute file system path (PHP's `ReplayGuard::isAbsolutePath`): a
/// drive-letter path, or a string that starts with `/` and whose first segment is a directory at
/// the file system's root (`/tmp/x`). A URL path (`/`, `/api/v1`, `//cdn.test/x`) isn't one.
fn is_absolute_path(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'\\' | b'/') {
        return true;
    }
    let Some(rest) = value.strip_prefix('/') else {
        return false;
    };
    let first = rest.split('/').next().unwrap_or_default();
    !first.is_empty()
        && first != "."
        && first != ".."
        && !first.contains(['\0', '\\'])
        && std::path::Path::new("/").join(first).is_dir()
}

/// The first key (dot path, under `key`) whose string value is an absolute path: a replayed config
/// value reaches the app's own paths only through the tokens.
fn absolute_path_in(key: &str, value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) if is_absolute_path(text) => Some(key.to_owned()),
        serde_json::Value::Object(map) => map
            .iter()
            .find_map(|(inner, item)| absolute_path_in(&format!("{key}.{inner}"), item)),
        serde_json::Value::Array(items) => items
            .iter()
            .enumerate()
            .find_map(|(i, item)| absolute_path_in(&format!("{key}.{i}"), item)),
        _ => None,
    }
}

/// Whether a config value holds a path token anywhere.
fn has_path_token(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::String(text) => text.starts_with(STORAGE_PATH_TOKEN) || text.starts_with(BASE_PATH_TOKEN),
        serde_json::Value::Object(map) => map.values().any(has_path_token),
        serde_json::Value::Array(items) => items.iter().any(has_path_token),
        _ => false,
    }
}

/// A replayed config value with this app's own paths in place of the tokens (PHP's
/// `ReplayGuard::localConfigValue`).
fn local_config_value(value: serde_json::Value, storage: &str, base: &str) -> serde_json::Value {
    match value {
        serde_json::Value::String(text) => {
            for (token, root) in [(STORAGE_PATH_TOKEN, storage), (BASE_PATH_TOKEN, base)] {
                if let Some(rest) = text.strip_prefix(token) {
                    return serde_json::Value::String(format!("{}{rest}", root.trim_end_matches(['/', '\\'])));
                }
            }
            serde_json::Value::String(text)
        }
        serde_json::Value::Object(map) => serde_json::Value::Object(
            map.into_iter()
                .map(|(key, item)| (key, local_config_value(item, storage, base)))
                .collect(),
        ),
        serde_json::Value::Array(items) => serde_json::Value::Array(
            items.into_iter().map(|item| local_config_value(item, storage, base)).collect(),
        ),
        other => other,
    }
}

/// The app's base path, as the generated code derives it (`laravel::config().app.base_path`, made
/// absolute); its storage path is `storage` in it, as laravel-rust's `App::storage_path` puts it.
fn app_base_path() -> String {
    let configured = laravel::config().app.base_path.clone();
    std::fs::canonicalize(&configured)
        .unwrap_or(configured)
        .to_string_lossy()
        .into_owned()
}

/// `X-Cognate-Replay-Config`, as PHP's `ReplayGuard::parseConfig` reads it: a JSON object of dot keys
/// (no empty segment, no whitespace) and values. A secret key, or an absolute path (the recording
/// carries the app's own paths only as tokens), refuses the request.
fn parse_config(text: &str) -> Result<Vec<(String, serde_json::Value)>, String> {
    let entries = match serde_json::from_str::<serde_json::Value>(text) {
        Err(_) => return Err("X-Cognate-Replay-Config is not JSON".to_owned()),
        Ok(serde_json::Value::Object(_)) => serde_json::from_str::<OrderedEntries>(text)
            .map_err(|_| "X-Cognate-Replay-Config is not JSON".to_owned())?
            .0,
        Ok(serde_json::Value::Array(items)) if items.is_empty() => Vec::new(),
        Ok(_) => return Err("X-Cognate-Replay-Config must be a JSON object of config keys".to_owned()),
    };
    for (key, value) in &entries {
        let whitespace = |c: char| matches!(c, ' ' | '\t' | '\n' | '\x0B' | '\x0C' | '\r');
        if key.split('.').any(|segment| segment.is_empty() || segment.contains(whitespace)) {
            return Err(format!(
                "X-Cognate-Replay-Config has a malformed config key: {}",
                serde_json::Value::String(key.clone())
            ));
        }
        if let Some(secret) = secret_config_key_in(key, value) {
            return Err(format!("X-Cognate-Replay-Config may not set the secret config key {secret}"));
        }
        if let Some(path) = absolute_path_in(key, value) {
            return Err(format!(
                "X-Cognate-Replay-Config may not set {path} to an absolute path: only the app's own paths, as {STORAGE_PATH_TOKEN} or {BASE_PATH_TOKEN}"
            ));
        }
    }
    Ok(entries)
}

/// Runs `future` with the config keys a replayed request's test changed, this app's own storage
/// and base path in place of the `{storage_path}` and `{base_path}` tokens. Only the replay shim
/// calls it, after its checks.
pub async fn with_config<F: std::future::Future>(
    overrides: Vec<(String, serde_json::Value)>,
    future: F,
) -> F::Output {
    let overrides = if overrides.iter().any(|(_, value)| has_path_token(value)) {
        let base = app_base_path();
        let storage = format!("{}/storage", base.trim_end_matches(['/', '\\']));
        overrides
            .into_iter()
            .map(|(key, value)| (key, local_config_value(value, &storage, &base)))
            .collect()
    } else {
        overrides
    };
    CONFIG_OVERRIDES.scope(Arc::new(overrides), future).await
}

/// The config keys the replayed request's test changed (`X-Cognate-Replay-Config`), in the order PHP
/// applies them; empty outside a replayed request.
pub fn config_overrides() -> Vec<(String, serde_json::Value)> {
    CONFIG_OVERRIDES
        .try_with(|overrides| overrides.as_ref().clone())
        .unwrap_or_default()
}

/// `config($key)` as the replayed request's overrides set it: the value of an overridden key, or
/// what an overridden parent holds for it (`null` when the parent has no such key, as PHP's
/// `config()` reads it). `None` when no override covers the key.
pub fn config_override(key: &str) -> Option<serde_json::Value> {
    CONFIG_OVERRIDES
        .try_with(|overrides| {
            let mut found = None;
            for (overridden, value) in overrides.iter() {
                if overridden == key {
                    found = Some(value.clone());
                } else if let Some(rest) = key
                    .strip_prefix(overridden.as_str())
                    .and_then(|rest| rest.strip_prefix('.'))
                {
                    let mut current = Some(value);
                    for part in rest.split('.') {
                        current = current.and_then(|v| match v {
                            serde_json::Value::Object(map) => map.get(part),
                            serde_json::Value::Array(items) => {
                                part.parse::<usize>().ok().and_then(|i| items.get(i))
                            }
                            _ => None,
                        });
                    }
                    found = Some(current.cloned().unwrap_or(serde_json::Value::Null));
                }
            }
            found
        })
        .ok()
        .flatten()
}

/// The marker's token when this process is a replay copy, read once.
fn token() -> Option<&'static str> {
    static TOKEN_OF: OnceLock<Option<String>> = OnceLock::new();
    TOKEN_OF.get_or_init(replay_token).as_deref()
}

fn replay_token() -> Option<String> {
    if std::env::var("COGNATE_DIFF_REPLAY").ok().as_deref() != Some("1") {
        return None;
    }
    let env = std::env::var("APP_ENV").unwrap_or_default();
    if env.is_empty() || env == "production" {
        return None;
    }
    let base = std::env::current_dir().ok()?.canonicalize().ok()?;
    let file = base.join(MARKER);
    let meta = std::fs::symlink_metadata(&file).ok()?;
    if !meta.file_type().is_file() {
        return None;
    }
    let data: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).ok()?).ok()?;
    let token = data["token"].as_str()?;
    if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return None;
    }
    if PathBuf::from(data["app"].as_str()?).canonicalize().ok()? != base {
        return None;
    }
    let workspace = PathBuf::from(data["workspace"].as_str()?).canonicalize().ok()?;
    if !workspace.join(WORKDIR_MARKER).is_file() || workspace == base || !base.starts_with(&workspace) {
        return None;
    }
    Some(token.to_owned())
}

/// Whether this process is a replay copy (the marker and the switch hold): its outgoing HTTP
/// requests never reach the network.
pub fn is_replay_copy() -> bool {
    token().is_some()
}

/// Standard base64 (with or without padding), as PHP's `base64_encode` writes it.
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut acc = 0u32;
    let mut bits = 0;
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// An `X-Cognate-Replay-Http-Fakes` value: base64 of a JSON list of at most 100 plain answers
/// (`{"method", "url", "status", "headers", "body"}` or `{"method", "url",
/// "connection_failed"}`), at most 256 KiB, as PHP's `ReplayGuard::decodeHttpFakes` accepts.
fn http_fakes(text: &str) -> Option<serde_json::Value> {
    if text.len() > 262_144 {
        return None;
    }
    let value: serde_json::Value = serde_json::from_slice(&base64_decode(text.trim())?).ok()?;
    let list = value.as_array()?;
    let keys = ["method", "url", "status", "headers", "body", "connection_failed"];
    let plain = |f: &serde_json::Value| {
        f.as_object().is_some_and(|o| {
            o.keys().all(|k| keys.contains(&k.as_str()))
                && o.get("method")
                    .and_then(|m| m.as_str())
                    .is_some_and(|m| (1..=16).contains(&m.len()) && m.bytes().all(|b| b.is_ascii_alphabetic()))
                && o.get("url").is_some_and(serde_json::Value::is_string)
        })
    };
    (list.len() <= 100 && list.iter().all(plain)).then_some(value)
}

fn loopback(ip: IpAddr) -> bool {
    ip.to_canonical().is_loopback()
}

/// Compares two strings in time that depends only on their lengths.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

fn refuse(reason: &str) -> laravel::Result<Response> {
    let body = serde_json::json!({ "error": format!("cognate-diff replay refused: {reason}") });
    let mut response = Response::new(Json(body)).with_status(StatusCode::FORBIDDEN);
    if let Ok(value) = HeaderValue::from_str(reason) {
        response.headers_mut().insert(ERROR, value);
    }
    Ok(response)
}

fn header(headers: &laravel::http::HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

/// What a request that passed the replay checks asks for.
#[derive(Debug, PartialEq)]
struct Replay {
    acting: Option<String>,
    now: Option<String>,
    /// `X-Cognate-Replay-Config`: the config keys the test changed, in order.
    config: Vec<(String, serde_json::Value)>,
    /// The recorded answers of the request's outgoing HTTP client calls.
    http: Option<serde_json::Value>,
    /// `X-Cognate-Replay-Http-Fakes` and `X-Cognate-Replay-Config` as they came, for a forwarded path: PHP's own
    /// shim parses them there.
    http_raw: Option<String>,
    config_raw: Option<String>,
    reconnect: bool,
    token: String,
    /// The replay and bridge headers to remove before the app sees the request.
    ours: Vec<String>,
}

/// The replay checks, given the marker's token (`None`: not a replay copy). `Ok(None)`: the
/// request goes on untouched (no replay copy, or no replay or bridge header); outside a replay copy
/// every replay header, `X-Cognate-Replay-Now` included, is ignored. `Err`: refused.
fn check(
    expected: Option<&str>,
    peer: Option<IpAddr>,
    headers: &laravel::http::HeaderMap,
) -> Result<Option<Replay>, String> {
    let Some(expected) = expected else {
        return Ok(None);
    };
    let ours: Vec<String> = headers
        .keys()
        .map(|name| name.as_str().to_owned())
        .filter(|name| replay_header(name))
        .collect();
    if ours.is_empty() {
        return Ok(None);
    }
    if !peer.is_some_and(loopback) {
        return Err("the request did not come from a loopback address".to_owned());
    }
    if let Some(name) = FORWARDING.iter().find(|name| headers.contains_key(**name)) {
        return Err(format!("the request carries a forwarding header ({name})"));
    }
    let given = header(headers, TOKEN).unwrap_or_default();
    if given.is_empty() || !same(expected, &given) {
        return Err("the replay token is missing or wrong".to_owned());
    }
    let now = header(headers, NOW).filter(|value| !value.is_empty());
    if let Some(text) = &now
        && crate::clock::parse(text).is_none()
    {
        return Err(format!("X-Cognate-Replay-Now is not a date: {text}"));
    }
    let config = match header(headers, CONFIG).filter(|value| !value.is_empty()) {
        Some(text) => parse_config(&text)?,
        None => Vec::new(),
    };
    let http_raw = header(headers, HTTP_FAKES).filter(|value| !value.is_empty());
    let http = match &http_raw {
        None => None,
        Some(text) => match http_fakes(text) {
            Some(list) => Some(list),
            None => return Err("X-Cognate-Replay-Http-Fakes is not base64 of a JSON list".to_owned()),
        },
    };
    Ok(Some(Replay {
        acting: header(headers, ACT_AS).filter(|value| !value.is_empty()),
        now,
        config,
        http,
        http_raw,
        config_raw: header(headers, CONFIG).filter(|value| !value.is_empty()),
        reconnect: header(headers, RECONNECT).as_deref() == Some("1"),
        token: given,
        ours,
    }))
}

/// The replay shim; prepended to the global middleware in `src/app.rs`.
#[middleware]
pub async fn replay(request: Request, next: Next) -> laravel::Result<Response> {
    let mut http = request.into_http();
    let peer = http
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|info| info.0.ip());
    let checked = match check(token(), peer, http.headers()) {
        Ok(Some(checked)) => checked,
        Ok(None) => return Ok(next.run(Request::from_http(http)).await),
        Err(reason) => return refuse(&reason),
    };
    for name in &checked.ours {
        http.headers_mut().remove(name.as_str());
    }
    if checked.reconnect {
        let manager = laravel::db::manager();
        for name in manager.connection_names() {
            manager.disconnect(&name);
        }
    }
    // `Carbon::setTestNow()` for this request only: the generated code's clock (src/clock.rs).
    let frozen = checked.now.as_deref().and_then(crate::clock::parse);

    if forwarded(http.uri().path()) {
        forward_replay(
            http.extensions_mut(),
            checked.acting,
            checked.now,
            checked.token,
            checked.http_raw,
            checked.config_raw,
        );
    } else if let Some(value) = checked.acting {
        let Some((guard, id)) = value.split_once(':').filter(|(g, i)| !g.is_empty() && !i.is_empty()) else {
            return refuse("X-Cognate-Replay-Act-As must be <guard>:<id>");
        };
        // A guard only the PHP app logs users in to: PHP's shim answers for it, through the
        // bridge's signed body (`cognate::ReplayActAs`, src/bridge.rs `php_user_on`).
        if !bridged_act_as(http.extensions_mut(), guard, &value, &checked.token) {
            if !GUARDS.contains(&guard) {
                return refuse(&format!("unknown guard {guard}"));
            }
            if let Err(reason) = act_as(http.extensions_mut(), id).await {
                return refuse(&reason);
            }
        }
    }

    // `config([...])` of the recorded test and the recorded answers of its HTTP client calls,
    // for this request only (none given: an empty list, so any call is refused).
    // The clock, configuration and HTTP replay scopes nest on the worker stack.
    // Carry a pointer across each scope, even for a large request.
    let run = Box::pin(with_config(
        checked.config,
        Box::pin(replay_http(checked.http, Box::pin(next.run(Request::from_http(http))))),
    ));
    Ok(match frozen {
        Some(at) => crate::clock::frozen(at, run).await,
        None => run.await,
    })
}

#[cfg(test)]
mod gate_tests {
    use super::*;

    const TOKEN_VALUE: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn headers(pairs: &[(&'static str, &str)]) -> laravel::http::HeaderMap {
        let mut map = laravel::http::HeaderMap::new();
        for (name, value) in pairs {
            map.insert(*name, HeaderValue::from_str(value).unwrap());
        }
        map
    }

    fn local() -> Option<IpAddr> {
        Some(IpAddr::from([127, 0, 0, 1]))
    }

    #[test]
    fn a_replayed_request_freezes_the_clock() {
        let h = headers(&[(TOKEN, TOKEN_VALUE), (NOW, "2026-12-02T09:41:12.000000+00:00")]);
        let checked = check(Some(TOKEN_VALUE), local(), &h).unwrap().unwrap();
        assert_eq!(checked.now.as_deref(), Some("2026-12-02T09:41:12.000000+00:00"));
    }

    #[test]
    fn outside_a_replay_copy_x_cognate_now_is_ignored() {
        let h = headers(&[(TOKEN, TOKEN_VALUE), (NOW, "2026-12-02T09:41:12+00:00")]);
        assert_eq!(check(None, local(), &h), Ok(None));
    }

    #[test]
    fn a_replayed_request_carries_the_config_its_test_changed() {
        let h = headers(&[(TOKEN, TOKEN_VALUE), (CONFIG, r#"{"app.env":"demo","app":{"debug":true},"features.flags":["a"]}"#)]);
        let checked = check(Some(TOKEN_VALUE), local(), &h).unwrap().unwrap();
        assert_eq!(
            checked.config,
            vec![
                ("app.env".to_owned(), serde_json::json!("demo")),
                ("app".to_owned(), serde_json::json!({"debug": true})),
                ("features.flags".to_owned(), serde_json::json!(["a"])),
            ]
        );
    }

    #[test]
    fn outside_a_replay_copy_x_cognate_config_is_ignored() {
        let h = headers(&[(TOKEN, TOKEN_VALUE), (CONFIG, r#"{"app.env":"demo"}"#)]);
        assert_eq!(check(None, local(), &h), Ok(None));
    }

    #[test]
    fn a_secret_or_malformed_config_key_refuses_the_request() {
        for bad in [
            r#"{"app.key":"base64:x"}"#,
            r#"{"APP.KEY":"x"}"#,
            r#"{"app.previous_keys":[]}"#,
            r#"{"database.connections.pgsql.password":"x"}"#,
            r#"{"services.billing":{"enabled":true,"webhook_secret":"x"}}"#,
            r#"{"services.maps.api_key":"x"}"#,
            r#"{"services.x.tokens":["a"]}"#,
            r#"{"sentry.dsn":"x"}"#,
            r#"{"services.cloud.credentials":{}}"#,
            r#"{"app..env":1}"#,
            r#"{"app env":1}"#,
            r#"{"":1}"#,
            r#"["app.env"]"#,
            "not json",
        ] {
            let h = headers(&[(TOKEN, TOKEN_VALUE), (CONFIG, bad)]);
            assert!(check(Some(TOKEN_VALUE), local(), &h).is_err(), "{bad}");
        }
        for plain in ["app.env", "app.debug", "auth.password_timeout", "auth.passwords.users.expire", "services.x.tokens_enabled"] {
            assert!(!is_secret_config_key(plain), "{plain}");
        }
        // Without the token the request is refused before its config is read.
        let h = headers(&[(CONFIG, r#"{"app.env":"demo"}"#)]);
        assert!(check(Some(TOKEN_VALUE), local(), &h).is_err());
    }

    #[test]
    fn a_path_in_the_config_travels_only_as_a_token() {
        // An absolute path is refused, wherever it sits in the value; a URL path is plain data.
        for bad in [
            r#"{"view.compiled":"/tmp/views"}"#,
            r#"{"filesystems.disks":{"backups":{"root":"/tmp/backups"}}}"#,
            r#"{"logging.paths":["x","/tmp/app.log"]}"#,
            r#"{"cache.stores.file.path":"C:\\cache"}"#,
        ] {
            let h = headers(&[(TOKEN, TOKEN_VALUE), (CONFIG, bad)]);
            let reason = check(Some(TOKEN_VALUE), local(), &h).unwrap_err();
            assert!(reason.contains("absolute path"), "{bad}: {reason}");
        }
        for plain in ["/", "/cognate-no-such-root-dir/v1", "//cdn.test/a.css", "relative/path", "{storage_path}/x"] {
            assert!(!is_absolute_path(plain), "{plain}");
        }
        let h = headers(&[(TOKEN, TOKEN_VALUE), (CONFIG, r#"{"session.path":"/","filesystems.disks.local.root":"{storage_path}/shop-7/app/"}"#)]);
        assert!(check(Some(TOKEN_VALUE), local(), &h).is_ok());
        // Each token takes this app's own path.
        let value = serde_json::json!({
            "root": "{storage_path}/shop-7/app/",
            "views": ["{base_path}/resources/views", "{base_path}"],
            "url": "https://x.test/{base_path}",
            "n": 3,
        });
        assert!(has_path_token(&value));
        assert_eq!(
            local_config_value(value, "/srv/app/storage/", "/srv/app"),
            serde_json::json!({
                "root": "/srv/app/storage/shop-7/app/",
                "views": ["/srv/app/resources/views", "/srv/app"],
                "url": "https://x.test/{base_path}",
                "n": 3,
            })
        );
        assert!(!has_path_token(&serde_json::json!({"env": "demo", "list": [1, "x"]})));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_config_overrides_stay_in_their_own_request() {
        let demo = vec![("app.env".to_owned(), serde_json::json!("demo"))];
        let local_env = vec![
            ("app".to_owned(), serde_json::json!({"env": "local"})),
            ("app.debug".to_owned(), serde_json::json!(true)),
        ];
        let first = tokio::spawn(with_config(demo, async {
            for _ in 0..50 {
                assert_eq!(config_override("app.env"), Some(serde_json::json!("demo")));
                assert_eq!(config_override("app.debug"), None);
                tokio::task::yield_now().await;
            }
            config_overrides().len()
        }));
        let second = tokio::spawn(with_config(local_env, async {
            for _ in 0..50 {
                assert_eq!(config_override("app.env"), Some(serde_json::json!("local")));
                assert_eq!(config_override("app.debug"), Some(serde_json::json!(true)));
                assert_eq!(config_override("app.name"), Some(serde_json::Value::Null));
                tokio::task::yield_now().await;
            }
            config_overrides().len()
        }));
        assert_eq!(first.await.unwrap(), 1);
        assert_eq!(second.await.unwrap(), 2);
        // Outside a replayed request: no override.
        assert_eq!(config_override("app.env"), None);
        assert!(config_overrides().is_empty());
    }

    #[test]
    fn a_request_that_fails_a_check_is_refused_and_never_frozen() {
        let now = (NOW, "2026-12-02T09:41:12+00:00");
        let wrong = headers(&[(TOKEN, &"f".repeat(64)), now]);
        assert!(check(Some(TOKEN_VALUE), local(), &wrong).is_err());
        let missing = headers(&[now]);
        assert!(check(Some(TOKEN_VALUE), local(), &missing).is_err());
        let ok = headers(&[(TOKEN, TOKEN_VALUE), now]);
        assert!(check(Some(TOKEN_VALUE), Some(IpAddr::from([10, 0, 0, 9])), &ok).is_err());
        assert!(check(Some(TOKEN_VALUE), None, &ok).is_err());
        let proxied = headers(&[(TOKEN, TOKEN_VALUE), now, ("x-forwarded-for", "127.0.0.1")]);
        assert!(check(Some(TOKEN_VALUE), local(), &proxied).is_err());
        let bad = headers(&[(TOKEN, TOKEN_VALUE), (NOW, "yesterday")]);
        assert!(check(Some(TOKEN_VALUE), local(), &bad).is_err());
    }

    #[test]
    fn a_replayed_request_carries_its_recorded_http_answers() {
        // base64 of `[{"method":"POST","url":"https://x.test/","status":204}]`
        let fakes = "W3sibWV0aG9kIjoiUE9TVCIsInVybCI6Imh0dHBzOi8veC50ZXN0LyIsInN0YXR1cyI6MjA0fV0=";
        let h = headers(&[(TOKEN, TOKEN_VALUE), (HTTP_FAKES, fakes)]);
        let checked = check(Some(TOKEN_VALUE), local(), &h).unwrap().unwrap();
        assert_eq!(
            checked.http,
            Some(serde_json::json!([{ "method": "POST", "url": "https://x.test/", "status": 204 }]))
        );
        let not_a_list = headers(&[(TOKEN, TOKEN_VALUE), (HTTP_FAKES, "e30=")]);
        assert!(check(Some(TOKEN_VALUE), local(), &not_a_list).is_err());
        let not_base64 = headers(&[(TOKEN, TOKEN_VALUE), (HTTP_FAKES, "not base64!")]);
        assert!(check(Some(TOKEN_VALUE), local(), &not_base64).is_err());
        // Outside a replay copy the header is ignored like every replay header.
        assert_eq!(check(None, local(), &h), Ok(None));
        assert!(!is_replay_copy());
    }

    /// Only the replay and the bridge headers make a request a replay request: a connector
    /// header goes on untouched (here from a non-loopback peer, which a replay request isn't
    /// allowed to be), each replay or bridge header is checked (and refused from there).
    #[test]
    fn only_the_replay_and_bridge_headers_make_a_replay_request() {
        let peer = Some(IpAddr::from([10, 0, 0, 9]));
        for name in [
            "x-cognate-route",
            "x-cognate-nonce",
            "x-cognate-replayable",
            "x-cognate-directive",
            "x-cognate-directive-signature",
            "x-cognate-served-by",
        ] {
            let h = headers(&[(name, "x")]);
            assert!(matches!(check(Some(TOKEN_VALUE), peer, &h), Ok(None)), "{name}");
        }
        for name in REPLAY_HEADERS.iter().chain(BRIDGE_HEADERS).copied() {
            let h = headers(&[(name, "x")]);
            assert!(check(Some(TOKEN_VALUE), peer, &h).is_err(), "{name}");
        }
    }
}
