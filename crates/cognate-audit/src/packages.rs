//! Maps the packages in `composer.lock` to Laravel Rust: built in, a community crate, the
//! Cognate bridge, a gap, or dev tooling. Rules are listed in `docs/audit.md`.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use serde_json::Value;

use crate::crates_io::{self, Outcome, Source};
use crate::report::{Package, Packages};
use crate::seed::{self, ALL_KINDS, Kind};

pub struct LockPackage {
    pub name: String,
    pub version: String,
    pub dev: bool,
    pub requires: Vec<String>,
}

pub fn parse_lock(text: &str) -> Result<Vec<LockPackage>, String> {
    let lock: Value =
        serde_json::from_str(text).map_err(|e| format!("composer.lock isn't valid JSON: {e}"))?;
    let mut out = Vec::new();
    for (key, dev) in [("packages", false), ("packages-dev", true)] {
        let Some(list) = lock.get(key).and_then(Value::as_array) else {
            continue;
        };
        for package in list {
            let Some(name) = package.get("name").and_then(Value::as_str) else {
                continue;
            };
            let requires = package
                .get("require")
                .and_then(Value::as_object)
                .map(|r| r.keys().filter(|k| is_package_name(k)).cloned().collect())
                .unwrap_or_default();
            out.push(LockPackage {
                name: name.to_ascii_lowercase(),
                version: package
                    .get("version")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                dev,
                requires,
            });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// `vendor/name`, not `php`, `ext-*`, `lib-*` or `composer-*`.
fn is_package_name(name: &str) -> bool {
    name.contains('/')
}

/// The `require` and `require-dev` keys of a `composer.json`.
pub fn direct_requirements(text: &str) -> Result<(BTreeSet<String>, Option<String>), String> {
    let json: Value =
        serde_json::from_str(text).map_err(|e| format!("composer.json isn't valid JSON: {e}"))?;
    let mut names = BTreeSet::new();
    for key in ["require", "require-dev"] {
        if let Some(map) = json.get(key).and_then(Value::as_object) {
            names.extend(
                map.keys()
                    .filter(|k| is_package_name(k))
                    .map(|k| k.to_ascii_lowercase()),
            );
        }
    }
    let php = json
        .get("require")
        .and_then(|r| r.get("php"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    Ok((names, php))
}

pub struct Mapping {
    pub packages: Packages,
    pub warnings: Vec<String>,
}

/// Classifies every locked package. `direct` lists the packages the app asks for; `None`
/// treats every locked package as direct (no `composer.json`).
pub fn map(
    lock: &[LockPackage],
    direct: Option<&BTreeSet<String>>,
    source: &mut dyn Source,
    now: u64,
) -> Mapping {
    let mut warnings = Vec::new();
    let by_name: HashMap<&str, &LockPackage> = lock.iter().map(|p| (p.name.as_str(), p)).collect();
    let is_direct = |name: &str| direct.is_none_or(|d| d.contains(name));

    let mut direct_out = Vec::new();
    let mut categories: HashMap<&str, Kind> = HashMap::new();
    let mut errors = 0usize;
    for package in lock.iter().filter(|p| is_direct(&p.name)) {
        let entry = classify_direct(package, source, now, &mut errors);
        categories.insert(
            package.name.as_str(),
            Kind::parse(&entry.category).unwrap_or(Kind::Bridge),
        );
        direct_out.push(entry);
    }
    if errors > 0 {
        warnings.push(format!(
            "crates.io could not be reached for {errors} package(s); they are reported as `bridge` without candidates"
        ));
    }

    // Which direct packages pull in each transitive one.
    let mut roots: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for root in lock.iter().filter(|p| is_direct(&p.name)) {
        let mut queue: VecDeque<&str> = root.requires.iter().map(String::as_str).collect();
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        while let Some(name) = queue.pop_front() {
            let name = name.to_ascii_lowercase();
            let Some(package) = by_name.get(name.as_str()) else {
                continue;
            };
            let name = package.name.as_str();
            if is_direct(name) || !seen.insert(name) {
                continue;
            }
            roots.entry(name).or_default().insert(root.name.as_str());
            queue.extend(package.requires.iter().map(String::as_str));
        }
    }

    let mut transitive = Vec::new();
    for package in lock.iter().filter(|p| !is_direct(&p.name)) {
        let via: Vec<String> = roots
            .get(package.name.as_str())
            .map(|r| r.iter().map(|s| (*s).to_owned()).collect())
            .unwrap_or_default();
        let (category, source_name, note, crates) = if package.dev {
            (Kind::DevTooling, "inherited", None, Vec::new())
        } else if let Some(entry) = seed::lookup(&package.name) {
            (
                entry.kind,
                "seed",
                non_empty(entry.note),
                entry.crates.iter().map(|c| (*c).to_owned()).collect(),
            )
        } else {
            // The most favourable category among the roots: a dependency needs no action of
            // its own as long as one package that needs it is handled.
            let best = via
                .iter()
                .filter_map(|r| categories.get(r.as_str()).copied())
                .min()
                .unwrap_or(Kind::Bridge);
            (best, "inherited", None, Vec::new())
        };
        transitive.push(Package {
            name: package.name.clone(),
            version: package.version.clone(),
            dev: package.dev,
            category: category.as_str().to_owned(),
            source: source_name.to_owned(),
            note,
            crates,
            candidates: Vec::new(),
            lookup: "skipped".to_owned(),
            query: None,
            via,
        });
    }

    let mut summary: BTreeMap<String, usize> = ALL_KINDS
        .iter()
        .map(|k| (k.as_str().to_owned(), 0))
        .collect();
    for package in &direct_out {
        *summary.entry(package.category.clone()).or_default() += 1;
    }
    Mapping {
        packages: Packages {
            lock_found: true,
            summary,
            transitive_count: transitive.len(),
            direct: direct_out,
            transitive,
        },
        warnings,
    }
}

fn non_empty(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_owned())
}

fn classify_direct(
    package: &LockPackage,
    source: &mut dyn Source,
    now: u64,
    errors: &mut usize,
) -> Package {
    let mut out = Package {
        name: package.name.clone(),
        version: package.version.clone(),
        dev: package.dev,
        category: String::new(),
        source: String::new(),
        note: None,
        crates: Vec::new(),
        candidates: Vec::new(),
        lookup: "skipped".to_owned(),
        query: None,
        via: Vec::new(),
    };
    if let Some(entry) = seed::lookup(&package.name) {
        out.category = entry.kind.as_str().to_owned();
        out.source = "seed".to_owned();
        out.note = non_empty(entry.note);
        out.crates = entry.crates.iter().map(|c| (*c).to_owned()).collect();
        out.lookup = "seed".to_owned();
        return out;
    }
    if package.dev {
        out.category = Kind::DevTooling.as_str().to_owned();
        out.source = "default".to_owned();
        out.note = Some("In require-dev: development tooling doesn't move to Rust.".to_owned());
        return out;
    }
    out.source = "default".to_owned();
    out.category = Kind::Bridge.as_str().to_owned();
    let Some(query) = crates_io::query_for(&package.name) else {
        out.note = Some(
            "No search terms left after removing the vendor and \"laravel\"/\"php\".".to_owned(),
        );
        return out;
    };
    match source.search(&query) {
        Outcome::Found {
            candidates,
            from_cache,
        } => {
            let candidates: Vec<_> = candidates
                .into_iter()
                .filter(|c| crates_io::is_relevant(c, &query))
                .take(3)
                .collect();
            out.lookup = if from_cache { "cache" } else { "network" }.to_owned();
            out.source = "crates.io".to_owned();
            if candidates.iter().any(|c| crates_io::is_strong(c, now)) {
                out.category = Kind::Crate.as_str().to_owned();
                out.note = Some(
                    "crates.io search candidates: check them before relying on one.".to_owned(),
                );
            } else if candidates.is_empty() {
                out.note = Some(
                    "No matching crates.io results: keep it in PHP through the bridge.".to_owned(),
                );
            } else {
                out.note = Some(
                    "Only weak crates.io results (under 10,000 downloads or no update in two years): keep it in PHP through the bridge unless one fits."
                        .to_owned(),
                );
            }
            out.candidates = candidates;
        }
        Outcome::OfflineMiss => {
            out.lookup = "offline-miss".to_owned();
            out.note = Some("Not looked up: --offline and no cached crates.io result.".to_owned());
        }
        Outcome::Error(error) => {
            *errors += 1;
            out.lookup = "error".to_owned();
            out.note = Some(error);
        }
    }
    out.query = Some(query);
    out
}

pub fn empty() -> Packages {
    Packages {
        lock_found: false,
        summary: ALL_KINDS
            .iter()
            .map(|k| (k.as_str().to_owned(), 0))
            .collect(),
        direct: Vec::new(),
        transitive_count: 0,
        transitive: Vec::new(),
    }
}
