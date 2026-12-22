//! Inspect the paths and text the generator writes, including the serialized report.
//! Each test binary supplies its own fixture list, golden tree and output generator.

use std::collections::BTreeSet;
use std::fs;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::{FIXTURES, outputs, root};

// Match the Rust bridge's symbols. The view data namespace is shared by both targets.
fn rust_terms() -> Regex {
    Regex::new(concat!(
        r"\bRust\b|\blaravel[-_]rust\b|\blaravel/rust-framework\b|\.rs\b|\bCargo\.(?:toml|lock)\b",
        r"|\bcargo[ \t]+(?:cognate[ \t]+generate|build|test|check|run)\b",
        r"|\b(?:rustc|rustfmt)\b|crate::|(?i:MiniJinja)|#\[job\b",
        r"|cognate::(?:[A-Z]\w*|forward\w*|context_connection|(?:current|with|without)_context)\b",
    ))
    .unwrap()
}

fn go_terms() -> Regex {
    Regex::new(concat!(
        r"\bLaravel[ \t]+Go\b|\bGo\b|\blaravel[-_]go\b|\.go\b|\bgo\.laravel\.com\b",
        r"|\bgo\.(?:mod|sum)\b|\bgo[ \t]+(?:build|test|vet|run|generate)\b|\bgofmt\b",
        r"|\bcargo[ \t]+cognate-go\b|\bcognate-laravel/go/bridge\b",
    ))
    .unwrap()
}

/// Check the extra report from --all-gaps with the same rules as the default output.
pub fn inspect(target: &str, name: &str, text: &str) -> Vec<String> {
    static RUST: LazyLock<Regex> = LazyLock::new(rust_terms);
    static GO: LazyLock<Regex> = LazyLock::new(go_terms);
    static INTERNAL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i:\blesson\s*#\s*[0-9]+)").unwrap());
    let foreign = match target {
        "laravel-go" => &*RUST,
        "laravel-rust" => &*GO,
        _ => panic!("unknown target {target}"),
    };
    let mut hits = Vec::new();
    if let Some(word) = foreign.find(name) {
        hits.push(format!("{name} (path): {}", word.as_str()));
    }
    for (i, line) in text.lines().enumerate() {
        if INTERNAL.is_match(line) {
            hits.push(format!("{name}:{}: internal reference", i + 1));
        }
        if let Some(word) = foreign.find(line) {
            hits.push(format!("{name}:{}: {}", i + 1, word.as_str()));
        }
    }
    hits
}

pub fn check(target: &str) {
    let (entry, manifest) = match target {
        "laravel-go" => ("main.go", "go.mod"),
        "laravel-rust" => ("src/main.rs", "Cargo.toml"),
        _ => panic!("unknown target {target}"),
    };
    let golden = root().join("tests/golden");
    let actual: BTreeSet<_> = fs::read_dir(&golden)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            assert!(entry.file_type().unwrap().is_dir());
            entry.file_name().into_string().unwrap()
        })
        .collect();
    let expected: BTreeSet<_> = FIXTURES.iter().map(|s| (*s).to_owned()).collect();
    assert!(!actual.is_empty());
    assert_eq!(expected.len(), FIXTURES.len(), "duplicate fixture");
    assert_eq!(actual, expected, "{target} golden directories");

    let mut hits = Vec::new();
    for fixture in FIXTURES {
        let files = outputs(fixture);
        for path in [entry, manifest, "cognate/report.json"] {
            let file = golden.join(fixture).join(path);
            let meta = fs::symlink_metadata(&file).unwrap();
            assert!(meta.is_file() && meta.len() > 0, "{fixture}/{path}");
            assert!(!files[path].is_empty(), "{fixture}/{path}");
        }
        let report: Value = serde_json::from_str(&files["cognate/report.json"]).unwrap();
        assert_eq!(report["schema"], "cognate.generate/2");
        assert_eq!(report["target"]["id"], target);
        assert!(report["target"].get("framework").is_none());
        assert!(report["target"].get("laravel_rust").is_none());
        assert!(report["units"].is_array());
        assert!(
            report["target"]["version"]
                .as_str()
                .is_some_and(|v| !v.trim().is_empty())
        );
        for (path, text) in files {
            let name = format!("{fixture}/{path}");
            hits.extend(inspect(target, &name, &text));
        }
    }
    assert!(hits.is_empty(), "{target} output:\n{}", hits.join("\n"));
}

#[test]
fn patterns_distinguish_target_terms_from_shared_commands_and_view_keys() {
    let rust = rust_terms();
    let go = go_terms();
    for term in [
        "Rust",
        "laravel-rust",
        "laravel_rust",
        "laravel/rust-framework",
        "src/main.rs",
        "Cargo.toml",
        "cargo cognate generate",
        "crate::bridge",
        "cognate::forward_routes",
        "cognate::context_connection",
        "MiniJinja",
        "#[job(backoff = [1])]",
    ] {
        assert!(rust.is_match(term) && !go.is_match(term), "{term}");
    }
    for term in [
        "Laravel Go",
        "Go",
        "laravel-go",
        "laravel_go",
        "go.laravel.com",
        "github.com/brf-tech/cognate-laravel/go/bridge",
        "main.go",
        "go.mod",
        "go build",
        "go test",
        "cargo cognate-go generate",
    ] {
        assert!(go.is_match(term) && !rust.is_match(term), "{term}");
    }
    for term in [
        "laravel-golden",
        "laravel-rustic",
        "cargo cognate diff",
        "cognate::locale",
        "cognate::call::0",
    ] {
        assert!(!rust.is_match(term) && !go.is_match(term), "{term}");
    }
}
