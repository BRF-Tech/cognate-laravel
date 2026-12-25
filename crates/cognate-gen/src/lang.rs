//! Localization: the app's language files, read as data. Laravel's `FileLoader` reads
//! `lang/<locale>/<group>.php` (arrays) and `lang/<locale>.json` (text keys) from its lang
//! paths, Laravel's own `lang/en/*.php` first and the app's after, and merges them
//! (`array_replace_recursive` for groups, `array_merge` for JSON). The generator merges them
//! the same way at build time; the generated `src/lang/` answers `__()`, `trans()` and
//! `trans_choice()` from the tables by the translator's rules.
//!
//! The lang path is `resources/lang` when that directory exists, otherwise `lang` (Laravel 13
//! `Application::bindPathsInContainer`). Package overrides (`lang/vendor/<namespace>/...`) are
//! read as the namespace's lines; the package's own lines live in its directory, which only its
//! service provider knows. The locale settings come from `config/app.php`: `env()` calls become
//! environment variables of the generated app (with PHP's default); `.env` is never read.

use std::collections::BTreeMap;

use serde::de::{Deserialize, Deserializer, MapAccess, Visitor};

use crate::facts::Facts;
use crate::ir::{Lang, LangGroup, LangNode, LangSetting};
use crate::php::{BinOp, Expr, UnOp};
use crate::report::{Gap, GapClass, Kind, Status, Unit};

/// Laravel's own language lines, in the framework (`TranslationServiceProvider::registerLoader`).
pub const FRAMEWORK_LANG: &str = "vendor/laravel/framework/src/Illuminate/Translation/lang";

/// What the app's language files hold.
#[derive(Debug, Clone, Default)]
pub struct Loaded {
    pub lang: Lang,
    /// The app has language files of its own (or Laravel's, from `vendor/`).
    pub has_files: bool,
    pub units: Vec<Unit>,
    pub warnings: Vec<String>,
}

/// Reads the lang paths and `config/app.php`.
pub fn load(facts: &Facts) -> Loaded {
    let mut out = Loaded::default();
    let app_path = if facts.app_dir.join("resources/lang").is_dir() {
        "resources/lang"
    } else {
        "lang"
    };
    let mut paths = Vec::new();
    if facts.app_dir.join(FRAMEWORK_LANG).is_dir() {
        paths.push(FRAMEWORK_LANG.to_owned());
    } else if facts.app_dir.join(app_path).is_dir() {
        out.warnings.push(format!(
            "{FRAMEWORK_LANG} isn't there (no vendor/): Laravel's own language lines (auth, pagination, passwords, validation) aren't in the generated tables"
        ));
    }
    if facts.app_dir.join(app_path).is_dir() {
        paths.push(app_path.to_owned());
    }

    // Groups: (namespace, group, locale) -> merged lines.
    let mut groups: BTreeMap<(String, String, String), LangGroup> = BTreeMap::new();
    let mut gaps_by: BTreeMap<(String, String, String), Vec<Gap>> = BTreeMap::new();
    // JSON: locale -> lines in merge order.
    let mut json: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    let mut json_sources: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut json_gaps: BTreeMap<String, Vec<Gap>> = BTreeMap::new();

    for path in &paths {
        for (locale, rel) in dirs(facts, path) {
            if locale == "vendor" {
                continue;
            }
            for file in facts.php_files_in(&rel) {
                let group = file
                    .rsplit('/')
                    .next()
                    .unwrap_or(&file)
                    .trim_end_matches(".php")
                    .to_owned();
                let key = ("*".to_owned(), group.clone(), locale.clone());
                let mut gaps = Vec::new();
                let lines = read_group(facts, &file, &mut gaps);
                gaps_by.entry(key.clone()).or_default().extend(gaps);
                let entry = groups.entry(key).or_insert_with(|| LangGroup {
                    namespace: "*".to_owned(),
                    group,
                    locale: locale.clone(),
                    lines: Vec::new(),
                    sources: Vec::new(),
                });
                entry.sources.push(file.clone());
                replace_recursive(&mut entry.lines, lines);
            }
        }
        // `lang/<locale>.json`.
        for (locale, rel) in json_files(facts, path) {
            json_sources
                .entry(locale.clone())
                .or_default()
                .push(rel.clone());
            let mut gaps = Vec::new();
            let lines = read_json(facts, &rel, &mut gaps);
            json_gaps.entry(locale.clone()).or_default().extend(gaps);
            let merged = json.entry(locale).or_default();
            // `array_merge`: string keys overwrite in place, integer keys are appended.
            for (k, v) in lines {
                if int_key(&k).is_some() {
                    merged.push((k, v));
                } else if let Some(slot) = merged.iter_mut().find(|(mk, _)| *mk == k) {
                    slot.1 = v;
                } else {
                    merged.push((k, v));
                }
            }
        }
        // Package overrides: `<path>/vendor/<namespace>/<locale>/<group>.php`.
        for (namespace, ns_rel) in dirs(facts, &format!("{path}/vendor")) {
            for (locale, rel) in dirs(facts, &ns_rel) {
                for file in facts.php_files_in(&rel) {
                    let group = file
                        .rsplit('/')
                        .next()
                        .unwrap_or(&file)
                        .trim_end_matches(".php")
                        .to_owned();
                    let key = (namespace.clone(), group.clone(), locale.clone());
                    let mut gaps = Vec::new();
                    let lines = read_group(facts, &file, &mut gaps);
                    gaps_by.entry(key.clone()).or_default().extend(gaps);
                    let entry = groups.entry(key).or_insert_with(|| LangGroup {
                        namespace: namespace.clone(),
                        group,
                        locale: locale.clone(),
                        lines: Vec::new(),
                        sources: Vec::new(),
                    });
                    entry.sources.push(file.clone());
                    replace_recursive(&mut entry.lines, lines);
                }
            }
        }
    }

    // `array_merge` renumbers integer keys from 0, in order.
    for lines in json.values_mut() {
        let mut next = 0i64;
        for (k, _) in lines.iter_mut() {
            if int_key(k).is_some() {
                *k = next.to_string();
                next += 1;
            }
        }
        let mut dedup: Vec<(String, String)> = Vec::new();
        for (k, v) in lines.drain(..) {
            match dedup.iter_mut().find(|(dk, _)| *dk == k) {
                Some(slot) => slot.1 = v,
                None => dedup.push((k, v)),
            }
        }
        dedup.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
        *lines = dedup;
    }

    out.has_files = !groups.is_empty() || !json.is_empty();
    for ((namespace, group, locale), g) in &groups {
        let gaps = gaps_by
            .remove(&(namespace.clone(), group.clone(), locale.clone()))
            .unwrap_or_default();
        let id = if namespace == "*" {
            format!("lang:{locale}/{group}")
        } else {
            format!("lang:{namespace}::{locale}/{group}")
        };
        let mut unit = Unit::new(
            Kind::Lang,
            id,
            if gaps.is_empty() {
                Status::Generated
            } else {
                Status::Partial
            },
        )
        .file("src/lang/lines.rs")
        .source(g.sources.first().cloned())
        .detail("lines", count_leaves(&g.lines))
        .detail("sources", &g.sources);
        if namespace != "*" {
            unit = unit.reason(format!(
                "the app's overrides of the package namespace `{namespace}`: the package's own lines are read by its service provider from its directory, so a key the app doesn't override answers the key itself"
            ));
        }
        unit.gaps = gaps;
        out.units.push(unit);
    }
    for (locale, lines) in &json {
        let gaps = json_gaps.remove(locale).unwrap_or_default();
        let mut unit = Unit::new(
            Kind::Lang,
            format!("lang:{locale}.json"),
            if gaps.is_empty() {
                Status::Generated
            } else {
                Status::Partial
            },
        )
        .file("src/lang/lines.rs")
        .source(json_sources.get(locale).and_then(|s| s.first().cloned()))
        .detail("lines", lines.len())
        .detail(
            "sources",
            json_sources.get(locale).cloned().unwrap_or_default(),
        );
        unit.gaps = gaps;
        out.units.push(unit);
    }

    // The locale settings.
    let mut settings_gaps = Vec::new();
    let locale = setting(facts, "locale", "APP_LOCALE", &mut settings_gaps);
    let fallback = setting(
        facts,
        "fallback_locale",
        "APP_FALLBACK_LOCALE",
        &mut settings_gaps,
    );
    let mut unit = Unit::new(
        Kind::Lang,
        "lang:settings",
        if settings_gaps.is_empty() {
            Status::Generated
        } else {
            Status::Partial
        },
    )
    .file("src/lang/mod.rs")
    .source(Some("config/app.php".to_owned()))
    .detail("locale", describe_setting(&locale))
    .detail("fallback_locale", describe_setting(&fallback));
    unit.gaps = settings_gaps;
    out.units.push(unit);

    out.lang = Lang {
        locale,
        fallback,
        json: json.into_iter().collect(),
        groups: groups.into_values().collect(),
    };
    out
}

fn describe_setting(s: &LangSetting) -> String {
    match &s.env {
        Some(env) => format!("env('{env}', '{}')", s.default),
        None => format!("'{}'", s.default),
    }
}

/// The subdirectories of a directory inside the app: (name, relative path), sorted.
fn dirs(facts: &Facts, rel: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(facts.app_dir.join(rel)) {
        for entry in entries.flatten() {
            if entry.path().is_dir() {
                let name = entry.file_name().to_string_lossy().into_owned();
                out.push((name.clone(), format!("{rel}/{name}")));
            }
        }
    }
    out.sort();
    out
}

/// `<path>/<locale>.json` files: (locale, relative path), sorted.
fn json_files(facts: &Facts, rel: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(facts.app_dir.join(rel)) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(locale) = name.strip_suffix(".json")
                && entry.path().is_file()
            {
                out.push((locale.to_owned(), format!("{rel}/{name}")));
            }
        }
    }
    out.sort();
    out
}

/// `config('app.<key>')` from `config/app.php`; Laravel's default when the app doesn't set it.
fn setting(facts: &Facts, key: &str, default_env: &str, gaps: &mut Vec<Gap>) -> LangSetting {
    app_setting(facts, key, default_env, "en", gaps)
}

/// `config('app.<key>')` from `config/app.php`, or Laravel's own default
/// (`env('<default_env>', '<default>')`) when the app doesn't set it.
pub fn app_setting(
    facts: &Facts,
    key: &str,
    default_env: &str,
    default: &str,
    gaps: &mut Vec<Gap>,
) -> LangSetting {
    let laravel = LangSetting {
        env: Some(default_env.to_owned()),
        default: default.to_owned(),
    };
    let Some(file) = facts.parse("config/app.php") else {
        return laravel;
    };
    let Some(Expr::Array(items)) = file.returned() else {
        return laravel;
    };
    let Some(item) = items
        .iter()
        .find(|i| matches!(&i.key, Some(Expr::Str(k)) if k == key))
    else {
        return laravel;
    };
    match &item.value {
        Expr::Str(s) => LangSetting {
            env: None,
            default: s.clone(),
        },
        Expr::Call(name, args) if name == "env" && !args.is_empty() && args.len() <= 2 => {
            match (Expr::positional(args, 0), Expr::positional(args, 1)) {
                (Some(Expr::Str(env)), None | Some(Expr::Null)) => LangSetting {
                    env: Some(env.clone()),
                    default: String::new(),
                },
                (Some(Expr::Str(env)), Some(Expr::Str(d))) => LangSetting {
                    env: Some(env.clone()),
                    default: d.clone(),
                },
                _ => {
                    gaps.push(computed_setting(key));
                    laravel
                }
            }
        }
        _ => {
            gaps.push(computed_setting(key));
            laravel
        }
    }
}

fn computed_setting(key: &str) -> Gap {
    Gap {
        class: GapClass::NotYet,
        construct: format!("config('app.{key}') computed in PHP"),
        location: Some("config/app.php".to_owned()),
        evidence: format!(
            "only a string or `env('NAME', 'default')` is read; the generated app uses Laravel's default `env('{}', 'en')`",
            if key == "locale" {
                "APP_LOCALE"
            } else {
                "APP_FALLBACK_LOCALE"
            }
        ),
        bridge: None,
    }
}

/// A `return [...]` language file. Values PHP computes (calls, constants) are gaps.
fn read_group(facts: &Facts, rel: &str, gaps: &mut Vec<Gap>) -> Vec<(String, LangNode)> {
    let source = std::fs::read_to_string(facts.app_dir.join(rel)).unwrap_or_default();
    let Some(file) = facts.parse(rel) else {
        return Vec::new();
    };
    match file.returned() {
        Some(Expr::Array(items)) => {
            let mut ctx = Reader {
                rel,
                source: &source,
                gaps,
            };
            ctx.array(items, "")
        }
        _ => {
            gaps.push(Gap {
                class: GapClass::NotYet,
                construct: "language file that doesn't return an array literal".to_owned(),
                location: Some(rel.to_owned()),
                evidence: "the generator reads `return [...]` language files as data".to_owned(),
                bridge: None,
            });
            Vec::new()
        }
    }
}

struct Reader<'a> {
    rel: &'a str,
    source: &'a str,
    gaps: &'a mut Vec<Gap>,
}

impl Reader<'_> {
    fn array(&mut self, items: &[crate::php::ArrayItem], prefix: &str) -> Vec<(String, LangNode)> {
        let mut out: Vec<(String, LangNode)> = Vec::new();
        let mut next: Option<i64> = None;
        for item in items {
            if item.spread {
                self.gap(prefix, "spread (`...`) in a language array");
                continue;
            }
            let key = match &item.key {
                None => {
                    let k = next.map_or(0, |n| n + 1);
                    k.to_string()
                }
                Some(Expr::Str(s)) => match int_key(s) {
                    Some(n) => n.to_string(),
                    None => s.clone(),
                },
                Some(Expr::Int(n)) => n.to_string(),
                Some(Expr::Unary(UnOp::Neg, inner)) if matches!(**inner, Expr::Int(_)) => {
                    let Expr::Int(n) = **inner else { continue };
                    (-n).to_string()
                }
                Some(Expr::Bool(b)) => i64::from(*b).to_string(),
                Some(Expr::Null) => String::new(),
                Some(Expr::Float(f)) => (*f as i64).to_string(),
                Some(_) => {
                    self.gap(prefix, "computed key in a language array");
                    continue;
                }
            };
            if let Some(n) = int_key(&key) {
                next = Some(next.map_or(n, |m| m.max(n)));
            }
            let path = if prefix.is_empty() {
                key.clone()
            } else {
                format!("{prefix}.{key}")
            };
            let Some(value) = self.node(&item.value, &path) else {
                continue;
            };
            match out.iter_mut().find(|(k, _)| *k == key) {
                Some(slot) => slot.1 = value,
                None => out.push((key, value)),
            }
        }
        out
    }

    fn node(&mut self, e: &Expr, path: &str) -> Option<LangNode> {
        Some(match e {
            Expr::Array(items) => LangNode::Group(self.array(items, path)),
            Expr::Int(n) => LangNode::Scalar {
                php: n.to_string(),
                json: n.to_string(),
            },
            Expr::Float(f) => LangNode::Scalar {
                php: php_float(*f),
                json: format!("{f:?}"),
            },
            Expr::Bool(b) => LangNode::Scalar {
                php: if *b { "1" } else { "" }.to_owned(),
                json: b.to_string(),
            },
            Expr::Null => LangNode::Scalar {
                php: String::new(),
                json: "null".to_owned(),
            },
            Expr::Unary(UnOp::Neg, inner) => match &**inner {
                Expr::Int(n) => LangNode::Scalar {
                    php: (-n).to_string(),
                    json: (-n).to_string(),
                },
                Expr::Float(f) => LangNode::Scalar {
                    php: php_float(-f),
                    json: format!("{:?}", -f),
                },
                _ => return self.computed(path, e),
            },
            other => match text(other) {
                Some(t) => LangNode::Text(t),
                None => return self.computed(path, e),
            },
        })
    }

    fn computed(&mut self, path: &str, e: &Expr) -> Option<LangNode> {
        let what = crate::body::describe(e);
        self.gap(path, &format!("language line computed in PHP ({what})"));
        None
    }

    fn gap(&mut self, path: &str, construct: &str) {
        let line = line_of(self.source, path.rsplit('.').next().unwrap_or(path));
        self.gaps.push(Gap {
            class: GapClass::NotYet,
            construct: construct.to_owned(),
            location: Some(match line {
                Some(l) => format!("{}:{l}", self.rel),
                None => self.rel.to_owned(),
            }),
            evidence: format!(
                "`{path}` isn't a literal: language files are read as data; the key is left out, so it answers the key itself"
            ),
            bridge: None,
        });
    }
}

/// A constant string expression: literals, constant interpolation and `.`.
fn text(e: &Expr) -> Option<String> {
    match e {
        Expr::Str(s) => Some(s.clone()),
        Expr::Interp(parts) => {
            let mut out = String::new();
            for p in parts {
                out.push_str(&text(p)?);
            }
            Some(out)
        }
        Expr::Binary(BinOp::Concat, l, r) => Some(text(l)? + &text(r)?),
        _ => None,
    }
}

/// The line where `'key' =>` is written, for gap locations.
fn line_of(source: &str, key: &str) -> Option<usize> {
    for quote in ['\'', '"'] {
        let needle = format!("{quote}{key}{quote}");
        let mut from = 0;
        while let Some(i) = source[from..].find(&needle) {
            let at = from + i;
            let after = source[at + needle.len()..].trim_start();
            if after.starts_with("=>") {
                return Some(source[..at].matches('\n').count() + 1);
            }
            from = at + needle.len();
        }
    }
    None
}

/// PHP's integer array keys: a string in canonical decimal form is stored as an integer.
pub fn int_key(s: &str) -> Option<i64> {
    let digits = s.strip_prefix('-').unwrap_or(s);
    if digits.is_empty()
        || !digits.bytes().all(|b| b.is_ascii_digit())
        || (digits.len() > 1 && digits.starts_with('0'))
        || s == "-0"
    {
        return None;
    }
    s.parse().ok()
}

/// `array_replace_recursive($base, $replacement)`.
pub fn replace_recursive(base: &mut Vec<(String, LangNode)>, replacement: Vec<(String, LangNode)>) {
    for (k, v) in replacement {
        match base.iter_mut().find(|(bk, _)| *bk == k) {
            Some((_, slot)) => match (slot, v) {
                (LangNode::Group(b), LangNode::Group(r)) => replace_recursive(b, r),
                (slot, v) => *slot = v,
            },
            None => base.push((k, v)),
        }
    }
}

fn count_leaves(lines: &[(String, LangNode)]) -> usize {
    lines
        .iter()
        .map(|(_, n)| match n {
            LangNode::Group(items) => count_leaves(items),
            _ => 1,
        })
        .sum()
}

/// A JSON language file: (key, PHP string) in file order. `null` values are left out (Laravel's
/// `isset` skips them); arrays and objects are gaps.
fn read_json(facts: &Facts, rel: &str, gaps: &mut Vec<Gap>) -> Vec<(String, String)> {
    let Ok(text) = std::fs::read_to_string(facts.app_dir.join(rel)) else {
        return Vec::new();
    };
    let parsed: Result<Ordered, _> = serde_json::from_str(&text);
    let Ok(Ordered(entries)) = parsed else {
        gaps.push(Gap {
            class: GapClass::NotYet,
            construct: "language JSON file that isn't a JSON object".to_owned(),
            location: Some(rel.to_owned()),
            evidence: "PHP throws \"contains an invalid JSON structure\" for it".to_owned(),
            bridge: None,
        });
        return Vec::new();
    };
    let mut out = Vec::new();
    for (k, v) in entries {
        let s = match v {
            serde_json::Value::String(s) => s,
            serde_json::Value::Bool(true) => "1".to_owned(),
            serde_json::Value::Bool(false) => String::new(),
            serde_json::Value::Null => continue,
            serde_json::Value::Number(n) => match n.as_i64() {
                Some(i) => i.to_string(),
                None => php_float(n.as_f64().unwrap_or(0.0)),
            },
            _ => {
                gaps.push(Gap {
                    class: GapClass::NotYet,
                    construct: "JSON language line that is an array or object".to_owned(),
                    location: Some(rel.to_owned()),
                    evidence: format!("`{k}`: left out, so it answers the key itself"),
                    bridge: None,
                });
                continue;
            }
        };
        out.push((k, s));
    }
    out
}

/// A JSON object's members in file order.
struct Ordered(Vec<(String, serde_json::Value)>);

impl<'de> Deserialize<'de> for Ordered {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Ordered;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a JSON object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Ordered, A::Error> {
                let mut out = Vec::new();
                while let Some((k, v)) = map.next_entry::<String, serde_json::Value>()? {
                    match out
                        .iter_mut()
                        .find(|e: &&mut (String, serde_json::Value)| e.0 == k)
                    {
                        Some(slot) => slot.1 = v,
                        None => out.push((k, v)),
                    }
                }
                Ok(Ordered(out))
            }
        }
        deserializer.deserialize_map(V)
    }
}

/// What a literal key gives in every locale the app has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyKind {
    /// A string in every locale (or the key itself).
    Text,
    /// A whole group (an array) in every locale.
    Group,
    /// A string in one locale and an array in another.
    Mixed,
}

/// Whether `__($key)` gives a string or an array, by `Translator::get`'s rules, in each of the
/// app's locales (with the fallback locale behind each).
pub fn key_kind(lang: &Lang, key: &str) -> KeyKind {
    let mut locales: Vec<&str> = lang.json.iter().map(|(l, _)| l.as_str()).collect();
    locales.extend(lang.groups.iter().map(|g| g.locale.as_str()));
    locales.sort_unstable();
    locales.dedup();
    let (namespace, group, item) = translator::parse_key(key);
    let (mut text, mut array) = (false, false);
    for locale in locales {
        if lang
            .json
            .iter()
            .any(|(l, lines)| l == locale && lines.iter().any(|(k, _)| k == key))
        {
            text = true;
            continue;
        }
        let mut found = None;
        for l in [locale, lang.fallback.default.as_str()] {
            let lines = lang
                .groups
                .iter()
                .find(|g| g.namespace == namespace && g.group == group && g.locale == l)
                .map_or(&[][..], |g| g.lines.as_slice());
            let node = match item {
                None => Some(LangNode::Group(lines.to_vec())),
                Some(item) => node_at(lines, item),
            };
            match node {
                Some(LangNode::Text(_)) => found = Some(false),
                Some(LangNode::Group(items)) if !items.is_empty() => found = Some(true),
                _ => continue,
            }
            break;
        }
        match found {
            Some(true) => array = true,
            _ => text = true,
        }
    }
    match (text, array) {
        (_, false) => KeyKind::Text,
        (false, true) => KeyKind::Group,
        (true, true) => KeyKind::Mixed,
    }
}

/// `Arr::get($lines, $item)` on the generator's tables.
fn node_at(lines: &[(String, LangNode)], item: &str) -> Option<LangNode> {
    if let Some((_, n)) = lines.iter().find(|(k, _)| k == item) {
        return Some(n.clone());
    }
    if !item.contains('.') {
        return None;
    }
    let mut current = lines;
    let mut node = None;
    for segment in item.split('.') {
        let (_, n) = current.iter().find(|(k, _)| k == segment)?;
        node = Some(n.clone());
        current = match n {
            LangNode::Group(items) => items.as_slice(),
            _ => &[],
        };
    }
    node
}

/// A float as PHP's `(string)` writes it (`precision=14`).
pub fn php_float(f: f64) -> String {
    translator::php_float(f)
}

/// The generated crate's translator, compiled here too: the generator's tests check it, and
/// [`php_float`] is the same code.
#[path = "../templates/laravel-rust/lang_translator.rs"]
#[allow(dead_code)]
pub mod translator;

#[cfg(test)]
mod tests {
    use super::translator::*;

    static LINES: &[(&str, Node)] = &[
        ("welcome", Node::Text("Welcome, :name!")),
        ("apples", Node::Text("{0} none|[1,19] some|[20,*] many")),
        ("items", Node::Text("one item|:count items")),
        ("nested", Node::Group(&[("deep", Node::Text("Deep :Name"))])),
        ("max", Node::Scalar("5", "5")),
    ];
    static TR: &[(&str, Node)] = &[("welcome", Node::Text("Hoş geldin, :name!"))];
    static TABLES: Tables = Tables {
        json: &[("tr", &[("Hello", "Merhaba"), ("Zero", "0")])],
        groups: &[
            Group {
                namespace: "*",
                group: "messages",
                locale: "en",
                lines: LINES,
            },
            Group {
                namespace: "*",
                group: "messages",
                locale: "tr",
                lines: TR,
            },
        ],
    };

    fn t(locale: &'static str) -> Translator<'static> {
        Translator {
            tables: &TABLES,
            locale,
            fallback: "en",
            unsettled: std::cell::Cell::new(None),
        }
    }

    #[test]
    fn get_and_fallback_like_laravel() {
        let r = [("name", Arg::from("ayşe"))];
        assert_eq!(
            t("tr")
                .get("messages.welcome", &r, None, true)
                .into_text()
                .unwrap(),
            "Hoş geldin, ayşe!"
        );
        assert_eq!(
            t("tr")
                .get("messages.nested.deep", &r, None, true)
                .into_text()
                .unwrap(),
            "Deep Ayşe"
        );
        assert_eq!(
            t("tr").get("Hello", &[], None, true).into_text().unwrap(),
            "Merhaba"
        );
        // A JSON line `"0"` is falsy: the key answers.
        assert_eq!(
            t("tr").get("Zero", &[], None, true).into_text().unwrap(),
            "Zero"
        );
        // A non-string leaf is a miss.
        assert_eq!(
            t("en")
                .get("messages.max", &[], None, true)
                .into_text()
                .unwrap(),
            "messages.max"
        );
        assert_eq!(
            t("en").get("messages", &[], None, true).to_json_string(),
            "{\"welcome\":\"Welcome, :name!\",\"apples\":\"{0} none|[1,19] some|[20,*] many\",\"items\":\"one item|:count items\",\"nested\":{\"deep\":\"Deep :Name\"},\"max\":5}"
        );
    }

    #[test]
    fn a_group_of_lines_has_no_text() {
        assert_eq!(
            t("en").get("messages.nested", &[], None, true).into_text(),
            None
        );
        assert_eq!(
            t("en").choice("messages.nested", Number::Int(2), &[], None),
            None
        );
    }

    #[test]
    fn choice_like_laravel() {
        assert_eq!(
            t("en")
                .choice("messages.apples", Number::Int(0), &[], None)
                .unwrap(),
            "none"
        );
        assert_eq!(
            t("en")
                .choice("messages.apples", Number::Int(7), &[], None)
                .unwrap(),
            "some"
        );
        assert_eq!(
            t("en")
                .choice("messages.apples", Number::Int(25), &[], None)
                .unwrap(),
            "many"
        );
        assert_eq!(
            t("en")
                .choice("messages.items", Number::Int(1), &[], None)
                .unwrap(),
            "one item"
        );
        assert_eq!(
            t("en")
                .choice("messages.items", Number::Int(3), &[], None)
                .unwrap(),
            "3 items"
        );
        // `tr` has no `items`: the fallback locale's plural rule applies (`tr`'s would give 0).
        assert_eq!(
            t("tr")
                .choice("messages.items", Number::Int(3), &[], None)
                .unwrap(),
            "3 items"
        );
        assert_eq!(plural_index("ru", Number::Int(22)), 1);
        assert_eq!(plural_index("ar", Number::Int(105)), 3);
        assert_eq!(plural_index("tr", Number::Int(5)), 0);
    }

    #[test]
    fn replacements_like_strtr() {
        let r = [("a", Arg::from("x")), ("ab", Arg::from("y"))];
        assert_eq!(make_replacements(":ab :a :A :AB", &r), "y x X Y");
        assert_eq!(
            make_replacements(":n", &[("n", Arg::Float(0.1 + 0.2))]),
            "0.3"
        );
    }

    /// The rows of php/tests/fixtures/text-case.json, which Laravel's translator wrote.
    #[test]
    fn replacements_change_case_like_php() {
        let table: serde_json::Value =
            serde_json::from_str(include_str!("../../../php/tests/fixtures/text-case.json"))
                .unwrap();
        let old = &table["answers"]["12"]["lines"];
        let rows = table["answers"]["13"]["lines"].as_array().unwrap();
        assert!(rows.len() >= 10);
        for (i, row) in rows.iter().enumerate() {
            let replace: Vec<(&str, Arg)> = row[1]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.as_str(), Arg::from(v.as_str().unwrap())))
                .collect();
            let line = row[0].as_str().unwrap();
            // Laravel 13's `Str::ucfirst()` is another: where they differ the answer is marked.
            let alike = old[i] == *row;
            assert_eq!(replacements_settled(line, &replace), alike, "{row}");
            if alike {
                assert_eq!(
                    make_replacements(line, &replace),
                    row[2].as_str().unwrap(),
                    "{row}"
                );
            }
        }
    }

    /// A replacement PHP 8.3 to 8.6 upper-case differently marks the answer, only where the line
    /// asks for it in upper case.
    #[test]
    fn a_replacement_the_versions_change_differently_is_marked() {
        for (key, value, unsettled) in [
            ("messages.nested.deep", "\u{19B}", true),
            ("messages.nested", "\u{19B}", true),
            ("messages.nested.deep", "a\u{19B}", false),
            ("messages.welcome", "\u{19B}", false),
        ] {
            let t = t("en");
            t.get(key, &[("name", Arg::from(value))], None, true);
            assert_eq!(t.unsettled.get().is_some(), unsettled, "{key} {value:?}");
        }
    }

    #[test]
    fn keys_parse_like_laravel() {
        assert_eq!(parse_key("pkg::file.a.b"), ("pkg", "file", Some("a.b")));
        assert_eq!(parse_key("file"), ("*", "file", None));
        assert_eq!(super::int_key("01"), None);
        assert_eq!(super::int_key("-3"), Some(-3));
    }
}
