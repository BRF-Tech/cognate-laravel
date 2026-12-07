//! Human answers to the report's `needs_decision` questions: `--decisions <file>`
//! (`cognate.decisions/1`).
//!
//! The generator never decides who may submit an input when the route's middleware doesn't say
//! (`anyone` is never a default). A human answers in a decisions file, and the generator applies
//! the answer, with three safeguards:
//!
//! - **Bound to the code.** Each decision carries the SHA-256 of the file that holds the input
//!   (the controller) and, for a `middleware` answer, of each middleware class it names. When any
//!   of them changed, the decision is stale: the code denies again and the report says why.
//! - **Audited.** Each decision has an `id`, `by` and `at`. The report lists every input that
//!   takes its authorization from a decision (`decided`), and the generated code names the
//!   decision.
//! - **`anyone` only when written.** It is generated only from an explicit `anyone` answer, and
//!   the report warns about each one.
//!
//! The same file answers the other questions the generator can't prove from the code: which
//! classes a container resolution of a class computed at run time can name (`resolve:<file>:<line>`,
//! answer `classes`, `resolve.rs`), bound to the file of the call and the files the classes were
//! read from; and whether a `Cache::remember*()` whose closure reads values that change at run
//! time may be recomputed on every call (`cache:<file>:<line>`, answer `recompute`,
//! `body_console.rs`), bound to the file of the call.

use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::Digest as _;

/// The format string of a decisions file.
pub const FORMAT: &str = "cognate.decisions/1";

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    format: String,
    decisions: Vec<Decision>,
}

/// One answer.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    /// A stable identifier, named in the generated code and the report.
    pub id: String,
    /// The report unit it answers (`input:<Name>`, `resolve:<file>:<line>`,
    /// `cache:<file>:<line>`).
    pub unit: String,
    /// `authenticated`, `middleware` or `anyone` for an input; `classes` for a resolution;
    /// `recompute` for a cache.
    pub answer: String,
    /// For `middleware`: the PHP middleware classes that authenticate the request. Every route
    /// that reaches the input must run one of them, translated in full.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub middleware: Vec<String>,
    /// For `classes`: every class the resolution can name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<String>,
    /// Who decided.
    pub by: String,
    /// When (a date).
    pub at: String,
    /// The code the answer was given for.
    pub binds: Binds,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// The code a decision is bound to: the input's file (a resolution's: the file of the call) and
/// the named middleware's files (a resolution's: the files its classes were read from).
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct Binds {
    pub input: FileHash,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub middleware: Vec<ClassHash>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<ClassHash>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct FileHash {
    pub file: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct ClassHash {
    pub class: String,
    pub file: String,
    pub sha256: String,
}

/// Reads and checks a decisions file.
pub fn load(path: &Path) -> crate::Result<Vec<Decision>> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("can't read the decisions file {}: {e}", path.display()))?;
    let file: File = serde_json::from_str(&text)
        .map_err(|e| format!("{}: not a {FORMAT} file: {e}", path.display()))?;
    if file.format != FORMAT {
        return Err(format!(
            "{}: format is `{}`, expected `{FORMAT}`",
            path.display(),
            file.format
        )
        .into());
    }
    let mut ids = BTreeSet::new();
    let mut units = BTreeSet::new();
    for d in &file.decisions {
        let bad = |why: &str| format!("{}: decision `{}`: {why}", path.display(), d.id);
        if d.id.trim().is_empty() || !ids.insert(d.id.clone()) {
            return Err(bad("`id` must be non-empty and unique").into());
        }
        if !units.insert(d.unit.clone()) {
            return Err(bad("another decision answers the same unit").into());
        }
        if d.by.trim().is_empty() || d.at.trim().is_empty() {
            return Err(bad("`by` and `at` are required").into());
        }
        if d.unit.starts_with("resolve:") {
            if d.answer != "classes" {
                return Err(bad("a `resolve:` unit's answer is `classes`").into());
            }
            if d.classes.is_empty() {
                return Err(bad("a `classes` answer names its classes").into());
            }
            if !d.middleware.is_empty() {
                return Err(bad("`middleware` is only for a `middleware` answer").into());
            }
            if d.binds.input.file.is_empty() || d.binds.input.sha256.is_empty() {
                return Err(bad("`binds.input` (file and sha256) is required").into());
            }
            continue;
        }
        if d.unit.starts_with("cache:") {
            if d.answer != "recompute" {
                return Err(bad("a `cache:` unit's answer is `recompute`").into());
            }
            if !d.classes.is_empty() || !d.middleware.is_empty() {
                return Err(bad("a `cache:` unit names no classes and no middleware").into());
            }
            if d.binds.input.file.is_empty() || d.binds.input.sha256.is_empty() {
                return Err(bad("`binds.input` (file and sha256) is required").into());
            }
            continue;
        }
        if !d.unit.starts_with("input:") {
            return Err(bad(
                "only `input:<Name>`, `resolve:<file>:<line>` and `cache:<file>:<line>` units can be decided",
            )
            .into());
        }
        if !d.classes.is_empty() {
            return Err(bad("`classes` is only for a `resolve:` unit").into());
        }
        match d.answer.as_str() {
            "authenticated" | "anyone" if d.middleware.is_empty() => {}
            "middleware" if !d.middleware.is_empty() => {}
            "middleware" => return Err(bad("a `middleware` answer names its classes").into()),
            "authenticated" | "anyone" => {
                return Err(bad("`middleware` is only for a `middleware` answer").into());
            }
            other => {
                return Err(bad(&format!(
                    "answer `{other}`: give `authenticated`, `middleware` or `anyone`"
                ))
                .into());
            }
        }
        if d.binds.input.file.is_empty() || d.binds.input.sha256.is_empty() {
            return Err(bad("`binds.input` (file and sha256) is required").into());
        }
        if d.answer == "middleware" {
            let bound: BTreeSet<&str> = d
                .binds
                .middleware
                .iter()
                .map(|m| m.class.as_str())
                .collect();
            if d.middleware.iter().any(|m| !bound.contains(m.as_str())) {
                return Err(
                    bad("every named middleware needs its hash in `binds.middleware`").into(),
                );
            }
        }
    }
    Ok(file.decisions)
}

/// The SHA-256 (lowercase hex) of a file of the app, `None` when it can't be read.
pub fn file_sha256(app_dir: &Path, rel: &str) -> Option<String> {
    let bytes = std::fs::read(app_dir.join(rel)).ok()?;
    let digest = sha2::Sha256::digest(&bytes);
    Some(digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// Why a decision no longer applies to the code, if it doesn't.
pub fn stale(app_dir: &Path, d: &Decision, current_input_file: &str) -> Option<String> {
    if d.binds.input.file != current_input_file {
        return Some(format!(
            "the input is now in `{current_input_file}`, the decision was given for `{}`",
            d.binds.input.file
        ));
    }
    match file_sha256(app_dir, &d.binds.input.file) {
        Some(h) if h == d.binds.input.sha256 => {}
        Some(_) => {
            return Some(format!(
                "`{}` changed since the decision",
                d.binds.input.file
            ));
        }
        None => return Some(format!("`{}` can't be read", d.binds.input.file)),
    }
    for m in &d.binds.middleware {
        match file_sha256(app_dir, &m.file) {
            Some(h) if h == m.sha256 => {}
            Some(_) => {
                return Some(format!(
                    "the middleware `{}` (`{}`) changed since the decision",
                    m.class, m.file
                ));
            }
            None => return Some(format!("`{}` can't be read", m.file)),
        }
    }
    for c in &d.binds.classes {
        match file_sha256(app_dir, &c.file) {
            Some(h) if h == c.sha256 => {}
            Some(_) => {
                return Some(format!(
                    "`{}` (`{}`) changed since the decision",
                    c.class, c.file
                ));
            }
            None => return Some(format!("`{}` can't be read", c.file)),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, rel: &str, text: &str) {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn decision(app: &Path) -> Decision {
        Decision {
            id: "D1".into(),
            unit: "input:NoteStoreInput".into(),
            answer: "middleware".into(),
            middleware: vec!["App\\Http\\Middleware\\Key".into()],
            classes: Vec::new(),
            by: "someone".into(),
            at: "2026-12-03".into(),
            binds: Binds {
                input: FileHash {
                    file: "app/C.php".into(),
                    sha256: file_sha256(app, "app/C.php").unwrap(),
                },
                middleware: vec![ClassHash {
                    class: "App\\Http\\Middleware\\Key".into(),
                    file: "app/M.php".into(),
                    sha256: file_sha256(app, "app/M.php").unwrap(),
                }],
                classes: Vec::new(),
            },
            note: None,
        }
    }

    #[test]
    fn a_decision_goes_stale_when_its_code_changes() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "app/C.php", "<?php // c");
        write(dir.path(), "app/M.php", "<?php // m");
        let d = decision(dir.path());
        assert_eq!(stale(dir.path(), &d, "app/C.php"), None);
        write(dir.path(), "app/M.php", "<?php // m changed");
        assert!(
            stale(dir.path(), &d, "app/C.php")
                .unwrap()
                .contains("middleware")
        );
        write(dir.path(), "app/M.php", "<?php // m");
        write(dir.path(), "app/C.php", "<?php // c changed");
        assert!(stale(dir.path(), &d, "app/C.php").is_some());
    }

    #[test]
    fn a_file_is_checked_before_it_is_used() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("d.json");
        std::fs::write(&p, r#"{"format":"cognate.decisions/1","decisions":[{"id":"D1","unit":"input:X","answer":"anyone","by":"","at":"2026-12-03","binds":{"input":{"file":"a","sha256":"b"}}}]}"#).unwrap();
        assert!(load(&p).unwrap_err().to_string().contains("`by` and `at`"));
        std::fs::write(&p, r#"{"format":"cognate.decisions/1","decisions":[{"id":"D1","unit":"input:X","answer":"maybe","by":"a","at":"b","binds":{"input":{"file":"a","sha256":"b"}}}]}"#).unwrap();
        assert!(load(&p).is_err());
        std::fs::write(&p, r#"{"format":"cognate.decisions/1","decisions":[{"id":"D1","unit":"input:X","answer":"middleware","middleware":["M"],"by":"a","at":"b","binds":{"input":{"file":"a","sha256":"b"}}}]}"#).unwrap();
        assert!(load(&p).unwrap_err().to_string().contains("hash"));
        std::fs::write(&p, r#"{"format":"cognate.decisions/1","decisions":[{"id":"D1","unit":"input:X","answer":"anyone","by":"a","at":"b","binds":{"input":{"file":"a","sha256":"b"}}}]}"#).unwrap();
        assert_eq!(load(&p).unwrap().len(), 1);
    }

    #[test]
    fn a_resolution_is_answered_with_its_classes() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("d.json");
        std::fs::write(&p, r#"{"format":"cognate.decisions/1","decisions":[{"id":"D1","unit":"resolve:app/S.php:9","answer":"classes","by":"a","at":"b","binds":{"input":{"file":"app/S.php","sha256":"b"}}}]}"#).unwrap();
        assert!(
            load(&p)
                .unwrap_err()
                .to_string()
                .contains("names its classes")
        );
        std::fs::write(&p, r#"{"format":"cognate.decisions/1","decisions":[{"id":"D1","unit":"resolve:app/S.php:9","answer":"anyone","classes":["App\\A"],"by":"a","at":"b","binds":{"input":{"file":"app/S.php","sha256":"b"}}}]}"#).unwrap();
        assert!(load(&p).unwrap_err().to_string().contains("`classes`"));
        std::fs::write(&p, r#"{"format":"cognate.decisions/1","decisions":[{"id":"D1","unit":"input:X","answer":"anyone","classes":["App\\A"],"by":"a","at":"b","binds":{"input":{"file":"a","sha256":"b"}}}]}"#).unwrap();
        assert!(
            load(&p)
                .unwrap_err()
                .to_string()
                .contains("only for a `resolve:`")
        );
        std::fs::write(&p, r#"{"format":"cognate.decisions/1","decisions":[{"id":"D1","unit":"resolve:app/S.php:9","answer":"classes","classes":["App\\A"],"by":"a","at":"b","binds":{"input":{"file":"app/S.php","sha256":"b"},"classes":[{"class":"App\\A","file":"app/A.php","sha256":"c"}]}}]}"#).unwrap();
        assert_eq!(load(&p).unwrap()[0].classes, vec!["App\\A".to_owned()]);
        write(dir.path(), "app/S.php", "<?php // s");
        write(dir.path(), "app/A.php", "<?php // a");
        let mut d = load(&p).unwrap().remove(0);
        d.binds.input.sha256 = file_sha256(dir.path(), "app/S.php").unwrap();
        d.binds.classes[0].sha256 = file_sha256(dir.path(), "app/A.php").unwrap();
        assert_eq!(stale(dir.path(), &d, "app/S.php"), None);
        write(dir.path(), "app/A.php", "<?php // a changed");
        assert!(
            stale(dir.path(), &d, "app/S.php")
                .unwrap()
                .contains("App\\A")
        );
    }

    #[test]
    fn a_cache_is_answered_with_recompute() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("d.json");
        std::fs::write(&p, r#"{"format":"cognate.decisions/1","decisions":[{"id":"D1","unit":"cache:app/E.php:36","answer":"classes","classes":["App\\A"],"by":"a","at":"b","binds":{"input":{"file":"app/E.php","sha256":"b"}}}]}"#).unwrap();
        assert!(load(&p).unwrap_err().to_string().contains("`recompute`"));
        std::fs::write(&p, r#"{"format":"cognate.decisions/1","decisions":[{"id":"D1","unit":"cache:app/E.php:36","answer":"recompute","by":"a","at":"b","binds":{"input":{"file":"","sha256":""}}}]}"#).unwrap();
        assert!(load(&p).unwrap_err().to_string().contains("binds.input"));
        std::fs::write(&p, r#"{"format":"cognate.decisions/1","decisions":[{"id":"D1","unit":"cache:app/E.php:36","answer":"recompute","by":"a","at":"b","binds":{"input":{"file":"app/E.php","sha256":"b"}}}]}"#).unwrap();
        let mut d = load(&p).unwrap().remove(0);
        write(dir.path(), "app/E.php", "<?php // e");
        d.binds.input.sha256 = file_sha256(dir.path(), "app/E.php").unwrap();
        assert_eq!(stale(dir.path(), &d, "app/E.php"), None);
        write(dir.path(), "app/E.php", "<?php // e changed");
        assert!(
            stale(dir.path(), &d, "app/E.php")
                .unwrap()
                .contains("changed")
        );
    }
}
