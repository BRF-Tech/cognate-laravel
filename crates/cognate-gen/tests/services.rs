//! The services' equivalence test: the generator translates the fixture app's services
//! (`tests/fixtures/services-app`), the translation is compiled with the PHP-semantics runtime and
//! the generated driver, and it runs `cases.json`. Its output must equal, byte for byte,
//! `expected.jsonl`, which is what PHP itself prints for the same cases
//! (`templates/php/service-driver.php`). When `php` is installed the PHP side is run too and
//! must print the same bytes; `COGNATE_BLESS=1` rewrites `expected.jsonl` from PHP (never from
//! Rust).
//!
//! The Rust side is built with `rustc` alone (the translation needs nothing but `std`), into a
//! temporary directory.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use cognate_gen::{Options, SchemaSource};

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/services-app")
}

fn generated() -> cognate_gen::Generated {
    let f = fixture();
    cognate_gen::generate(&Options {
        app_dir: f.join("app"),
        php_facts: f.join("php-facts.json"),
        audit: None,
        schema: SchemaSource::File(f.join("schema.json")),
        package: Some("services-fixture-rust".to_owned()),
        cognate: cognate_gen::ir::CognateDep::Path("../../../../cognate".to_owned()),
        decisions: None,
        php_session: false,
        untranslated: cognate_gen::Untranslated::Stub,
        php: None,
        diff: None,
    })
    .expect("generate")
}

fn run(cmd: &mut Command, input: &[u8]) -> Vec<u8> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("spawn");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(input)
        .expect("write cases");
    let out = child.wait_with_output().expect("wait");
    assert!(out.status.success(), "{cmd:?} failed");
    out.stdout
}

/// Builds the translated services with the generated driver as one `rustc` crate.
fn build_driver(dir: &Path) -> PathBuf {
    let g = generated();
    let src = dir.join("src");
    std::fs::create_dir_all(src.join("services")).unwrap();
    for f in &g.files {
        if matches!(
            f.path.as_str(),
            "src/php_rt.rs" | "src/php_round.rs" | "src/php_version.rs"
        ) || f.path.starts_with("src/services/")
        {
            std::fs::write(dir.join(&f.path), &f.contents).unwrap();
        }
    }
    std::fs::write(
        src.join("main.rs"),
        "mod php_round;\nmod php_rt;\nmod php_version;\nmod services;\n\nuse std::io::{Read, Write};\n\nfn main() {\n    let mut input = Vec::new();\n    std::io::stdin().read_to_end(&mut input).unwrap();\n    let out = php_rt::run(&services::Api, &input);\n    std::io::stdout().write_all(&out).unwrap();\n}\n",
    )
    .unwrap();
    let exe = dir.join(if cfg!(windows) {
        "driver.exe"
    } else {
        "driver"
    });
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_owned());
    let status = Command::new(rustc)
        .args([
            "--edition",
            "2024",
            "-O",
            "--crate-name",
            "driver",
            "-A",
            "dead_code",
            "-o",
        ])
        .arg(&exe)
        .arg(src.join("main.rs"))
        .status()
        .expect("rustc");
    assert!(status.success(), "the translated services don't compile");
    exe
}

fn php_available() -> bool {
    Command::new("php")
        .arg("-v")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// `Tally\Abacus` carries `#[Scoped]`, an attribute the generator doesn't read: nothing of the
/// class is translated, its gaps being the attribute's and those of its methods pointing at it.
const ATTRIBUTED_SERVICE: &str = "service:App\\Services\\Tally\\Abacus";

/// The gaps `ATTRIBUTED_SERVICE` has: (construct, words its evidence gives).
const ATTRIBUTED_SERVICE_GAPS: &[(&str, &str)] = &[
    (
        "attribute the generator doesn't read",
        "attribute `Illuminate\\Container\\Attributes\\Scoped`",
    ),
    (
        "method of a class with an attribute the generator doesn't read",
        "`App\\Services\\Tally\\Abacus` (the class's gaps name it)",
    ),
];

#[test]
fn the_services_are_translated_in_full() {
    let g = generated();
    let services: Vec<_> = g
        .report
        .units
        .iter()
        .filter(|u| u.kind == cognate_gen::report::Kind::Service)
        .collect();
    assert!(services.len() >= 8, "{} service units", services.len());
    assert!(
        services.iter().any(|u| u.id == ATTRIBUTED_SERVICE),
        "no {ATTRIBUTED_SERVICE}"
    );
    for u in services {
        if u.id == ATTRIBUTED_SERVICE {
            let gaps: Vec<(&str, &str)> = u
                .gaps
                .iter()
                .map(|g| (g.construct.as_str(), g.evidence.as_str()))
                .collect();
            let fits = gaps.len() == ATTRIBUTED_SERVICE_GAPS.len()
                && gaps
                    .iter()
                    .zip(ATTRIBUTED_SERVICE_GAPS)
                    .all(|((c, e), (wc, we))| c == wc && e.contains(we));
            assert!(fits, "{}: {gaps:?}", u.id);
            continue;
        }
        assert!(u.gaps.is_empty(), "{}: {:?}", u.id, u.gaps);
    }
}

#[test]
fn rust_and_php_print_the_same_bytes() {
    let cases = std::fs::read(fixture().join("cases.json")).unwrap();
    let expected_path = fixture().join("expected.jsonl");
    if php_available() {
        let driver =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("templates/php/service-driver.php");
        let php = run(
            Command::new("php").arg(&driver).arg(fixture().join("app")),
            &cases,
        );
        if std::env::var_os("COGNATE_BLESS").is_some() {
            std::fs::write(&expected_path, &php).unwrap();
        }
        let expected = std::fs::read(&expected_path).expect("expected.jsonl");
        assert_eq!(
            String::from_utf8_lossy(&php),
            String::from_utf8_lossy(&expected),
            "PHP's output differs from expected.jsonl (COGNATE_BLESS=1 rewrites it from PHP)"
        );
    } else {
        eprintln!("php isn't installed: comparing the translation with expected.jsonl only");
    }
    let expected = std::fs::read(&expected_path).expect("expected.jsonl");
    let dir = tempfile::tempdir().unwrap();
    let exe = build_driver(dir.path());
    let rust = run(&mut Command::new(exe), &cases);
    let (rust, expected) = (
        String::from_utf8_lossy(&rust).into_owned(),
        String::from_utf8_lossy(&expected).into_owned(),
    );
    for (r, e) in rust.lines().zip(expected.lines()) {
        assert_eq!(r, e, "the translation differs from PHP");
    }
    assert_eq!(rust.lines().count(), expected.lines().count());
}
