//! The rough migration estimate: each file lands in one bucket. A heuristic, not a
//! measurement; the rules are spelled out in `docs/audit.md` and versioned by `RULES_VERSION`.

use crate::report::{Bucket, Estimate, Unit};

pub const RULES_VERSION: u32 = 1;
pub const BUCKETS: &[&str] = &["deterministic", "partial", "llm", "no-target"];

/// What a file contains that moves it out of its layer's default bucket.
#[derive(Debug, Default, Clone, Copy)]
pub struct Triggers {
    pub raw_sql: usize,
    pub process: usize,
    pub dynamic: usize,
    pub magic_methods: usize,
    pub inline_validation: usize,
    pub lazy_loading: usize,
}

/// By the layer alone: a file of a `deterministic` layer can still hold what the generator answers
/// 501 for, such as a form request with `prepareForValidation()`.
fn layer_default(layer: &str) -> &'static str {
    match layer {
        "filament_resource"
        | "filament_page"
        | "filament_widget"
        | "filament_other"
        | "livewire"
        | "mcp"
        | "view_filament_livewire"
        | "lang" => "no-target",
        "model" | "migration" | "factory_seeder" | "route" | "config" | "enum" | "form_request"
        | "controller" => "deterministic",
        "service" => "llm",
        _ => "partial",
    }
}

/// The bucket and the reasons for it. `None` for tests, which the estimate leaves out.
pub fn bucket(layer: &str, t: Triggers) -> Option<(&'static str, Vec<String>)> {
    if layer == "test" {
        return None;
    }
    let default = layer_default(layer);
    if default == "no-target" {
        return Some(("no-target", vec![format!("layer: {layer}")]));
    }
    let mut llm = Vec::new();
    for (count, name) in [
        (t.raw_sql, "raw SQL"),
        (t.process, "process/shell"),
        (t.dynamic, "dynamic code"),
        (t.magic_methods, "magic methods"),
    ] {
        if count > 0 {
            llm.push(format!("{name}: {count}"));
        }
    }
    if !llm.is_empty() {
        return Some(("llm", llm));
    }
    if default == "llm" {
        return Some(("llm", vec![format!("layer: {layer}")]));
    }
    let mut partial = Vec::new();
    if t.inline_validation > 0 {
        partial.push(format!(
            "inline validation: {} (authorization decision)",
            t.inline_validation
        ));
    }
    if t.lazy_loading > 0 {
        partial.push(format!("lazy loading candidates: {}", t.lazy_loading));
    }
    if !partial.is_empty() {
        return Some(("partial", partial));
    }
    if default == "partial" {
        return Some(("partial", vec![format!("layer: {layer}")]));
    }
    Some(("deterministic", Vec::new()))
}

fn pct(part: usize, whole: usize) -> f64 {
    crate::php_facts::pct(part as u64, whole as u64)
}

pub fn summarize(units: &[Unit]) -> Estimate {
    let counted: Vec<&Unit> = units.iter().filter(|u| u.bucket.is_some()).collect();
    let total_units = counted.len();
    let total_lines: usize = counted.iter().map(|u| u.lines).sum();
    let buckets = BUCKETS
        .iter()
        .map(|name| {
            let in_bucket: Vec<&&Unit> = counted
                .iter()
                .filter(|u| u.bucket.as_deref() == Some(*name))
                .collect();
            let lines = in_bucket.iter().map(|u| u.lines).sum();
            Bucket {
                bucket: (*name).to_owned(),
                units: in_bucket.len(),
                units_pct: pct(in_bucket.len(), total_units),
                lines,
                lines_pct: pct(lines, total_lines),
            }
        })
        .collect();
    Estimate {
        method: "rough-heuristic",
        rules_version: RULES_VERSION,
        units: total_units,
        lines: total_lines,
        buckets,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules() {
        let none = Triggers::default();
        assert_eq!(bucket("model", none).unwrap().0, "deterministic");
        assert_eq!(
            bucket("filament_resource", Triggers { raw_sql: 3, ..none })
                .unwrap()
                .0,
            "no-target"
        );
        assert_eq!(
            bucket(
                "controller",
                Triggers {
                    inline_validation: 1,
                    ..none
                }
            )
            .unwrap()
            .0,
            "partial"
        );
        assert_eq!(
            bucket(
                "controller",
                Triggers {
                    raw_sql: 1,
                    inline_validation: 1,
                    ..none
                }
            )
            .unwrap()
            .0,
            "llm"
        );
        assert_eq!(bucket("service", none).unwrap().0, "llm");
        assert_eq!(bucket("job", none).unwrap().0, "partial");
        assert!(bucket("test", none).is_none());
    }
}
