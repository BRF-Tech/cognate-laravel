//! Turning what a target answered and wrote into comparable facts, pairing auto-increment
//! ids, and diffing two targets.
//!
//! A fact is a path and a normalized value:
//!
//! ```text
//! status                                  200
//! header/content-type                     "application/json"
//! cookie/XSRF-TOKEN                       "<csrf>; path=/; samesite=lax"
//! body/json/data/0/title                  "Hello"
//! body/text/L12                           (HTML and text bodies: compared as lines)
//! db/posts/inserted/+0/title              "Hello"
//! db/posts/updated/id=3/title             "New title"
//! db/posts/deleted/id=4                   true
//! ```

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use similar::{Algorithm, DiffOp};

use crate::config::Config;
use crate::normalize::{Literals, Normalizer};
use crate::snapshot::{DbChanges, DbState, ForeignKey, sort_canonical};

/// What one target answered and wrote for one request.
#[derive(Debug, Clone, Default)]
pub struct Observation {
    pub status: Option<u16>,
    pub headers: BTreeMap<String, Vec<String>>,
    pub body: Vec<u8>,
    /// The request couldn't be sent or answered.
    pub error: Option<String>,
    pub db: Option<DbChanges>,
    pub db_error: Option<String>,
    pub ms: u64,
}

/// table => (primary key, foreign keys)
pub type Schema = BTreeMap<String, (Vec<String>, Vec<ForeignKey>)>;

pub fn schema_of(state: &DbState) -> Schema {
    state
        .tables
        .iter()
        .map(|(n, t)| (n.clone(), (t.primary_key.clone(), t.foreign_keys.clone())))
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BodyKind {
    Json,
    Html,
    Text,
    Binary,
    Empty,
}

pub fn body_kind(headers: &BTreeMap<String, Vec<String>>, body: &[u8]) -> BodyKind {
    if body.is_empty() {
        return BodyKind::Empty;
    }
    let ct = headers
        .get("content-type")
        .and_then(|v| v.first())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ct.contains("json") {
        BodyKind::Json
    } else if ct.contains("html") {
        BodyKind::Html
    } else if ct.starts_with("text/") || ct.contains("xml") || ct.contains("javascript") {
        BodyKind::Text
    } else if std::str::from_utf8(body).is_ok() {
        let trimmed = body.trim_ascii_start();
        if trimmed.starts_with(b"{") || trimmed.starts_with(b"[") {
            BodyKind::Json
        } else {
            BodyKind::Text
        }
    } else {
        BodyKind::Binary
    }
}

/// Auto-increment ids a target allocated differently from the primary: table => other => primary.
pub type IdMap = BTreeMap<String, BTreeMap<i64, i64>>;

/// Pairs the integer primary keys of rows inserted by the primary and by another target,
/// in insertion order, and maps the other target's ids onto the primary's where they differ.
pub fn id_map(primary: &DbChanges, other: &DbChanges, schema: &Schema) -> IdMap {
    let mut map = IdMap::new();
    for (table, p) in primary {
        let (Some(o), Some((pk, _))) = (other.get(table), schema.get(table)) else {
            continue;
        };
        if pk.len() != 1 || p.keyless {
            continue;
        }
        let ids = |rows: &[BTreeMap<String, Value>]| -> Vec<Option<i64>> {
            rows.iter()
                .map(|r| r.get(&pk[0]).and_then(Value::as_i64))
                .collect()
        };
        let pairs: BTreeMap<i64, i64> = ids(&o.inserted)
            .into_iter()
            .zip(ids(&p.inserted))
            .filter_map(|(o, p)| match (o, p) {
                (Some(o), Some(p)) if o != p => Some((o, p)),
                _ => None,
            })
            .collect();
        if !pairs.is_empty() {
            map.insert(table.clone(), pairs);
        }
    }
    map
}

/// Rewrites another target's changes with an id map: the primary keys of its inserted rows
/// and every foreign key column that references a mapped table.
pub fn apply_id_map(changes: &mut DbChanges, map: &IdMap, schema: &Schema) {
    if map.is_empty() {
        return;
    }
    let remap = |table: &str, v: &mut Value| {
        if let Some(i) = v.as_i64()
            && let Some(p) = map.get(table).and_then(|m| m.get(&i))
        {
            *v = Value::from(*p);
        }
    };
    for (table, ch) in changes.iter_mut() {
        let (pk, fks) = schema.get(table).cloned().unwrap_or_default();
        for row in &mut ch.inserted {
            if pk.len() == 1
                && let Some(v) = row.get_mut(&pk[0])
            {
                remap(table.as_str(), v);
            }
            for fk in &fks {
                if let Some(v) = row.get_mut(&fk.column) {
                    remap(fk.table.as_str(), v);
                }
            }
        }
        for cols in ch.updated.values_mut() {
            for fk in &fks {
                if let Some((_, after)) = cols.get_mut(&fk.column) {
                    remap(fk.table.as_str(), after);
                }
            }
        }
    }
}

/// The id map flattened over tables, for response bodies; an id mapped differently by two
/// tables is ambiguous and left out.
pub fn flat_ids(map: &IdMap) -> BTreeMap<i64, i64> {
    let mut flat = BTreeMap::new();
    let mut ambiguous = BTreeSet::new();
    for pairs in map.values() {
        for (o, p) in pairs {
            match flat.insert(*o, *p) {
                Some(prev) if prev != *p => {
                    ambiguous.insert(*o);
                }
                _ => {}
            }
        }
    }
    for o in ambiguous {
        flat.remove(&o);
    }
    flat
}

/// Maps integer values of `id`, `*_id` and `*Id` keys in a JSON body.
pub fn map_json_ids(value: &mut Value, flat: &BTreeMap<i64, i64>) {
    match value {
        Value::Object(o) => {
            for (k, v) in o.iter_mut() {
                let idish = k == "id" || k.ends_with("_id") || k.ends_with("Id");
                if idish
                    && let Some(i) = v.as_i64()
                    && let Some(p) = flat.get(&i)
                {
                    *v = Value::from(*p);
                } else {
                    map_json_ids(v, flat);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|v| map_json_ids(v, flat)),
        _ => {}
    }
}

/// Maps numeric path segments of a URL (a `Location` header).
pub fn map_url_ids(url: &str, flat: &BTreeMap<i64, i64>) -> String {
    if flat.is_empty() {
        return url.to_owned();
    }
    let (path, rest) = match url.find(['?', '#']) {
        Some(i) => url.split_at(i),
        None => (url, ""),
    };
    let mapped: Vec<String> = path
        .split('/')
        .map(|s| match s.parse::<i64>().ok().and_then(|i| flat.get(&i)) {
            Some(p) if s.bytes().all(|b| b.is_ascii_digit()) => p.to_string(),
            _ => s.to_owned(),
        })
        .collect();
    format!("{}{rest}", mapped.join("/"))
}

pub struct FactContext<'a> {
    pub normalizer: &'a Normalizer,
    pub config: &'a Config,
    pub literals: &'a Literals,
    /// Ids to rewrite onto the primary's (empty for the primary itself).
    pub ids: &'a BTreeMap<i64, i64>,
}

#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub map: BTreeMap<String, Value>,
    /// Normalized lines of an HTML or text body.
    pub lines: Vec<String>,
}

fn escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

fn flatten(prefix: &str, value: &Value, out: &mut BTreeMap<String, Value>) {
    match value {
        Value::Object(o) if !o.is_empty() => {
            for (k, v) in o {
                flatten(&format!("{prefix}/{}", escape(k)), v, out);
            }
        }
        Value::Array(a) if !a.is_empty() => {
            for (i, v) in a.iter().enumerate() {
                flatten(&format!("{prefix}/{i}"), v, out);
            }
        }
        _ => {
            out.insert(prefix.to_owned(), value.clone());
        }
    }
}

/// 64-bit FNV-1a, to compare binary bodies.
fn fnv(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

pub fn facts(obs: &Observation, ctx: &FactContext<'_>, db: Option<&DbChanges>) -> Facts {
    let n = ctx.normalizer;
    let lit = ctx.literals;
    let mut f = Facts::default();
    f.map.insert(
        "status".to_owned(),
        obs.status.map_or(Value::Null, Value::from),
    );
    if let Some(e) = &obs.error {
        f.map
            .insert("error".to_owned(), Value::String(n.string(e, lit)));
    }
    for name in &ctx.config.compare.headers {
        let name = name.to_ascii_lowercase();
        if let Some(values) = obs.headers.get(&name) {
            let mut v = n.string(&values.join(", "), lit);
            if name == "location" {
                v = map_url_ids(&v, ctx.ids);
            }
            f.map.insert(format!("header/{name}"), Value::String(v));
        }
    }
    for cookie in obs.headers.get("set-cookie").into_iter().flatten() {
        let (name, value) = n.set_cookie(cookie, lit);
        f.map
            .insert(format!("cookie/{}", escape(&name)), Value::String(value));
    }
    match body_kind(&obs.headers, &obs.body) {
        BodyKind::Empty => {}
        BodyKind::Json => match serde_json::from_slice::<Value>(&obs.body) {
            Ok(v) => {
                let mut v = n.value(&v, lit);
                map_json_ids(&mut v, ctx.ids);
                flatten("body/json", &v, &mut f.map);
            }
            Err(_) => {
                f.lines = n.text_lines(&String::from_utf8_lossy(&obs.body), lit, false);
            }
        },
        kind @ (BodyKind::Html | BodyKind::Text) => {
            f.lines = n.text_lines(
                &String::from_utf8_lossy(&obs.body),
                lit,
                kind == BodyKind::Html,
            );
        }
        BodyKind::Binary => {
            f.map
                .insert("body/bytes".to_owned(), Value::from(obs.body.len()));
            f.map
                .insert("body/fnv64".to_owned(), Value::String(fnv(&obs.body)));
        }
    }
    if let Some(e) = &obs.db_error {
        f.map
            .insert("db/error".to_owned(), Value::String(n.string(e, lit)));
    }
    for (table, ch) in db.into_iter().flatten() {
        if ctx.config.ignores_table(table) {
            continue;
        }
        let t = escape(table);
        let mut inserted: Vec<BTreeMap<String, Value>> = ch
            .inserted
            .iter()
            .map(|r| {
                r.iter()
                    .map(|(c, v)| (c.clone(), n.value(v, lit)))
                    .collect()
            })
            .collect();
        if ch.keyless {
            sort_canonical(&mut inserted);
        }
        for (i, row) in inserted.iter().enumerate() {
            for (c, v) in row {
                f.map
                    .insert(format!("db/{t}/inserted/+{i}/{}", escape(c)), v.clone());
            }
        }
        for key in ch.deleted.keys() {
            f.map
                .insert(format!("db/{t}/deleted/{}", escape(key)), Value::Bool(true));
        }
        for (key, cols) in &ch.updated {
            for (c, (_, after)) in cols {
                f.map.insert(
                    format!("db/{t}/updated/{}/{}", escape(key), escape(c)),
                    n.value(after, lit),
                );
            }
        }
    }
    f
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DiffKind {
    /// Both have the field, with different values.
    Changed,
    /// Only the primary has it.
    Missing,
    /// Only the other target has it.
    Extra,
}

#[derive(Debug, Clone, Serialize)]
pub struct Difference {
    pub path: String,
    pub kind: DiffKind,
    pub primary: Value,
    #[serde(rename = "other")]
    pub other: Value,
    /// Text bodies: the primary's line range (start, length), 0-based.
    #[serde(skip)]
    pub lines: Option<(usize, usize)>,
}

const MAX_SHOWN: usize = 400;

/// A text difference: kind, the primary's line range and the other target's (start, length).
type Hunk = (DiffKind, (usize, usize), (usize, usize));

pub fn shown(v: &Value) -> Value {
    match v {
        Value::String(s) if s.chars().count() > MAX_SHOWN => {
            let head: String = s.chars().take(MAX_SHOWN).collect();
            Value::String(format!(
                "{head}... ({} more characters)",
                s.chars().count() - MAX_SHOWN
            ))
        }
        other => other.clone(),
    }
}

/// Every field that differs between the primary's facts and another target's.
pub fn diff(primary: &Facts, other: &Facts) -> Vec<Difference> {
    let mut out = Vec::new();
    for (path, pv) in &primary.map {
        match other.map.get(path) {
            Some(ov) if ov == pv => {}
            Some(ov) => out.push(Difference {
                path: path.clone(),
                kind: DiffKind::Changed,
                primary: shown(pv),
                other: shown(ov),
                lines: None,
            }),
            None => out.push(Difference {
                path: path.clone(),
                kind: DiffKind::Missing,
                primary: shown(pv),
                other: Value::Null,
                lines: None,
            }),
        }
    }
    for (path, ov) in &other.map {
        if !primary.map.contains_key(path) {
            out.push(Difference {
                path: path.clone(),
                kind: DiffKind::Extra,
                primary: Value::Null,
                other: shown(ov),
                lines: None,
            });
        }
    }
    if primary.lines != other.lines {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let ops = similar::capture_diff_slices_deadline(
            Algorithm::Myers,
            &primary.lines,
            &other.lines,
            Some(deadline),
        );
        let join = |lines: &[String]| -> Value {
            if lines.is_empty() {
                Value::Null
            } else {
                shown(&Value::String(lines.join("\n")))
            }
        };
        // A replaced block is split into line pairs (and a remainder), so a noisy line next to
        // a real change doesn't hide it, and the change doesn't drag the noisy line along.
        let mut hunks: Vec<Hunk> = Vec::new();
        for op in ops {
            match op {
                DiffOp::Equal { .. } => {}
                DiffOp::Delete {
                    old_index,
                    old_len,
                    new_index,
                } => {
                    hunks.push((DiffKind::Missing, (old_index, old_len), (new_index, 0)));
                }
                DiffOp::Insert {
                    old_index,
                    new_index,
                    new_len,
                } => {
                    hunks.push((DiffKind::Extra, (old_index, 0), (new_index, new_len)));
                }
                DiffOp::Replace {
                    old_index,
                    old_len,
                    new_index,
                    new_len,
                } => {
                    let pairs = old_len.min(new_len);
                    for k in 0..pairs {
                        hunks.push((DiffKind::Changed, (old_index + k, 1), (new_index + k, 1)));
                    }
                    if old_len > pairs {
                        hunks.push((
                            DiffKind::Missing,
                            (old_index + pairs, old_len - pairs),
                            (new_index + pairs, 0),
                        ));
                    }
                    if new_len > pairs {
                        hunks.push((
                            DiffKind::Extra,
                            (old_index + old_len, 0),
                            (new_index + pairs, new_len - pairs),
                        ));
                    }
                }
            }
        }
        for (kind, old, new) in hunks {
            out.push(Difference {
                path: format!("body/text/L{}", old.0 + 1),
                kind,
                primary: join(&primary.lines[old.0..old.0 + old.1]),
                other: join(&other.lines[new.0..new.0 + new.1]),
                lines: Some(old),
            });
        }
    }
    out
}

/// What already differs between two runs of the same app on one request.
#[derive(Debug, Clone, Default)]
pub struct Noise {
    pub paths: BTreeSet<String>,
    /// Text bodies: primary lines that changed, and positions where lines were inserted.
    pub lines: BTreeSet<usize>,
    pub inserts: BTreeSet<usize>,
}

impl Noise {
    pub fn from_diff(diffs: &[Difference]) -> Self {
        let mut noise = Noise::default();
        for d in diffs {
            match d.lines {
                Some((start, 0)) => {
                    noise.inserts.insert(start);
                }
                Some((start, len)) => noise.lines.extend(start..start + len),
                None => {
                    noise.paths.insert(d.path.clone());
                }
            }
        }
        noise
    }

    /// Whether a difference of the candidate is explained by this noise.
    pub fn explains(&self, d: &Difference) -> bool {
        match d.lines {
            Some((start, 0)) => self.inserts.contains(&start),
            Some((start, len)) => (start..start + len).all(|l| self.lines.contains(&l)),
            None => self.paths.contains(&d.path),
        }
    }
}

/// A field path with array indices, inserted-row positions and row keys as `*`, for noise
/// shared by all the requests of a route.
pub fn wildcard(path: &str) -> String {
    path.split('/')
        .map(|s| {
            let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
            let row_key = s.contains('=') && !s.starts_with('=');
            if digits(s)
                || s.strip_prefix('+').is_some_and(digits)
                || s.strip_prefix('#').is_some_and(digits)
                || row_key
            {
                "*"
            } else {
                s
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::snapshot::{DbState, Snapshot, diff_states};
    use serde_json::json;

    fn ctx_parts() -> (Normalizer, Config, Literals) {
        let config = Config::default();
        (
            Normalizer::new(&config, &BTreeMap::new(), Some("s".to_owned())),
            config,
            Literals::default(),
        )
    }

    fn json_obs(status: u16, body: Value) -> Observation {
        let mut headers = BTreeMap::new();
        headers.insert(
            "content-type".to_owned(),
            vec!["application/json".to_owned()],
        );
        Observation {
            status: Some(status),
            headers,
            body: body.to_string().into_bytes(),
            ..Observation::default()
        }
    }

    #[test]
    fn json_is_compared_structurally() {
        let (n, c, l) = ctx_parts();
        let none = BTreeMap::new();
        let ctx = FactContext {
            normalizer: &n,
            config: &c,
            literals: &l,
            ids: &none,
        };
        let a = facts(
            &json_obs(
                200,
                json!({"b": 1, "a": [1, {"x": "2026-12-02T10:00:00.000000Z"}]}),
            ),
            &ctx,
            None,
        );
        let b = facts(
            &Observation {
                body: br#"{"a":[1,{"x":"2026-12-02 10:00:00"}],"b":1}"#.to_vec(),
                ..json_obs(200, json!(null))
            },
            &ctx,
            None,
        );
        assert!(diff(&a, &b).is_empty(), "{:?}", diff(&a, &b));
        let c2 = facts(&json_obs(201, json!({"b": 2, "a": [1]})), &ctx, None);
        let d = diff(&a, &c2);
        let paths: Vec<&str> = d.iter().map(|d| d.path.as_str()).collect();
        assert_eq!(paths, vec!["body/json/a/1/x", "body/json/b", "status"]);
        assert_eq!(d[0].kind, DiffKind::Missing);
    }

    #[test]
    fn maps_shifted_auto_increment_ids() {
        let state = |posts: Value, comments: Value| -> DbState {
            Snapshot::from_json(&json!({"driver": "sqlite", "tables": {
                "posts": {"columns": ["id", "title"], "rows": posts},
                "comments": {"columns": ["id", "post_id", "body"], "rows": comments}
            }}))
            .state
        };
        let before = state(json!([[1, "a"]]), json!([]));
        let primary_after = state(json!([[1, "a"], [2, "b"]]), json!([[1, 2, "c"]]));
        let other_after = state(json!([[1, "a"], [7, "b"]]), json!([[1, 7, "c"]]));
        let mut schema = schema_of(&primary_after);
        schema.insert("posts".into(), (vec!["id".into()], vec![]));
        schema.insert(
            "comments".into(),
            (
                vec!["id".into()],
                vec![ForeignKey {
                    column: "post_id".into(),
                    table: "posts".into(),
                    to: "id".into(),
                }],
            ),
        );
        let p = diff_states(&before, &primary_after);
        let mut o = diff_states(&before, &other_after);
        let map = id_map(&p, &o, &schema);
        assert_eq!(map["posts"][&7], 2);
        apply_id_map(&mut o, &map, &schema);
        assert_eq!(o, p);

        let flat = flat_ids(&map);
        let mut body = json!({"data": {"id": 7, "post_id": 7, "count": 7}});
        map_json_ids(&mut body, &flat);
        assert_eq!(body, json!({"data": {"id": 2, "post_id": 2, "count": 7}}));
        assert_eq!(
            map_url_ids("http://localhost/posts/7?x=7", &flat),
            "http://localhost/posts/2?x=7"
        );
    }

    #[test]
    fn html_noise_is_filtered_by_primary_lines() {
        let lines = |v: &[&str]| Facts {
            lines: v.iter().map(|s| (*s).to_owned()).collect(),
            ..Facts::default()
        };
        let primary = lines(&["<p>", "random 1", "stable", "</p>"]);
        let secondary = lines(&["<p>", "random 2", "stable", "</p>"]);
        let candidate = lines(&["<p>", "random 3", "STABLE", "</p>"]);
        let noise = Noise::from_diff(&diff(&primary, &secondary));
        let d = diff(&primary, &candidate);
        let real: Vec<_> = d.iter().filter(|d| !noise.explains(d)).collect();
        assert_eq!(real.len(), 1, "{d:?}");
        assert_eq!(real[0].path, "body/text/L3");
    }

    fn html_obs(status: u16, body: &str) -> Observation {
        let mut headers = BTreeMap::new();
        headers.insert(
            "content-type".to_owned(),
            vec!["text/html; charset=utf-8".to_owned()],
        );
        Observation {
            status: Some(status),
            headers,
            body: body.as_bytes().to_vec(),
            ..Observation::default()
        }
    }

    /// Laravel's health page (`health-up.blade.php`), as it renders: `heading` and `ms` vary.
    fn health_page(heading: &str, ms: u32) -> String {
        format!(
            "<!DOCTYPE html>\n<html lang=\"en\">\n<body class=\"antialiased\">\n<div class=\"ml-6\">\n    <h2 class=\"text-xl font-semibold text-gray-900\">Application {heading}</h2>\n\n    <p class=\"mt-2 text-gray-500 text-sm leading-relaxed\">\n        HTTP request received.\n\n                    Response rendered in {ms}ms.\n            </p>\n</div>\n</body>\n</html>\n"
        )
    }

    #[test]
    fn the_health_pages_render_time_is_not_compared() {
        let (n, c, l) = ctx_parts();
        let none = BTreeMap::new();
        let ctx = FactContext {
            normalizer: &n,
            config: &c,
            literals: &l,
            ids: &none,
        };
        let primary = facts(&html_obs(200, &health_page("up", 12)), &ctx, None);
        let candidate = facts(&html_obs(200, &health_page("up", 36)), &ctx, None);
        assert!(
            diff(&primary, &candidate).is_empty(),
            "{:?}",
            diff(&primary, &candidate)
        );
        assert!(
            primary
                .lines
                .iter()
                .any(|l| l == crate::normalize::HEALTH_TIMING)
        );

        // A changed status or other text on the health page still differs.
        let down = facts(
            &html_obs(500, &health_page("experiencing problems", 12)),
            &ctx,
            None,
        );
        let paths: Vec<String> = diff(&primary, &down).into_iter().map(|d| d.path).collect();
        assert!(paths.contains(&"status".to_owned()), "{paths:?}");
        assert!(
            paths.iter().any(|p| p.starts_with("body/text/")),
            "{paths:?}"
        );

        // The same sentence in another page is compared as it is.
        let other = |ms: u32| {
            format!("<html><body><h2>Report</h2><p>Response rendered in {ms}ms.</p></body></html>")
        };
        let a = facts(&html_obs(200, &other(12)), &ctx, None);
        let b = facts(&html_obs(200, &other(36)), &ctx, None);
        let d = diff(&a, &b);
        assert_eq!(d.len(), 1, "{d:?}");
        assert_eq!(
            d[0].primary,
            Value::from("<p>Response rendered in 12ms.</p>")
        );
        // ... and so is a text body that only quotes the health page.
        let quoted = |ms: u32| {
            let mut obs = html_obs(200, &health_page("up", ms));
            obs.headers
                .insert("content-type".to_owned(), vec!["text/plain".to_owned()]);
            obs
        };
        let d = diff(
            &facts(&quoted(12), &ctx, None),
            &facts(&quoted(36), &ctx, None),
        );
        assert_eq!(d.len(), 1, "{d:?}");
    }

    #[test]
    fn wildcards() {
        assert_eq!(
            wildcard("body/json/data/12/token"),
            "body/json/data/*/token"
        );
        assert_eq!(
            wildcard("db/posts/inserted/+3/created_at"),
            "db/posts/inserted/*/created_at"
        );
        assert_eq!(
            wildcard("db/users/updated/id=4/remember_token"),
            "db/users/updated/*/remember_token"
        );
        assert_eq!(wildcard("status"), "status");
    }
}
