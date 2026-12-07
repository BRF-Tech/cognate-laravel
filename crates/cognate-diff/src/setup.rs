//! Setup gaps: recorded requests that failed because of the recording's setup, not because of
//! the app or the translation.
//!
//! A work copy differs from production where the copy step can't follow it. The known case: a
//! page that uses `@vite` throws `Illuminate\Foundation\ViteManifestNotFoundException` when the
//! copy has no `public/build/manifest.json` (an app whose assets were never built). Such a
//! request fails in the recording itself, and every replay target fails the same way: it
//! measures the copy, not the code. The harness reports it as a **setup gap**, never as a PASS,
//! a FAIL or "both 5xx".
//!
//! The rules are explicit and each needs evidence from the recording, in this order:
//!
//! 1. `response.exception` (recorded since the recorder captures the exception a response
//!    carries): the exception or one it wraps is of the rule's class, or its message starts with
//!    the rule's text;
//! 2. the test's own failure (`failure` on the test line): its message names the rule's text;
//! 3. the recorded response body names the rule's class or text (a debug error page);
//! 4. for recordings made before 1 and 2 existed: `manifest.json`'s `errors`, which hold the tail
//!    of the test run's output, name the rule's text and `at <test file>:<line>`; the request's
//!    test failed and its file is that one.
//!
//! In every case the recorded status is `5xx`.

use serde::Serialize;
use serde_json::Value;

use crate::recording::{RecordedException, RecordedRequest, Recording};

/// A setup failure the harness recognizes.
struct Rule {
    /// The `setup_gap.kind` it reports.
    kind: &'static str,
    /// Exception classes that name it.
    classes: &'static [&'static str],
    /// The start of the exception's message.
    message: &'static str,
}

/// The known setup gaps. Add a rule only with a recorded case that shows it.
const RULES: &[Rule] = &[Rule {
    kind: "vite_manifest",
    classes: &["Illuminate\\Foundation\\ViteManifestNotFoundException"],
    message: "Vite manifest not found at: ",
}];

/// Why a recorded request is a setup gap, with the evidence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SetupGap {
    /// The rule: `vite_manifest`.
    pub kind: &'static str,
    /// Where the evidence is: `response.exception`, `test.failure`, `response.body` or
    /// `manifest.errors`.
    pub evidence: &'static str,
    /// The exception class, when the recording names it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exception: Option<String>,
    /// The failure's message (the first line, at most 300 characters).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// What the copy lacks, when the message says it (`.../public/build/manifest.json`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub missing: Option<String>,
}

/// The setup gap a recorded request shows, if any.
pub fn classify(rec: &Recording, r: &RecordedRequest) -> Option<SetupGap> {
    let response = r.response.as_ref()?;
    if !response.status.is_some_and(|s| s >= 500) && response.exception.is_none() {
        return None;
    }
    // 1. The exception the response carries.
    if let Some(e) = &response.exception {
        for rule in RULES {
            if let Some(found) = e
                .chain()
                .find(|x| matches(rule, &x.class, x.message.as_deref()))
            {
                return Some(gap(
                    rule,
                    "response.exception",
                    Some(found.class.clone()),
                    found.message.as_deref(),
                ));
            }
        }
    }
    if !response.status.is_some_and(|s| s >= 500) {
        return None;
    }
    // 2. The test's own failure.
    if let Some(failure) = r
        .test
        .as_ref()
        .and_then(|t| rec.tests.get(t))
        .and_then(|t| t.failure.as_ref())
    {
        for rule in RULES {
            if let Some(at) = failure.message.find(rule.message) {
                return Some(gap(
                    rule,
                    "test.failure",
                    None,
                    Some(&failure.message[at..]),
                ));
            }
        }
    }
    // 3. The recorded body.
    if let Some(body) = response.body.as_ref().map(|b| b.decode()) {
        let text = String::from_utf8_lossy(&body);
        for rule in RULES {
            if let Some(at) = text.find(rule.message) {
                return Some(gap(rule, "response.body", None, Some(&text[at..])));
            }
            if let Some(class) = rule.classes.iter().find(|c| text.contains(**c)) {
                return Some(gap(rule, "response.body", Some((*class).to_owned()), None));
            }
        }
    }
    // 4. The test run's output in the manifest (older recordings).
    let failed = r
        .test
        .as_ref()
        .and_then(|t| rec.tests.get(t))
        .is_some_and(|t| t.status == "failed" || t.status == "errored");
    if !failed {
        return None;
    }
    for error in manifest_errors(rec) {
        for rule in RULES {
            let Some(at) = error.find(rule.message) else {
                continue;
            };
            let names_file = test_files(&error[at..])
                .iter()
                .any(|f| test_is_in(r.test.as_deref(), r.test_file.as_deref(), f));
            if names_file {
                return Some(gap(rule, "manifest.errors", None, Some(&error[at..])));
            }
        }
    }
    None
}

/// Whether a recorded test lives in `file` (`tests/Feature/PageTest.php`, as PHPUnit's output names
/// it): its `test_file` ends with it, or its class is the file's (`Tests\Feature\PageTest`, any
/// letter case). Pest's classes are generated (`P\Tests\Feature\PageTest`, `test_file` names the
/// `eval()`'d code), so for Pest only the class tells.
fn test_is_in(test: Option<&str>, test_file: Option<&str>, file: &str) -> bool {
    if let Some(path) = test_file.map(|p| p.replace('\\', "/"))
        && (path == file || path.ends_with(&format!("/{file}")))
    {
        return true;
    }
    let Some(class) = test.and_then(|t| t.split("::").next()) else {
        return false;
    };
    let class = class.strip_prefix("P\\").unwrap_or(class).to_lowercase();
    let from_file = file
        .trim_end_matches(".php")
        .replace('/', "\\")
        .to_lowercase();
    !from_file.is_empty() && (class == from_file || class.ends_with(&format!("\\{from_file}")))
}

fn matches(rule: &Rule, class: &str, message: Option<&str>) -> bool {
    rule.classes.contains(&class) || message.is_some_and(|m| m.starts_with(rule.message))
}

fn gap(
    rule: &Rule,
    evidence: &'static str,
    exception: Option<String>,
    message: Option<&str>,
) -> SetupGap {
    let first = message.map(|m| {
        let line = m.lines().next().unwrap_or("").trim();
        line.chars().take(300).collect::<String>()
    });
    let missing = first.as_deref().and_then(|m| {
        let rest = m.strip_prefix(rule.message)?;
        let end = rest.find(" (").unwrap_or(rest.len());
        let path = rest[..end].trim();
        (!path.is_empty()).then(|| path.to_owned())
    });
    SetupGap {
        kind: rule.kind,
        evidence,
        exception,
        message: first,
        missing,
    }
}

/// The messages of `manifest.json`'s `errors`.
fn manifest_errors(rec: &Recording) -> Vec<String> {
    rec.manifest
        .as_ref()
        .and_then(|m| m.get("errors"))
        .and_then(Value::as_array)
        .map(|errors| {
            errors
                .iter()
                .filter_map(|e| e.get("message").and_then(Value::as_str))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// The test files a failure's text points at (`at tests/Feature/PageTest.php:39`).
fn test_files(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("at ") {
        let after = &rest[at + 3..];
        let token: String = after
            .chars()
            .take_while(|c| !c.is_whitespace() && *c != ')')
            .collect();
        if let Some((path, line)) = token.rsplit_once(':')
            && path.ends_with(".php")
            && !line.is_empty()
            && line.bytes().all(|b| b.is_ascii_digit())
        {
            out.push(path.replace('\\', "/").trim_start_matches("./").to_owned());
        }
        rest = after;
    }
    out
}

impl RecordedException {
    /// The exception and the ones it wraps.
    pub fn chain(&self) -> impl Iterator<Item = &RecordedException> {
        std::iter::once(self).chain(self.previous.iter())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recording(lines: &[&str], manifest: Option<&str>) -> (tempfile::TempDir, Recording) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("requests.jsonl"), lines.join("\n") + "\n").unwrap();
        if let Some(m) = manifest {
            std::fs::write(dir.path().join("manifest.json"), m).unwrap();
        }
        let rec = Recording::load(dir.path()).unwrap();
        (dir, rec)
    }

    /// A recorded request whose response carries the Vite exception (wrapped by Blade's
    /// `ViewException`, as Laravel renders a view that throws).
    #[test]
    fn a_response_that_names_the_vite_exception_is_a_setup_gap() {
        let (_d, rec) = recording(
            &[
                r#"{"seq":1,"type":"request","test":"PageTest::shows","method":"GET","uri":"/page","response":{"status":500,"body":{"text":"Server Error"},"exception":{"class":"Illuminate\\View\\ViewException","message":"Vite manifest not found at: /work/app/public/build/manifest.json (View: /work/app/resources/views/page.blade.php)","file":"vendor/laravel/framework/src/Illuminate/Foundation/Vite.php","line":946,"previous":[{"class":"Illuminate\\Foundation\\ViteManifestNotFoundException","message":"Vite manifest not found at: /work/app/public/build/manifest.json","file":"vendor/laravel/framework/src/Illuminate/Foundation/Vite.php","line":946}]}}}"#,
                r#"{"seq":2,"type":"test","test":"PageTest::shows","status":"failed","requests":1}"#,
            ],
            None,
        );
        let gap = classify(&rec, &rec.requests[0]).expect("a setup gap");
        assert_eq!(gap.kind, "vite_manifest");
        assert_eq!(gap.evidence, "response.exception");
        assert_eq!(
            gap.exception.as_deref(),
            Some("Illuminate\\View\\ViewException")
        );
        assert_eq!(
            gap.missing.as_deref(),
            Some("/work/app/public/build/manifest.json")
        );
    }

    #[test]
    fn the_exception_class_alone_is_evidence() {
        let (_d, rec) = recording(
            &[
                r#"{"seq":1,"type":"request","method":"GET","uri":"/page","response":{"status":500,"exception":"Illuminate\\Foundation\\ViteManifestNotFoundException"}}"#,
            ],
            None,
        );
        let gap = classify(&rec, &rec.requests[0]).expect("a setup gap");
        assert_eq!(
            gap.exception.as_deref(),
            Some("Illuminate\\Foundation\\ViteManifestNotFoundException")
        );
        assert_eq!(gap.missing, None);
    }

    #[test]
    fn the_failed_test_message_is_evidence() {
        let (_d, rec) = recording(
            &[
                r#"{"seq":1,"type":"request","test":"PageTest::shows","method":"GET","uri":"/page","response":{"status":500,"body":{"text":"Server Error"}}}"#,
                r#"{"seq":2,"type":"test","test":"PageTest::shows","status":"failed","requests":1,"failure":{"class":"PHPUnit\\Framework\\ExpectationFailedException","message":"Expected response status code [200] but received 500.\nThe following exception occurred during the last request:\n\nIlluminate\\View\\ViewException: Vite manifest not found at: /w/app/public/build/manifest.json (View: /w/app/resources/views/page.blade.php)"}}"#,
            ],
            None,
        );
        let gap = classify(&rec, &rec.requests[0]).expect("a setup gap");
        assert_eq!(gap.evidence, "test.failure");
        assert_eq!(
            gap.missing.as_deref(),
            Some("/w/app/public/build/manifest.json")
        );
    }

    #[test]
    fn a_debug_page_that_names_the_class_is_evidence() {
        let (_d, rec) = recording(
            &[
                r#"{"seq":1,"type":"request","method":"GET","uri":"/page","response":{"status":500,"body":{"text":"<h1>Illuminate\\Foundation\\ViteManifestNotFoundException</h1>"}}}"#,
            ],
            None,
        );
        assert_eq!(
            classify(&rec, &rec.requests[0]).unwrap().evidence,
            "response.body"
        );
    }

    /// A recording made before the recorder captured exceptions: the test run's output in the
    /// manifest names the message and the test file, and only that file's failed tests count.
    #[test]
    fn an_older_recording_reads_the_manifest_errors() {
        let manifest = r#"{"schema":"cognate.diff-recording/1","errors":[{"severity":"info","message":"The test suite exited with 1; the requests of the tests that ran are recorded. #85 {main}\n----\nVite manifest not found at: /w/app/public/build/manifest.json (View: /w/app/resources/views/page.blade.php)\nat tests/Feature/PageTest.php:39"}]}"#;
        let (_d, rec) = recording(
            &[
                r#"{"seq":1,"type":"request","test":"Tests\\Feature\\PageTest::shows","test_file":"/w/app/tests/Feature/PageTest.php","method":"GET","uri":"/page","response":{"status":500,"body":{"text":"Server Error"}}}"#,
                r#"{"seq":2,"type":"request","test":"Tests\\Feature\\OtherTest::fails","test_file":"/w/app/tests/Feature/OtherTest.php","method":"GET","uri":"/other","response":{"status":500,"body":{"text":"Server Error"}}}"#,
                r#"{"seq":3,"type":"request","test":"Tests\\Feature\\PageTest::passes","test_file":"/w/app/tests/Feature/PageTest.php","method":"GET","uri":"/page","response":{"status":500,"body":{"text":"Server Error"}}}"#,
                r#"{"seq":4,"type":"test","test":"Tests\\Feature\\PageTest::shows","status":"failed","requests":1}"#,
                r#"{"seq":5,"type":"test","test":"Tests\\Feature\\OtherTest::fails","status":"failed","requests":1}"#,
                r#"{"seq":6,"type":"test","test":"Tests\\Feature\\PageTest::passes","status":"passed","requests":1}"#,
            ],
            Some(manifest),
        );
        let gap = classify(&rec, &rec.requests[0]).expect("a setup gap");
        assert_eq!(gap.evidence, "manifest.errors");
        assert_eq!(
            gap.missing.as_deref(),
            Some("/w/app/public/build/manifest.json")
        );
        // Another test file, and a test that passed (its 500 was expected), aren't.
        assert_eq!(classify(&rec, &rec.requests[1]), None);
        assert_eq!(classify(&rec, &rec.requests[2]), None);
    }

    /// Pest generates its test classes: the recorded `test_file` is `eval()`'d code, and only the
    /// test's class (`P\Tests\Feature\PageTest`) names the file the output points at.
    #[test]
    fn a_pest_test_is_found_by_its_class() {
        let manifest = r#"{"schema":"cognate.diff-recording/1","errors":[{"severity":"info","message":"The test suite exited with 1.\nVite manifest not found at: /w/app/public/build/manifest.json (View: /w/app/resources/views/page.blade.php)\nat tests/Feature/PageTest.php:39"}]}"#;
        let (_d, rec) = recording(
            &[
                r#"{"seq":1,"type":"request","test":"P\\Tests\\Feature\\PageTest::__pest_evaluable_it_shows_the_page","test_file":"/w/app/vendor/pestphp/pest/src/Factories/TestCaseFactory.php(175) : eval()'d code","method":"GET","uri":"/page","response":{"status":500,"body":{"text":"Server Error"}}}"#,
                r#"{"seq":2,"type":"request","test":"P\\Tests\\Feature\\OtherPageTest::__pest_evaluable_it_fails","test_file":"/w/app/vendor/pestphp/pest/src/Factories/TestCaseFactory.php(175) : eval()'d code","method":"GET","uri":"/other","response":{"status":500}}"#,
                r#"{"seq":3,"type":"test","test":"P\\Tests\\Feature\\PageTest::__pest_evaluable_it_shows_the_page","status":"failed","requests":1}"#,
                r#"{"seq":4,"type":"test","test":"P\\Tests\\Feature\\OtherPageTest::__pest_evaluable_it_fails","status":"failed","requests":1}"#,
            ],
            Some(manifest),
        );
        assert_eq!(
            classify(&rec, &rec.requests[0]).unwrap().evidence,
            "manifest.errors"
        );
        assert_eq!(classify(&rec, &rec.requests[1]), None);
    }

    #[test]
    fn a_plain_server_error_is_not_a_setup_gap() {
        let (_d, rec) = recording(
            &[
                r#"{"seq":1,"type":"request","test":"T::a","method":"GET","uri":"/a","response":{"status":500,"exception":{"class":"RuntimeException","message":"boom"}}}"#,
                r#"{"seq":2,"type":"request","test":"T::b","method":"GET","uri":"/b","response":{"status":200,"body":{"text":"Vite manifest not found at: /x (a page that prints the words)"}}}"#,
                r#"{"seq":3,"type":"test","test":"T::a","status":"failed","requests":1}"#,
            ],
            None,
        );
        assert_eq!(classify(&rec, &rec.requests[0]), None);
        assert_eq!(classify(&rec, &rec.requests[1]), None);
    }
}
