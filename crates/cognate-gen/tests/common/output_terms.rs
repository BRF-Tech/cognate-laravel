//! Inspect the paths and text the generator writes, including the serialized report.
//! Each test binary supplies its own fixture list, golden tree and output generator.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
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
        r"|cognate::(?:[A-Z]\w*|forward\w*|(?:using_)?context_connection|(?:current|with|without)_context)\b",
        r"|\bcrates?\b|\b[Cc]argo\b",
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

/// What a Go app says with one of the Rust target's words and still means its own: the text, and
/// why it stays. Each is taken out of a line before the line is searched, so another word beside
/// it is still found.
const OWN_WORDS: &[(&str, &str)] = &[
    (
        r"\bcargo cognate-go\b",
        "the command that writes and checks a Go app",
    ),
    (
        r"\bcargo cognate (?:diff|bridge adapters)\b",
        "a command that serves both targets",
    ),
    (
        r#"/crates/\{id\}|"crate"|\bcrate \*Crate\b|\bcrate\.CognateGoClone\b"#,
        "a test app's own routes, model and parameter",
    ),
    (
        r"`(?:crates\.archived_at|tenant_sample\.crates)`",
        "the same app's table",
    ),
];

/// Words of Laravel's own views that read like the Go target's name: they reach the app's page.
const LARAVEL_TEXT: &str = "\"Go to page :page\"";

/// String literals of the generator that name a target and never reach the other target's app:
/// the whole literal, and why.
const CODE: &[(&str, &str)] = &[
    (
        r"^[\w./{}-]*\.rs$",
        "a file of this repository, or a unit's Rust file, which the Go target replaces with its own",
    ),
    (
        r"^(?:_test)?\.go$|^cognate-(?:go-)?gen/templates/laravel-(?:go|rust)$",
        "where a test of this repository finds both runtimes",
    ),
    (
        r"^crate(?:::[\w{}]+)*$",
        "a path in the representation; each target writes its own name for it",
    ),
    (
        r"^\s*// `CacheManager::resolve\(\)`\.",
        "code only the Rust target writes",
    ),
];

/// Check the extra report from --all-gaps with the same rules as the default output.
pub fn inspect(target: &str, name: &str, text: &str) -> Vec<String> {
    static RUST: LazyLock<Regex> = LazyLock::new(rust_terms);
    static GO: LazyLock<Regex> = LazyLock::new(go_terms);
    static INTERNAL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i:\blesson\s*#\s*[0-9]+)").unwrap());
    static OWN: LazyLock<Vec<Regex>> = LazyLock::new(|| {
        let words = OWN_WORDS.iter();
        words.map(|(text, _)| Regex::new(text).unwrap()).collect()
    });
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
        let mut line = line.to_owned();
        if target == "laravel-go" {
            for own in OWN.iter() {
                line = own.replace_all(&line, " ").into_owned();
            }
        } else {
            line = line.replace(LARAVEL_TEXT, " ");
        }
        let line = line.as_str();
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

/// The string literals of a Rust source with the line each starts on: comments, characters and the
/// test module at the end are left out, and escapes are read as far as a word's edges need them.
/// `Err`: the line of a literal or comment that doesn't end, and what it is.
fn literals(source: &str) -> Result<Vec<(usize, String)>, (usize, &'static str)> {
    let mut out = Vec::new();
    let mut rest = source;
    while let Some(c) = rest.chars().next() {
        // Outside a literal: a renderer's own literals hold test modules too.
        if rest.starts_with("\n#[cfg(test)]\nmod ") {
            break;
        }
        let open_at = |what| (line_of(source, rest), what);
        let skip = if rest.starts_with("//") {
            rest.find('\n').unwrap_or(rest.len())
        } else if rest.starts_with("/*") {
            comment(rest).ok_or_else(|| open_at("a comment"))?
        } else if c.is_alphanumeric() || c == '_' {
            let word = rest
                .find(|c: char| !c.is_alphanumeric() && c != '_')
                .unwrap_or(rest.len());
            let hashes = rest[word..].chars().take_while(|c| *c == '#').count();
            let open = word + hashes;
            if matches!(&rest[..word], "r" | "br" | "cr") && rest[open..].starts_with('"') {
                let close = format!("\"{}", "#".repeat(hashes));
                let text = &rest[open + 1..];
                let len = text.find(&close).ok_or_else(|| open_at("a raw string"))?;
                out.push((line_of(source, rest), text[..len].to_owned()));
                open + 1 + len + close.len()
            } else {
                // `b"x"`, `c"x"` and `b'x'` go on as a string or a character.
                word
            }
        } else if c == '"' {
            let (text, len) = string(&rest[1..]).ok_or_else(|| open_at("a string"))?;
            out.push((line_of(source, rest), text));
            len + 1
        } else if c == '\'' {
            // `'x'` or `'\n'` is a character, `'a` a lifetime.
            let mut chars = rest[1..].char_indices();
            match (chars.next(), chars.next()) {
                (Some((_, '\\')), Some((i, x))) => {
                    let from = 1 + i + x.len_utf8();
                    let end = rest[from..].find('\'');
                    from + end.ok_or_else(|| open_at("a character"))? + 1
                }
                (Some(_), Some((i, '\''))) => i + 2,
                _ => 1,
            }
        } else {
            c.len_utf8()
        };
        rest = &rest[skip..];
    }
    Ok(out)
}

/// The length of the block comment `text` starts with; block comments nest.
fn comment(text: &str) -> Option<usize> {
    let mut depth = 0;
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        if text[at..].starts_with("/*") {
            depth += 1;
            at += 2;
        } else if text[at..].starts_with("*/") {
            depth -= 1;
            at += 2;
            if depth == 0 {
                return Some(at);
            }
        } else {
            at += c.len_utf8();
        }
    }
    None
}

/// The line `rest`, a tail of `source`, starts on.
fn line_of(source: &str, rest: &str) -> usize {
    source[..source.len() - rest.len()].matches('\n').count() + 1
}

/// The string literal whose text starts here, and its length with the closing quote.
fn string(text: &str) -> Option<(String, usize)> {
    let mut out = String::new();
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Some((out, i + 1)),
            '\\' => match chars.next()?.1 {
                'n' | 'r' => out.push('\n'),
                't' => out.push('\t'),
                '\n' => while chars.next_if(|(_, c)| c.is_whitespace()).is_some() {},
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}

/// Every file under `dir` with that extension (any, when it is empty).
fn files_under(dir: &Path, extension: &str, out: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files_under(&path, extension, out);
        } else if extension.is_empty() || path.extension().is_some_and(|e| e == extension) {
            out.push(path);
        }
    }
}

/// The fixtures reach only some of the generator's messages, so the messages themselves are
/// searched too: the shared analysis names neither target, and each target's own renderer and
/// templates don't name the other.
#[test]
fn messages_no_fixture_reaches_name_only_their_own_target() {
    let crates = root().join("..");
    let code: Vec<Regex> = CODE.iter().map(|(t, _)| Regex::new(t).unwrap()).collect();
    let (mut hits, mut read) = (Vec::new(), 0);
    let mut used = vec![false; CODE.len()];
    let mut sources = Vec::new();
    for dir in ["cognate-gen/src", "cognate-go-gen/src"] {
        files_under(&crates.join(dir), "rs", &mut sources);
    }
    for path in sources {
        let name = path.strip_prefix(&crates).unwrap().to_str().unwrap();
        let name = name.replace('\\', "/");
        let targets: &[&str] = if name.starts_with("cognate-go-gen/") {
            &["laravel-go"]
        } else if name.starts_with("cognate-gen/src/target/") {
            &["laravel-rust"]
        } else {
            &["laravel-go", "laravel-rust"]
        };
        let texts = match literals(&fs::read_to_string(&path).unwrap()) {
            Ok(texts) => texts,
            Err((line, what)) => {
                hits.push(format!(
                    "{name}:{line}: {what} that starts here doesn't end"
                ));
                continue;
            }
        };
        for (line, text) in texts {
            read += 1;
            for target in targets {
                let found = inspect(target, "", &text);
                if found.is_empty() {
                    continue;
                }
                if let Some(i) = code.iter().position(|c| c.is_match(&text)) {
                    used[i] = true;
                    continue;
                }
                for hit in found {
                    hits.push(format!("{name}:{line} ({target}){hit}"));
                }
            }
        }
    }
    for (dir, target) in [
        ("cognate-gen/templates/laravel-rust", "laravel-rust"),
        ("cognate-go-gen/templates/laravel-go", "laravel-go"),
    ] {
        let mut templates = Vec::new();
        files_under(&crates.join(dir), "", &mut templates);
        assert!(!templates.is_empty(), "{dir}");
        for path in templates {
            let text = fs::read_to_string(&path).unwrap();
            let file = path.file_name().unwrap().to_str().unwrap();
            for hit in inspect(target, "", &text) {
                hits.push(format!("{dir} {file}{hit}"));
            }
        }
    }
    assert!(read > 5000, "only {read} literals read");
    assert!(hits.is_empty(), "messages:\n{}", hits.join("\n"));
    for ((text, why), used) in CODE.iter().zip(used) {
        assert!(used, "nothing needs this exception: {text} ({why})");
    }
}

#[test]
fn a_literal_is_read_and_a_comment_isnt() {
    let source = concat!(
        "// \"Rust\"\nfn a<'a>(x: &'a str) { b('\"', '\\'', \"one\\nGo\"); }\n",
        "/* \"Go\" */ const R: &str = r#\"a \"crate\" b\"#;\n\"long \\\n    line\"",
        "\nr#\"\n#[cfg(test)]\nmod a {}\"#;",
        "\n#[cfg(test)]\nmod tests { const X: &str = \"Rust\"; }",
    );
    assert_eq!(
        literals(source).unwrap(),
        [
            (2, "one\nGo".to_owned()),
            (3, "a \"crate\" b".to_owned()),
            (4, "long line".to_owned()),
            (6, "\n#[cfg(test)]\nmod a {}".to_owned()),
        ]
    );
}

#[test]
fn every_kind_of_literal_ends_where_rust_ends_it() {
    let texts = |source: &str| -> Vec<String> {
        let read = literals(source).unwrap();
        read.into_iter().map(|(_, text)| text).collect()
    };
    for (source, text) in [
        ("r\"a\\\" + x", "a\\"),
        ("r##\"a \"# b\"## + x", "a \"# b"),
        ("b\"a\\\"b\" + x", "a\"b"),
        ("br#\"a\"b\"# + x", "a\"b"),
        ("c\"a\" + cr\"b\"", "a|b"),
        (
            "[b'\"', b'\\'', b'\\\\', '\"', '\\u{22}', '\u{e9}'] \"a\"",
            "a",
        ),
        (
            "fn f<'a>(r#type: &'a str) { 'l: loop { break 'l \"a\" } }",
            "a",
        ),
        ("/* \"x /* \"y */ ' z */ \"a\"", "a"),
        ("// \"x\n\"a\"", "a"),
        ("\"`a` // b /* c\"", "`a` // b /* c"),
        ("\"a\\\\\" \"b\"", "a\\|b"),
    ] {
        assert_eq!(texts(source).join("|"), text, "{source}");
    }
    for (source, at) in [
        ("\nr#\"a\"", (2, "a raw string")),
        ("\"a\\\"", (1, "a string")),
        ("\n\n/* /* */", (3, "a comment")),
        ("'\\n", (1, "a character")),
    ] {
        assert_eq!(literals(source), Err(at), "{source}");
    }
}

#[test]
fn an_apps_own_words_hide_nothing_beside_them() {
    for text in [
        "`cargo cognate-go generate`",
        "once it passes `cargo cognate diff`",
        "`cargo cognate bridge adapters` writes it",
        "GET|HEAD api/v1/crates/{id}/archived-at",
        "`tenant_sample.crates` left out",
        "func NewOuter(rt *phprt.Rt, crate *Crate) *Outer {",
    ] {
        assert_eq!(inspect("laravel-go", "x", text), [""; 0], "{text}");
    }
    for text in [
        "`cargo cognate generate`",
        "`cargo cognate-go generate` and cargo build",
        "/crates/{id} of this crate's",
        "Rust's /crates/{id}",
        "crates/cognate-gen",
    ] {
        assert_eq!(inspect("laravel-go", "x", text).len(), 1, "{text}");
    }
    let go = "`cargo cognate-go generate`";
    assert_eq!(inspect("laravel-rust", "x", go).len(), 1);
    let both = "`cargo cognate diff`";
    assert_eq!(inspect("laravel-rust", "x", both), [""; 0]);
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
        "cognate::using_context_connection",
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
    ] {
        assert!(go.is_match(term) && !rust.is_match(term), "{term}");
    }
    for term in [
        "laravel-golden",
        "laravel-rustic",
        "cognate::locale",
        "cognate::call::0",
    ] {
        assert!(!rust.is_match(term) && !go.is_match(term), "{term}");
    }
}
