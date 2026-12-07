//! crates.io search, used to suggest community crates for packages the seed table doesn't know.
//!
//! Follows the crates.io crawler policy: at most one request per second, and a User-Agent
//! naming the tool and where to find it. Responses are cached on disk; `--offline` reads only
//! the cache. Search results are candidates for a human to check, never a verified mapping.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::report::CrateCandidate;

pub const USER_AGENT: &str = concat!(
    "cognate-audit/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/brf-tech/cognate-laravel)"
);
const API: &str = "https://crates.io/api/v1/crates";
const MIN_INTERVAL: Duration = Duration::from_millis(1100);
/// Cached results older than this are fetched again when online.
const CACHE_TTL_SECS: u64 = 7 * 24 * 3600;
const CACHE_DIR: &str = "search-v1";

#[derive(Debug, Clone)]
pub enum Outcome {
    Found {
        candidates: Vec<CrateCandidate>,
        from_cache: bool,
    },
    /// `--offline` and no cached result.
    OfflineMiss,
    Error(String),
}

pub trait Source {
    fn search(&mut self, query: &str) -> Outcome;
}

pub struct CratesIo {
    cache_dir: Option<PathBuf>,
    offline: bool,
    now: u64,
    last_request: Option<Instant>,
    agent: Option<ureq::Agent>,
    pub requests: usize,
}

impl CratesIo {
    pub fn new(cache_dir: Option<PathBuf>, offline: bool, now: u64) -> Self {
        Self {
            cache_dir,
            offline,
            now,
            last_request: None,
            agent: None,
            requests: 0,
        }
    }

    fn cache_path(&self, query: &str) -> Option<PathBuf> {
        self.cache_dir.as_ref().map(|dir| {
            dir.join(CACHE_DIR)
                .join(format!("{}.json", cache_key(query)))
        })
    }

    fn read_cache(&self, query: &str) -> Option<(u64, Value)> {
        let text = fs::read_to_string(self.cache_path(query)?).ok()?;
        let value: Value = serde_json::from_str(&text).ok()?;
        let fetched_at = value.get("fetched_at")?.as_u64()?;
        Some((fetched_at, value.get("body")?.clone()))
    }

    fn write_cache(&self, query: &str, body: &Value) {
        let Some(path) = self.cache_path(query) else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let entry = serde_json::json!({ "query": query, "fetched_at": self.now, "body": body });
        if let Ok(text) = serde_json::to_string_pretty(&entry) {
            let _ = fs::write(path, text + "\n");
        }
    }

    fn fetch(&mut self, query: &str) -> Result<Value, String> {
        if let Some(last) = self.last_request {
            let elapsed = last.elapsed();
            if elapsed < MIN_INTERVAL {
                thread::sleep(MIN_INTERVAL - elapsed);
            }
        }
        let agent = self.agent.get_or_insert_with(|| {
            ureq::Agent::config_builder()
                .timeout_global(Some(Duration::from_secs(30)))
                .user_agent(USER_AGENT)
                .build()
                .into()
        });
        self.last_request = Some(Instant::now());
        self.requests += 1;
        let mut response = agent
            .get(API)
            .query("q", query)
            .query("per_page", "5")
            .call()
            .map_err(|e| format!("crates.io search for `{query}` failed: {e}"))?;
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|e| format!("crates.io response for `{query}`: {e}"))?;
        serde_json::from_str(&body)
            .map_err(|e| format!("crates.io response for `{query}` isn't JSON: {e}"))
    }
}

impl Source for CratesIo {
    fn search(&mut self, query: &str) -> Outcome {
        let cached = self.read_cache(query);
        if let Some((fetched_at, body)) = &cached
            && (self.offline || self.now.saturating_sub(*fetched_at) < CACHE_TTL_SECS)
        {
            return Outcome::Found {
                candidates: parse_search(body),
                from_cache: true,
            };
        }
        if self.offline {
            return Outcome::OfflineMiss;
        }
        match self.fetch(query) {
            Ok(body) => {
                self.write_cache(query, &body);
                Outcome::Found {
                    candidates: parse_search(&body),
                    from_cache: false,
                }
            }
            Err(error) => match cached {
                Some((_, body)) => Outcome::Found {
                    candidates: parse_search(&body),
                    from_cache: true,
                },
                None => Outcome::Error(error),
            },
        }
    }
}

/// The cache file name for a query: lower-case ASCII letters, digits and dashes.
pub fn cache_key(query: &str) -> String {
    let mut key: String = query
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    while key.contains("--") {
        key = key.replace("--", "-");
    }
    let key = key.trim_matches('-');
    if key.is_empty() {
        "_".to_owned()
    } else {
        key.to_owned()
    }
}

/// The results of a crates.io `GET /api/v1/crates?q=...` response, in its order.
pub fn parse_search(body: &Value) -> Vec<CrateCandidate> {
    let Some(crates) = body.get("crates").and_then(Value::as_array) else {
        return Vec::new();
    };
    crates
        .iter()
        .filter_map(|c| {
            let name = c.get("name")?.as_str()?.to_owned();
            let version = ["max_stable_version", "max_version", "newest_version"]
                .iter()
                .find_map(|k| c.get(*k).and_then(Value::as_str))
                .unwrap_or("")
                .to_owned();
            Some(CrateCandidate {
                url: format!("https://crates.io/crates/{name}"),
                name,
                version,
                downloads: c.get("downloads").and_then(Value::as_u64).unwrap_or(0),
                recent_downloads: c.get("recent_downloads").and_then(Value::as_u64),
                updated_at: c
                    .get("updated_at")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                description: c
                    .get("description")
                    .and_then(Value::as_str)
                    .map(|d| d.trim().to_owned()),
            })
        })
        .collect()
}

/// The search terms for a Composer package: its name without the vendor and without words
/// that only say "for Laravel" or "for PHP" (`spatie/laravel-permission` -> `permission`).
pub fn query_for(package: &str) -> Option<String> {
    let name = package
        .rsplit('/')
        .next()
        .unwrap_or(package)
        .to_ascii_lowercase();
    let mut name = name.as_str();
    for prefix in ["laravel-", "php-", "lumen-"] {
        name = name.strip_prefix(prefix).unwrap_or(name);
    }
    for suffix in ["-for-laravel", "-laravel", "-php", "-bundle"] {
        name = name.strip_suffix(suffix).unwrap_or(name);
    }
    let mut words: Vec<&str> = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty() && !matches!(*w, "laravel" | "php"))
        .map(|w| {
            if w.len() > 6 {
                w.strip_prefix("php").unwrap_or(w)
            } else {
                w
            }
        })
        .collect();
    // `twilio/sdk`: a name that only says what kind of package it is keeps its vendor.
    if !words.is_empty()
        && words.iter().all(|w| GENERIC_WORDS.contains(w))
        && let Some((vendor, _)) = package.split_once('/')
    {
        words.insert(0, vendor);
    }
    if words.is_empty() {
        None
    } else {
        Some(words.join(" "))
    }
}

/// Words that say what kind of package it is, not what it does.
const GENERIC_WORDS: &[&str] = &[
    "sdk",
    "api",
    "client",
    "library",
    "lib",
    "package",
    "plugin",
    "core",
    "tools",
    "toolkit",
    "helper",
    "helpers",
    "support",
    "bridge",
    "bundle",
    "integration",
    "framework",
];

/// Whether a search result is about the query at all: its name contains one of the query's
/// words, or its description contains the whole query. crates.io also matches keywords and
/// categories, which brings in unrelated crates.
pub fn is_relevant(candidate: &CrateCandidate, query: &str) -> bool {
    let name = candidate.name.to_ascii_lowercase();
    let query = query.to_ascii_lowercase();
    query
        .split(' ')
        .any(|word| word.len() >= 3 && !GENERIC_WORDS.contains(&word) && name.contains(word))
        || candidate
            .description
            .as_deref()
            .is_some_and(|d| d.to_ascii_lowercase().contains(&query))
}

/// Whether a candidate is solid enough to call the package `crate` (a rough threshold, see
/// `docs/audit.md`): 10,000 downloads and an update within two years of the audit.
pub fn is_strong(candidate: &CrateCandidate, now: u64) -> bool {
    candidate.downloads >= 10_000
        && crate::time::parse_rfc3339_date(&candidate.updated_at)
            .is_some_and(|updated| now.saturating_sub(updated) <= 730 * 24 * 3600)
}

/// Where the cache lives by default: `$XDG_CACHE_HOME`, `~/.cache` or `%LOCALAPPDATA%`.
pub fn default_cache_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".cache")))?;
    Some(base.join("cognate-audit").join("crates-io"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queries() {
        assert_eq!(
            query_for("spatie/laravel-permission").as_deref(),
            Some("permission")
        );
        assert_eq!(query_for("maatwebsite/excel").as_deref(), Some("excel"));
        assert_eq!(
            query_for("barryvdh/laravel-dompdf").as_deref(),
            Some("dompdf")
        );
        assert_eq!(
            query_for("intervention/image-laravel").as_deref(),
            Some("image")
        );
        assert_eq!(
            query_for("phpoffice/phpspreadsheet").as_deref(),
            Some("spreadsheet")
        );
        assert_eq!(query_for("twilio/sdk").as_deref(), Some("twilio sdk"));
        assert_eq!(query_for("aws/aws-sdk-php").as_deref(), Some("aws sdk"));
        assert_eq!(query_for("acme/laravel").as_deref(), None);
    }

    #[test]
    fn relevance() {
        let candidate = |name: &str, description: &str| CrateCandidate {
            name: name.to_owned(),
            version: "1.0.0".to_owned(),
            downloads: 0,
            recent_downloads: None,
            updated_at: String::new(),
            description: Some(description.to_owned()),
            url: String::new(),
        };
        assert!(is_relevant(&candidate("permission", "x"), "permission"));
        assert!(is_relevant(
            &candidate("role-system", "Role and permission checks"),
            "permission"
        ));
        assert!(!is_relevant(
            &candidate("authentik-client", "API client for authentik"),
            "permission"
        ));
        assert!(!is_relevant(
            &candidate("github-copilot-sdk", "Copilot SDK"),
            "twilio sdk"
        ));
        assert!(is_relevant(
            &candidate("twilio-rs", "Twilio API client"),
            "twilio sdk"
        ));
    }

    #[test]
    fn cache_keys_are_safe_file_names() {
        assert_eq!(cache_key("permission"), "permission");
        assert_eq!(cache_key("x\"><script>"), "x-script");
        assert_eq!(cache_key("../../etc"), "etc");
        assert_eq!(cache_key("///"), "_");
    }
}
