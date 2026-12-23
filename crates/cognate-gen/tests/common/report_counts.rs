//! The report's counts against its own units and against the code the target wrote, the same for
//! every target. The golden tests of the Laravel Rust target (`tests/generate.rs`) and of the
//! Laravel Go target (`crates/cognate-go-gen/tests/golden.rs`) both run [`check`] on each golden
//! `cognate/report.json`; each reads its own generated source for what answers 501 as a whole
//! ([`Whole`]), so a figure can't count code the app doesn't run.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

/// The units whose generated code runs nothing of the body, read from the generated source.
#[derive(Debug, Default)]
pub struct Whole {
    /// `route:<label>`: the route answers 501 for every request.
    pub routes: BTreeSet<String>,
    /// `handler:<php>` and `function:<key>`: a bare 501, or not written at all.
    pub units: BTreeSet<String>,
}

/// The coverage totals and the unit `details` key each is the sum of.
pub const COVERAGE_KEYS: [(&str, &str); 4] = [
    ("methods_total", "methods"),
    ("methods_translated", "methods_translated"),
    ("expressions_total", "expressions"),
    ("expressions_translated", "expressions_translated"),
];

fn n(v: &Value, key: &str) -> u64 {
    v.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// What doesn't hold in one app's report, one line each.
pub fn check(app: &str, report: &Value, whole: &Whole) -> Vec<String> {
    let mut bad = Vec::new();
    let units: &[Value] = report["units"].as_array().map_or(&[], Vec::as_slice);
    let by_id: BTreeMap<&str, &Value> = units
        .iter()
        .filter_map(|u| u["id"].as_str().map(|id| (id, u)))
        .collect();
    let routes: Vec<&Value> = units.iter().filter(|u| u["kind"] == "route").collect();
    let generated = routes.iter().filter(|u| u["status"] == "generated").count();

    // The complete routes are the route units generated in full.
    let complete = n(&report["routes"], "complete");
    if complete != generated as u64 {
        bad.push(format!(
            "{app}: routes.complete is {complete}, but {generated} route units are generated"
        ));
    }

    // The forwarded routes are the units with that status, and only their body says so.
    let forwarded = routes
        .iter()
        .filter(|u| u["status"] == "forwarded")
        .count();
    let bodies = routes
        .iter()
        .filter(|u| u["details"]["body"] == "forwarded")
        .count();
    let counted = n(&report["routes"], "forwarded");
    if counted != forwarded as u64 || bodies != forwarded {
        bad.push(format!(
            "{app}: routes.forwarded is {counted}, with {forwarded} route units forwarded and {bodies} forwarded bodies"
        ));
    }

    // A unit that answers 501 as a whole: its body is a stub, and nothing of it counts as
    // translated.
    for id in whole.routes.iter().chain(&whole.units) {
        let Some(u) = by_id.get(id.as_str()) else {
            bad.push(format!(
                "{app}: the code answers 501 for {id} as a whole, but the report has no such unit"
            ));
            continue;
        };
        let d = &u["details"];
        if u["kind"] == "route" && d["body"] != "stub" {
            bad.push(format!(
                "{app}: {id} answers 501 as a whole, but its details.body is {}",
                d["body"]
            ));
        }
        for key in ["expressions_translated", "methods_translated"] {
            if n(d, key) > 0 {
                bad.push(format!(
                    "{app}: {id} answers 501 as a whole, but carries {key} {}",
                    n(d, key)
                ));
            }
        }
    }

    // `routes.body_only` counts the routes whose handler body this target translated and that a
    // stubbed middleware keeps from being complete: the same two fields of each route unit, its
    // stubbed-middleware reason and its details.body. Such a route answers 501 until the
    // middleware is translated, through the middleware, never through its own code: none answers
    // 501 as a whole, and the figure is the number of such route units.
    let mut body_only: Vec<&str> = Vec::new();
    for u in &routes {
        let stubbed = u["reasons"].as_array().is_some_and(|r| {
            r.iter()
                .any(|x| x.as_str().is_some_and(|x| x.contains("middleware stubbed")))
        });
        if !stubbed || u["details"]["body"] != "translated" {
            continue;
        }
        let id = u["id"].as_str().unwrap_or_default();
        body_only.push(id);
        if whole.routes.contains(id) {
            bad.push(format!(
                "{app}: {id} has its body translated and a stubbed middleware, and answers 501 as a whole; routes.body_only counts it"
            ));
        }
    }
    let counted = n(&report["routes"], "body_only");
    if counted != body_only.len() as u64 {
        bad.push(format!(
            "{app}: routes.body_only is {counted}, but {} route units have their body translated and a stubbed middleware: {}",
            body_only.len(),
            body_only.join(", ")
        ));
    }

    // The summary counts the units.
    let mut by_status: BTreeMap<String, u64> = BTreeMap::new();
    let mut by_kind: BTreeMap<String, BTreeMap<String, u64>> = BTreeMap::new();
    for u in units {
        let status = u["status"].as_str().unwrap_or_default().to_owned();
        let kind = u["kind"].as_str().unwrap_or_default().to_owned();
        *by_status.entry(status.clone()).or_default() += 1;
        *by_kind.entry(kind).or_default().entry(status).or_default() += 1;
    }
    let summary = &report["summary"];
    if n(summary, "units") != units.len() as u64
        || summary["by_status"] != serde_json::json!(by_status)
        || summary["by_kind"] != serde_json::json!(by_kind)
    {
        bad.push(format!("{app}: the summary doesn't count the units"));
    }

    // The diff coverage splits the routes it judged by their status.
    if let Some(dc) = report.get("diff_coverage") {
        let judged = routes.iter().filter(|u| u["details"].get("diff").is_some());
        let (mut done, mut not_done) = (0u64, 0u64);
        for u in judged {
            if u["status"] == "generated" {
                done += 1;
            } else {
                not_done += 1;
            }
        }
        for (part, want) in [("complete", done), ("not_complete", not_done)] {
            let got = n(&dc[part], "routes");
            if got != want {
                bad.push(format!(
                    "{app}: diff_coverage.{part}.routes is {got}, but {want} route units are"
                ));
            }
        }
    }

    // The coverage totals are the sums of the units' own counts.
    for (total, key) in COVERAGE_KEYS {
        let sum: u64 = units.iter().map(|u| n(&u["details"], key)).sum();
        let got = n(&report["coverage"], total);
        if got != sum {
            bad.push(format!(
                "{app}: coverage.{total} is {got}, but the units' details.{key} sum to {sum}"
            ));
        }
    }
    bad
}
