//! The `cognate.diff/1` report and its terminal summary.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Serialize;
use serde_json::Value;

use crate::compare::{Difference, IdMap};
use crate::config::{Clock, NoiseScope, Timestamps};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    /// The candidate matches the primary after normalization and noise filtering (or, with no
    /// candidate, the primary and secondary agree on the status).
    Pass,
    /// The candidate differs from the primary on at least one field that isn't noise.
    Fail,
    /// The primary and the secondary (the same PHP app) answered with different statuses:
    /// the request isn't deterministic, and the candidate can't be judged on it.
    Unstable,
    /// Not replayed; see `reason`.
    Skipped,
    /// The primary couldn't answer, or a database couldn't be reset.
    Error,
    /// The request failed in the recording for a reason in the recording's setup (see
    /// `setup_gap`; `crate::setup`), and the primary fails the same way: it measures the copy,
    /// not the code, so it is neither a PASS nor a FAIL.
    #[serde(rename = "setup_gap")]
    SetupGap,
    /// The candidate matches, but writes a time in another format than the primary does
    /// (`RequestResult::time_forms`): the same moment, not the same answer.
    #[serde(rename = "time_form")]
    TimeForm,
}

#[derive(Debug, Clone, Serialize)]
pub struct Generator {
    pub name: &'static str,
    pub version: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecordingInfo {
    pub dir: String,
    pub app: Option<String>,
    pub requests: usize,
    pub tests: usize,
    pub invalid_lines: usize,
    pub db_driver: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TargetInfo {
    pub name: String,
    pub kind: &'static str,
    pub base_url: String,
    pub app: Option<String>,
    pub database: Option<String>,
    pub log: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Settings {
    pub reset: &'static str,
    pub clock: Clock,
    pub timestamps: Timestamps,
    pub noise: NoiseScope,
    pub headers: Vec<String>,
    pub ignore_tables: Vec<String>,
    pub ignore_rules: usize,
    pub replace_rules: usize,
    pub config: Option<String>,
    pub normalizers: Vec<&'static str>,
    /// `--only` globs: when set, only the matching routes were replayed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub only: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Summary {
    /// `pass`, `fail`, or `baseline` (no candidate: only the noise baseline was measured).
    pub outcome: &'static str,
    pub requests: usize,
    pub replayed: usize,
    pub skipped: usize,
    pub errors: usize,
    pub passed: usize,
    pub failed: usize,
    pub unstable: usize,
    /// Requests that failed in the recording for a setup reason (`outcome: setup_gap`): not
    /// judged.
    pub setup_gaps: usize,
    /// Requests whose only difference is the format of a time (`outcome: time_form`).
    pub time_forms: usize,
    /// Fields that differ between the primary and the candidate and aren't noise.
    pub differences: usize,
    /// Candidate differences filtered because the secondary differed on them too.
    pub noise_filtered: usize,
    /// Candidate differences dropped by `[[ignore]]` rules.
    pub ignored: usize,
    /// Distinct noisy field patterns the secondary showed, over all routes.
    pub noise_fields: usize,
    /// `Set-Cookie` headers each named cookie rule changed (`normalize::COOKIE_RULES`), over
    /// every target.
    pub normalised: BTreeMap<&'static str, usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StatusMismatch {
    pub seq: u64,
    pub route: String,
    pub test: Option<String>,
    pub recorded: Option<u16>,
    pub primary: Option<u16>,
}

/// How faithfully the primary's replay reproduces what the tests saw.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Fidelity {
    pub compared: usize,
    pub status_matches: usize,
    pub mismatches: Vec<StatusMismatch>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Tally {
    pub requests: usize,
    pub passed: usize,
    pub failed: usize,
    pub unstable: usize,
    pub skipped: usize,
    pub errors: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub setup_gaps: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub time_forms: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

impl Tally {
    pub fn add(&mut self, outcome: Outcome) {
        self.requests += 1;
        match outcome {
            Outcome::Pass => self.passed += 1,
            Outcome::Fail => self.failed += 1,
            Outcome::Unstable => self.unstable += 1,
            Outcome::Skipped => self.skipped += 1,
            Outcome::Error => self.errors += 1,
            Outcome::SetupGap => self.setup_gaps += 1,
            Outcome::TimeForm => self.time_forms += 1,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct RouteResult {
    pub route: String,
    #[serde(flatten)]
    pub tally: Tally,
    pub differences: usize,
    /// Field patterns the secondary showed as noisy on this route.
    pub noise: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TestResult {
    pub test: String,
    /// The test's own outcome when it was recorded.
    pub recorded: Option<String>,
    #[serde(flatten)]
    pub tally: Tally,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct TargetAnswer {
    pub status: Option<u16>,
    pub ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub db_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RequestResult {
    pub seq: u64,
    pub test: Option<String>,
    /// `smoke` for a request `cognate-diff record --smoke` made, absent for a test's request.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub route: String,
    pub method: String,
    pub uri: String,
    pub outcome: Outcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// For `setup_gap`: the rule and the evidence (`crate::setup::SetupGap`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setup_gap: Option<crate::setup::SetupGap>,
    pub recorded_status: Option<u16>,
    pub targets: BTreeMap<String, TargetAnswer>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub differences: Vec<Difference>,
    /// Fields that hold the same moment in another format, the digits of a fraction as zeros.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub time_forms: Vec<Difference>,
    /// Candidate fields filtered as noise.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub noise_filtered: Vec<String>,
    /// Fields on which the secondary differed from the primary.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub baseline: Vec<Difference>,
    /// Auto-increment ids paired onto the primary's, per target.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub id_map: BTreeMap<String, IdMap>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub schema: &'static str,
    pub generated_at: String,
    pub generator: Generator,
    pub recording: RecordingInfo,
    pub targets: Vec<TargetInfo>,
    pub settings: Settings,
    pub summary: Summary,
    pub fidelity: Fidelity,
    pub routes: Vec<RouteResult>,
    pub tests: Vec<TestResult>,
    pub requests: Vec<RequestResult>,
}

impl Report {
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".to_owned())
    }
}

fn short(v: &Value) -> String {
    let s = match v {
        Value::Null => "(none)".to_owned(),
        Value::String(s) => format!("{s:?}"),
        other => other.to_string(),
    };
    let s = s.replace('\n', "\\n");
    if s.chars().count() > 70 {
        format!("{}...", s.chars().take(67).collect::<String>())
    } else {
        s
    }
}

/// The terminal summary.
pub fn summary(r: &Report) -> String {
    let s = &r.summary;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "cognate diff: {} requests from {} tests ({} replayed, {} skipped{})",
        s.requests,
        r.recording.tests,
        s.replayed,
        s.skipped,
        if s.errors > 0 {
            format!(", {} errors", s.errors)
        } else {
            String::new()
        }
    );
    let targets: Vec<String> = r
        .targets
        .iter()
        .map(|t| format!("{} ({} {})", t.name, t.kind, t.base_url))
        .collect();
    let _ = writeln!(out, "targets: {}", targets.join(", "));
    if r.targets.iter().any(|t| t.name == "secondary") {
        let routes = r.routes.iter().filter(|x| !x.noise.is_empty()).count();
        let _ = writeln!(
            out,
            "noise baseline: {} noisy field patterns on {routes} routes; {} candidate fields filtered as noise",
            s.noise_fields, s.noise_filtered
        );
    }
    if s.unstable > 0 {
        let _ = writeln!(
            out,
            "unstable: {} requests answered with different statuses by primary and secondary",
            s.unstable
        );
    }
    if s.setup_gaps > 0 {
        let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
        for q in r.requests.iter().filter_map(|q| q.setup_gap.as_ref()) {
            *kinds.entry(q.kind).or_default() += 1;
        }
        let kinds: Vec<String> = kinds.iter().map(|(k, n)| format!("{k} {n}")).collect();
        let _ = writeln!(
            out,
            "setup gaps: {} requests failed in the recording for a setup reason ({}); not judged",
            s.setup_gaps,
            kinds.join(", ")
        );
    }
    if r.fidelity.compared > 0 {
        let _ = writeln!(
            out,
            "fidelity: the primary reproduced {}/{} recorded statuses",
            r.fidelity.status_matches, r.fidelity.compared
        );
    }
    for (rule, n) in &s.normalised {
        let _ = writeln!(out, "normalised: {rule}, {n} headers");
    }
    if s.time_forms > 0 {
        let _ = writeln!(
            out,
            "time format only: {} answers hold the primary's moments, written in another format",
            s.time_forms
        );
        for req in r
            .requests
            .iter()
            .filter(|q| q.outcome == Outcome::TimeForm)
            .take(3)
        {
            for d in req.time_forms.iter().take(1) {
                let _ = writeln!(
                    out,
                    "  #{} {} {} {}: {} -> {}",
                    req.seq,
                    req.method,
                    req.uri,
                    d.path,
                    short(&d.primary),
                    short(&d.other)
                );
            }
        }
    }
    match s.outcome {
        "baseline" => {
            let _ = writeln!(out, "result: BASELINE (no candidate)");
        }
        "pass" => {
            let _ = writeln!(out, "result: PASS, 0 differences in {} requests", s.passed);
        }
        _ if s.failed == 0 && s.errors == 0 => {
            let _ = writeln!(
                out,
                "result: FAIL, 0 differences but {} answers with another time format",
                s.time_forms
            );
        }
        _ => {
            let routes = r.routes.iter().filter(|x| x.tally.failed > 0).count();
            let _ = writeln!(
                out,
                "result: FAIL, {} differences in {} requests on {routes} routes",
                s.differences, s.failed
            );
            for req in r
                .requests
                .iter()
                .filter(|q| q.outcome == Outcome::Fail)
                .take(10)
            {
                let _ = writeln!(out, "  #{} {} {}", req.seq, req.method, req.uri);
                for d in req.differences.iter().take(3) {
                    let _ = writeln!(
                        out,
                        "      {}: {} -> {}",
                        d.path,
                        short(&d.primary),
                        short(&d.other)
                    );
                }
                if req.differences.len() > 3 {
                    let _ = writeln!(out, "      ... {} more", req.differences.len() - 3);
                }
            }
        }
    }
    for req in r
        .requests
        .iter()
        .filter(|q| q.outcome == Outcome::Error)
        .take(5)
    {
        let reason = req.reason.as_deref().unwrap_or("");
        let _ = writeln!(
            out,
            "  error #{} {} {}: {}",
            req.seq, req.method, req.uri, reason
        );
    }
    out
}
