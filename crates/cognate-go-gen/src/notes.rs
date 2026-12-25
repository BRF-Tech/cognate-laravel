//! What the Laravel Go target adds to Cognate's report: the gaps of the units it can't render
//! yet (each fails closed), the files it wrote for each unit, and review entries for the units
//! that wait on Cognate's structured services IR (R2), and the units it answers 501 for as a whole
//! or doesn't write (a stub body, nothing translated). The report Cognate's `analyze` built stays
//! as it is otherwise; `apply` runs `Report::finish` again, so the summary, the complete routes,
//! the coverage and the diff coverage's split count the Go code, not the analysis's Rust body.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use cognate_gen::Generated;
use cognate_gen::body::adapters::AdapterUse;
use cognate_gen::report::{Bridge, Gap, GapClass, Kind, Review, Status};
use cognate_gen::target::OutFile;

/// Why php/http_client.go may answer 501 once a request was sent.
const HTTP_STOPS: &str =
    "an HTTP client response encoded as `br` or `zstd`, or a URL with a `{name}` in it";

/// The construct of the gap every unit that needs the services layer gets.
pub const SERVICES_GAP: &str = "services/islands: pending Cognate R2";

/// What the target found while rendering, by unit id.
#[derive(Debug, Default)]
pub struct Notes {
    /// Unit id -> the Go file that holds it.
    pub files: BTreeMap<String, String>,
    /// The same calls used for this target's PHP configuration and manifest.
    pub adapters: Vec<AdapterUse>,
    /// Unit id -> gaps of the Go target (the unit fails closed from its first one).
    pub gaps: BTreeMap<String, Vec<Gap>>,
    /// Unit id -> why the Go target left it out or stopped.
    pub reasons: BTreeMap<String, Vec<String>>,
    /// Review entries (the services layer, pending R2).
    pub review: Vec<Review>,
    /// Kinds of unit the target doesn't render at all yet, with the gap each such unit gets.
    pub kinds: Vec<(Kind, Gap)>,
    /// Warnings for the report.
    pub warnings: Vec<String>,
    /// Unit id -> a unit the target answers 501 for as a whole, or doesn't write, with the stub
    /// category it adds to `routes.stub_categories` (`None`: another unit counts it).
    pub whole: BTreeMap<String, Option<String>>,
    /// Unit id -> the methods and expressions it counts as translated that the Go code writes
    /// as stubs or leaves out (a services class's methods that fail closed).
    pub untranslated: BTreeMap<String, (usize, usize)>,
    /// Unit id -> its run-time guards (`cognate_gen::guards`), for `details.run_time_guards`.
    pub guards: BTreeMap<String, Vec<String>>,
    /// Unit id -> why it may answer 501 after its first write (`cognate_gen::late`).
    pub late: BTreeMap<String, Vec<String>>,
    queues: BTreeMap<String, cognate_gen::queue_sites::Readiness>,
}

/// The stub category of a unit that fails closed from `gap`, worded as the analysis words its own
/// stub bodies' categories.
pub fn category(gap: &Gap) -> String {
    match gap.class {
        GapClass::ThirdParty => format!("third-party package: {}", gap.construct),
        _ => format!("not translated yet: {}", gap.construct),
    }
}

/// The target's notes while it renders (`Target::render` takes `&self`).
#[derive(Debug, Default)]
pub struct Recorder(RefCell<Notes>);

impl Recorder {
    pub fn file(&self, unit: impl Into<String>, file: impl Into<String>) {
        self.0.borrow_mut().files.insert(unit.into(), file.into());
    }

    pub fn gap(&self, unit: &str, gap: Gap) {
        let mut notes = self.0.borrow_mut();
        let list = notes.gaps.entry(unit.to_owned()).or_default();
        if !list.contains(&gap) {
            list.push(gap);
        }
    }

    /// Append causes after the caller's own gaps, keeping the callee's source location.
    /// A recursive call or a diamond in the call graph must not repeat a cause.
    pub fn include_causes(&self, callee: impl Fn(&Gap) -> Option<String>) {
        let mut notes = self.0.borrow_mut();
        let original = notes.gaps.clone();
        for gaps in notes.gaps.values_mut() {
            let mut visited = BTreeSet::new();
            let mut next = 0;
            while next < gaps.len() {
                let target = callee(&gaps[next]);
                next += 1;
                if let Some(unit) = target
                    && visited.insert(unit.clone())
                    && let Some(causes) = original.get(&unit)
                {
                    for cause in causes {
                        if !gaps.contains(cause) {
                            gaps.push(cause.clone());
                        }
                    }
                }
            }
        }
    }

    pub fn reason(&self, unit: &str, reason: impl Into<String>) {
        let reason = reason.into();
        let mut notes = self.0.borrow_mut();
        let list = notes.reasons.entry(unit.to_owned()).or_default();
        if !list.contains(&reason) {
            list.push(reason);
        }
    }

    /// The services layer (Rust text in Cognate's IR until R2): a `not_yet` gap and one review
    /// entry per unit.
    pub fn services(&self, unit: &str, construct: &str, location: Option<String>) {
        self.gap(
            unit,
            Gap {
                class: GapClass::NotYet,
                construct: SERVICES_GAP.to_owned(),
                location: location.clone(),
                evidence: format!(
                    "The Go target needs a structured representation of `{construct}` to translate it."
                ),
                bridge: None,
            },
        );
        let mut notes = self.0.borrow_mut();
        if notes.review.iter().any(|r| r.unit == unit) {
            return;
        }
        notes.review.push(services_review(unit, location));
    }

    /// Every unit of `kind` gets `gap` (the target doesn't render that kind yet).
    pub fn kind(&self, kind: Kind, construct: &str, evidence: &str) {
        self.0.borrow_mut().kinds.push((
            kind,
            Gap {
                class: GapClass::NotYet,
                construct: construct.to_owned(),
                location: None,
                evidence: evidence.to_owned(),
                bridge: None,
            },
        ));
    }

    pub fn warning(&self, text: impl Into<String>) {
        self.0.borrow_mut().warnings.push(text.into());
    }

    /// `unit` answers 501 as a whole in the Go code, or isn't written: nothing of it runs.
    pub fn whole(&self, unit: impl Into<String>, category: Option<String>) {
        let mut notes = self.0.borrow_mut();
        let e = notes.whole.entry(unit.into()).or_default();
        if e.is_none() {
            *e = category;
        }
    }

    /// The run-time guards of the Go code, once every stub is known: `stubbed` are the services'
    /// members it doesn't write, `closed` further units that fail closed.
    pub fn guards(
        &self,
        app: &cognate_gen::ir::App,
        stubbed: &BTreeSet<String>,
        closed: &BTreeSet<String>,
    ) {
        let mut notes = self.0.borrow_mut();
        let found = cognate_gen::guards::found(app, stubbed, &|unit| {
            notes.whole.contains_key(unit) || closed.contains(unit)
        });
        notes.guards = found;
        notes.late = cognate_gen::late::found(app, Some(HTTP_STOPS));
        notes.queues =
            cognate_gen::queue_sites::readiness(app, crate::target::laravel_go::queue_tenants(app));
        let Notes { queues, whole, .. } = &mut *notes;
        queues.retain(|id, _| !whole.contains_key(id) && !closed.contains(id));
        let Notes { late, whole, .. } = &mut *notes;
        late.retain(|id, _| !whole.contains_key(id) && !closed.contains(id));
    }

    /// Part of `unit` the analysis translated doesn't run in the Go code: `methods` and
    /// `expressions` come off its translated counts.
    pub fn untranslated(&self, unit: impl Into<String>, methods: usize, expressions: usize) {
        let mut notes = self.0.borrow_mut();
        let e = notes.untranslated.entry(unit.into()).or_default();
        e.0 += methods;
        e.1 += expressions;
    }

    pub(crate) fn adapters(&self, calls: Vec<AdapterUse>) {
        self.0.borrow_mut().adapters = calls;
    }

    pub fn take(&self) -> Notes {
        std::mem::take(&mut self.0.borrow_mut())
    }
}

/// The review entry of a unit that waits on Cognate's R2.
fn services_review(unit: &str, location: Option<String>) -> Review {
    Review {
        unit: unit.to_owned(),
        kind: "target_gap".to_owned(),
        question: "This unit uses the application services (or an island of PHP values the services rules translate). The Laravel Go target can't render it yet: it answers 501 from there (fails closed).".to_owned(),
        found: location.into_iter().collect(),
        why: "The Go target cannot translate this use of application services from the available representation.".to_owned(),
        proposed: serde_json::Value::Null,
        options: vec![
            "wait for Cognate R2, then regenerate".to_owned(),
            "keep the route in PHP (http_forward through the bridge)".to_owned(),
        ],
        owner_fix: Vec::new(),
    }
}

/// The Go file a Cognate (Rust) file path stands for, when the Go target writes one; `None`
/// when it doesn't.
pub fn go_file(rust: &str) -> Option<String> {
    let rules: &[(&str, &str)] = &[
        ("src/models/", "models/"),
        ("src/http/handlers/", "handlers/"),
        ("src/http/inputs/", "inputs/"),
        ("src/routes/", "routes/"),
    ];
    for (from, to) in rules {
        if let Some(rest) = rust.strip_prefix(from) {
            let stem = rest.strip_suffix(".rs")?;
            return Some(format!("{to}{stem}.go"));
        }
    }
    match rust {
        "database/migrations/0001_01_01_000000_cognate_base_schema.rs" => {
            Some("database/migrations/migrations.go".to_owned())
        }
        "src/errors.rs" => Some("php/errors.go".to_owned()),
        _ => None,
    }
}

/// Applies the target's notes to the report: each unit's Go file, its gaps (a unit generated
/// in full that has one becomes partial), the review entries; then the summary again and
/// `cognate/review.json`.
pub fn apply(generated: &mut Generated, mut notes: Notes) {
    let report = &mut generated.report;
    let known: std::collections::BTreeSet<String> =
        report.units.iter().map(|u| u.id.clone()).collect();
    for id in notes.gaps.keys().chain(notes.files.keys()) {
        if !known.contains(id) {
            report.warnings.push(format!(
                "cognate-go: the Laravel Go target noted a unit the report doesn't have: {id}"
            ));
        }
    }
    for u in &mut report.units {
        if u.status == Status::KeptInPhp {
            continue;
        }
        for (kind, gap) in &notes.kinds {
            if u.kind == *kind {
                notes.whole.entry(u.id.clone()).or_default();
                notes
                    .gaps
                    .entry(u.id.clone())
                    .or_default()
                    .push(gap.clone());
                notes.files.remove(&u.id);
                if gap.construct == SERVICES_GAP && !notes.review.iter().any(|r| r.unit == u.id) {
                    notes.review.push(services_review(&u.id, u.source.clone()));
                }
            }
        }
    }
    let mut had_adapters = false;
    for u in &mut report.units {
        u.bridged.retain_mut(|w| {
            if w.strategy != Bridge::AdapterCall {
                return true;
            }
            had_adapters = true;
            let Some(call) = notes.adapters.iter().find(|call| {
                call.unit == u.id
                    && call.package == w.construct
                    && w.location.as_ref() == Some(&call.location)
            }) else {
                return false;
            };
            w.how = format!(
                "Through the PHP adapter `{}.{}` in cognate/bridge-adapters.json",
                call.service, call.method.name
            );
            true
        });
        u.file = match notes.files.get(&u.id) {
            Some(f) => Some(f.clone()),
            None if notes.kinds.iter().any(|(k, _)| *k == u.kind) => None,
            None => u.file.as_deref().and_then(go_file),
        };
        if let Some(gaps) = notes.gaps.get(&u.id) {
            for g in gaps {
                if !u.gaps.contains(g) {
                    u.gaps.push(g.clone());
                }
            }
            u.status = u.status.with_gap();
        }
        if let Some(reasons) = notes.reasons.get(&u.id) {
            // A whole stub does not run even the prefix the analysis could translate.
            let blocked =
                matches!(u.kind, Kind::Handler | Kind::Function) && notes.whole.contains_key(&u.id);
            // The analysis records the cut as the first reason for both kinds of body.
            if blocked
                && let Some(cut) = u.details.get("cut").and_then(|v| v.as_str())
                && let Some(prefix) = u.reasons.first_mut()
            {
                *prefix = format!("The analysis stopped at {cut}. No part of this body runs.");
            }
            for r in reasons {
                if !u.reasons.contains(r) {
                    if blocked {
                        u.reasons.insert(0, r.clone());
                    } else {
                        u.reasons.push(r.clone());
                    }
                }
            }
        }
        // Nothing of it runs here: its body is a stub and nothing counts as translated. A
        // handler the analysis already stubs is counted in its category; one it translated up to
        // a guard prefix moves from that category to the Go target's own.
        if let Some(category) = notes.whole.get(&u.id) {
            let counted = u.reasons.iter().any(|r| r.starts_with("501 stub:"));
            if let Some(category) = category.as_ref().filter(|_| !counted) {
                let cats = &mut report.routes.stub_categories;
                if u.details.contains_key("cut")
                    && let Some(n) = cats.get_mut("guard prefix")
                {
                    *n -= 1;
                    if *n == 0 {
                        cats.remove("guard prefix");
                    }
                }
                *cats.entry(category.clone()).or_default() += 1;
            }
            cognate_gen::report::Report::whole_stub(u);
        } else if let Some(&(methods, expressions)) = notes.untranslated.get(&u.id) {
            for (key, less) in [
                ("methods_translated", methods),
                ("expressions_translated", expressions),
            ] {
                if let Some(n) = u.details.get(key).and_then(serde_json::Value::as_u64) {
                    let n = usize::try_from(n).unwrap_or(usize::MAX);
                    u.details
                        .insert(key.to_owned(), serde_json::json!(n.saturating_sub(less)));
                }
            }
        }
    }
    // A kind the target doesn't render has become a stub above.
    notes.guards.retain(|id, _| !notes.whole.contains_key(id));
    cognate_gen::guards::note(report, &notes.guards);
    notes.late.retain(|id, _| !notes.whole.contains_key(id));
    cognate_gen::late::note(report, &notes.late);
    cognate_gen::queue_sites::note(report, &notes.queues);
    report.review.extend(notes.review);
    report.warnings.extend(notes.warnings);
    report.finish();
    if had_adapters {
        report
            .bridge
            .wired
            .entry("adapter_call".to_owned())
            .or_default();
    }
    generated.files.retain(|f| f.path != "cognate/review.json");
    if !report.review.is_empty() {
        generated.files.push(OutFile {
            path: "cognate/review.json".to_owned(),
            contents: cognate_gen::review::file(&report.review),
        });
    }
    generated.files.sort_by(|a, b| a.path.cmp(&b.path));
}
