//! The optional configuration file (`--config cognate-diff.toml`).
//!
//! ```toml
//! [compare]
//! headers = ["content-type", "location"]     # response headers compared (set-cookie always is)
//! timestamps = "canonical"                    # canonical | mask | off
//! clock = "recorded"                          # recorded: targets run at the recorded time; real
//! noise = "route"                             # route: a noisy field is noisy for its whole route; request; off
//! ignore_tables = ["sessions", "cache", "cache_locks", "sqlite_sequence"]
//!
//! [[ignore]]                                  # fields never compared
//! route = "GET api/posts*"                    # glob over "METHOD route-uri", default "*"
//! paths = ["body/json/meta/**", "db/audits/**"]
//! reason = "audit rows carry the request id"
//!
//! [[replace]]                                 # regex rewrites of text bodies and string values
//! pattern = "req_[0-9a-f]{16}"
//! with = "<request-id>"
//!
//! [env]                                       # extra environment for the PHP targets
//! MAIL_MAILER = "array"
//! ```

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;

use crate::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Timestamps {
    /// Parsed and rewritten as `YYYY-MM-DDTHH:MM:SSZ` (UTC, fractional seconds dropped).
    #[default]
    Canonical,
    /// Replaced by `<timestamp>`.
    Mask,
    /// Left alone.
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Clock {
    /// Each request runs at the time the test ran it (`X-Cognate-Replay-Now`).
    #[default]
    Recorded,
    Real,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum NoiseScope {
    /// A field that differed between primary and secondary on one request of a route is
    /// noise on every request of that route (array indices and row keys as wildcards).
    #[default]
    Route,
    Request,
    Off,
}

pub const DEFAULT_HEADERS: &[&str] = &[
    "content-type",
    "location",
    "content-disposition",
    "www-authenticate",
];

pub const DEFAULT_IGNORED_TABLES: &[&str] = &[
    "sessions",
    "cache",
    "cache_locks",
    "sqlite_sequence",
    "telescope_*",
    "pulse_*",
];

#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Compare {
    pub headers: Vec<String>,
    pub timestamps: Timestamps,
    pub clock: Clock,
    pub noise: NoiseScope,
    pub ignore_tables: Vec<String>,
    /// Seconds before a replayed request times out.
    pub timeout: u64,
    /// The candidate's session cookie, when its name differs from the PHP app's (a Laravel Rust
    /// app keeps its own sessions under its own `SESSION_COOKIE`): compared as the session
    /// cookie.
    pub candidate_session_cookie: Option<String>,
}

impl Default for Compare {
    fn default() -> Self {
        Compare {
            headers: DEFAULT_HEADERS.iter().map(|s| (*s).to_owned()).collect(),
            timestamps: Timestamps::default(),
            clock: Clock::default(),
            noise: NoiseScope::default(),
            ignore_tables: DEFAULT_IGNORED_TABLES
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
            timeout: 60,
            candidate_session_cookie: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct IgnoreRule {
    #[serde(default = "any_route")]
    pub route: String,
    pub paths: Vec<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

fn any_route() -> String {
    "*".to_owned()
}

#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Replace {
    pub pattern: String,
    pub with: String,
}

#[derive(Debug, Clone, Default, Deserialize, serde::Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub compare: Compare,
    pub ignore: Vec<IgnoreRule>,
    pub replace: Vec<Replace>,
    pub env: BTreeMap<String, String>,
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| Error::Config(format!("can't read {}: {e}", path.display())))?;
        Self::parse(&text).map_err(|e| Error::Config(format!("{}: {e}", path.display())))
    }

    pub fn parse(text: &str) -> std::result::Result<Self, String> {
        let config: Config = toml::from_str(text).map_err(|e| e.to_string())?;
        for r in &config.replace {
            regex::Regex::new(&r.pattern)
                .map_err(|e| format!("replace pattern {:?}: {e}", r.pattern))?;
        }
        Ok(config)
    }

    /// Whether a field path is ignored on a route.
    pub fn ignores(&self, route: &str, path: &str) -> bool {
        self.ignore
            .iter()
            .any(|r| glob(&r.route, route) && r.paths.iter().any(|p| path_glob(p, path)))
    }

    pub fn ignores_table(&self, table: &str) -> bool {
        let short = table.rsplit('.').next().unwrap_or(table);
        self.compare
            .ignore_tables
            .iter()
            .any(|p| glob(p, table) || glob(p, short))
    }
}

/// `*` matches any run of characters (`/` included).
pub fn glob(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (None::<usize>, 0usize);
    while ti < t.len() {
        if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// A field path glob: segments split by `/`; `**` matches any number of segments, `*`
/// inside a segment matches within it.
pub fn path_glob(pattern: &str, path: &str) -> bool {
    let p: Vec<&str> = pattern.split('/').collect();
    let s: Vec<&str> = path.split('/').collect();
    fn walk(p: &[&str], s: &[&str]) -> bool {
        match p.first() {
            None => s.is_empty(),
            Some(&"**") => (0..=s.len()).any(|i| walk(&p[1..], &s[i..])),
            Some(seg) => !s.is_empty() && glob(seg, s[0]) && walk(&p[1..], &s[1..]),
        }
    }
    walk(&p, &s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        assert!(glob("GET posts*", "GET posts/{post}"));
        assert!(glob("*", ""));
        assert!(!glob("POST *", "GET posts"));
        assert!(glob("telescope_*", "telescope_entries"));
        assert!(path_glob(
            "body/json/**/updated_at",
            "body/json/data/0/updated_at"
        ));
        assert!(path_glob("body/json/**/updated_at", "body/json/updated_at"));
        assert!(path_glob(
            "db/*/inserted/*/created_at",
            "db/posts/inserted/+0/created_at"
        ));
        assert!(!path_glob(
            "db/*/inserted/*/created_at",
            "db/posts/updated/id=1/created_at"
        ));
        assert!(path_glob("header/x-*", "header/x-request-id"));
    }

    #[test]
    fn parses_and_rejects() {
        let c = Config::parse(
            "[compare]\ntimestamps = \"mask\"\n[[ignore]]\npaths = [\"body/json/token\"]\n[[replace]]\npattern = \"a+\"\nwith = \"b\"\n[env]\nX = \"1\"\n",
        )
        .unwrap();
        assert_eq!(c.compare.timestamps, Timestamps::Mask);
        assert!(c.ignores("GET x", "body/json/token"));
        assert!(c.ignores_table("public.sessions"));
        assert_eq!(c.env["X"], "1");
        assert!(Config::parse("[compare]\nunknown = 1\n").is_err());
        assert!(Config::parse("[[replace]]\npattern = \"(\"\nwith = \"\"\n").is_err());
    }
}
