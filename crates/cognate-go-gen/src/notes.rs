//! What the Laravel Go target adds to Cognate's report: the gaps of the units it can't render
//! yet (each fails closed), the files it wrote for each unit, and review entries for the units
//! that wait on Cognate's structured services IR (R2). The report Cognate's `analyze` built stays
//! as it is otherwise; `apply` runs `Report::finish` again so the summary counts these.

use std::cell::RefCell;
use std::collections::BTreeMap;

use cognate_gen::Generated;
use cognate_gen::report::{Gap, GapClass, Kind, Review, Status};
use cognate_gen::target::OutFile;

/// The construct of the gap every unit that needs the services layer gets.
pub const SERVICES_GAP: &str = "services/islands: pending Cognate R2";

/// What the target found while rendering, by unit id.
#[derive(Debug, Default)]
pub struct Notes {
    /// Unit id -> the Go file that holds it.
    pub files: BTreeMap<String, String>,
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
                    "{construct}: Cognate's IR holds it as Rust text (docs/go.md, E1); the Laravel Go target renders it once Cognate's R2 gives it a structured form"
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
        why: "Cognate's IR carries the services layer as Rust source text (ServiceModule.code, E::Service, E::Island); a Go target needs it structured. Cognate's R2 restructures it.".to_owned(),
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
    for u in &mut report.units {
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
            if u.status == Status::Generated {
                u.status = Status::Partial;
            }
        }
        if let Some(reasons) = notes.reasons.get(&u.id) {
            for r in reasons {
                if !u.reasons.contains(r) {
                    u.reasons.push(r.clone());
                }
            }
        }
    }
    report.review.extend(notes.review);
    report.warnings.extend(notes.warnings);
    report.finish();
    generated.files.retain(|f| f.path != "cognate/review.json");
    if !report.review.is_empty() {
        generated.files.push(OutFile {
            path: "cognate/review.json".to_owned(),
            contents: cognate_gen::review::file(&report.review),
        });
    }
    generated.files.sort_by(|a, b| a.path.cmp(&b.path));
}
