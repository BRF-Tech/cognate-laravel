//! A build-level guard of the generated models' stamps, run on its own (`#[ignore]`: it builds a
//! scratch crate against laravel-rust): `cargo test -p cognate-gen --test stamp_guard -- --ignored`,
//! `COGNATE_STAMP_GUARD_LARAVEL_RUST` selects a release or `target` (the generator pin by default).
//!
//! The generated models declare `created_at` and `updated_at` as raw identifiers
//! (`pub r#created_at: Option<DbTime>`) of the app's column time (`DbTime`, src/clock.rs).
//! laravel-rust's `#[model]` derive recognises a stamp by the field identifier's text and stamps it
//! from its own clock as a `Timestamp`, which binds the UTC instant where PHP writes the app zone's
//! wall clock; the raw identifier's text doesn't match, so the derive leaves the stamps to the
//! generated code, which sets them on every write (tests/generate.rs,
//! `every_write_of_a_stamped_model_sets_its_stamps`). This test pins both halves on the pinned
//! laravel-rust version: the raw form builds, and the plain form doesn't (the derive's stamp needs
//! `From<Timestamp>`, which the column time doesn't have). If a laravel-rust version recognised the
//! raw form, the stamp would need `From<Timestamp>` there too and the raw build would fail.

use cognate_gen::target::{Target, default_target};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The lines around the column time's code in the template's src/clock.rs. The code between them
/// is compiled unchanged for the generated target. Older releases use a different row type.
const BEGIN: &str = "// --- The column time (`DbTime`): begin.\n";
const END: &str = "// --- The column time (`DbTime`): end.\n";
/// The template's src/php.rs function that writes a column time in JSON.
const TIME_JSON: &str = "pub fn time_json(";
/// The template's src/php.rs constants that name a 501 of a time column.
const GAPS: [&str; 2] = [
    "pub(crate) const DATE_BC_GAP: &str =",
    "pub(crate) const TIME_TEXT_GAP: &str =",
];

fn write(dir: &Path, rel: &str, text: &str) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A model with one stamp field declared as `field` (`created_at` or `r#created_at`).
fn bin(field: &str) -> String {
    format!(
        r#"mod php {{
    pub fn not_translated(message: impl Into<String>) -> laravel::Error {{
        let message: String = message.into();
        panic!("{{message}}")
    }}

    use serde_json::Value;
    include!("../../time_json.rs");
}}

mod clock {{
    #![allow(dead_code)]
    use laravel::time::Timestamp;
    use laravel::time::tz::TimeZone;

    pub fn timezone() -> &'static TimeZone {{
        static ZONE: std::sync::OnceLock<TimeZone> = std::sync::OnceLock::new();
        ZONE.get_or_init(|| TimeZone::UTC)
    }}

    pub fn out_of_range() -> laravel::Error {{
        crate::php::not_translated("date out of range")
    }}

    include!("../../db_time.rs");
}}

use clock::DbTime;

#[laravel::model::model(table = "guards")]
pub struct Guard {{
    pub id: i64,
    pub {field}: Option<DbTime>,
}}

fn main() {{
    println!("{{}}", std::mem::size_of::<Guard>());
}}
"#
    )
}

fn cargo_check(dir: &Path, name: &str) -> (bool, String) {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let out = Command::new(cargo)
        .args(["check", "--quiet", "--bin", name, "--manifest-path"])
        .arg(dir.join("Cargo.toml"))
        .env("CARGO_TARGET_DIR", dir.join("target"))
        .env_remove("RUSTFLAGS")
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
#[ignore = "builds a scratch crate against laravel-rust; run with --ignored"]
fn a_stamp_builds_only_as_a_raw_identifier() {
    let active = default_target().version();
    let requested = std::env::var("COGNATE_STAMP_GUARD_LARAVEL_RUST");
    let version = match requested.as_deref() {
        Ok("target") | Err(std::env::VarError::NotPresent) => active,
        Ok(version) => version,
        Err(error) => panic!("invalid stamp guard version: {error}"),
    };
    assert!(
        !version.is_empty() && version.chars().all(|c| c.is_ascii_digit() || c == '.'),
        "{version}"
    );
    println!("Checking model stamps against laravel-rust {version}");
    let template = include_str!("../templates/laravel-rust/clock.rs");
    let start = template.find(BEGIN).expect("the column time's begin line") + BEGIN.len();
    let len = template[start..]
        .find(END)
        .expect("the column time's end line");
    let section = &template[start..start + len];
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("stamp-guard-{version}"));
    write(
        &dir,
        "Cargo.toml",
        &format!(
            "[package]\nname = \"stamp-guard\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n[workspace]\n\n[[bin]]\nname = \"raw\"\npath = \"src/bin/raw.rs\"\n\n[[bin]]\nname = \"plain\"\npath = \"src/bin/plain.rs\"\n\n[dependencies]\nlaravel-rust = {{ version = \"={version}\", default-features = false, features = [\"database-sqlite\"] }}\nserde = {{ version = \"1\", features = [\"derive\"] }}\nserde_json = \"1\"\ntokio = {{ version = \"1\", default-features = false, features = [\"rt\"] }}\n"
        ),
    );
    if matches!(version, "0.1.5" | "0.2.0") {
        // Keep the historical derives under test. Adapt only Decode's row parameter.
        assert_ne!(version, active, "must check the exact target template");
        const ROW: &str = "fn decode(row: &laravel::db::Row,";
        const ANY_ROW: &str = "fn decode(row: &laravel::db::AnyRow,";
        assert_eq!(section.matches(ROW).count(), 1);
        write(&dir, "db_time.rs", &section.replace(ROW, ANY_ROW));
    } else {
        write(&dir, "db_time.rs", section);
    }
    let php = include_str!("../templates/laravel-rust/php.rs");
    let start = php.find(TIME_JSON).expect("php.rs writes a time in JSON");
    let len = php[start..].find("\n}\n").expect("the function's end") + "\n}\n".len();
    let mut code = String::new();
    for gap in GAPS {
        let at = php.find(gap).expect("php.rs names the 501");
        let end = php[at..].find(";\n").expect("the constant's end") + ";\n".len();
        code.push_str(&php[at..at + end]);
    }
    code.push_str(&php[start..start + len]);
    write(&dir, "time_json.rs", &code);
    write(&dir, "src/bin/raw.rs", &bin("r#created_at"));
    write(&dir, "src/bin/plain.rs", &bin("created_at"));

    let (ok, stderr) = cargo_check(&dir, "raw");
    assert!(
        ok,
        "the raw form must build on laravel-rust {version}:\n{stderr}"
    );
    let (ok, stderr) = cargo_check(&dir, "plain");
    assert!(
        !ok,
        "the plain form built on laravel-rust {version}: the derive no longer needs From<Timestamp> for a stamp; check that it doesn't stamp `r#created_at` either"
    );
    assert!(
        stderr.contains("E0277")
            && stderr.contains("From<")
            && stderr.contains("Timestamp")
            && stderr.contains("DbTime"),
        "the plain form failed for another reason on laravel-rust {version}:\n{stderr}"
    );
}
