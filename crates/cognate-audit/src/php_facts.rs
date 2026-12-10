//! Reads `php-facts.json` (schema `cognate.php-facts/1`), written by the Composer package
//! `brf-tech/cognate-laravel` inside the booted app: PHPStan + Larastan types, `route:list`,
//! `model:show` and an optional lazy-loading recording.
//!
//! Every section may be missing, and unknown fields are ignored, so newer files still read.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const SCHEMA: &str = "cognate.php-facts/1";

pub const HOW_TO_COLLECT: &str = "Not collected. Types, routes and models need the booted app. With the Composer package `brf-tech/cognate-laravel` installed (dev), run `vendor/bin/cognate-facts . --out php-facts.json` (add `--run-tests` to record lazy loading), or `php <cognate checkout>/php/bin/cognate-facts <app dir> --out php-facts.json` without installing anything; the app is only read. Then run `cargo cognate audit <app dir> --php-facts php-facts.json`. See docs/php-facts.md.";

#[derive(Debug, Deserialize)]
struct File {
    schema: Option<String>,
    /// `"incomplete"` when cognate-facts failed closed (exit 4); absent otherwise.
    status: Option<String>,
    status_reason: Option<String>,
    generated_at: Option<String>,
    #[serde(default)]
    generator: Value,
    types: Option<Types>,
    laravel: Option<Laravel>,
    lazy_loading: Option<LazyLoadingIn>,
    #[serde(default)]
    errors: Vec<ErrorIn>,
}

#[derive(Debug, Default, Deserialize)]
struct Counts {
    #[serde(default)]
    functions: u64,
    #[serde(default)]
    params: u64,
    #[serde(default)]
    params_mixed: u64,
    #[serde(default)]
    returns: u64,
    #[serde(default)]
    returns_mixed: u64,
    #[serde(default)]
    properties: u64,
    #[serde(default)]
    properties_mixed: u64,
}

#[derive(Debug, Deserialize)]
struct FileCounts {
    path: String,
    #[serde(flatten)]
    counts: Counts,
}

#[derive(Debug, Deserialize)]
struct Types {
    summary: Option<Counts>,
    #[serde(default)]
    files: Vec<FileCounts>,
}

#[derive(Debug, Deserialize)]
struct Laravel {
    routes: Option<Vec<Value>>,
    models: Option<Vec<ModelIn>>,
}

#[derive(Debug, Deserialize)]
struct ModelIn {
    class: String,
    #[serde(default)]
    raw: Value,
}

#[derive(Debug, Deserialize)]
struct LazyLoadingIn {
    #[serde(default)]
    recorded: bool,
    #[serde(default)]
    violations: Vec<Violation>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Violation {
    pub model: String,
    pub relation: String,
    #[serde(default)]
    pub count: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ErrorIn {
    #[serde(default)]
    pub stage: String,
    #[serde(default)]
    pub message: String,
}

/// What the report keeps from `php-facts.json`.
#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    pub schema: Option<String>,
    pub schema_ok: bool,
    pub generated_at: Option<String>,
    pub generator: Value,
    pub types: Option<TypesSummary>,
    pub routes: Option<RoutesSummary>,
    pub models: Option<ModelsSummary>,
    pub lazy_loading: Option<LazySummary>,
    pub errors: Vec<ErrorIn>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TypesSummary {
    pub functions: u64,
    pub params: u64,
    pub params_mixed: u64,
    pub returns: u64,
    pub returns_mixed: u64,
    pub properties: u64,
    pub properties_mixed: u64,
    /// `mixed` share of all parameter, return and property types, in percent.
    pub mixed_pct: f64,
    /// The files with the most `mixed` types, at most 20.
    pub worst_files: Vec<TypeFile>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TypeFile {
    pub path: String,
    pub mixed: u64,
    pub total: u64,
    pub mixed_pct: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct RoutesSummary {
    pub total: usize,
    pub without_auth: usize,
    /// Routes with no authentication middleware. Each needs a human decision before a
    /// validated input on it may be declared `anyone`; `anyone` is never the default.
    pub anyone_candidates: Vec<Route>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Route {
    pub method: String,
    pub uri: String,
    pub name: Option<String>,
    pub action: Option<String>,
    pub middleware: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelsSummary {
    pub count: usize,
    pub relations: usize,
    pub relations_by_type: BTreeMap<String, usize>,
    pub models: Vec<ModelEntry>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelEntry {
    pub class: String,
    pub relations: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct LazySummary {
    pub recorded: bool,
    pub violations: Vec<Violation>,
}

pub fn pct(part: u64, whole: u64) -> f64 {
    if whole == 0 {
        0.0
    } else {
        (part as f64 * 1000.0 / whole as f64).round() / 10.0
    }
}

/// Parses a php-facts file. Warnings (an unexpected schema, say) go to `warnings`.
pub fn read(text: &str, warnings: &mut Vec<String>) -> Result<Summary, String> {
    let file: File =
        serde_json::from_str(text).map_err(|e| format!("php-facts file isn't valid: {e}"))?;
    let schema_ok = file.schema.as_deref() == Some(SCHEMA);
    if !schema_ok {
        warnings.push(format!(
            "php-facts schema is {}, expected {SCHEMA}; reading the fields this version knows",
            file.schema
                .as_deref()
                .map_or("missing".to_owned(), |s| format!("`{s}`"))
        ));
    }
    if file.status.as_deref() == Some("incomplete") {
        warnings.push(format!(
            "php-facts file is incomplete ({}): cognate-facts exited 4 for it and the generators \
             refuse it; its errors say what failed",
            file.status_reason.as_deref().unwrap_or("no reason given")
        ));
    }

    let types = file.types.map(|t| {
        let s = t.summary.unwrap_or_default();
        let total = s.params + s.returns + s.properties;
        let mixed = s.params_mixed + s.returns_mixed + s.properties_mixed;
        let mut worst: Vec<TypeFile> = t
            .files
            .iter()
            .map(|f| {
                let c = &f.counts;
                let total = c.params + c.returns + c.properties;
                let mixed = c.params_mixed + c.returns_mixed + c.properties_mixed;
                TypeFile {
                    path: f.path.clone(),
                    mixed,
                    total,
                    mixed_pct: pct(mixed, total),
                }
            })
            .filter(|f| f.mixed > 0)
            .collect();
        worst.sort_by(|a, b| b.mixed.cmp(&a.mixed).then_with(|| a.path.cmp(&b.path)));
        worst.truncate(20);
        TypesSummary {
            functions: s.functions,
            params: s.params,
            params_mixed: s.params_mixed,
            returns: s.returns,
            returns_mixed: s.returns_mixed,
            properties: s.properties,
            properties_mixed: s.properties_mixed,
            mixed_pct: pct(mixed, total),
            worst_files: worst,
        }
    });
    // An all-zero summary means PHPStan didn't run (the errors say why), not a fully typed app.
    let types = types.filter(|t| t.functions + t.params + t.returns + t.properties > 0);

    // Empty lists mean `route:list` or `model:show` failed (the errors say why).
    let (routes, models) = match file.laravel {
        Some(laravel) => (
            laravel
                .routes
                .filter(|r| !r.is_empty())
                .map(|r| routes_summary(&r)),
            laravel
                .models
                .filter(|m| !m.is_empty())
                .map(|m| models_summary(&m)),
        ),
        None => (None, None),
    };

    let lazy_loading = file.lazy_loading.map(|l| {
        let mut violations = l.violations;
        violations.sort_by(|a, b| {
            b.count
                .cmp(&a.count)
                .then_with(|| (&a.model, &a.relation).cmp(&(&b.model, &b.relation)))
        });
        LazySummary {
            recorded: l.recorded,
            violations,
        }
    });

    Ok(Summary {
        schema: file.schema,
        schema_ok,
        generated_at: file.generated_at,
        generator: file.generator,
        types,
        routes,
        models,
        lazy_loading,
        errors: file.errors,
    })
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        Some(Value::String(s)) => s
            .split(['\n', ','])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

/// Middleware that authenticates (or requires a user, as `can:` does).
pub fn is_auth_middleware(m: &str) -> bool {
    m == "auth"
        || m.starts_with("auth:")
        || m.starts_with("auth.")
        || m.starts_with("can:")
        || m.contains("Authenticate")
        || m == "Illuminate\\Auth\\Middleware\\Authorize"
        || m.starts_with("Illuminate\\Auth\\Middleware\\Authorize:")
}

fn routes_summary(routes: &[Value]) -> RoutesSummary {
    let mut candidates: Vec<Route> = routes
        .iter()
        .map(|r| Route {
            method: r
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            uri: r
                .get("uri")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            name: r.get("name").and_then(Value::as_str).map(str::to_owned),
            action: r.get("action").and_then(Value::as_str).map(str::to_owned),
            middleware: string_list(r.get("middleware")),
        })
        .filter(|r| !r.middleware.iter().any(|m| is_auth_middleware(m)))
        .collect();
    candidates.sort_by(|a, b| (&a.uri, &a.method).cmp(&(&b.uri, &b.method)));
    RoutesSummary {
        total: routes.len(),
        without_auth: candidates.len(),
        anyone_candidates: candidates,
    }
}

fn models_summary(models: &[ModelIn]) -> ModelsSummary {
    let mut by_type: BTreeMap<String, usize> = BTreeMap::new();
    let mut entries = Vec::new();
    let mut total = 0;
    for model in models {
        let relations = model
            .raw
            .get("relations")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for relation in &relations {
            let kind = relation
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            *by_type.entry(kind.to_owned()).or_default() += 1;
        }
        total += relations.len();
        entries.push(ModelEntry {
            class: model.class.clone(),
            relations: relations.len(),
        });
    }
    entries.sort_by(|a, b| a.class.cmp(&b.class));
    ModelsSummary {
        count: models.len(),
        relations: total,
        relations_by_type: by_type,
        models: entries,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The audit still reads a facts file cognate-facts marked incomplete (its errors explain
    /// the app), and says that it is incomplete.
    #[test]
    fn an_incomplete_facts_file_is_reported_as_incomplete() {
        let mut warnings = Vec::new();
        let text = r#"{"schema": "cognate.php-facts/1", "status": "incomplete", "status_reason": "model:show showed none of the app's 3 models", "laravel": {"routes": [], "models": []}, "errors": []}"#;
        assert!(read(text, &mut warnings).is_ok());
        assert!(
            warnings.iter().any(|w| w.contains("incomplete")
                && w.contains("model:show showed none of the app's 3 models")),
            "{warnings:?}"
        );

        let mut warnings = Vec::new();
        let text = r#"{"schema": "cognate.php-facts/1", "laravel": {"routes": [], "models": []}, "errors": []}"#;
        assert!(read(text, &mut warnings).is_ok());
        assert!(warnings.is_empty(), "{warnings:?}");
    }
}
