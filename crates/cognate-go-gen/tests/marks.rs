//! What a request does that can't be taken back says so first, in both targets
//! (`cognate_gen::target::marks`): a request whose code stops goes to PHP only when nothing did. A
//! new effect in the runtime without a mark fails here.

use std::path::Path;
use std::sync::LazyLock;

use cognate_gen::target::marks::{self, Mark};
use regex::Regex;

/// What has an effect outside the process. The database isn't here: its driver's statements are
/// all seen (`php_touched.rs`, `php/touched.go`).
static EFFECT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"request\.send\(\)|fs::(write|copy|create_dir\w*|remove\w+|rename|set_permissions|File::create)\(",
        r"|DirBuilder::new|OpenOptions::new|Command::new|laravel::queue::dispatch\(",
        r"|\.(session_\w+|call)\(&?(cookies|named|cookie_header|format|service)\b|bridge\.call\(",
        r"|os\.(Write\w*|Create\w*|Mkdir\w*|Remove\w*|Rename|OpenFile|Chmod)\(|exec\.Command|httpClient\.Do\(",
        r"|\.Dispatch\(\w+, job\)|Client\.(Session\w+|Call)\(|file\.write\(|p\.send\(",
    ))
    .unwrap()
});
static FUNCTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^\s*(?:pub(?:\([^)]*\))? )?(?:const )?(?:async )?fn (\w+)|^func (?:\([^)]*\) )?(\w+)",
    )
    .unwrap()
});

/// The effects that need no mark of their own, each with why.
const FREE: &[(&str, &str)] = &[
    ("http_client.rs send_live", "`send` marks it"),
    ("http_client.rs pool", "each `send` marks itself"),
    (
        "php_session.rs php_session",
        "marked after it, when PHP didn't keep the session unsaved: no code of the app ran yet",
    ),
    (
        "bridgeapp/websession.go Handle",
        "as in php_session.rs: marked after it, before any code of the app",
    ),
    (
        "php_tables.rs lock_file",
        "the lock file of `migrate`, which serves no request",
    ),
    (
        "queue_within.rs push",
        "a row of the request's own connection",
    ),
    (
        "php/queueing.go within",
        "a row of the request's own connection",
    ),
    (
        "rules_files.rs write_file",
        "marked where its directory is made, before the file",
    ),
    ("php/validate_files.go write", "`StoreFile` marks it"),
];

fn marked(dir: &str, marks: &[Mark]) -> Vec<(String, String)> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut out = Vec::new();
    let mut left = vec![crates.join(dir)];
    let mut found = vec![0; marks.len()];
    while let Some(dir_or_file) = left.pop() {
        if dir_or_file.is_dir() {
            left.extend(
                std::fs::read_dir(&dir_or_file)
                    .unwrap()
                    .map(|e| e.unwrap().path()),
            );
            continue;
        }
        let name = dir_or_file.strip_prefix(crates.join(dir)).unwrap();
        let name = name.to_str().unwrap().replace('\\', "/");
        let test = ["_test.go", "_tests.rs", "testing.rs"];
        if !(name.ends_with(".rs") || name.ends_with(".go"))
            || test.iter().any(|t| name.ends_with(t))
        {
            continue;
        }
        let mut text = std::fs::read_to_string(&dir_or_file).unwrap();
        for (m, found) in marks.iter().zip(&mut found) {
            let at = text.matches(m.at).count();
            *found += at;
            if at > 0 {
                text = text.replace(m.at, &format!("{}{}", m.mark, m.at));
            }
        }
        out.push((name, text));
    }
    for (m, found) in marks.iter().zip(found) {
        // The bridge's own calls are written by the generator.
        assert!(
            found > 0 || m.path == "src/bridge.rs",
            "{}: {}",
            m.path,
            m.at
        );
    }
    out
}

#[test]
fn every_effect_of_the_runtime_is_marked() {
    let (mut seen, mut without) = (0, Vec::new());
    let mut free: Vec<&str> = FREE.iter().map(|(free, _)| *free).collect();
    for (dir, marks) in [
        ("cognate-gen/templates/laravel-rust", marks::RUST),
        (
            "cognate-go-gen/templates/laravel-go",
            cognate_go_gen::target::laravel_go::MARKS,
        ),
    ] {
        for (file, text) in marked(dir, marks) {
            let (mut function, mut touched) = (String::new(), false);
            for line in text.lines() {
                let start = line.trim_start();
                if start.starts_with("#[cfg(test)]") || start.starts_with("mod tests") {
                    break;
                }
                if let Some(c) = FUNCTION.captures(line) {
                    function = c.get(1).or(c.get(2)).unwrap().as_str().to_owned();
                    touched = false;
                }
                touched |= start.contains("crate::php::touch(") || start.contains("Touch(");
                if start.starts_with("//") || start.starts_with("func ") || !EFFECT.is_match(line) {
                    continue;
                }
                seen += 1;
                let at = format!("{file} {function}");
                free.retain(|free| *free != at);
                if !touched && !FREE.iter().any(|(free, _)| *free == at) {
                    without.push(format!("{at}: {start}"));
                }
            }
        }
    }
    assert!(
        without.is_empty(),
        "effects without a mark:\n{}",
        without.join("\n")
    );
    assert!(free.is_empty(), "no such effect any more: {free:?}");
    assert!(seen > 12, "{seen}");
}

/// The files of `php/` are one Go package, and which of them an app gets differs: a name two of them
/// declare breaks only the app that gets both.
#[test]
fn no_two_files_of_the_php_package_declare_one_name() {
    static NAME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^(?:func|type|var|const) (\w+)").unwrap());
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("templates/laravel-go/php");
    let mut found: Vec<(String, String)> = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let file = path.file_name().unwrap().to_str().unwrap().to_owned();
        if file.ends_with(".go") {
            let text = std::fs::read_to_string(&path).unwrap();
            found.extend(
                NAME.captures_iter(&text)
                    .map(|c| (c[1].to_owned(), file.clone())),
            );
        }
    }
    assert!(found.len() > 500, "only {} names", found.len());
    found.sort();
    // The generator takes the one of transaction.go out where queueing.go wraps it.
    let twice: Vec<_> = found
        .windows(2)
        .filter(|w| w[0].0 == w[1].0 && !["TransactionValue", "init"].contains(&w[0].0.as_str()))
        .collect();
    assert!(twice.is_empty(), "{twice:#?}");
}
