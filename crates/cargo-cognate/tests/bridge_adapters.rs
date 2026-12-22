use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::json;

fn go_report() -> serde_json::Value {
    json!({
        "schema": "cognate.generate/2",
        "target": {"id": "laravel-go", "version": "go.laravel.com v0.4.0"},
        "summary": {"units": 2},
        "bridge": {"wired": {"adapter_call": 0, "http_forward": 1}},
        "units": [
            {"kind": "handler", "id": "handler:a", "status": "partial",
             "gaps": [{"bridge": "adapter_call"}]},
            {"kind": "route", "id": "route:b", "status": "generated",
             "bridged": [{"strategy": "http_forward"}]}
        ]
    })
}

struct Fixture(PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn fixture(name: &str) -> Fixture {
    let tmp = Path::new(env!("CARGO_TARGET_TMPDIR"));
    fs::create_dir_all(tmp).unwrap();
    let dir = tmp.join(format!("{name}-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::create_dir(dir.join("cognate")).unwrap();
    Fixture(dir)
}

fn run(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_cargo-cognate"))
        .current_dir(dir)
        .args(["bridge", "adapters", "--out", "adapters"])
        .args(args)
        .output()
        .unwrap()
}

const MANIFEST: &str = "cognate/bridge-adapters.json";
const GENERATE: &[&str] = &["--manifest", MANIFEST];
const CHECK: &[&str] = &["--manifest", MANIFEST, "--host", "php", "--check"];

#[test]
fn skips_only_the_missing_standard_php_manifest() {
    let fixture = fixture("missing-adapters");
    let dir = &fixture.0;
    let report = dir.join("cognate/report.json");
    let out = dir.join("adapters");
    let valid = go_report();
    assert_eq!(run(dir, &[]).status.code(), Some(2));
    assert_eq!(run(dir, GENERATE).status.code(), Some(1));

    fs::write(&report, valid.to_string()).unwrap();
    for args in [GENERATE, CHECK] {
        let reply = run(dir, args);
        assert!(reply.status.success());
        assert!(reply.stderr.is_empty());
        assert_eq!(
            reply.stdout.as_slice(),
            b"The generated Go app makes no PHP adapter calls, so no files were written.\n"
        );
    }
    let go = run(dir, &["--manifest", MANIFEST, "--host", "go"]);
    assert_eq!(go.status.code(), Some(1));
    fs::create_dir(dir.join("other")).unwrap();
    fs::copy(&report, dir.join("other/report.json")).unwrap();
    for path in ["cognate/other.json", "other/bridge-adapters.json"] {
        let wrong = run(dir, &["--manifest", path]);
        assert_eq!(wrong.status.code(), Some(1));
    }
    assert!(!out.exists());
}

#[test]
fn incomplete_or_contradictory_evidence_fails() {
    let fixture = fixture("adapter-report");
    let dir = &fixture.0;
    let valid = go_report();
    let report = dir.join("cognate/report.json");
    let out = dir.join("adapters");
    for (field, value) in [
        ("/schema", json!("cognate.generate/1")),
        ("/target/id", json!("laravel-rust")),
        ("/target/version", json!("")),
        ("/summary/units", json!(1)),
        ("/bridge/wired", json!([0, 1, 0, 0])),
        ("/target", json!(["laravel-go", "0.4.0"])),
        ("/summary", json!([2])),
        ("/bridge", json!([{"adapter_call": 0, "http_forward": 1}])),
        ("/units/0", json!(["handler", "handler:a", "partial", []])),
        ("/units/1/bridged/0", json!(["http_forward"])),
        ("/units/0/status", json!("unknown")),
        ("/bridge/wired", json!({"http_forward": 1})),
        ("/bridge/wired/adapter_call", json!(1)),
        ("/bridge/wired/adapter_call", json!("0")),
        ("/bridge/wired/http_forward", json!(2)),
        ("/units", json!(null)),
        ("/units/1/bridged", json!(null)),
        ("/units/1/bridged/0/strategy", json!("adapter_call")),
    ] {
        let mut bad = valid.clone();
        *bad.pointer_mut(field).unwrap() = value;
        fs::write(&report, bad.to_string()).unwrap();
        assert_eq!(run(dir, GENERATE).status.code(), Some(1), "{field}");
    }
    let duplicate = valid.to_string().replace(
        r#""adapter_call":0"#,
        r#""adapter_call":1,"adapter_call":0"#,
    );
    assert_ne!(duplicate, valid.to_string());
    for text in ["{", &duplicate] {
        fs::write(&report, text).unwrap();
        assert_eq!(run(dir, GENERATE).status.code(), Some(1));
    }
    assert!(!out.exists());
}

#[test]
fn stale_services_fail_check_and_existing_manifests_take_precedence() {
    let fixture = fixture("adapter-files");
    let dir = &fixture.0;
    let report = dir.join("cognate/report.json");
    let out = dir.join("adapters");
    let services = out.join("services.php");
    fs::write(&report, go_report().to_string()).unwrap();
    fs::create_dir(&out).unwrap();
    fs::write(&services, "old").unwrap();
    assert_eq!(run(dir, CHECK).status.code(), Some(1));
    assert!(run(dir, GENERATE).status.success());
    assert_eq!(fs::read_to_string(&services).unwrap(), "old");

    let file = dir.join(MANIFEST);
    #[cfg(unix)]
    let file = {
        std::os::unix::fs::symlink("source.json", &file).unwrap();
        assert_eq!(run(dir, GENERATE).status.code(), Some(1));
        file.with_file_name("source.json")
    };
    fs::write(&file, "{").unwrap();
    assert_eq!(run(dir, GENERATE).status.code(), Some(1));
    fs::write(&report, "{").unwrap();
    fs::write(
        file,
        r#"{"format":"cognate.bridge-adapters/1","namespace":"App","adapters":[]}"#,
    )
    .unwrap();
    assert!(run(dir, GENERATE).status.success());
    assert!(run(dir, CHECK).status.success());
    assert_ne!(fs::read_to_string(services).unwrap(), "old");
}
