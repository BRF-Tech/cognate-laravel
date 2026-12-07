//! The audit report: what `audit.json` holds (schema `cognate.audit/1`, see `docs/audit.md`).
//!
//! Every list is sorted, so the same app gives the same JSON byte for byte.

use std::collections::BTreeMap;

use serde::Serialize;

/// The schema identifier written to `audit.json`.
pub const SCHEMA: &str = "cognate.audit/1";

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub schema: &'static str,
    pub generator: Generator,
    /// RFC 3339, UTC.
    pub generated_at: String,
    pub app: AppInfo,
    pub inventory: Inventory,
    pub constructs: Constructs,
    pub packages: Packages,
    pub estimate: Estimate,
    pub php_facts: PhpFacts,
    pub parse_errors: Vec<ParseErrorEntry>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Generator {
    pub name: &'static str,
    pub version: &'static str,
    pub parser: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppInfo {
    /// The audited directory's name. Never the absolute path.
    pub name: String,
    /// `laravel/framework` from `composer.lock`, if present.
    pub laravel_version: Option<String>,
    /// The `php` constraint from `composer.json`, if present.
    pub php_constraint: Option<String>,
    /// Whether the app uses `Modules/<Name>/` (nwidart/laravel-modules layout).
    pub modules: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Inventory {
    pub totals: Totals,
    pub layers: Vec<LayerCount>,
    pub modules: Vec<ModuleCount>,
    /// One entry per scanned file.
    pub units: Vec<Unit>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Totals {
    pub files: usize,
    pub lines: usize,
    pub php_files: usize,
    pub blade_files: usize,
    pub test_files: usize,
    pub test_lines: usize,
    pub files_with_parse_errors: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct LayerCount {
    pub layer: String,
    pub files: usize,
    pub lines: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModuleCount {
    pub name: String,
    pub files: usize,
    pub lines: usize,
    pub layers: Vec<LayerCount>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Unit {
    pub file: String,
    pub layer: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    /// The first class-like declared in the file, fully qualified.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    pub lines: usize,
    /// Estimate bucket; `null` for tests, which the estimate leaves out.
    pub bucket: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Location {
    pub file: String,
    pub line: u32,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Category {
    pub count: usize,
    /// Count per `kind`.
    pub by_kind: BTreeMap<String, usize>,
    pub locations: Vec<Location>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Constructs {
    pub raw_sql: Category,
    pub process: Category,
    pub dynamic: Category,
    pub magic_methods: Category,
    pub inline_validation: Category,
    pub form_requests: FormRequests,
    pub lazy_loading: LazyLoading,
    pub global_scopes: Category,
    pub soft_deletes: Category,
    pub morph: Category,
    pub facades: Informational,
    pub container: Informational,
}

#[derive(Debug, Clone, Serialize)]
pub struct FormRequests {
    pub count: usize,
    /// `authorize()` is `return true;`: anyone may submit. A human decides whether that holds.
    pub authorize_true: usize,
    /// No `authorize()` method: Laravel PHP treats that as allowed.
    pub authorize_missing: usize,
    pub authorize_logic: usize,
    pub classes: Vec<FormRequestEntry>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FormRequestEntry {
    pub class: String,
    pub file: String,
    pub line: u32,
    pub authorize: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct LazyLoading {
    /// Always `true`: a static guess, not a measurement.
    pub estimate: bool,
    pub count: usize,
    pub in_loops: usize,
    pub relations_found: usize,
    pub locations: Vec<LazyLocation>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LazyLocation {
    pub file: String,
    pub line: u32,
    pub relation: String,
    pub in_loop: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Informational {
    pub count: usize,
    pub by_name: BTreeMap<String, usize>,
    /// The files with the most calls, at most 20.
    pub top_files: Vec<FileCount>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileCount {
    pub file: String,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Packages {
    pub lock_found: bool,
    /// Direct packages per category.
    pub summary: BTreeMap<String, usize>,
    pub direct: Vec<Package>,
    pub transitive_count: usize,
    pub transitive: Vec<Package>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Package {
    pub name: String,
    pub version: String,
    pub dev: bool,
    pub category: String,
    /// `seed`, `crates.io`, `default` or `inherited`.
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Known crates from the seed table.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub crates: Vec<String>,
    /// crates.io search results: candidates, not a verified mapping.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<CrateCandidate>,
    /// How crates.io was consulted: `seed`, `skipped`, `cache`, `network`, `offline-miss` or `error`.
    pub lookup: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    /// For a transitive package: the direct packages that pull it in.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub via: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CrateCandidate {
    pub name: String,
    pub version: String,
    pub downloads: u64,
    pub recent_downloads: Option<u64>,
    pub updated_at: String,
    pub description: Option<String>,
    pub url: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Estimate {
    /// Always `rough-heuristic`: see `docs/audit.md`.
    pub method: &'static str,
    pub rules_version: u32,
    pub units: usize,
    pub lines: usize,
    pub buckets: Vec<Bucket>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Bucket {
    pub bucket: String,
    pub units: usize,
    pub units_pct: f64,
    pub lines: usize,
    pub lines_pct: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PhpFacts {
    NotCollected { how_to_collect: String },
    Collected(Box<crate::php_facts::Summary>),
}

#[derive(Debug, Clone, Serialize)]
pub struct ParseErrorEntry {
    pub file: String,
    pub errors: usize,
    pub first: String,
}
