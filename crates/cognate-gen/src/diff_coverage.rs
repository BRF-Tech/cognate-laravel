//! Diff coverage: which routes a differential test (`cargo cognate diff`, `cognate.diff/1`) judged,
//! and how. Nothing the generator writes is accepted on its own word: a route counts as accepted
//! only when a recorded request ran it and passed. `--diff <diff.json>` puts this into the
//! report, per route unit (`details.diff`) and summed (`diff_coverage`).
//!
//! Each replayed request is counted by what its PASS measured (see docs/diff.md, "Reading a
//! result"): the success path (the primary answered 2xx or 3xx), the error path (4xx, as
//! recorded), a refusal of what the test recorded as a success (`reject_only`: the replay didn't
//! reproduce the test), both sides failing (`both_5xx`), a FAIL, a setup gap (`setup_gap`: the
//! request failed in the recording for a setup reason, such as a missing Vite manifest, and the
//! primary repeats it), or a request the harness couldn't judge (unstable, skipped, error). A
//! route's class follows from its requests:
//!
//! - `fail`: at least one FAIL;
//! - `verified`: no FAIL and at least one success-path PASS, `by` the tests or, when every
//!   success-path PASS came from a smoke request (`cognate-diff record --smoke`), `smoke`;
//! - `verified_error_path_only`: no FAIL, no success-path PASS, at least one error-path PASS;
//! - `setup_gap`: requests, all of them setup gaps: not judged, and the reason is the copy;
//! - `not_judged`: requests, none of them judged;
//! - `no_recorded_request`: no recorded request ran it.
//!
//! A replay never judges the CSRF check: PHP's replay shim lets every request through
//! (`VerifyCsrfToken::except(['*'])`) and so does the generated check in a replay copy, since the
//! recorded requests come from tests, which carry no token. A route the `csrf` review names (php-session-csrf:
//! older php-facts can't say that the route leaves the middleware out, so the generated
//! app checks it) gets `csrf`: "CSRF not judged", whatever its class.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;
use serde_json::Value;

use crate::report::{Kind, Report, Status};
use crate::{Error, Result};

const DIFF_SCHEMA: &str = "cognate.diff/1";

/// One replayed request, as far as coverage needs it.
#[derive(Debug, Clone)]
pub struct Judged {
    pub route: String,
    pub method: String,
    pub measured: Measured,
    /// `test` (a feature test's request) or `smoke` (`cognate-diff record --smoke`).
    pub source: String,
}

/// What a request measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Measured {
    Success,
    ErrorPath,
    RejectOnly,
    Both5xx,
    Fail,
    /// `setup_gap`: the recording's setup failed the request (never PASS, FAIL or both 5xx).
    SetupGap,
    NotJudged,
}

/// A loaded `cognate.diff/1` report.
#[derive(Debug, Clone)]
pub struct DiffResults {
    pub requests: Vec<Judged>,
    pub recorded: usize,
    pub replayed: usize,
    /// `--only` globs the diff ran with: a filtered run covers only what it replayed.
    pub only: Vec<String>,
}

/// Reads a `cognate.diff/1` report.
pub fn load(path: &Path) -> Result<DiffResults> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| Error::new(format!("cannot read {}: {e}", path.display())))?;
    let v: Value = serde_json::from_str(&text)
        .map_err(|e| Error::new(format!("{} isn't JSON: {e}", path.display())))?;
    parse(&v).map_err(|e| Error::new(format!("{}: {e}", path.display())))
}

pub fn parse(v: &Value) -> std::result::Result<DiffResults, String> {
    if v["schema"].as_str() != Some(DIFF_SCHEMA) {
        return Err(format!("not a {DIFF_SCHEMA} report"));
    }
    let candidate = v["targets"]
        .as_array()
        .is_some_and(|t| t.iter().any(|t| t["name"].as_str() == Some("candidate")));
    if !candidate {
        return Err("the diff ran without a candidate: it measured only the noise baseline".into());
    }
    let mut requests = Vec::new();
    for r in v["requests"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
        let primary = r["targets"]["primary"]["status"].as_u64();
        let recorded = r["recorded_status"].as_u64();
        let path = match r["outcome"].as_str().unwrap_or("") {
            "pass" => match primary {
                Some(p) if p >= 500 => Measured::Both5xx,
                Some(p) if p >= 400 => {
                    if recorded.is_some_and(|s| s < 400) {
                        Measured::RejectOnly
                    } else {
                        Measured::ErrorPath
                    }
                }
                Some(_) => Measured::Success,
                None => Measured::NotJudged,
            },
            "fail" => Measured::Fail,
            "setup_gap" => Measured::SetupGap,
            _ => Measured::NotJudged,
        };
        requests.push(Judged {
            route: r["route"].as_str().unwrap_or("").to_owned(),
            method: r["method"].as_str().unwrap_or("").to_owned(),
            measured: path,
            source: r["source"].as_str().unwrap_or("test").to_owned(),
        });
    }
    let only = v["settings"]["only"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    Ok(DiffResults {
        recorded: v["summary"]["requests"].as_u64().unwrap_or(0) as usize,
        replayed: v["summary"]["replayed"].as_u64().unwrap_or(0) as usize,
        requests,
        only,
    })
}

/// Per route: its requests by what they measured, and the class that follows.
#[derive(Debug, Clone, Default, Serialize)]
pub struct RouteCoverage {
    pub class: &'static str,
    /// For `verified` and `verified_error_path_only`: `tests`, or `smoke` when only smoke
    /// requests measured it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<&'static str>,
    pub requests: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub smoke: usize,
    pub success: usize,
    pub error_path: usize,
    pub reject_only: usize,
    pub both_5xx: usize,
    pub fail: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub setup_gap: usize,
    pub not_judged: usize,
    /// A route the `csrf` review names: what the replay can't judge, with the review's site.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub csrf: Option<String>,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// Route counts by class.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ClassCounts {
    pub routes: usize,
    pub verified_by_tests: usize,
    pub verified_by_smoke_only: usize,
    pub verified_error_path_only: usize,
    pub fail: usize,
    /// Routes whose only requests are setup gaps: not judged.
    pub setup_gap: usize,
    pub not_judged: usize,
    pub no_recorded_request: usize,
}

impl ClassCounts {
    fn add(&mut self, c: &RouteCoverage) {
        self.add_class(c.class, c.by);
    }

    /// A route of `class` (`by` for a verified one), as a route unit's `details.diff` has them.
    pub(crate) fn add_class(&mut self, class: &str, by: Option<&str>) {
        self.routes += 1;
        match (class, by) {
            ("verified", Some("smoke")) => self.verified_by_smoke_only += 1,
            ("verified", _) => self.verified_by_tests += 1,
            ("verified_error_path_only", _) => self.verified_error_path_only += 1,
            ("fail", _) => self.fail += 1,
            ("setup_gap", _) => self.setup_gap += 1,
            ("not_judged", _) => self.not_judged += 1,
            _ => self.no_recorded_request += 1,
        }
    }
}

/// Requests by what they measured.
#[derive(Debug, Clone, Default, Serialize)]
pub struct RequestCounts {
    pub replayed: usize,
    pub smoke: usize,
    pub success: usize,
    pub error_path: usize,
    pub reject_only: usize,
    pub both_5xx: usize,
    pub fail: usize,
    /// Requests that failed in the recording for a setup reason (`outcome: setup_gap`).
    pub setup_gap: usize,
    pub not_judged: usize,
    /// Requests no route of the report answers (a path no route matched).
    pub unmatched: usize,
}

/// `diff_coverage` in the report.
#[derive(Debug, Clone, Default, Serialize)]
pub struct DiffCoverage {
    /// `cognate.diff/1`: requests in the recording, and how many were replayed.
    pub recorded: usize,
    pub replayed: usize,
    /// The diff's `--only` globs: when set, the other routes weren't replayed.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub only: Vec<String>,
    /// Complete routes (`routes.complete`): the ones the generator calls translated in full.
    pub complete: ClassCounts,
    /// The other routes (forwarded to PHP, partial, guard prefix, stubs).
    pub not_complete: ClassCounts,
    pub requests: RequestCounts,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unmatched_routes: Vec<String>,
    /// Routes the `csrf` review names, whose CSRF check no replay judges (`details.diff.csrf`).
    #[serde(skip_serializing_if = "is_zero")]
    pub csrf_not_judged: usize,
}

/// A route key with Livewire's endpoint prefix (`livewire-` and 8 hex digits, computed from the
/// app key) as one name: the facts and the recording come from copies with different keys.
fn key(k: &str) -> String {
    let (method, uri) = k.split_once(' ').unwrap_or(("", k));
    let segments: Vec<&str> = uri
        .split('/')
        .map(|s| {
            let hashed = s.strip_prefix("livewire-").is_some_and(|h| {
                h == crate::connector::LIVEWIRE_KEY
                    || (h.len() == 8
                        && h.bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
            });
            if hashed { "livewire-{key}" } else { s }
        })
        .collect();
    format!("{method} {}", segments.join("/"))
}

/// The methods and URI of a route unit (`route:GET|HEAD api/notes/{note}`).
fn route_keys(id: &str) -> Vec<String> {
    let Some(rest) = id.strip_prefix("route:") else {
        return Vec::new();
    };
    let Some((methods, uri)) = rest.split_once(' ') else {
        return Vec::new();
    };
    methods
        .split('|')
        .map(|m| key(&format!("{m} {uri}")))
        .collect()
}

/// Adds the diff's coverage to the report: `details.diff` on every route unit with requests or
/// complete, and the `diff_coverage` summary. `csrf_checked` are the routes the `csrf` review
/// names, with their `withoutMiddleware()` site (`ir::CsrfConfig::checked_routes`).
pub fn apply(report: &mut Report, results: &DiffResults, csrf_checked: &[(String, String)]) {
    let mut by_key: BTreeMap<String, usize> = BTreeMap::new();
    for (i, u) in report.units.iter().enumerate() {
        if u.kind == Kind::Route {
            for k in route_keys(&u.id) {
                by_key.entry(k).or_insert(i);
            }
        }
    }
    let mut per_unit: BTreeMap<usize, RouteCoverage> = BTreeMap::new();
    let mut summary = DiffCoverage {
        recorded: results.recorded,
        replayed: results.replayed,
        only: results.only.clone(),
        ..DiffCoverage::default()
    };
    let mut unmatched: BTreeMap<String, ()> = BTreeMap::new();
    for r in &results.requests {
        let c = &mut summary.requests;
        c.replayed += 1;
        let smoke = r.source == "smoke";
        if smoke {
            c.smoke += 1;
        }
        match r.measured {
            Measured::Success => c.success += 1,
            Measured::ErrorPath => c.error_path += 1,
            Measured::RejectOnly => c.reject_only += 1,
            Measured::Both5xx => c.both_5xx += 1,
            Measured::Fail => c.fail += 1,
            Measured::SetupGap => c.setup_gap += 1,
            Measured::NotJudged => c.not_judged += 1,
        }
        let route = key(&r.route);
        let unit = by_key.get(&route).copied().or_else(|| {
            // A HEAD request answers on the route's GET.
            route
                .strip_prefix("HEAD ")
                .and_then(|uri| by_key.get(&format!("GET {uri}")).copied())
        });
        let Some(unit) = unit else {
            c.unmatched += 1;
            unmatched.insert(r.route.clone(), ());
            continue;
        };
        let rc = per_unit.entry(unit).or_default();
        rc.requests += 1;
        if smoke {
            rc.smoke += 1;
        }
        match r.measured {
            Measured::Success => {
                rc.success += 1;
                if !smoke {
                    rc.by = Some("tests");
                } else if rc.by.is_none() {
                    rc.by = Some("smoke");
                }
            }
            Measured::ErrorPath => rc.error_path += 1,
            Measured::RejectOnly => rc.reject_only += 1,
            Measured::Both5xx => rc.both_5xx += 1,
            Measured::Fail => rc.fail += 1,
            Measured::SetupGap => rc.setup_gap += 1,
            Measured::NotJudged => rc.not_judged += 1,
        }
    }
    // Who measured the error path of a route verified on its error path only.
    let error_by: BTreeMap<usize, &'static str> = {
        let mut m = BTreeMap::new();
        for r in &results.requests {
            if !matches!(r.measured, Measured::ErrorPath | Measured::RejectOnly) {
                continue;
            }
            if let Some(&unit) = by_key.get(&key(&r.route)) {
                let e = m.entry(unit).or_insert("smoke");
                if r.source != "smoke" {
                    *e = "tests";
                }
            }
        }
        m
    };
    summary.unmatched_routes = unmatched.into_keys().collect();
    for (i, u) in report.units.iter_mut().enumerate() {
        if u.kind != Kind::Route {
            continue;
        }
        let mut rc = per_unit.remove(&i).unwrap_or_default();
        rc.class = if rc.requests == 0 {
            "no_recorded_request"
        } else if rc.fail > 0 {
            rc.by = None;
            "fail"
        } else if rc.success > 0 {
            "verified"
        } else if rc.error_path + rc.reject_only > 0 {
            rc.by = error_by.get(&i).copied();
            "verified_error_path_only"
        } else if rc.setup_gap == rc.requests {
            rc.by = None;
            "setup_gap"
        } else {
            rc.by = None;
            "not_judged"
        };
        if let Some((_, site)) = csrf_checked
            .iter()
            .find(|(route, _)| u.id == format!("route:{route}"))
        {
            rc.csrf = Some(format!(
                "CSRF not judged. Replay skips CSRF checks. A missing required token can cause a 419 (review csrf:web, {site})"
            ));
            summary.csrf_not_judged += 1;
        }
        let complete = u.status == Status::Generated;
        if complete {
            summary.complete.add(&rc);
        } else {
            summary.not_complete.add(&rc);
        }
        u.details.insert(
            "diff".to_owned(),
            serde_json::to_value(&rc).unwrap_or_default(),
        );
    }
    report.diff_coverage = Some(summary);
}

/// The terminal line for `cargo cognate generate --diff`.
pub fn summary_line(c: &DiffCoverage) -> String {
    let k = &c.complete;
    let r = &c.requests;
    let mut s = format!(
        "diff coverage: {} complete routes: {} verified by tests, {} verified by smoke requests only, {} on their error path only, {} FAIL, {} only setup gaps, {} not judged, {} with no recorded request",
        k.routes,
        k.verified_by_tests,
        k.verified_by_smoke_only,
        k.verified_error_path_only,
        k.fail,
        k.setup_gap,
        k.not_judged,
        k.no_recorded_request
    );
    s.push_str(&format!(
        "\n  requests: {} replayed ({} smoke): {} success-path PASS, {} error-path PASS, {} PASS where PHP refused what the test recorded, {} both 5xx, {} FAIL, {} setup gaps (failed in the recording for a setup reason), {} not judged, {} on no route",
        r.replayed,
        r.smoke,
        r.success,
        r.error_path,
        r.reject_only,
        r.both_5xx,
        r.fail,
        r.setup_gap,
        r.not_judged,
        r.unmatched
    ));
    if !c.only.is_empty() {
        s.push_str(&format!(
            "\n  the diff ran with --only {}: routes outside it weren't replayed",
            c.only.join(" ")
        ));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(route: &str, outcome: &str, recorded: u64, primary: u64, source: Option<&str>) -> Value {
        let mut v = serde_json::json!({
            "route": route, "method": route.split(' ').next().unwrap(), "uri": "/",
            "outcome": outcome, "recorded_status": recorded,
            "targets": {"primary": {"status": primary}, "candidate": {"status": primary}}
        });
        if let Some(s) = source {
            v["source"] = Value::from(s);
        }
        v
    }

    #[test]
    fn requests_are_counted_by_what_they_measured() {
        let v = serde_json::json!({
            "schema": "cognate.diff/1",
            "targets": [{"name": "primary"}, {"name": "candidate"}],
            "summary": {"requests": 6, "replayed": 6},
            "settings": {},
            "requests": [
                req("GET a", "pass", 200, 200, None),
                req("GET a", "pass", 404, 404, None),
                req("GET b", "pass", 302, 404, None),
                req("GET c", "pass", 200, 500, None),
                req("GET d", "fail", 200, 200, None),
                req("GET e", "pass", 200, 200, Some("smoke")),
                req("GET f", "setup_gap", 500, 500, None),
            ]
        });
        let r = parse(&v).unwrap();
        let paths: Vec<Measured> = r.requests.iter().map(|x| x.measured).collect();
        assert_eq!(
            paths,
            vec![
                Measured::Success,
                Measured::ErrorPath,
                Measured::RejectOnly,
                Measured::Both5xx,
                Measured::Fail,
                Measured::Success,
                Measured::SetupGap
            ]
        );
        assert_eq!(r.requests[5].source, "smoke");
        assert_eq!(r.requests[0].source, "test");
    }

    #[test]
    fn a_baseline_without_a_candidate_is_refused() {
        let v = serde_json::json!({"schema": "cognate.diff/1", "targets": [{"name": "primary"}]});
        assert!(parse(&v).is_err());
        assert!(parse(&serde_json::json!({"schema": "x"})).is_err());
    }

    #[test]
    fn route_keys_cover_every_method() {
        assert_eq!(
            route_keys("route:GET|HEAD api/notes/{note}"),
            vec!["GET api/notes/{note}", "HEAD api/notes/{note}"]
        );
        assert!(route_keys("handler:X").is_empty());
        assert_eq!(
            route_keys("route:GET|HEAD livewire-0a1b2c3d/livewire.min.js")[0],
            key("GET livewire-9f9f9f9f/livewire.min.js")
        );
    }
}
