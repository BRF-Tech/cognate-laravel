//! The golden tests: the Laravel Go target on Cognate's own synthetic fixtures must write exactly
//! the files under `tests/golden/<fixture>`, and the same bytes twice in a row. The fixtures'
//! inputs are Cognate's own, read from this checkout (`crates/cognate-gen/tests/fixtures`,
//! `php/tests/fixtures`), never copied; `COGNATE_FIXTURES_DIR` can name another checkout. `COGNATE_GO_BLESS=1` rewrites the golden files (and says
//! which stale ones it removes). Every golden app must also pass
//! `gofmt -l` (empty), `go vet ./...` and `go build ./...` with the provided go.sum, and
//! `go test -run TestTheAppStarts .` (main_test.go: the app built as main builds it serves one
//! request, so a route table Go's ServeMux refuses or any other startup problem fails).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cognate_gen::{Options, SchemaSource};

/// Cognate's fixtures the Laravel Go target is checked on: the first six since the start, then
/// the ones with application services, tenants and try/catch, then the differential-test apps of
/// the app-fn-tenant fix (a tenant one of the app's functions starts), of what the app's own functions
/// return to a handler, and of the php-bound-values fix (values PHP binds in its own way).
/// `granary-app` is the differential-test app of try/catch in a handler.
const FIXTURES: &[&str] = &[
    "diff-app",
    "translate-app",
    "errors-app",
    "bridge-app",
    "tx-app",
    "coll-app",
    "services-app",
    "tenant-app",
    "events-app",
    "apiary-app",
    "herbarium-app",
    "kiln-app",
    "granary-app",
    "routes-app",
];

/// The fixtures whose app is a whole Laravel app under Cognate's `php/tests/fixtures/<name>`
/// (the differential test's), not `crates/cognate-gen/tests/fixtures/<name>/app`.
const PHP_APPS: &[&str] = &[
    "diff-app",
    "apiary-app",
    "herbarium-app",
    "kiln-app",
    "granary-app",
];

/// The checkout Cognate's fixtures are read from: this repository (two levels above this crate),
/// unless `COGNATE_FIXTURES_DIR` names another one.
fn cognate_dir() -> PathBuf {
    match std::env::var_os("COGNATE_FIXTURES_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => root().join("..").join(".."),
    }
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn options(fixture: &str) -> Options {
    let cognate = cognate_dir();
    let fixtures = cognate
        .join("crates/cognate-gen/tests/fixtures")
        .join(fixture);
    let app_dir = if PHP_APPS.contains(&fixture) {
        cognate.join("php/tests/fixtures").join(fixture)
    } else {
        fixtures.join("app")
    };
    let package = format!("{}-fixture-go", fixture.trim_end_matches("-app"));
    Options {
        app_dir,
        php_facts: fixtures.join("php-facts.json"),
        audit: None,
        schema: SchemaSource::File(fixtures.join("schema.json")),
        package: Some(package),
        cognate: cognate_gen::ir::CognateDep::default(),
        decisions: Some(fixtures.join("decisions.json")).filter(|p| p.is_file()),
        diff: Some(fixtures.join("diff.json")).filter(|p| p.is_file()),
    }
}

/// Every generated file, plus the report, by path.
fn outputs(fixture: &str) -> BTreeMap<String, String> {
    outputs_with(fixture, false)
}

/// The same, with `--all-gaps` on or off.
fn outputs_with(fixture: &str, all_gaps: bool) -> BTreeMap<String, String> {
    let options = options(fixture);
    let (facts, db) = cognate_gen::load(&options).expect("load");
    let analysis = cognate_gen::analyze(&options, facts, db).expect("analyze");
    let target = cognate_go_gen::LaravelGo02::new(Some("../../../../../go".to_owned()))
        .with_all_gaps(all_gaps);
    let generated = cognate_go_gen::render(analysis, &target);
    let mut out: BTreeMap<String, String> = generated
        .files
        .iter()
        .map(|f| (f.path.clone(), f.contents.clone()))
        .collect();
    out.insert(
        "cognate/report.json".to_owned(),
        serde_json::to_string_pretty(&generated.report).unwrap() + "\n",
    );
    out
}

fn read_tree(dir: &Path, base: &Path, out: &mut BTreeMap<String, String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            read_tree(&path, base, out);
        } else {
            let rel = path
                .strip_prefix(base)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            out.insert(rel, std::fs::read_to_string(&path).unwrap());
        }
    }
}

#[test]
fn output_matches_the_golden_files() {
    for fixture in FIXTURES {
        let golden = root().join("tests/golden").join(fixture);
        let out = outputs(fixture);
        if std::env::var_os("COGNATE_GO_BLESS").is_some() {
            let mut existing = BTreeMap::new();
            read_tree(&golden, &golden, &mut existing);
            for stale in existing.keys().filter(|k| !out.contains_key(*k)) {
                eprintln!("bless {fixture}: removing the stale golden file {stale}");
                std::fs::remove_file(golden.join(stale)).unwrap();
            }
            for (path, contents) in &out {
                let p = golden.join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, contents).unwrap();
            }
        }
        let mut expected = BTreeMap::new();
        read_tree(&golden, &golden, &mut expected);
        assert_eq!(
            out.keys().collect::<Vec<_>>(),
            expected.keys().collect::<Vec<_>>(),
            "{fixture}: the set of generated files changed; rerun with COGNATE_GO_BLESS=1 and read the diff"
        );
        for (path, contents) in &out {
            assert_eq!(
                contents, &expected[path],
                "{fixture}/{path} differs from the golden file; rerun with COGNATE_GO_BLESS=1 and read the diff"
            );
        }
    }
}

#[test]
fn output_is_deterministic() {
    for fixture in FIXTURES {
        assert_eq!(outputs(fixture), outputs(fixture), "{fixture}");
    }
}

#[test]
fn every_file_is_lf_and_every_go_file_names_its_package() {
    for fixture in FIXTURES {
        for (path, contents) in outputs(fixture) {
            assert!(!contents.contains('\r'), "{fixture}/{path} has a CR");
            if path.ends_with(".go") {
                assert!(
                    contents.lines().any(|l| l.starts_with("package ")),
                    "{fixture}/{path} has no package clause"
                );
            }
        }
    }
}

#[test]
fn the_report_names_the_laravel_go_target() {
    let options = options("diff-app");
    let (facts, db) = cognate_gen::load(&options).expect("load");
    let analysis = cognate_gen::analyze(&options, facts, db).expect("analyze");
    let generated = cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo02::new(None));
    assert_eq!(generated.report.target.id, "laravel-go-0.2");
    assert_eq!(
        generated.report.target.laravel_rust,
        "go.laravel.com v0.2.0"
    );
    // No unit keeps a Rust file of Cognate's target.
    for u in &generated.report.units {
        if let Some(f) = &u.file {
            assert!(!f.ends_with(".rs"), "{}: {f}", u.id);
        }
    }
}

/// The generated route check's test (php/php_test.go) carries a copy of the shared connector
/// vectors' signing parts (an app can't read Cognate's fixtures): it must equal
/// php/tests/fixtures/connector-vectors.json.
#[test]
fn the_replay_shims_header_lists_are_the_shared_vectors() {
    let template = include_str!("../templates/laravel-go-0.2/php/replay.go");
    let list = |name: &str| -> Vec<String> {
        let start = template
            .find(&format!("{name} = []string{{"))
            .unwrap_or_else(|| panic!("no {name}"));
        let rest = &template[start..];
        let end = rest.find('}').unwrap();
        rest[..end]
            .split('"')
            .skip(1)
            .step_by(2)
            .map(str::to_owned)
            .collect()
    };
    let path = cognate_dir().join("php/tests/fixtures/connector-vectors.json");
    let shared: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    for (name, family) in [("replayHeaders", "replay"), ("bridgeHeaders", "bridge")] {
        let expected: Vec<String> = shared["headers"][family]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_ascii_lowercase())
            .collect();
        assert_eq!(list(name), expected, "{name}");
    }
}

#[test]
fn the_route_checks_copy_of_the_shared_vectors_is_current() {
    let template = include_str!("../templates/laravel-go-0.2/php/php_test.go");
    let copy = template
        .split_once("const cognateSharedVectors = `")
        .and_then(|(_, rest)| rest.split_once('`'))
        .map(|(copy, _)| copy)
        .expect("the template's cognateSharedVectors");
    let copy: serde_json::Value = serde_json::from_str(copy).unwrap();
    let path = cognate_dir().join("php/tests/fixtures/connector-vectors.json");
    let shared: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let signing = &shared["signing"];
    assert_eq!(
        copy,
        serde_json::json!({
            "app_key": signing["app_key"],
            "route_mismatch": signing["directive"]["route_mismatch"],
            "route_header": signing["route_header"],
        }),
        "python3 tools/vectors/generate.py --write"
    );
}

/// A text as a Go string literal, as php_test.go's error JSON table writes it: `"`, `\` and a
/// newline escaped; the table's texts are ASCII (PHP escaped everything past it).
fn go_literal(s: &str) -> String {
    assert!(s.is_ascii(), "{s:?}");
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A text as the runtimes' secure-casts tables write it: a Rust literal, or with `go` a Go one,
/// a character past printable ASCII escaped.
fn secure_literal(s: &str, go: bool) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            ' '..='~' => out.push(c),
            c if !go => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c if (c as u32) <= 0xFFFF => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push_str(&format!("\\U{:08x}", c as u32)),
        }
    }
    out.push('"');
    out
}

/// php/tests/fixtures/secure-casts.json as the runtimes' tables write it: its app key, its
/// `encrypted` rows (case, the stored text, the plaintext, or the message of PHP's
/// `DecryptException`) and its `hashed` rows with a text given (case, the value set, the text PHP
/// stored, kept as given, the message of PHP's `RuntimeException`), each a line of the table.
fn secure_casts_rows(path: PathBuf, go: bool) -> (String, Vec<String>, Vec<String>) {
    let t: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let lit = |s: &str| secure_literal(s, go);
    let row = |items: Vec<String>| {
        if go {
            format!("\t{{{}}},", items.join(", "))
        } else {
            format!("        ({}),", items.join(", "))
        }
    };
    let text = |v: &serde_json::Value| v.as_str().unwrap_or("").to_owned();
    let mut encrypted = Vec::new();
    for w in t["writes"].as_array().unwrap() {
        if w["cast"] == "encrypted" && w["raw"].is_string() && w["thrown"].is_null() {
            encrypted.push(row(vec![
                lit(&text(&w["label"])),
                lit(&text(&w["raw"])),
                lit(&text(&w["plain"])),
                lit(""),
            ]));
        }
    }
    for r in t["reads"].as_array().unwrap() {
        if r["cast"] != "encrypted" {
            continue;
        }
        let (plain, thrown) = if r["thrown"].is_null() {
            (
                serde_json::from_str::<String>(r["read"].as_str().unwrap()).unwrap(),
                String::new(),
            )
        } else {
            (String::new(), text(&r["thrown"]["message"]))
        };
        encrypted.push(row(vec![
            lit(&text(&r["label"])),
            lit(&text(&r["stored"])),
            lit(&plain),
            lit(&thrown),
        ]));
    }
    let mut hashed = Vec::new();
    for w in t["writes"].as_array().unwrap() {
        if w["cast"] != "hashed" || w["given_kind"] != "string" {
            continue;
        }
        let given: String = serde_json::from_str(w["given"].as_str().unwrap()).unwrap();
        hashed.push(row(vec![
            lit(&text(&w["label"])),
            lit(&given),
            lit(&text(&w["raw"])),
            (w["hash"]["kept"] == true).to_string(),
            lit(&text(&w["thrown"]["message"])),
        ]));
    }
    assert!(encrypted.len() >= 6 && hashed.len() >= 8);
    (lit(t["app_key"].as_str().unwrap()), encrypted, hashed)
}
/// The security-cast fixtures: errors-app's `App\Models\Locker` (SQLite: a column per cast whose
/// write Eloquent transforms for security, and `label` without one) and `App\Models\Card` (a
/// `hashed` column PHP serializes and a `$hidden` one), and tenant-app's `App\Models\Safe`
/// (PostgreSQL: `encrypted` on a `text` and a `jsonb` column, the `AsEncrypted*` casts on `text`,
/// and `token` and `stash`, whose casts only the model's source declares). PHP's answers at run
/// time are php/tests/fixtures/secure-casts.json's. Per column: its cast, and per controller
/// method what each target translates: `exact` (in full, through the cast's own read or write)
/// or `501` (a stub whose report names the cast).
const SECURE_COLUMNS: &[SecureColumn] = &[
    (
        "errors-app",
        "secret",
        "`encrypted`",
        &[
            ("read", "exact"),
            ("find", "exact"),
            ("pluck", "exact"),
            ("create", "exact"),
            ("save", "501"),
            ("update", "501"),
            ("upsert", "501"),
            ("queryUpdate", "501"),
        ],
    ),
    (
        "errors-app",
        "tags",
        "`encrypted:array`",
        SECURE_NOT_MODELLED,
    ),
    (
        "errors-app",
        "jnote",
        "`encrypted:json`",
        SECURE_NOT_MODELLED,
    ),
    (
        "errors-app",
        "items",
        "`encrypted:collection`",
        SECURE_NOT_MODELLED,
    ),
    (
        "errors-app",
        "shape",
        "`encrypted:object`",
        SECURE_NOT_MODELLED,
    ),
    (
        "errors-app",
        "vault",
        "AsEncryptedArrayObject",
        SECURE_NOT_MODELLED,
    ),
    (
        "errors-app",
        "bag",
        "AsEncryptedCollection",
        SECURE_NOT_MODELLED,
    ),
    (
        "errors-app",
        "pin",
        "`hashed`",
        &[
            ("read", "exact"),
            ("find", "exact"),
            ("pluck", "exact"),
            ("create", "exact"),
            ("save", "exact"),
            ("update", "exact"),
            ("upsert", "exact"),
            ("queryUpdate", "501"),
        ],
    ),
    (
        "tenant-app",
        "secret",
        "`encrypted`",
        &[("read", "exact"), ("create", "exact")],
    ),
    (
        "tenant-app",
        "token",
        "`encrypted`",
        &[("read", "exact"), ("create", "exact")],
    ),
    (
        "tenant-app",
        "vault",
        "AsEncryptedArrayObject",
        &[("read", "501"), ("create", "501")],
    ),
    (
        "tenant-app",
        "bag",
        "AsEncryptedCollection",
        &[("read", "501"), ("create", "501")],
    ),
    (
        "tenant-app",
        "doc",
        "`encrypted`",
        &[("read", "501"), ("create", "501")],
    ),
    (
        "tenant-app",
        "stash",
        "AsEncryptedCollection",
        &[("read", "501"), ("create", "501")],
    ),
];

/// A column of the security-cast fixtures: its fixture, its name, its cast, and per controller
/// method what each target translates (`exact` or `501`).
type SecureColumn = (
    &'static str,
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);

/// Every path of a column whose cast isn't modelled yet (errors-app's `Locker`).
const SECURE_NOT_MODELLED: &[(&str, &str)] = &[
    ("read", "501"),
    ("find", "501"),
    ("pluck", "501"),
    ("create", "501"),
    ("createText", "501"),
    ("save", "501"),
    ("update", "501"),
    ("upsert", "501"),
    ("queryUpdate", "501"),
];

/// The serializing methods: `show` (a `Locker`, every cast) and tenant-app's `show` (a `Safe`)
/// answer 501 and their reports name the `encrypted` cast; `showArray` answers 501 (neither target
/// translates `->toArray()`); `showCard` answers 501 naming `hashed`: PHP serializes the hash of
/// the column not in `$hidden`, which laravel-rust's model never serializes (the lowering both
/// targets share fails closed); tenant-app's `secrets` (`get()` of the `encrypted` column, whose
/// JSON PHP shows decrypted) answers 501 naming the hidden column's `get()`. The last field is
/// what the 501's report must name.
const SECURE_SERIALIZING: &[(&str, &str, &str, &str, &str)] = &[
    (
        "errors-app",
        "LockerController",
        "show",
        "501",
        "`encrypted`",
    ),
    (
        "errors-app",
        "LockerController",
        "showArray",
        "501",
        "->toArray()",
    ),
    (
        "errors-app",
        "LockerController",
        "showCard",
        "501",
        "`hashed`",
    ),
    ("tenant-app", "SafeController", "show", "501", "`encrypted`"),
    (
        "tenant-app",
        "SafeController",
        "secrets",
        "501",
        "get() of a hidden model column",
    ),
];

/// A column's method as the fixture's controller names it: `read` of `secret` is `readSecret`.
fn secure_method(path: &str, column: &str) -> String {
    let column = column[..1].to_uppercase() + &column[1..];
    match path.strip_suffix("Text") {
        Some(p) => format!("{p}{column}Text"),
        None => format!("{path}{column}"),
    }
}

fn secure_controller(fixture: &str) -> &'static str {
    if fixture == "tenant-app" {
        "SafeController"
    } else {
        "LockerController"
    }
}

/// The cast's own write and read in a line of generated code, and whether the column is only
/// to be named through them (`encrypted`) or not at all (a cast not modelled).
fn secure_cast_kind(cast: &str, fixture: &str, column: &str) -> &'static str {
    match (cast, fixture, column) {
        ("`hashed`", _, _) => "hashed",
        ("`encrypted`", "tenant-app", "doc") => "unnamed",
        ("`encrypted`", _, _) => "encrypted",
        _ => "unnamed",
    }
}

/// The text of a value written in a line from `at` on: up to the first `,`, `;`, `}` or `)` at
/// its own depth (or the line's end).
fn secure_value(line: &str, at: usize) -> &str {
    let mut depth = 0i32;
    let mut in_str = false;
    let mut prev = ' ';
    for (i, c) in line[at..].char_indices() {
        if in_str {
            if c == '"' && prev != '\\' {
                in_str = false;
            }
            prev = c;
            continue;
        }
        match c {
            '"' => in_str = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth == 0 => return line[at..at + i].trim(),
            ')' | ']' | '}' => depth -= 1,
            ',' | ';' if depth == 0 => return line[at..at + i].trim(),
            _ => {}
        }
        prev = c;
    }
    line[at..].trim()
}

/// Whether `word` is at `at` of `line` with no identifier character right after it.
fn secure_word_end(line: &str, end: usize) -> bool {
    !line[end..]
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The positions where `token` is in `line` as a whole word (a token ending in an identifier
/// character: none right after it, and not a method call, a `(` right after it).
fn secure_positions(line: &str, token: &str) -> Vec<usize> {
    let word = token.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = line[from..].find(token) {
        let at = from + i;
        let end = at + token.len();
        if !word || (secure_word_end(line, end) && !line[end..].starts_with('(')) {
            out.push(at);
        }
        from = end;
    }
    out
}

/// Whether a value written to the column is the cast's own write (`write`), directly or through
/// the variables (and model fields) it was copied from, earlier in `body`.
fn secure_traced(body: &str, value: &str, write: &str, depth: usize) -> bool {
    if value.contains(write) {
        return true;
    }
    if depth == 0 {
        return false;
    }
    let mut v = value.trim();
    for wrap in ["Some(", "php.Ptr(", "&"] {
        if let Some(inner) = v.strip_prefix(wrap) {
            v = inner.strip_suffix(')').unwrap_or(inner);
        }
    }
    for tail in [".clone()", ".into()"] {
        v = v.strip_suffix(tail).unwrap_or(v);
    }
    if v.is_empty()
        || !v
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
    {
        return false;
    }
    let bindings = [
        format!("let {v} = "),
        format!("let mut {v} = "),
        format!("{v} = "),
        format!("{v} := "),
        format!("{v}, err := "),
        format!("{v}, err = "),
    ];
    // A binding at a line's start or inside a one-line block (`{ let v = ...; ... }`).
    body.lines().any(|line| {
        bindings.iter().any(|b| {
            line.match_indices(b.as_str()).any(|(at, _)| {
                !line[..at]
                    .chars()
                    .last()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
                    && secure_traced(body, secure_value(line, at + b.len()), write, depth - 1)
            })
        })
    })
}
/// A known gap of the Go target on a path of a security-cast fixture that isn't the cast's: the
/// unit answers 501 there whatever the column's cast.
const SECURE_GO_UNRELATED: &[&str] = &["updatePin"];

/// Each security cast per path on the Go target (`SECURE_COLUMNS`, `SECURE_SERIALIZING`): the unit
/// is translated in full or is a 501 whose report names the cast; and in every handler of the
/// fixtures' controllers no line writes a secure column but through its cast's write
/// (`php.Encrypt`, `php.HashedCast`) and none reads an `encrypted` one but through `php.Decrypt`
/// (on its line, or into a variable only `php.Decrypt` reads); a column whose cast isn't modelled
/// is named nowhere. A model's PHPArray leaves them out. A failure lists every check that
/// failed.
#[test]
fn the_security_casts_never_write_plain_or_read_raw() {
    let mut checked = 0;
    let mut bad: Vec<String> = Vec::new();
    for fixture in ["errors-app", "tenant-app"] {
        let out = outputs(fixture);
        let controller = secure_controller(fixture);
        let file = format!(
            "handlers/{}.go",
            if fixture == "tenant-app" {
                "safe_controller"
            } else {
                "locker_controller"
            }
        );
        let src = &out[&file];
        let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
        let unit = |method: &str| {
            let id = format!("handler:App\\Http\\Controllers\\{controller}@{method}");
            report["units"]
                .as_array()
                .unwrap()
                .iter()
                .find(|u| u["id"] == id.as_str())
                .unwrap_or_else(|| panic!("{id}"))
                .clone()
        };
        let body = |method: &str| -> String {
            let pascal = method[..1].to_uppercase() + &method[1..];
            let from = format!("func {controller}{pascal}(");
            let at = src
                .find(&from)
                .unwrap_or_else(|| panic!("{fixture}: {from}"));
            let end = at + src[at..].find("\n}\n").unwrap();
            src[at..end].to_owned()
        };
        let mut expect: Vec<(String, &str, &str)> = Vec::new();
        for &(f, column, cast, paths) in SECURE_COLUMNS {
            if f == fixture {
                for &(path, want) in paths {
                    expect.push((secure_method(path, column), want, cast));
                }
            }
        }
        for &(f, _, method, want, word) in SECURE_SERIALIZING {
            if f == fixture {
                expect.push((method.to_owned(), want, word));
            }
        }
        for (method, want, word) in &expect {
            let u = unit(method);
            let b = body(method);
            let status = u["status"].as_str().unwrap_or("").to_owned();
            let stub = b.contains("php.NotTranslated()");
            if *want == "exact" && SECURE_GO_UNRELATED.contains(&method.as_str()) {
                // A gap of the Go target that isn't the cast's: whatever it is, not one naming it.
                if status != "generated" && u.to_string().contains(word) {
                    bad.push(format!(
                        "{fixture} {method}: {status}, a gap naming {word}: {}",
                        u["gaps"]
                    ));
                }
            } else if *want == "exact" {
                if status != "generated" || stub {
                    bad.push(format!(
                        "{fixture} {method}: {status}, want translated in full: {}",
                        u["gaps"]
                    ));
                }
            } else if status != "partial" || !stub {
                bad.push(format!("{fixture} {method}: {status}, want a 501"));
            } else if !u.to_string().contains(word) {
                bad.push(format!(
                    "{fixture} {method}: a 501 whose report doesn't name {word}: {}",
                    u["gaps"]
                ));
            }
            checked += 1;
        }
        let handlers: Vec<String> = src
            .match_indices("\nfunc ")
            .map(|(at, _)| {
                let end = at + 1 + src[at + 1..].find("\n}\n").unwrap();
                src[at + 1..end].to_owned()
            })
            .collect();
        assert!(handlers.len() > 10, "{fixture}");
        for &(f, column, cast, _) in SECURE_COLUMNS {
            if f != fixture {
                continue;
            }
            let kind = secure_cast_kind(cast, fixture, column);
            let (write, read) = match kind {
                "hashed" => ("php.HashedCast", ""),
                _ => ("php.Encrypt", "php.Decrypt"),
            };
            let field = format!(".{}{}", column[..1].to_uppercase(), &column[1..]);
            let key = format!("\"{column}\"");
            for h in &handlers {
                let name = h["func ".len()..].split('(').next().unwrap_or("");
                for line in h.lines() {
                    if line.trim_start().starts_with("//") {
                        continue;
                    }
                    let named = secure_positions(line, &field);
                    let keys: Vec<usize> =
                        line.match_indices(key.as_str()).map(|(at, _)| at).collect();
                    if named.is_empty() && keys.is_empty() {
                        continue;
                    }
                    checked += 1;
                    if kind == "unnamed" {
                        bad.push(format!(
                            "{fixture} {name}: `{column}` ({cast}) is named: {}",
                            line.trim()
                        ));
                        continue;
                    }
                    let mut writes = 0;
                    for &at in &keys {
                        let rest = &line[at + key.len()..];
                        if let Some(v) = rest.strip_prefix(": ") {
                            let value = secure_value(v, 0);
                            if !secure_traced(h, value, write, 6) {
                                bad.push(format!(
                                    "{fixture} {name}: `{column}` written without {write}: {}",
                                    line.trim()
                                ));
                            }
                            writes += 1;
                        }
                    }
                    let assigns = secure_positions(line, &format!("{field} = "));
                    for &at in &assigns {
                        let value = secure_value(line, at + field.len() + 3);
                        if !secure_traced(h, value, write, 6) {
                            bad.push(format!(
                                "{fixture} {name}: `{column}` set without {write}: {}",
                                line.trim()
                            ));
                        }
                    }
                    if kind == "encrypted"
                        && !line.contains(read)
                        && !line.contains(write)
                        && !(named.len() == assigns.len() && keys.len() == writes)
                    {
                        // A read into a variable that only `php.Decrypt` reads (the Go target
                        // lowers a call into statements: `x = m.Secret`, then `php.DecryptOpt(r, x)`).
                        let lhs = line
                            .trim()
                            .split([' ', ','])
                            .next()
                            .unwrap_or("")
                            .to_owned();
                        let decrypted_only = !lhs.is_empty()
                            && [
                                format!("{lhs} = "),
                                format!("{lhs} := "),
                                format!("{lhs}, err := "),
                            ]
                            .iter()
                            .any(|b| line.trim_start().starts_with(b.as_str()))
                            && h.lines()
                                .filter(|l| *l != line && !secure_positions(l, &lhs).is_empty())
                                .filter(|l| !l.trim_start().starts_with(&format!("var {lhs} ")))
                                .all(|l| l.contains(read));
                        if !decrypted_only {
                            bad.push(format!(
                                "{fixture} {name}: `{column}` read without {read}: {}",
                                line.trim()
                            ));
                        }
                    }
                }
            }
        }
        // The models' PHPArray: a secure column left out (`hashed` too, as the Rust model does).
        let models: &[&str] = if fixture == "tenant-app" {
            &["safe"]
        } else {
            &["locker", "card"]
        };
        for file in models {
            let m = &out[&format!("models/{file}.go")];
            let array = &m[m.find(") PHPArray() php.Object {").expect("PHPArray")..];
            let array = &array[..array.find("\n}\n").unwrap()];
            let card: &[&str] = if *file == "card" {
                &["pin", "code"]
            } else {
                &[]
            };
            let columns = SECURE_COLUMNS
                .iter()
                .filter(|&&(f, _, _, _)| f == fixture && *file != "card")
                .map(|&(_, c, _, _)| c)
                .chain(card.iter().copied());
            for column in columns {
                checked += 1;
                if array.contains(&format!("Key: \"{column}\"")) {
                    bad.push(format!(
                        "{fixture} model {file}.{column}: in PHPArray, its value isn't PHP's"
                    ));
                }
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{} of {checked} checks failed:\n{}",
        bad.len(),
        bad.join("\n")
    );
    assert!(checked > 80, "{checked}");
}

/// The Go runtime's secure-casts tables (php/php_test.go's secureEncryptedCases and
/// secureHashedCases) are the shared ones PHP wrote (php/tests/fixtures/secure-casts.json).
#[test]
fn the_go_runtimes_secure_casts_tables_are_the_shared_ones() {
    let template = include_str!("../templates/laravel-go-0.2/php/php_test.go");
    let (key, encrypted, hashed) = secure_casts_rows(
        cognate_dir().join("php/tests/fixtures/secure-casts.json"),
        true,
    );
    assert!(
        template.contains(&format!("const secureCastsKey = {key}\n")),
        "copy php/tests/fixtures/secure-casts.json's app key into php_test.go"
    );
    for (var, shared) in [
        ("var secureEncryptedCases = ", encrypted),
        ("var secureHashedCases = ", hashed),
    ] {
        let at = template.find(var).expect(var);
        let start = at + template[at..].find("}{\n").unwrap() + 3;
        let rows: Vec<&str> = template[start..start + template[start..].find("\n}\n").unwrap()]
            .lines()
            .collect();
        assert_eq!(
            rows, shared,
            "copy php/tests/fixtures/secure-casts.json into php_test.go"
        );
    }
}

/// The Go runtime's Cache-Control table (php/php_test.go's cacheControlCases) is the shared one
/// PHP wrote (php/tests/fixtures/cache-control.json).
#[test]
fn the_go_runtimes_cache_control_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-go-0.2/php/php_test.go");
    let from = "\texpires   string\n}{\n";
    let start = template.find(from).expect("cacheControlCases") + from.len();
    let rows: Vec<&str> = template[start..start + template[start..].find("\n}").unwrap()]
        .lines()
        .collect();
    let path = cognate_dir().join("php/tests/fixtures/cache-control.json");
    let table: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let text = |v: &serde_json::Value| go_literal(v.as_str().unwrap_or(""));
    let shared: Vec<String> = table["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            let sets: Vec<String> = c["sets"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| format!("{{{}, {}}}", go_literal(k), text(v)))
                .collect();
            format!(
                "\t{{{}, [][2]string{{{}}}, {}, {}, {}, {}, {}, {}, {}, {}}},",
                text(&c["name"]),
                sets.join(", "),
                text(&c["protocol"]),
                c["https"].as_bool().unwrap(),
                text(&c["user_agent"]),
                c["error_page"].as_bool().unwrap(),
                c["status"].as_u64().unwrap(),
                text(&c["cache_control"]),
                text(&c["pragma"]),
                text(&c["expires"])
            )
        })
        .collect();
    assert!(!shared.is_empty());
    assert_eq!(
        rows, shared,
        "copy php/tests/fixtures/cache-control.json into php_test.go"
    );
}

/// A route-methods case's body encoding as the boot test's column has it: none (`""`) or
/// `base64`, the table's only encoding (a body that isn't UTF-8 text). Any other value fails the
/// copy check; it is never copied as text.
fn route_methods_encoding(encoding: &serde_json::Value) -> &'static str {
    match encoding.as_str() {
        None if encoding.is_null() => "",
        Some("base64") => "base64",
        _ => panic!("body_encoding {encoding}, which the boot tests don't know"),
    }
}

/// The copy check refuses a body encoding the boot tests don't know.
#[test]
#[should_panic(expected = "body_encoding \"gzip\", which the boot tests don't know")]
fn the_route_methods_copy_check_refuses_an_unknown_body_encoding() {
    route_methods_encoding(&serde_json::json!("gzip"));
}

/// The Go boot test's copy of php/tests/fixtures/route-methods.json
/// (templates/laravel-go-0.2/route_methods_test.go's routeMethodsCases) is the table PHP wrote (a
/// character past printable ASCII escaped; a body that isn't UTF-8 text in base64, with its
/// encoding), and only an app with the table's routes (the routes-app fixture) gets that test.
#[test]
fn the_go_boot_tests_route_methods_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-go-0.2/route_methods_test.go");
    let from = "\tbody         string\n}{\n";
    let start = template.find(from).expect("routeMethodsCases") + from.len();
    let rows: Vec<&str> = template[start..start + template[start..].find("\n}").unwrap()]
        .lines()
        .collect();
    let path = cognate_dir().join("php/tests/fixtures/route-methods.json");
    let table: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    // A table of another format may mean something else by its fields: refused.
    assert_eq!(table["format"], "cognate.route-methods/2");
    let text = |v: &serde_json::Value| secure_literal(v.as_str().unwrap_or(""), true);
    let shared: Vec<String> = table["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            format!(
                "\t{{{}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}}},",
                text(&c["method"]),
                text(&c["path"]),
                text(&c["request"]["content_type"]),
                text(&c["request"]["body"]),
                secure_literal(route_methods_encoding(&c["request"]["body_encoding"]), true),
                c["status"].as_u64().unwrap(),
                text(&c["allow"]),
                text(&c["content_type"]),
                text(&c["cache_control"]),
                text(&c["route"]),
                text(&c["body"])
            )
        })
        .collect();
    assert!(!shared.is_empty());
    assert_eq!(
        rows, shared,
        "copy php/tests/fixtures/route-methods.json into route_methods_test.go"
    );
    for fixture in FIXTURES {
        assert_eq!(
            outputs(fixture).contains_key("route_methods_test.go"),
            *fixture == "routes-app",
            "{fixture}"
        );
    }
}

/// The Go runtime's router errors table (php/php_test.go's routerErrorsCases) is the shared one
/// PHP wrote (php/tests/fixtures/router-errors.json).
#[test]
fn the_go_runtimes_router_errors_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-go-0.2/php/php_test.go");
    let from = "\tbody, htmlTitle                string\n}{\n";
    let start = template.find(from).expect("routerErrorsCases") + from.len();
    let rows: Vec<&str> = template[start..start + template[start..].find("\n}").unwrap()]
        .lines()
        .collect();
    let path = cognate_dir().join("php/tests/fixtures/router-errors.json");
    let table: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let text = |v: &serde_json::Value| go_literal(v.as_str().unwrap_or(""));
    let shared: Vec<String> = table["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            format!(
                "\t{{{}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}}},",
                text(&c["method"]),
                text(&c["path"]),
                text(&c["accept"]),
                text(&c["protocol"]),
                c["status"].as_u64().unwrap(),
                text(&c["allow"]),
                text(&c["content_type"]),
                text(&c["cache_control"]),
                text(&c["pragma"]),
                text(&c["expires"]),
                text(&c["body"]),
                text(&c["html_title"])
            )
        })
        .collect();
    assert!(!shared.is_empty());
    assert_eq!(
        rows, shared,
        "copy php/tests/fixtures/router-errors.json into php_test.go"
    );
}

/// The Go runtime's error JSON table (php/php_test.go's errorJSONCases) is the shared one PHP
/// wrote (php/tests/fixtures/error-json.json).
#[test]
fn the_go_runtimes_error_json_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-go-0.2/php/php_test.go");
    let from = "\tbody                      string\n}{\n";
    let start = template.find(from).expect("errorJSONCases") + from.len();
    let rows: Vec<&str> = template[start..start + template[start..].find("\n}").unwrap()]
        .lines()
        .collect();
    let path = cognate_dir().join("php/tests/fixtures/error-json.json");
    let table: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let shared: Vec<String> = table["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            format!(
                "\t{{{}, {}, {}, {}, {}, {}}},",
                go_literal(c["name"].as_str().unwrap()),
                go_literal(c["render"].as_str().unwrap()),
                c["status"].as_u64().unwrap(),
                go_literal(c["content_type"].as_str().unwrap_or("")),
                go_literal(c["cache_control"].as_str().unwrap_or("")),
                go_literal(c["body"].as_str().unwrap())
            )
        })
        .collect();
    assert!(!shared.is_empty());
    assert_eq!(
        rows, shared,
        "copy php/tests/fixtures/error-json.json into php_test.go"
    );
}

/// The Go runtime's ModelNotFoundException table (php/php_test.go's modelNotFoundCases) is the
/// shared one PHP wrote (php/tests/fixtures/model-not-found.json).
#[test]
fn the_go_runtimes_model_not_found_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-go-0.2/php/php_test.go");
    let from = "var modelNotFoundCases = []struct{ call, class, kind, key, message string }{\n";
    let start = template.find(from).expect("modelNotFoundCases");
    let rest = &template[start + from.len()..];
    let rows: Vec<Vec<String>> = rest[..rest.find("\n}").unwrap()]
        .lines()
        .map(|l| l.split('`').skip(1).step_by(2).map(str::to_owned).collect())
        .collect();
    let path = cognate_dir().join("php/tests/fixtures/model-not-found.json");
    let table: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let shared: Vec<Vec<String>> = table["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            ["call", "class", "key_kind", "key", "message"]
                .iter()
                .map(|k| c[*k].as_str().unwrap().to_owned())
                .collect()
        })
        .collect();
    assert!(!shared.is_empty());
    assert_eq!(
        rows, shared,
        "copy php/tests/fixtures/model-not-found.json into php_test.go"
    );
}

/// firstOrFail()/findOrFail() behind a null guard (tx-app's OrderController@parent): where no row
/// can match, the generated code throws the ModelNotFoundException the query's own no-row path
/// throws. php.ModelNotFound gives the shared table's messages (php_test.go's modelNotFoundCases,
/// checked above against php/tests/fixtures/model-not-found.json):
/// - firstOrFail(): no key (the table's keyless rows);
/// - findOrFail(null), an optional key that is null: no key either (the table's `null` row), so
///   the key goes as nil when it is null;
/// - findOrFail($order->id) behind another null guard: the key as the app gave it (the table's
///   `int` rows).
#[test]
fn a_null_guard_throws_the_tables_model_not_found() {
    let table =
        std::fs::read_to_string(cognate_dir().join("php/tests/fixtures/model-not-found.json"))
            .unwrap();
    let table: serde_json::Value = serde_json::from_str(&table).unwrap();
    let row = |kind: &str| {
        table["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["call"] == "findOrFail" && c["key_kind"] == kind)
            .map(|c| c["message"].as_str().unwrap().to_owned())
            .unwrap()
    };
    assert!(row("null").ends_with("].") && row("int").ends_with("] 9"));

    let files = outputs("tx-app");
    let handlers = &files["handlers/order_controller.go"];
    let start = handlers
        .find("func OrderControllerParent(")
        .expect("parent rendered");
    let body = &handlers[start..start + handlers[start..].find("\n}\n").unwrap()];
    assert!(!body.contains("NotTranslated"), "{body}");
    assert!(!body.contains("php.HTTP(404"), "{body}");
    let call = "php.ModelNotFound(\"App\\\\Models\\\\Order\", ";
    let args: Vec<&str> = body
        .match_indices(call)
        .map(|(i, _)| {
            let rest = &body[i + call.len()..];
            &rest[..rest.find(')').unwrap()]
        })
        // Not the route binding's own 404 for a parameter that isn't a key.
        .filter(|arg| *arg != "params[0]")
        .collect();
    assert_eq!(args.len(), 3, "{body}");
    // firstOrFail(): keyless.
    assert_eq!(args[0], "nil", "{body}");
    // findOrFail(null): the optional key, nil when it is null.
    let key = args[1];
    assert!(body.contains(&format!("var {key} any")), "{body}");
    assert!(body.contains(&format!("\t{key} = *")), "{body}");
    // findOrFail($order->id): the key as given, bound before the query.
    let given = args[2];
    assert!(given.starts_with("cognate_go"), "{body}");
    assert!(body.contains(&format!("{given} := order.ID")), "{body}");
}

/// `--all-gaps` (`LaravelGo02::with_all_gaps`) changes the report only:
/// - every generated file is byte for byte the same as without it;
/// - each unit's gaps start with the ones it had without it, in the same order;
/// - a body that fails closed at a statement goes on past it, so the gaps of its later statements
///   are listed too.
#[test]
fn all_gaps_lists_every_statements_gap_and_changes_no_code() {
    let mut gained = 0;
    for fixture in FIXTURES {
        let plain = outputs_with(fixture, false);
        let all = outputs_with(fixture, true);
        let code = |o: &BTreeMap<String, String>| {
            o.iter()
                .filter(|(p, _)| p.as_str() != "cognate/report.json")
                .map(|(p, c)| (p.clone(), c.clone()))
                .collect::<BTreeMap<_, _>>()
        };
        assert_eq!(code(&plain), code(&all), "{fixture}: the code differs");
        let units = |o: &BTreeMap<String, String>| -> BTreeMap<String, Vec<String>> {
            let report: serde_json::Value =
                serde_json::from_str(&o["cognate/report.json"]).unwrap();
            report["units"]
                .as_array()
                .unwrap()
                .iter()
                .map(|u| {
                    let gaps = u["gaps"]
                        .as_array()
                        .map(|g| {
                            g.iter()
                                .map(|x| format!("{} | {}", x["construct"], x["evidence"]))
                                .collect()
                        })
                        .unwrap_or_default();
                    (u["id"].as_str().unwrap().to_owned(), gaps)
                })
                .collect()
        };
        let (plain, all) = (units(&plain), units(&all));
        assert_eq!(
            plain.keys().collect::<Vec<_>>(),
            all.keys().collect::<Vec<_>>(),
            "{fixture}: the units differ"
        );
        for (id, gaps) in &plain {
            let more = &all[id];
            assert!(
                more.len() >= gaps.len() && more[..gaps.len()] == gaps[..],
                "{fixture} {id}: {gaps:?} is not the start of {more:?}"
            );
            gained += more.len() - gaps.len();
        }
    }
    assert!(gained > 0, "no fixture body has a gap after its first");
}

/// The Go runtime's `encrypted` and `hashed` cast tests (php/php_test.go's encryptedCastCases and
/// hashedCastCases) read what PHP wrote: each row is the compatibility kit's own
/// (compat/fixtures/php/encryption.json and hashing.json), so a refreshed kit can't leave a stale
/// copy behind.
#[test]
fn the_go_runtimes_cast_vectors_are_the_kits() {
    let template = include_str!("../templates/laravel-go-0.2/php/php_test.go");
    let rows = |from: &str| -> Vec<Vec<String>> {
        let start = template.find(from).expect(from);
        let rest = &template[start + from.len()..];
        rest[..rest.find("\n}").unwrap()]
            .lines()
            .map(|l| l.split('`').skip(1).step_by(2).map(str::to_owned).collect())
            .collect()
    };
    let kit = |file: &str| -> serde_json::Value {
        let path = cognate_dir().join("compat/fixtures/php").join(file);
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    };
    let encryption = kit("encryption.json");
    let encrypted =
        rows("var encryptedCastCases = []struct{ name, key, plaintext, payload string }{\n");
    assert!(!encrypted.is_empty());
    for row in &encrypted {
        let case = encryption["strings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == row[0].as_str())
            .unwrap_or_else(|| panic!("{} isn't in the kit", row[0]));
        let want: Vec<String> = ["name", "key", "plaintext", "payload"]
            .iter()
            .map(|k| case[*k].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            row, &want,
            "copy compat/fixtures/php/encryption.json into php_test.go"
        );
    }
    let hashing = kit("hashing.json");
    let hashed =
        rows("var hashedCastCases = []struct{ name, algorithm, password, hash string }{\n");
    assert!(!hashed.is_empty());
    for row in &hashed {
        let case = hashing["hashes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == row[0].as_str())
            .unwrap_or_else(|| panic!("{} isn't in the kit", row[0]));
        let want: Vec<String> = ["name", "algorithm", "password", "hash"]
            .iter()
            .map(|k| case[*k].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            row, &want,
            "copy compat/fixtures/php/hashing.json into php_test.go"
        );
    }
}

/// `--all-gaps` goes past a failed statement inside a closure too: tx-app's
/// OrderController@confirm runs a `DB::transaction()` callback whose two statements (the order's
/// write and the job dispatched after it) both have a gap. Without the flag the report names the
/// first; with it, both, the first one first.
#[test]
fn all_gaps_goes_past_a_failed_statement_in_a_closure() {
    let gaps = |all_gaps: bool| -> Vec<String> {
        let out = outputs_with("tx-app", all_gaps);
        let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
        report["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == "handler:App\\Http\\Controllers\\OrderController@confirm")
            .expect("the confirm handler's unit")["gaps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| format!("{} | {}", g["construct"], g["evidence"]))
            .collect()
    };
    let (plain, all) = (gaps(false), gaps(true));
    assert_eq!(plain.len(), 1, "{plain:?}");
    assert_eq!(all.len(), 2, "{all:?}");
    assert_eq!(all[0], plain[0]);
}

/// `--all-gaps` lists a failed function's calls of functions dropped in the same round. tx-app's
/// `Checkout::reopen` calls `bump`. Here a copy of the app makes both fail on their own (a
/// variable that starts as null, which the Go target doesn't render yet), so both are dropped in
/// the first round, when the call itself still rendered. The report must still name the call,
/// after `reopen`'s own gaps.
#[test]
fn all_gaps_lists_calls_of_functions_dropped_in_the_same_round() {
    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap().flatten() {
            let path = entry.path();
            let target = to.join(entry.file_name());
            if path.is_dir() {
                copy(&path, &target);
            } else {
                std::fs::copy(&path, &target).unwrap();
            }
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("tx-app");
    let app = dir.path().join("app");
    copy(&opts.app_dir, &app);
    let checkout = app.join("app/Services/Checkout.php");
    let text = std::fs::read_to_string(&checkout).unwrap();
    let call = "        if (! $order->wasRecentlyCreated) {\n            $this->bump($order);";
    assert!(text.contains(call), "{text}");
    let bump = "        $order->revision += 1;";
    assert!(text.contains(bump), "{text}");
    let unrendered = "        $none = null;\n";
    std::fs::write(
        &checkout,
        text.replace(call, &format!("{unrendered}{call}"))
            .replace(bump, &format!("{unrendered}{bump}")),
    )
    .unwrap();
    opts.app_dir = app;
    let gaps = |all_gaps: bool| -> Vec<(String, String)> {
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        let target = cognate_go_gen::LaravelGo02::new(None).with_all_gaps(all_gaps);
        let generated = cognate_go_gen::render(analysis, &target);
        let unit = generated
            .report
            .units
            .iter()
            .find(|u| u.id == "function:App\\Services\\Checkout::reopen")
            .expect("reopen's unit");
        unit.gaps
            .iter()
            .map(|g| (g.construct.clone(), g.evidence.clone()))
            .collect()
    };
    let call_gap = |g: &(String, String)| {
        g.0.ends_with("a call of an app function the target doesn't render")
            && g.1 == "checkout_bump"
    };
    let plain = gaps(false);
    let all = gaps(true);
    assert!(!plain.is_empty() && !call_gap(&plain[0]), "{plain:?}");
    assert_eq!(all[0], plain[0], "{all:?}");
    assert!(all.iter().any(call_gap), "{all:?}");
}

/// The Go runtime's CSRF table (php/php_test.go's csrfRules) is the shared one PHP wrote
/// (php/tests/fixtures/csrf-rules.json).
#[test]
fn the_go_runtimes_csrf_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-go-0.2/php/php_test.go");
    let from =
        "var csrfRules = []struct{ config, method, site, token, laravel12, laravel13 string }{\n";
    let start = template.find(from).expect("csrfRules");
    let rest = &template[start + from.len()..];
    let rows: Vec<Vec<String>> = rest[..rest.find("\n}").unwrap()]
        .lines()
        .map(|l| l.split('"').skip(1).step_by(2).map(str::to_owned).collect())
        .collect();
    let path = cognate_dir().join("php/tests/fixtures/csrf-rules.json");
    let rules: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let text = |v: &serde_json::Value, none: &str| v.as_str().unwrap_or(none).to_owned();
    let shared: Vec<Vec<String>> = rules["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            vec![
                text(&c["config"], ""),
                text(&c["method"], ""),
                text(&c["sec_fetch_site"], ""),
                text(&c["token"], ""),
                text(&c["laravel12"], "-"),
                text(&c["laravel13"], "-"),
            ]
        })
        .collect();
    assert_eq!(
        rows, shared,
        "copy php/tests/fixtures/csrf-rules.json into php_test.go"
    );
}

/// The web group's PreventRequestForgery takes Laravel 13's origin step only when php-facts
/// records Laravel 13; Laravel 12 and an unrecorded major get the token only.
#[test]
fn the_go_csrf_check_follows_the_recorded_laravel_major() {
    let fixture = "translate-app";
    let facts_path = options(fixture).php_facts;
    let base: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&facts_path).unwrap()).unwrap();
    let app_go = |version: Option<&str>| -> String {
        let dir = tempfile::tempdir().unwrap();
        let mut facts = base.clone();
        match version {
            Some(v) => facts["generator"]["laravel"] = v.into(),
            None => {
                facts["generator"]
                    .as_object_mut()
                    .unwrap()
                    .remove("laravel");
            }
        }
        let path = dir.path().join("php-facts.json");
        std::fs::write(&path, facts.to_string()).unwrap();
        let mut opts = options(fixture);
        opts.php_facts = path;
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        let target = cognate_go_gen::LaravelGo02::new(Some("../../../../../go".to_owned()));
        let generated = cognate_go_gen::render(analysis, &target);
        generated
            .files
            .iter()
            .find(|f| f.path == "bootstrap/app.go")
            .map(|f| f.contents.clone())
            .expect("bootstrap/app.go")
    };
    let app = app_go(Some("13.45.0"));
    assert!(
        app.contains("bridgeapp.PreventRequestForgery{OriginCheck: true}"),
        "{app}"
    );
    assert!(app.contains("// php-facts records Laravel 13.45.0: PreventRequestForgery's rules"));
    for (version, why) in [
        (
            Some("12.75.0"),
            "// php-facts records Laravel 12.75.0: VerifyCsrfToken's rules",
        ),
        (
            None,
            "// php-facts records no Laravel version (`generator.laravel`): the token only",
        ),
    ] {
        let app = app_go(version);
        assert!(
            app.contains("bridgeapp.PhpSession{}, bridgeapp.PreventRequestForgery{})"),
            "{version:?}: {app}"
        );
        assert!(app.contains(why), "{version:?}");
    }
}

/// Laravel's error pages for an app without `vendor/`, on the Go target: the copy of the major
/// php-facts records (Laravel 12's `minimal` page differs from 13's in its classes); with another
/// major, or none, the pages that extend `minimal` answer 501 (`php.RefusedViews`).
#[test]
fn the_error_pages_are_the_recorded_laravel_majors() {
    let fixture = "kiln-app";
    let base: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(options(fixture).php_facts).unwrap())
            .unwrap();
    let files = |version: Option<&str>| -> BTreeMap<String, String> {
        let dir = tempfile::tempdir().unwrap();
        let mut facts = base.clone();
        match version {
            Some(v) => facts["generator"]["laravel"] = v.into(),
            None => {
                facts["generator"]
                    .as_object_mut()
                    .unwrap()
                    .remove("laravel");
            }
        }
        let path = dir.path().join("php-facts.json");
        std::fs::write(&path, facts.to_string()).unwrap();
        let mut opts = options(fixture);
        opts.php_facts = path;
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        let target = cognate_go_gen::LaravelGo02::new(Some("../../../../../go".to_owned()));
        cognate_go_gen::render(analysis, &target)
            .files
            .iter()
            .map(|f| (f.path.clone(), f.contents.clone()))
            .collect()
    };
    for (version, body, not) in [
        (
            "13.45.0",
            "<body class=\"antialiased bg-white text-black\">",
            "<body class=\"antialiased\">",
        ),
        (
            "12.76.0",
            "<body class=\"antialiased\">",
            "<body class=\"antialiased bg-white text-black\">",
        ),
    ] {
        let out = files(Some(version));
        let minimal = out.get("resources/errors/minimal.tmpl").expect(version);
        assert!(minimal.contains(body), "{version}: {minimal}");
        assert!(!minimal.contains(not), "{version}: {minimal}");
        let app = &out["bootstrap/app.go"];
        assert!(
            app.contains(
                "\tphp.ErrorViews[\"404\"] = php.ErrorView{Before: \"\\n\\n\", After: \"\\n\"}"
            ),
            "{version}: {app}"
        );
        assert!(!app.contains("RefusedViews"), "{version}");
    }
    for version in [None, Some("11.48.0")] {
        let out = files(version);
        assert!(
            !out.contains_key("resources/errors/minimal.tmpl"),
            "{version:?}"
        );
        let app = &out["bootstrap/app.go"];
        assert!(
            app.contains("\tphp.RefusedViews = []string{\"401\", \"402\", \"403\", \"404\", \"419\", \"429\", \"500\", \"503\"}"),
            "{version:?}: {app}"
        );
        assert!(!app.contains("php.ErrorViews[\"404\"]"), "{version:?}");
    }
}

/// JSON columns (an `array` cast) and `?->` on a model that may be null (coll-app's
/// ShelfController `card`, `note` and `relabel`, and `Trail::note`) render with no gap of the Go
/// target's own, and so does the observer that calls `Trail::note` with them:
/// - `$shelf->labels` read without `?->` on a model that may be null, its decoded value;
/// - `$shelf?->books()->...->get() ?? collect()`: the query runs only when the model is there,
///   else the empty list;
/// - an `array` cast written by create() and by an attribute set + save(), as json_encode()
///   writes it with no flags (php.JSONCast), the created model holding that text, save()
///   comparing the decoded values (php.JSONChanged).
#[test]
fn json_columns_and_nullsafe_chains_render() {
    let out = outputs("coll-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let units = report["units"].as_array().unwrap();
    for id in [
        "handler:App\\Http\\Controllers\\ShelfController@card",
        "handler:App\\Http\\Controllers\\ShelfController@note",
        "handler:App\\Http\\Controllers\\ShelfController@relabel",
        "function:App\\Http\\Controllers\\ShelfController::cardOf",
        "function:App\\Support\\Trail::note<Book>",
        "function:App\\Support\\Trail::note<Shelf>",
        "function:App\\Observers\\BookObserver::created<Book>",
    ] {
        let unit = units
            .iter()
            .find(|u| u["id"] == id)
            .unwrap_or_else(|| panic!("{id}"));
        let own: Vec<&serde_json::Value> = unit["gaps"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|g| {
                g["construct"]
                    .as_str()
                    .is_some_and(|c| c.starts_with("laravel-go-0.2:"))
            })
            .collect();
        assert!(own.is_empty(), "{id}: {own:?}");
    }
    let code: String = out
        .iter()
        .filter(|(p, _)| p.ends_with(".go"))
        .map(|(_, c)| c.as_str())
        .collect();
    for call in [
        "php.JSONColumnPtr(",
        "php.JSONCastPtr(",
        "\"App\\\\Models\\\\TrailEntry\", \"changes\")",
        "php.JSONChangedPtr(",
    ] {
        assert!(code.contains(call), "{call}");
    }
}

/// A JSON column whose cast isn't `array` or `json` answers 501 on the Go target (coll-app's
/// Badge: an `object` cast, which reads `{}` as an object where `array` reads a list; Locker: a
/// `collection` cast, which reads a Collection): a read of Badge's
/// (`LockerController@perks`), a Badge as JSON, whose toArray() shows it (`@badge`), and
/// create() of a Locker, whose column is hidden (`@store`).
#[test]
fn a_json_column_of_another_cast_answers_501() {
    let out = outputs("coll-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let units = report["units"].as_array().unwrap();
    for id in [
        "handler:App\\Http\\Controllers\\LockerController@perks",
        "handler:App\\Http\\Controllers\\LockerController@badge",
        "handler:App\\Http\\Controllers\\LockerController@store",
    ] {
        let unit = units
            .iter()
            .find(|u| u["id"] == id)
            .unwrap_or_else(|| panic!("{id}"));
        let guarded = unit["gaps"].as_array().into_iter().flatten().any(|g| {
            g["construct"].as_str().is_some_and(|c| {
                c.starts_with("laravel-go-0.2:") && c.contains("cast isn't `array` or `json`")
            })
        });
        assert!(guarded, "{id}: {}", unit["gaps"]);
    }
}

/// The gaps of a report unit (none: an empty list).
fn unit_gaps<'r>(units: &'r [serde_json::Value], id: &str) -> Vec<&'r serde_json::Value> {
    let unit = units
        .iter()
        .find(|u| u["id"] == id)
        .unwrap_or_else(|| panic!("{id}"));
    unit["gaps"].as_array().into_iter().flatten().collect()
}

/// A JSON column whose `array` cast only the model's own source declares renders on the Go
/// target, through the same php.JSONColumn / php.JSONCast as a cast model:show reports
/// (tenant-app's Sketch: `$casts = ['layers' => 'array']` on a tenant table, so model:show gives
/// no attributes and php-facts no cast): a read of `layers`, the model as JSON, whose toArray()
/// shows it, and create() with an array value, each with no gap.
#[test]
fn a_json_column_cast_only_in_the_model_s_own_source_renders() {
    let out = outputs("tenant-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let units = report["units"].as_array().unwrap();
    for id in [
        "handler:App\\Http\\Controllers\\SketchController@layers",
        "handler:App\\Http\\Controllers\\SketchController@show",
        "handler:App\\Http\\Controllers\\SketchController@store",
    ] {
        let gaps = unit_gaps(units, id);
        assert!(gaps.is_empty(), "{id}: {gaps:?}");
    }
    let handlers = &out["handlers/sketch_controller.go"];
    assert!(handlers.contains("php.JSONColumnPtr("), "read");
    assert!(handlers.contains("php.JSONCastPtr("), "create()");
    assert!(
        out["models/sketch.go"].contains("php.JSONColumnPtr("),
        "toArray()"
    );
}

/// A JSON column whose cast a trait declares answers 501 on the Go target, its reason naming the
/// column (tenant-app's Mural: `layers` gets `'array'` from the HasLayerCasts trait's casts(),
/// which the model's own source doesn't declare and model:show doesn't report for a tenant
/// table): a read of `layers`, the model as JSON and create().
#[test]
fn a_json_column_whose_cast_a_trait_declares_answers_501() {
    let out = outputs("tenant-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let units = report["units"].as_array().unwrap();
    for id in [
        "handler:App\\Http\\Controllers\\MuralController@layers",
        "handler:App\\Http\\Controllers\\MuralController@show",
        "handler:App\\Http\\Controllers\\MuralController@store",
    ] {
        let gaps = unit_gaps(units, id);
        let guarded = gaps.iter().any(|g| {
            g["construct"].as_str().is_some_and(|c| {
                c.starts_with("laravel-go-0.2:") && c.contains("cast isn't `array` or `json`")
            }) && g["evidence"]
                .as_str()
                .is_some_and(|e| e.starts_with("App\\Models\\Mural::layers: "))
        });
        assert!(guarded, "{id}: {gaps:?}");
    }
}

/// A `$hidden` column leaves the model's JSON only (`toArray()`): PHP's `where()` and `orderBy()`
/// on one are plain SQL. tenant-app's `AccessKey::digest` is hidden; the access-key middleware
/// finds its key by it (where and orderBy) and renders on the Go target, as a handler's query
/// does (`AccessKeyController@byDigest`). A query that returns the column's values answers 501:
/// `pluck()` and `get()` of the column, whose JSON PHP leaves it out of.
#[test]
fn a_query_filters_and_orders_by_a_hidden_column() {
    let out = outputs("tenant-app");
    let mw = &out["handlers/middleware.go"];
    assert!(
        mw.contains(
            r#"php.First(r, model.Query[models.AccessKey]().Where("digest", "=", digest).OrderBy("digest"))"#
        ),
        "{mw}"
    );
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let units = report["units"].as_array().unwrap();
    for id in [
        "middleware:App\\Http\\Middleware\\TenantFromAccessKey",
        "handler:App\\Http\\Controllers\\AccessKeyController@byDigest",
    ] {
        let unit = units
            .iter()
            .find(|u| u["id"] == id)
            .unwrap_or_else(|| panic!("{id}"));
        assert_eq!(unit["status"], "generated", "{unit}");
        let gaps = unit_gaps(units, id);
        assert!(gaps.is_empty(), "{id}: {gaps:?}");
    }
    for (method, construct) in [
        ("digests", "pluck() of a hidden model column"),
        ("listing", "get() of a hidden model column"),
    ] {
        let id = format!("handler:App\\Http\\Controllers\\AccessKeyController@{method}");
        let gaps = unit_gaps(units, &id);
        assert!(
            gaps.iter()
                .any(|g| g["construct"] == construct && g["evidence"] == "`AccessKey::digest`"),
            "{id}: {gaps:?}"
        );
    }
    let handlers = &out["handlers/access_key_controller.go"];
    assert!(!handlers.contains("php.Pluck("), "{handlers}");
    assert!(!handlers.contains(r#"Key: "digest""#), "{handlers}");
}

/// A query by a `$hidden` column on a model that leaves out another `$hidden` column
/// (tenant-app's `TideController`), on the Go target: the left-out column stays out of the
/// model's JSON, as PHP's JSON leaves it out. Both hidden flags are php-facts' (`model:show`'s
/// attributes).
/// - `Driftlog` filters and orders by its hidden `serial` (`driftBySerial`): translated in full;
///   its PHPArray() has neither `serial` (hidden) nor `sealed_at` (left out, no field).
/// - The same query on `Kelpbed` (`kelpBySerial`), whose own `reveal()` calls
///   `makeVisible('sealed_at')`, answers 501 naming the column and `makeVisible`.
/// - A query ordered by the left-out `sealed_at` (`driftBySeal`) stays a gap naming it: a hidden
///   column a query may use is a field of the model, and a left-out column isn't one.
#[test]
fn a_left_out_hidden_column_stays_out_of_json_after_a_hidden_column_query() {
    let out = outputs("tenant-app");
    let model = &out["models/driftlog.go"];
    assert!(model.contains(r#"`db:"serial"`"#), "{model}");
    assert!(!model.contains(r#"Key: "serial""#), "{model}");
    assert!(!model.contains("sealed_at"), "{model}");
    let tide = &out["handlers/tide_controller.go"];
    assert!(
        tide.contains(r#"model.Query[models.Driftlog]().Where("serial", "=", "#),
        "{tide}"
    );
    assert!(tide.contains(r#".OrderBy("serial")"#), "{tide}");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let units = report["units"].as_array().unwrap();
    let id = |method: &str| format!("handler:App\\Http\\Controllers\\TideController@{method}");
    let drift = units
        .iter()
        .find(|u| u["id"] == id("driftBySerial").as_str())
        .unwrap_or_else(|| panic!("driftBySerial"));
    assert_eq!(drift["status"], "generated", "{drift}");
    let gaps = unit_gaps(units, &id("driftBySerial"));
    assert!(gaps.is_empty(), "driftBySerial: {gaps:?}");
    let gaps = unit_gaps(units, &id("kelpBySerial"));
    assert!(
        gaps.iter().any(|g| {
            g["construct"] == "JSON of a model with a column the model leaves out"
                && g["evidence"].as_str().is_some_and(|e| {
                    e.contains("`kelpbeds.sealed_at`") && e.contains("makeVisible")
                })
        }),
        "kelpBySerial: {gaps:?}"
    );
    let gaps = unit_gaps(units, &id("driftBySeal"));
    assert!(
        gaps.iter().any(|g| {
            g["construct"] == "query on a column the model doesn't map"
                && g["evidence"] == "`Driftlog::sealed_at`"
        }),
        "driftBySeal: {gaps:?}"
    );
}

/// errors-app's `ChronletController`: each date column of `Chronlet` changed by an attribute and
/// `save()`, by `update()` and by `updateOrCreate()` (php/tests/fixtures/date-changes.json,
/// PHP's answers). (method, what the Go target writes, the word): `exact`, translated in full
/// with the change check the word names; `text`, the same with text parsed at run time (its
/// runtime gap only); `501`, a 501 whose report names the word. `update()` with a change check
/// is `AppS::Fill`, which the Go target doesn't render yet.
/// The `Chronset` rows are a model model:show reported no attributes for: its own `casts()` is
/// trusted for a column the schema gives a date type (`xstamp`), and nothing else (`ystamp`'s
/// cast comes from a trait, `zstamp`'s column has a type the generator doesn't map,
/// `created_at` has no cast of the model's own).
const DATE_CHANGE_PATHS: &[(&str, &str, &str)] = &[
    ("saveJstamp", "exact", "php.OptTimeChanged("),
    ("updateJstamp", "501", "AppS::Fill"),
    ("upsertJstamp", "exact", "php.OptHeldTimeChanged("),
    ("saveKstamp", "exact", "php.TimeChanged("),
    ("updateKstamp", "501", "AppS::Fill"),
    ("upsertKstamp", "exact", "php.HeldTimeChanged("),
    ("saveCreatedAt", "exact", "php.OptTimeChanged("),
    ("updateCreatedAt", "501", "AppS::Fill"),
    ("upsertCreatedAt", "exact", "php.OptHeldTimeChanged("),
    ("updateJstampNull", "501", "AppS::Fill"),
    ("updateLabelJstamp", "501", "AppS::Fill"),
    ("saveJstampText", "text", "php.OptTimeChanged("),
    ("updateJstampText", "501", "AppS::Fill"),
    ("saveWstamp", "501", "declared in the model's source only"),
    ("updateWstamp", "501", "declared in the model's source only"),
    ("upsertWstamp", "501", "declared in the model's source only"),
    ("savePstamp", "501", "no date cast"),
    ("updatePstamp", "501", "no date cast"),
    ("upsertPstamp", "501", "no date cast"),
    ("saveFstamp", "501", "cast `datetime:Y-m-d H:i`"),
    ("updateFstamp", "501", "cast `datetime:Y-m-d H:i`"),
    ("upsertFstamp", "501", "cast `datetime:Y-m-d H:i`"),
    ("saveTstamp", "501", "cast `timestamp`"),
    ("updateTstamp", "501", "cast `timestamp`"),
    ("upsertTstamp", "501", "cast `timestamp`"),
    ("saveVstamp", "501", "model:show's cast is stale"),
    ("updateVstamp", "501", "model:show's cast is stale"),
    ("upsertVstamp", "501", "model:show's cast is stale"),
    ("saveQday", "501", "cast `date`"),
    ("updateQday", "501", "unsupported type"),
    ("upsertQday", "501", "unsupported type"),
    ("saveQrate", "501", "F64"),
    ("updateQrate", "501", "F64"),
    ("upsertQrate", "501", "F64"),
    ("updateLabelQrate", "501", "F64"),
    ("saveXstamp", "exact", "php.OptTimeChanged("),
    ("updateXstamp", "501", "AppS::Fill"),
    ("upsertXstamp", "exact", "php.OptHeldTimeChanged("),
    ("saveYstamp", "501", "its own casts declare none"),
    ("updateYstamp", "501", "its own casts declare none"),
    ("upsertYstamp", "501", "its own casts declare none"),
    ("saveChronsetCreatedAt", "501", "its own casts declare none"),
    (
        "updateChronsetCreatedAt",
        "501",
        "its own casts declare none",
    ),
    (
        "upsertChronsetCreatedAt",
        "501",
        "its own casts declare none",
    ),
    ("saveZstamp", "501", "column's type is unknown"),
    ("updateZstamp", "501", "column's type is unknown"),
    ("upsertZstamp", "501", "column's type is unknown"),
];

/// The runtime gap of text written to a date column (php.DateFromText).
const DATE_TEXT_GAP: &str = "text written to a date column in a form only strtotime() reads";

/// A date column's change check is generated only for a `datetime` or `immutable_datetime` cast
/// model:show reported, or the model's own when model:show reported no attributes for the model
/// (Eloquent compares `fromDateTime()` of both, whole seconds); any other
/// date column, and any column whose change check isn't generated, answers 501 naming it: an
/// `update()` never writes every value without the check.
#[test]
fn the_change_check_of_a_date_compares_whole_seconds_of_a_reported_date_cast() {
    let out = outputs("errors-app");
    let src = &out["handlers/chronlet_controller.go"];
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let mut bad: Vec<String> = Vec::new();
    for &(method, want, word) in DATE_CHANGE_PATHS {
        let id = format!("handler:App\\Http\\Controllers\\ChronletController@{method}");
        let u = report["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == id.as_str())
            .unwrap_or_else(|| panic!("{id}"));
        let from = format!(
            "func ChronletController{}{}(",
            method[..1].to_uppercase(),
            &method[1..]
        );
        let at = src.find(&from).unwrap_or_else(|| panic!("{from}"));
        let body = &src[at..at + src[at..].find("\n}\n").unwrap()];
        let status = u["status"].as_str().unwrap_or("");
        let stub = body.contains("php.NotTranslated()");
        let gaps: Vec<&str> = u["gaps"]
            .as_array()
            .map(|g| g.iter().filter_map(|g| g["construct"].as_str()).collect())
            .unwrap_or_default();
        match want {
            "exact" if status != "generated" || stub || !body.contains(word) => bad.push(format!(
                "{method}: {status}, want translated with {word}: {}",
                u["gaps"]
            )),
            "text"
                if stub
                    || !body.contains(word)
                    || !body.contains("php.OptDateFromText(")
                    || gaps.iter().any(|g| *g != DATE_TEXT_GAP) =>
            {
                bad.push(format!(
                    "{method}: {status}, want translated with {word} and the text's runtime gap: {}",
                    u["gaps"]
                ));
            }
            "501" if status != "partial" || !stub || !u.to_string().contains(word) => {
                bad.push(format!(
                    "{method}: {status}, want a 501 naming {word}: {}",
                    u["gaps"]
                ));
            }
            _ => {}
        }
    }
    assert!(
        bad.is_empty(),
        "{} of {} paths:\n{}",
        bad.len(),
        DATE_CHANGE_PATHS.len(),
        bad.join("\n")
    );
}

/// php/tests/fixtures/date-changes.json's change rows of its `datetime` column (`update()`) as
/// the Go runtime's table writes them: (the app's zone, case, the text the row held, how the
/// value is given, the value, the zone of a Carbon given, whether PHP wrote the row). `save()`,
/// the `immutable_datetime` column and `created_at` decide every case the same, which this
/// checks.
fn date_changes_rows(path: PathBuf) -> Vec<String> {
    let t: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let lit = |v: &serde_json::Value| secure_literal(v.as_str().unwrap_or(""), true);
    let changes = t["changes"].as_array().unwrap();
    let mut rows = Vec::new();
    for c in changes {
        if c["column"] != "c_datetime" || c["op"] != "update" {
            continue;
        }
        assert!(c["thrown"].is_null(), "{c}");
        let same: Vec<&serde_json::Value> = changes
            .iter()
            .filter(|o| {
                o["zone"] == c["zone"]
                    && o["label"] == c["label"]
                    && ["c_datetime", "c_immutable", "created_at"]
                        .contains(&o["column"].as_str().unwrap_or(""))
            })
            .collect();
        assert!(same.len() >= 2, "{c}");
        for o in same {
            assert_eq!(o["writes"], c["writes"], "{o}");
        }
        let g = &c["given"];
        let items = [
            lit(&c["zone"]),
            lit(&c["label"]),
            lit(&c["stored_before"]),
            lit(&g["kind"]),
            lit(&g["value"]),
            lit(&g["zone"]),
            (c["writes"] != 0).to_string(),
        ]
        .join(", ");
        rows.push(format!("\t{{{items}}},"));
    }
    rows
}

/// The Go runtime's date change-check table (php/php_test.go's dateChangesCases) is the shared
/// one PHP wrote (php/tests/fixtures/date-changes.json).
#[test]
fn the_go_runtimes_date_changes_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-go-0.2/php/php_test.go");
    let at = template
        .find("var dateChangesCases = ")
        .expect("dateChangesCases");
    let start = at + template[at..].find("}{\n").unwrap() + 3;
    let rows: Vec<&str> = template[start..start + template[start..].find("\n}\n").unwrap()]
        .lines()
        .collect();
    let shared = date_changes_rows(cognate_dir().join("php/tests/fixtures/date-changes.json"));
    assert_eq!(rows.len(), 15);
    assert_eq!(
        rows, shared,
        "copy php/tests/fixtures/date-changes.json into php_test.go"
    );
}

/// php/tests/fixtures/time-writes.json's rows the Go runtime's tests take, as php/php_test.go
/// writes them: `timeZoneWrites` (a Carbon in another zone than the app's, written to `c_cast`
/// and `c_plain`) and `uncastTextCases` (text written to `c_plain`).
fn time_writes_go_rows(path: PathBuf) -> (Vec<String>, Vec<String>) {
    let t: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let s = |v: &serde_json::Value| go_literal(v.as_str().unwrap_or(""));
    let creates = t["creates"].as_array().unwrap();
    let zones = creates
        .iter()
        .filter(|c| {
            c["given"]["kind"] == "carbon"
                && c["given"]["zone"] != c["zone"]
                && (c["column"] == "c_cast" || c["column"] == "c_plain")
        })
        .map(|c| {
            assert!(c["thrown"].is_null(), "{c}");
            let items = [
                s(&c["driver"]),
                s(&c["zone"]),
                s(&c["column"]),
                s(&c["label"]),
                s(&c["given"]["value"]),
                s(&c["given"]["zone"]),
                s(&c["stored"]),
            ]
            .join(", ");
            format!("\t{{{items}}},")
        })
        .collect();
    let texts = creates
        .iter()
        .filter(|c| c["column"] == "c_plain" && c["given"]["kind"] == "text")
        .map(|c| {
            let thrown = !c["thrown"].is_null();
            let stored = if thrown {
                go_literal("")
            } else {
                s(&c["stored"])
            };
            let items = [
                s(&c["driver"]),
                s(&c["zone"]),
                s(&c["label"]),
                s(&c["given"]["value"]),
                thrown.to_string(),
                stored,
            ]
            .join(", ");
            format!("\t{{{items}}},")
        })
        .collect();
    (zones, texts)
}

/// The Go runtime's time tables of the zone a time is written in and of text written to a time
/// column without a date cast (php/php_test.go's timeZoneWrites and uncastTextCases) are the
/// shared one PHP wrote (php/tests/fixtures/time-writes.json).
#[test]
fn the_go_runtimes_time_writes_tables_are_the_shared_one() {
    let template = include_str!("../templates/laravel-go-0.2/php/php_test.go");
    let block = |name: &str| -> Vec<&str> {
        let at = template
            .find(&format!("var {name} = "))
            .unwrap_or_else(|| panic!("{name}"));
        let start = at + template[at..].find("}{\n").unwrap() + 3;
        template[start..start + template[start..].find("\n}\n").unwrap()]
            .lines()
            .collect()
    };
    let (zones, texts) =
        time_writes_go_rows(cognate_dir().join("php/tests/fixtures/time-writes.json"));
    assert_eq!(zones.len(), 8);
    assert_eq!(texts.len(), 32);
    assert_eq!(
        block("timeZoneWrites"),
        zones,
        "copy php/tests/fixtures/time-writes.json into php_test.go"
    );
    assert_eq!(
        block("uncastTextCases"),
        texts,
        "copy php/tests/fixtures/time-writes.json into php_test.go"
    );
}

/// tenant-app's `TideController`: central models with a PostgreSQL `timestamp(0) with time zone`
/// column a migration adds with `DB::statement` (the type is the migrated database's, schema.json),
/// in an app whose zone comes from the environment, so the models leave the column out. (method,
/// `exact` or `501`, the words its report gives): `Tidemark` as JSON (PHP renders `noted_at`), a
/// read and a write of `noted_at`; `Kelpbed` as JSON (`sealed_at` is in `$hidden`, but the model's
/// own method calls `makeVisible()`); `Driftlog` as JSON (`sealed_at` is in `$hidden` and nothing
/// makes it visible: PHP's JSON hasn't got it either).
const TIDE_PATHS: &[(&str, &str, &[&str])] = &[
    (
        "markShow",
        "501",
        &[
            "`tidemarks.noted_at`",
            "`timestamp(0) with time zone`",
            "not a fixed UTC literal",
        ],
    ),
    ("markNoted", "501", &["noted_at"]),
    ("markCreate", "501", &["noted_at"]),
    ("kelpShow", "501", &["`kelpbeds.sealed_at`", "makeVisible"]),
    ("driftShow", "exact", &[]),
];

/// The Go target, from the same lowering: a model's JSON whose table has a column the model
/// leaves out (a type the generator doesn't map, a `timestamp with time zone` column outside a
/// fixed-UTC app, a user-defined type, a column missing from the schema) answers 501 naming the
/// column, the table and why, unless PHP's JSON leaves it out too (`$hidden`, `$visible`) and
/// nothing can change that at run time; a read or a write of such a column answers 501 as before.
#[test]
fn a_model_with_a_left_out_column_is_never_serialized_without_it_on_go() {
    let out = outputs("tenant-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let units = report["units"].as_array().unwrap();
    let mut bad: Vec<String> = Vec::new();
    for &(method, want, words) in TIDE_PATHS {
        let id = format!("handler:App\\Http\\Controllers\\TideController@{method}");
        let unit = units
            .iter()
            .find(|u| u["id"] == id.as_str())
            .unwrap_or_else(|| panic!("{id}"));
        let gaps: Vec<&serde_json::Value> = unit["gaps"].as_array().into_iter().flatten().collect();
        let text = gaps
            .iter()
            .map(|g| format!("{} {}", g["construct"], g["evidence"]))
            .collect::<Vec<_>>()
            .join("\n");
        match want {
            "exact" if !gaps.is_empty() => bad.push(format!("{method}: gaps {text}")),
            "501" if gaps.is_empty() => bad.push(format!("{method}: translated")),
            "501" => {
                for w in words {
                    if !text.contains(w) {
                        bad.push(format!("{method}: no {w:?} in {text}"));
                    }
                }
            }
            _ => {}
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A row of `GLAZE_PATHS`: (method, `exact` or `501`, the words its report gives).
type GlazePath = (&'static str, &'static str, &'static [&'static str]);

/// events-app's `GlazeController`: models whose JSON PHP builds beyond the values of their
/// columns. `Quillon` has an accessor on `motto` and an `Attribute` mutator on `crest`, so the
/// model leaves both columns out: its JSON, a read of `motto` and a write of `crest` answer 501,
/// and a read of `gloss` (no accessor) is translated. `Tessel` appends `gleam`, `Ormolu` has its
/// own `serializeDate()` and `Corbel` its own `toArray()`; `Finial`'s accessor and `$appends` are
/// only in its source (model:show gave it no attributes); `Lintel`'s `booted()` hides a column on
/// every model a query gives. `Plinth`'s accessor isn't appended, so its JSON is translated, and
/// each call that changes at run time what a model shows answers 501 naming the call. None of it
/// depends on the Laravel major.
const GLAZE_PATHS: &[GlazePath] = &[
    (
        "quillon",
        "501",
        &[
            "`quillons.motto`",
            "`quillons.crest`",
            "accessor or mutator",
        ],
    ),
    ("quillonMotto", "501", &["motto"]),
    ("quillonCrest", "501", &["crest"]),
    ("quillonGloss", "exact", &[]),
    ("tessel", "501", &["`Tessel::gleam`", "$appends"]),
    ("ormolu", "501", &["`Ormolu::serializeDate()`"]),
    ("corbel", "501", &["`Corbel::toArray()`"]),
    ("finial", "501", &["`Finial::gleam`", "`finials.gloss`"]),
    ("finialGloss", "501", &["gloss"]),
    ("lintel", "501", &["`Lintel`", "makeHidden"]),
    ("plinth", "exact", &[]),
    ("plinthHidden", "501", &["makeHidden"]),
    ("plinthVisible", "501", &["makeVisible"]),
    ("plinthSetHidden", "501", &["setHidden"]),
    ("plinthSetVisible", "501", &["setVisible"]),
    ("plinthAppend", "501", &["append"]),
    ("plinthsHidden", "501", &["makeHidden"]),
];

/// A row of `ACCESSOR_MODELS`: (model, the construct and a word of each gap its unit gives).
type AccessorModel = (&'static str, &'static [(&'static str, &'static str)]);

/// events-app's models (`GLAZE_PATHS`) and the gaps of their model units: a column a PHP accessor
/// or mutator computes is left out, an appended attribute is named as one, and an accessor that
/// isn't appended (`Plinth`'s `shimmer`, model:show's `appended: false`) isn't called appended.
/// `Finial`'s come from its source. A model's own `serializeDate()`, `toArray()` or `booted()`
/// leaves its unit alone: its JSON answers 501 where a handler builds it.
const ACCESSOR_MODELS: &[AccessorModel] = &[
    (
        "Quillon",
        &[
            ("column with a PHP accessor or mutator", "`quillons.motto`"),
            ("column with a PHP accessor or mutator", "`quillons.crest`"),
        ],
    ),
    (
        "Tessel",
        &[("appended attribute (accessor in $appends)", "`gleam`")],
    ),
    (
        "Finial",
        &[
            ("column with a PHP accessor or mutator", "`finials.gloss`"),
            ("appended attribute (accessor in $appends)", "`gleam`"),
        ],
    ),
    ("Plinth", &[("attribute accessor/mutator", "`shimmer`")]),
    ("Ormolu", &[]),
    ("Corbel", &[]),
    ("Lintel", &[]),
];

/// Each row's handler unit against what it should be: `exact` (generated, no gap) or `501` (gaps
/// whose constructs and evidence give every word); the rows that aren't.
fn handler_rows(report: &serde_json::Value, controller: &str, rows: &[GlazePath]) -> Vec<String> {
    let units = report["units"].as_array().unwrap();
    let mut bad: Vec<String> = Vec::new();
    for &(method, want, words) in rows {
        let id = format!("handler:App\\Http\\Controllers\\{controller}@{method}");
        let Some(unit) = units.iter().find(|u| u["id"] == id.as_str()) else {
            bad.push(format!("{method}: no unit"));
            continue;
        };
        let gaps: Vec<&serde_json::Value> = unit["gaps"].as_array().into_iter().flatten().collect();
        let text = gaps
            .iter()
            .map(|g| format!("{} {}", g["construct"], g["evidence"]))
            .collect::<Vec<_>>()
            .join("\n");
        match want {
            "exact" if !gaps.is_empty() || unit["status"] != "generated" => {
                bad.push(format!("{method}: {} {text}", unit["status"]))
            }
            "501" if gaps.is_empty() => bad.push(format!("{method}: translated")),
            "501" => {
                for w in words {
                    if !text.contains(w) {
                        bad.push(format!("{method}: no {w:?} in {text}"));
                    }
                }
            }
            _ => {}
        }
    }
    bad
}

/// Each model's unit against its `ACCESSOR_MODELS` row: exactly those gaps; the rows that aren't.
fn accessor_models(report: &serde_json::Value) -> Vec<String> {
    let units = report["units"].as_array().unwrap();
    let mut bad: Vec<String> = Vec::new();
    for &(model, want) in ACCESSOR_MODELS {
        let id = format!("model:App\\Models\\{model}");
        let Some(unit) = units.iter().find(|u| u["id"] == id.as_str()) else {
            bad.push(format!("{model}: no unit"));
            continue;
        };
        let gaps: Vec<(&str, &str)> = unit["gaps"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|g| {
                (
                    g["construct"].as_str().unwrap_or(""),
                    g["evidence"].as_str().unwrap_or(""),
                )
            })
            .collect();
        if gaps.len() != want.len() {
            bad.push(format!("{model}: {} gaps {gaps:?}", gaps.len()));
        }
        for &(construct, word) in want {
            if !gaps
                .iter()
                .any(|&(c, e)| c == construct && e.contains(word))
            {
                bad.push(format!(
                    "{model}: no {construct:?} naming {word} in {gaps:?}"
                ));
            }
        }
    }
    bad
}

/// The Go target, from the same lowering: PHP's JSON of a model can hold more than its columns'
/// values (an accessor's or a mutator's value, an appended attribute, the model's own serializer,
/// a call that hides or shows a column at run time). Each answers 501 naming it (`GLAZE_PATHS`),
/// and the rest is translated.
#[test]
fn a_model_s_json_php_builds_beyond_its_columns_answers_501_on_go() {
    let out = outputs("events-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let bad = handler_rows(&report, "GlazeController", GLAZE_PATHS);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The model units name each accessor by what PHP does with it (`ACCESSOR_MODELS`), and the Go
/// models have no field for a column an accessor or a mutator computes.
#[test]
fn a_model_names_its_accessors_by_what_php_does_with_them_on_go() {
    let out = outputs("events-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let bad = accessor_models(&report);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    let quillon = &out["models/quillon.go"];
    assert!(
        !quillon.contains("motto") && !quillon.contains("crest"),
        "{quillon}"
    );
    assert!(quillon.contains(r#"`db:"gloss"`"#), "{quillon}");
    let finial = &out["models/finial.go"];
    assert!(!finial.contains("gloss"), "{finial}");
}

/// bridge-app's `OrderController@conceal` on Go: `makeHiddenIf()` is Eloquent's, not the
/// package's, so it isn't a bridge call to the package; it answers 501 naming the call.
#[test]
fn an_eloquent_call_on_a_model_with_a_package_trait_isn_t_a_package_call_on_go() {
    let out = outputs("bridge-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let units = report["units"].as_array().unwrap();
    let gaps = unit_gaps(
        units,
        "handler:App\\Http\\Controllers\\OrderController@conceal",
    );
    assert!(
        gaps.iter().any(|g| g["construct"]
            .as_str()
            .is_some_and(|c| c.contains("makeHiddenIf"))),
        "{gaps:?}"
    );
    assert!(gaps.iter().all(|g| g["bridge"].is_null()), "{gaps:?}");
}

type UncastRow = (String, String, String, String, Vec<String>);

/// cognate-gen's rows of time and `date` columns without a date cast
/// (tests/fixtures/uncast-time-paths.json, its generate.rs reads them too), on the Go target:
/// `text` rows write or compare text through `php.UncastTimeText` / `php.OptUncastTimeText` (the
/// Go app's driver is compiled in).
fn uncast_time_paths() -> Vec<UncastRow> {
    serde_json::from_str(include_str!(
        "../../cognate-gen/tests/fixtures/uncast-time-paths.json"
    ))
    .unwrap()
}

/// The runtime gap of text written to (or compared with) a time column without a date cast.
const UNCAST_TEXT_GAP: &str =
    "text for a time column without a date cast in a form the time table doesn't prove";

/// cognate-gen's `time_columns_without_a_date_cast_answer_501_where_php_shows_the_text` on the
/// Go target: every use of the value of a time or `date` column without a date cast answers 501
/// naming the column, text is written or compared only through the table-proven op, and a
/// column model:show didn't report takes the model's own literal `datetime` cast only when
/// nothing else can change it.
#[test]
fn time_columns_without_a_date_cast_answer_501_where_php_shows_the_text() {
    let rows = uncast_time_paths();
    assert!(rows.len() > 30, "{} rows", rows.len());
    let mut bad: Vec<String> = Vec::new();
    let mut outs: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for (fixture, controller, method, want, words) in &rows {
        let out = outs
            .entry(fixture.clone())
            .or_insert_with(|| outputs(fixture));
        let file = format!(
            "handlers/{}_controller.go",
            cognate_gen::names::snake(controller)
        );
        let src = &out[&file];
        let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
        let id = format!("handler:App\\Http\\Controllers\\{controller}Controller@{method}");
        let u = report["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == id.as_str())
            .unwrap_or_else(|| panic!("{id}"));
        let from = format!(
            "func {controller}Controller{}{}(",
            method[..1].to_uppercase(),
            &method[1..]
        );
        let at = src.find(&from).unwrap_or_else(|| panic!("{from}"));
        let body = &src[at..at + src[at..].find("\n}\n").unwrap()];
        let status = u["status"].as_str().unwrap_or("");
        let stub = body.contains("php.NotTranslated()");
        let gaps: Vec<&serde_json::Value> = u["gaps"].as_array().into_iter().flatten().collect();
        let constructs: Vec<&str> = gaps
            .iter()
            .filter_map(|g| g["construct"].as_str())
            .collect();
        let text = gaps
            .iter()
            .map(|g| {
                format!(
                    "{} | {}",
                    g["construct"].as_str().unwrap_or(""),
                    g["evidence"].as_str().unwrap_or("")
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let missing: Vec<&String> = words
            .iter()
            .filter(|w| !text.contains(w.as_str()))
            .collect();
        let row = format!("{fixture} {controller}Controller@{method}");
        match want.as_str() {
            "exact" if status != "generated" || stub || !gaps.is_empty() => {
                bad.push(format!("{row}: {status}, want translated: {text}"))
            }
            "text" => {
                let call = if words[0].starts_with("opt_") {
                    "php.OptUncastTimeText("
                } else {
                    "php.UncastTimeText("
                };
                if stub
                    || !body.contains(call)
                    || constructs.is_empty()
                    || constructs.iter().any(|g| *g != UNCAST_TEXT_GAP)
                {
                    bad.push(format!(
                        "{row}: {status}, want translated with {call} and the text's runtime gap only: {text}"
                    ));
                }
            }
            "501" | "left" if status != "partial" || !stub || !missing.is_empty() => bad.push(
                format!("{row}: {status}, want a 501 naming {missing:?}: {text}"),
            ),
            "left" if text.contains("cast status") || text.contains("without a date cast") => bad
                .push(format!(
                    "{row}: the left-out column reached the cast rule: {text}"
                )),
            _ => {}
        }
    }
    assert!(
        bad.is_empty(),
        "{} of {} paths:\n{}",
        bad.len(),
        rows.len(),
        bad.join("\n")
    );
}
