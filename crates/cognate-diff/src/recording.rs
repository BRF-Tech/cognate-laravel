//! Reading a recording written by `php/bin/cognate-diff record` (schema `cognate.diff-recording/1`).
//!
//! ```text
//! <dir>/requests.jsonl        one line per request ({"type": "request"}) and per finished test ({"type": "test"})
//! <dir>/snapshots/<sha>.json  database snapshots, content-addressed
//! <dir>/blobs/<sha>           multipart bodies
//! <dir>/ddl/<sha>.sql         PostgreSQL schema dumps (experimental)
//! <dir>/context.json          morph map, session cookie name, app environment, guards
//! <dir>/manifest.json         what was recorded, how, and the work copy's path
//! ```

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::{Error, Result, io_error};

pub const SCHEMA: &str = "cognate.diff-recording/1";

/// PHP encodes an empty associative array as `[]`; read it as an empty map.
pub fn map_or_empty_list<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    let value = Value::deserialize(deserializer)?;
    match value {
        Value::Null => Ok(T::default()),
        Value::Array(ref a) if a.is_empty() => Ok(T::default()),
        other => serde_json::from_value(other).map_err(serde::de::Error::custom),
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Context {
    #[serde(default)]
    pub laravel: Option<String>,
    #[serde(default)]
    pub app_env: Option<String>,
    #[serde(default)]
    pub session_cookie: Option<String>,
    #[serde(default, deserialize_with = "map_or_empty_list")]
    pub morph_map: BTreeMap<String, String>,
    #[serde(default)]
    pub db_connection: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Identity {
    pub guard: String,
    pub id: Value,
    #[serde(default)]
    pub class: Option<String>,
    #[serde(default)]
    pub exists: Option<bool>,
}

impl Identity {
    /// The `X-Cognate-Replay-Act-As` value: `<guard>:<id>`.
    pub fn header(&self) -> String {
        let id = match &self.id {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        format!("{}:{id}", self.guard)
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Bytes {
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub base64: Option<String>,
}

impl Bytes {
    pub fn decode(&self) -> Vec<u8> {
        if let Some(text) = &self.text {
            return text.as_bytes().to_vec();
        }
        self.base64
            .as_deref()
            .and_then(|b| base64::engine::general_purpose::STANDARD.decode(b).ok())
            .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct RecordedBody {
    pub kind: String,
    #[serde(default)]
    pub content_type: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub base64: Option<String>,
    #[serde(default)]
    pub blob: Option<String>,
    #[serde(default)]
    pub files: Vec<Value>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RouteInfo {
    #[serde(default)]
    pub uri: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub action: Option<String>,
}

/// An exception a recorded response carries: its class, message, file and line, and the
/// exceptions it wraps. Older recordings hold the class only, as a string.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecordedException {
    pub class: String,
    pub message: Option<String>,
    pub file: Option<String>,
    pub line: Option<u64>,
    pub previous: Vec<RecordedException>,
}

impl<'de> Deserialize<'de> for RecordedException {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        Ok(Self::from_value(&Value::deserialize(deserializer)?))
    }
}

impl RecordedException {
    fn from_value(v: &Value) -> Self {
        if let Some(class) = v.as_str() {
            return Self {
                class: class.to_owned(),
                ..Self::default()
            };
        }
        Self {
            class: v
                .get("class")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            message: v.get("message").and_then(Value::as_str).map(str::to_owned),
            file: v.get("file").and_then(Value::as_str).map(str::to_owned),
            line: v.get("line").and_then(Value::as_u64),
            previous: v
                .get("previous")
                .and_then(Value::as_array)
                .map(|list| list.iter().map(Self::from_value).collect())
                .unwrap_or_default(),
        }
    }
}

/// A JSON object's entries in their order (PHP's `[]` for an empty one too).
fn ordered_entries<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Vec<(String, Value)>, D::Error> {
    struct Entries;
    impl<'de> serde::de::Visitor<'de> for Entries {
        type Value = Vec<(String, Value)>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a JSON object")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut out = Vec::new();
            while let Some(entry) = map.next_entry::<String, Value>()? {
                out.push(entry);
            }
            Ok(out)
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            if seq.next_element::<Value>()?.is_some() {
                return Err(serde::de::Error::custom(
                    "a list where an object was expected",
                ));
            }
            Ok(Vec::new())
        }
        fn visit_unit<E: serde::de::Error>(self) -> std::result::Result<Self::Value, E> {
            Ok(Vec::new())
        }
    }
    deserializer.deserialize_any(Entries)
}

/// The config keys the test changed before the request, since the app booted (`config`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct RecordedConfig {
    /// Dot key => the value the request saw, in the recorded order: replayed as
    /// `X-Cognate-Replay-Config`, which applies them in that order.
    #[serde(default, deserialize_with = "ordered_entries")]
    pub set: Vec<(String, Value)>,
    /// Secret keys, by name only: the request can't be replayed with them.
    #[serde(default)]
    pub secret: Vec<String>,
    /// `database.*` keys: the harness sets every target's database itself.
    #[serde(default)]
    pub dropped: Vec<String>,
    /// Keys whose value wasn't plain data.
    #[serde(default)]
    pub unreplayable: Vec<String>,
    /// Keys whose value held an absolute path outside the app's storage and base path (a path of
    /// the recording machine), by name only. Paths inside them are in `set` as `{storage_path}`
    /// and `{base_path}` tokens, which each target resolves to its own.
    #[serde(default)]
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RecordedResponse {
    #[serde(default)]
    pub status: Option<u16>,
    #[serde(default, deserialize_with = "map_or_empty_list")]
    pub headers: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub body: Option<Bytes>,
    #[serde(default)]
    pub streamed: bool,
    #[serde(default)]
    pub route: Option<RouteInfo>,
    /// The exception the app's handler rendered into the response (or that left the app).
    #[serde(default)]
    pub exception: Option<RecordedException>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RecordedRequest {
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub test: Option<String>,
    #[serde(default)]
    pub test_seq: Option<u64>,
    /// The test's file, as PHPUnit names it.
    #[serde(default)]
    pub test_file: Option<String>,
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub uri: String,
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default, deserialize_with = "map_or_empty_list")]
    pub headers: BTreeMap<String, Vec<String>>,
    /// Cookie values as the app received them (strings; PHP array cookies are left out of the replay).
    #[serde(default, deserialize_with = "map_or_empty_list")]
    pub cookies: BTreeMap<String, Value>,
    #[serde(default)]
    pub body: Option<RecordedBody>,
    #[serde(default)]
    pub auth: Option<Identity>,
    #[serde(default)]
    pub now: Option<String>,
    #[serde(default)]
    pub snapshot: Option<String>,
    #[serde(default)]
    pub snapshot_error: Option<String>,
    #[serde(default)]
    pub db_driver: Option<String>,
    #[serde(default)]
    pub recorder_error: Option<String>,
    /// `smoke` for a request `cognate-diff record --smoke` made (a GET no test made); absent for
    /// a test's request.
    #[serde(default)]
    pub source: Option<String>,
    /// The config keys the test changed before the request.
    #[serde(default)]
    pub config: Option<RecordedConfig>,
    #[serde(default)]
    pub response: Option<RecordedResponse>,
    /// The HTTP client calls the request made and what answered them (faked or real): method,
    /// URL, status, headers and body, or `connection_failed`. A replay answers the same calls
    /// with them (`X-Cognate-Replay-Http-Fakes`).
    #[serde(default)]
    pub http_client: Vec<Value>,
}

impl RecordedRequest {
    /// The `X-Cognate-Replay-Http-Fakes` value: base64 of the JSON list of answers (method, URL and the
    /// response or the failed connection), or `None` when the request made no call.
    pub fn http_fakes_header(&self) -> Option<String> {
        if self.http_client.is_empty() {
            return None;
        }
        let answers: Vec<Value> = self
            .http_client
            .iter()
            .map(|call| {
                let mut a = serde_json::Map::new();
                for key in [
                    "method",
                    "url",
                    "status",
                    "headers",
                    "body",
                    "connection_failed",
                ] {
                    if let Some(v) = call.get(key) {
                        a.insert(key.to_owned(), v.clone());
                    }
                }
                Value::Object(a)
            })
            .collect();
        let json = serde_json::to_vec(&Value::Array(answers)).ok()?;
        Some(base64::engine::general_purpose::STANDARD.encode(json))
    }
}

impl RecordedRequest {
    /// `METHOD route-uri` (`GET posts/{post}`), or the path with numeric segments as `{n}`.
    pub fn route_key(&self) -> String {
        if let Some(uri) = self
            .response
            .as_ref()
            .and_then(|r| r.route.as_ref())
            .and_then(|r| r.uri.as_deref())
        {
            return format!(
                "{} {}",
                self.method,
                root_as_slash(uri.trim_start_matches('/'))
            );
        }
        let path = self.uri.split('?').next().unwrap_or("");
        let generic: Vec<&str> = path
            .trim_start_matches('/')
            .split('/')
            .map(|s| {
                if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
                    "{n}"
                } else {
                    s
                }
            })
            .collect();
        format!("{} {}", self.method, root_as_slash(&generic.join("/")))
    }

    /// Why this request can't be replayed, if it can't.
    pub fn unreplayable(&self) -> Option<String> {
        if let Some(e) = &self.recorder_error {
            return Some(format!("the recorder failed on this request: {e}"));
        }
        if self.method.is_empty() || !self.uri.starts_with('/') {
            return Some("no method or URI recorded".to_owned());
        }
        if let Some(auth) = &self.auth
            && auth.exists == Some(false)
        {
            return Some(format!(
                "the test acted as a user that was never saved ({}); ActAs loads users from the database",
                auth.header()
            ));
        }
        if let Some(body) = &self.body
            && body
                .files
                .iter()
                .any(|f| f.get("readable") == Some(&Value::Bool(false)))
        {
            return Some("an uploaded file was not readable when it was recorded".to_owned());
        }
        if let Some(config) = &self.config {
            if !config.secret.is_empty() {
                return Some(format!(
                    "the test changed secret config keys before the request ({}); their values aren't recorded, so the replay can't carry them (X-Cognate-Replay-Config)",
                    config.secret.join(", ")
                ));
            }
            if !config.unreplayable.is_empty() {
                return Some(format!(
                    "the test set config keys to values that aren't plain data ({}); the replay can't carry them (X-Cognate-Replay-Config)",
                    config.unreplayable.join(", ")
                ));
            }
            if !config.paths.is_empty() {
                return Some(format!(
                    "the test set config keys to absolute paths outside the app ({}); their values aren't recorded, so the replay can't carry them (X-Cognate-Replay-Config)",
                    config.paths.join(", ")
                ));
            }
        }
        // The targets refuse more answers than this (ReplayGuard::MAX_HTTP_FAKES and
        // MAX_HTTP_FAKES_BYTES, the generated shim's checks): every target would answer 403.
        if self.http_client.len() > MAX_HTTP_FAKES
            || self
                .http_fakes_header()
                .is_some_and(|h| h.len() > MAX_HTTP_FAKES_BYTES)
        {
            return Some(format!(
                "the request made {} HTTP client calls whose recorded answers are over the replay's limits ({MAX_HTTP_FAKES} answers, {MAX_HTTP_FAKES_BYTES} bytes)",
                self.http_client.len()
            ));
        }
        None
    }

    /// The config keys to replay in `X-Cognate-Replay-Config`, when the test changed any.
    pub fn config_overrides(&self) -> Option<&[(String, Value)]> {
        self.config
            .as_ref()
            .map(|c| c.set.as_slice())
            .filter(|set| !set.is_empty())
    }
}

/// Why a recorded test failed or errored (`failure` on its line).
#[derive(Debug, Clone, Default, serde::Serialize, Deserialize)]
pub struct TestFailure {
    #[serde(default)]
    pub class: String,
    #[serde(default)]
    pub message: String,
}

/// The most HTTP client answers one replayed request carries (`X-Cognate-Replay-Http-Fakes`).
pub const MAX_HTTP_FAKES: usize = 100;
/// The longest `X-Cognate-Replay-Http-Fakes` value (bytes of base64).
pub const MAX_HTTP_FAKES_BYTES: usize = 262_144;

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct TestOutcome {
    pub status: String,
    pub requests: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure: Option<TestFailure>,
}

#[derive(Debug, Clone)]
pub struct Recording {
    pub dir: PathBuf,
    pub manifest: Option<Value>,
    pub context: Context,
    pub requests: Vec<RecordedRequest>,
    pub tests: BTreeMap<String, TestOutcome>,
    /// Lines that couldn't be read.
    pub invalid_lines: usize,
}

impl Recording {
    pub fn load(dir: &Path) -> Result<Self> {
        let file = dir.join("requests.jsonl");
        let text = fs::read_to_string(&file).map_err(|e| {
            Error::Recording(format!(
                "{} can't be read ({e}); record with `php php/bin/cognate-diff record <app>`",
                file.display()
            ))
        })?;
        let mut requests = Vec::new();
        let mut tests = BTreeMap::new();
        let mut invalid_lines = 0;
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let Ok(value) = serde_json::from_str::<Value>(line) else {
                invalid_lines += 1;
                continue;
            };
            match value.get("type").and_then(Value::as_str) {
                Some("test") => {
                    let name = value
                        .get("test")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    tests.insert(
                        name,
                        TestOutcome {
                            status: value
                                .get("status")
                                .and_then(Value::as_str)
                                .unwrap_or("unknown")
                                .to_owned(),
                            requests: value.get("requests").and_then(Value::as_u64).unwrap_or(0),
                            failure: value
                                .get("failure")
                                .and_then(|f| serde_json::from_value(f.clone()).ok()),
                        },
                    );
                }
                _ => match serde_json::from_value::<RecordedRequest>(value) {
                    Ok(request) => requests.push(request),
                    Err(_) => invalid_lines += 1,
                },
            }
        }
        requests.sort_by_key(|r| r.seq);
        let read_json = |name: &str| -> Option<Value> {
            fs::read_to_string(dir.join(name))
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
        };
        let manifest = read_json("manifest.json");
        if let Some(schema) = manifest
            .as_ref()
            .and_then(|m| m.get("schema"))
            .and_then(Value::as_str)
            && schema != SCHEMA
        {
            return Err(Error::Recording(format!(
                "{} has schema {schema}; this version reads {SCHEMA}",
                dir.join("manifest.json").display()
            )));
        }
        let context = read_json("context.json")
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        Ok(Recording {
            dir: dir.to_path_buf(),
            manifest,
            context,
            requests,
            tests,
            invalid_lines,
        })
    }

    /// The work copy the recording was made in (`manifest.app.copy`).
    pub fn app_copy(&self) -> Option<PathBuf> {
        self.manifest
            .as_ref()?
            .get("app")?
            .get("copy")?
            .as_str()
            .map(PathBuf::from)
    }

    pub fn app_name(&self) -> Option<String> {
        self.manifest
            .as_ref()?
            .get("app")?
            .get("name")?
            .as_str()
            .map(str::to_owned)
    }

    fn content_path(&self, sub: &str, hash: &str, ext: &str) -> Result<PathBuf> {
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::Recording(format!("not a content hash: {hash}")));
        }
        Ok(self.dir.join(sub).join(format!("{hash}{ext}")))
    }

    pub fn snapshot_path(&self, hash: &str) -> Result<PathBuf> {
        self.content_path("snapshots", hash, ".json")
    }

    pub fn ddl_path(&self, hash: &str) -> Result<PathBuf> {
        self.content_path("ddl", hash, ".sql")
    }

    /// The bytes to send as the request body.
    pub fn body_bytes(&self, body: &RecordedBody) -> Result<Vec<u8>> {
        if let Some(blob) = &body.blob {
            let path = self.content_path("blobs", blob, "")?;
            return fs::read(&path).map_err(|e| io_error("can't read", &path, e));
        }
        Ok(Bytes {
            text: body.text.clone(),
            base64: body.base64.clone(),
        }
        .decode())
    }
}

/// The root route reads as `/`, not as an empty string.
fn root_as_slash(path: &str) -> &str {
    if path.is_empty() { "/" } else { path }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_requests_tests_and_php_empty_maps() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("requests.jsonl"),
            concat!(
                r#"{"seq":2,"type":"request","test":"T::b","method":"GET","uri":"/posts/7","headers":[],"cookies":[],"response":{"status":200,"headers":[]}}"#,
                "\n",
                r#"{"seq":1,"type":"request","test":"T::a","method":"POST","uri":"/posts","auth":{"guard":"web","id":3,"exists":true},"response":{"status":201,"route":{"uri":"posts"}}}"#,
                "\n",
                r#"{"seq":3,"type":"test","test":"T::a","status":"passed","requests":1}"#,
                "\nnot json\n"
            ),
        )
        .unwrap();
        fs::write(
            dir.path().join("context.json"),
            r#"{"morph_map":[],"session_cookie":"app_session"}"#,
        )
        .unwrap();
        let rec = Recording::load(dir.path()).unwrap();
        assert_eq!(rec.requests.len(), 2);
        assert_eq!(rec.requests[0].seq, 1);
        assert_eq!(rec.requests[0].route_key(), "POST posts");
        assert_eq!(rec.requests[1].route_key(), "GET posts/{n}");
        assert_eq!(rec.requests[0].auth.as_ref().unwrap().header(), "web:3");
        assert_eq!(rec.tests["T::a"].status, "passed");
        assert_eq!(rec.invalid_lines, 1);
        assert_eq!(rec.context.session_cookie.as_deref(), Some("app_session"));
        assert!(rec.snapshot_path("../etc").is_err());
    }

    #[test]
    fn reads_the_config_a_test_changed_and_refuses_secret_keys() {
        let req: RecordedRequest = serde_json::from_str(
            r#"{"seq":1,"method":"GET","uri":"/demo","config":{"set":{"app.env":"demo","features.flags":["a"]},"dropped":["database.default"]}}"#,
        )
        .unwrap();
        assert_eq!(req.unreplayable(), None);
        let set = req.config_overrides().unwrap();
        assert_eq!(
            set,
            &[
                ("app.env".to_owned(), Value::from("demo")),
                ("features.flags".to_owned(), serde_json::json!(["a"])),
            ]
        );
        // The recorded order is kept (`config([...])` applies keys in order).
        let ordered: RecordedRequest = serde_json::from_str(
            r#"{"seq":4,"method":"GET","uri":"/","config":{"set":{"z.b":1,"a.c":2}}}"#,
        )
        .unwrap();
        let keys: Vec<&str> = ordered
            .config_overrides()
            .unwrap()
            .iter()
            .map(|(k, _)| k.as_str())
            .collect();
        assert_eq!(keys, ["z.b", "a.c"]);
        let secret: RecordedRequest = serde_json::from_str(
            r#"{"seq":2,"method":"GET","uri":"/demo","config":{"set":{"app.env":"demo"},"secret":["services.billing.secret"]}}"#,
        )
        .unwrap();
        assert!(
            secret
                .unreplayable()
                .unwrap()
                .contains("services.billing.secret")
        );
        let none: RecordedRequest = serde_json::from_str(
            r#"{"seq":3,"method":"GET","uri":"/","config":{"dropped":["database.default"]}}"#,
        )
        .unwrap();
        assert!(none.config_overrides().is_none());
        // The app's own paths travel as tokens; a path outside it was kept by name only.
        let tokens: RecordedRequest = serde_json::from_str(
            r#"{"seq":5,"method":"GET","uri":"/","config":{"set":{"filesystems.disks.local.root":"{storage_path}/shop-7/app"}}}"#,
        )
        .unwrap();
        assert_eq!(tokens.unreplayable(), None);
        let outside: RecordedRequest = serde_json::from_str(
            r#"{"seq":6,"method":"GET","uri":"/","config":{"set":{"app.env":"demo"},"paths":["view.compiled"]}}"#,
        )
        .unwrap();
        let reason = outside.unreplayable().unwrap();
        assert!(reason.contains("absolute paths outside the app"));
        assert!(reason.contains("view.compiled"));
    }

    #[test]
    fn reads_a_recorded_exception_as_a_class_or_an_object() {
        let old: RecordedResponse =
            serde_json::from_str(r#"{"status":500,"exception":"RuntimeException"}"#).unwrap();
        assert_eq!(old.exception.unwrap().class, "RuntimeException");
        let new: RecordedResponse = serde_json::from_str(
            r#"{"status":500,"exception":{"class":"A","message":"m","file":"app/x.php","line":3,"previous":[{"class":"B"}]}}"#,
        )
        .unwrap();
        let e = new.exception.unwrap();
        assert_eq!(
            (e.class.as_str(), e.line, e.previous[0].class.as_str()),
            ("A", Some(3), "B")
        );
    }

    #[test]
    fn the_root_route_is_a_slash() {
        let req: RecordedRequest = serde_json::from_str(
            r#"{"seq":1,"method":"GET","uri":"/","response":{"status":302,"route":{"uri":"/"}}}"#,
        )
        .unwrap();
        assert_eq!(req.route_key(), "GET /");
        let req: RecordedRequest =
            serde_json::from_str(r#"{"seq":2,"method":"GET","uri":"/?a=1"}"#).unwrap();
        assert_eq!(req.route_key(), "GET /");
    }
}
