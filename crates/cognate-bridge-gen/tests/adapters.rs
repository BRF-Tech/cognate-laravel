//! `adapter_call`: the PHP adapters generated from a manifest must match the golden files byte for
//! byte, and the generator must refuse what its grammar doesn't allow.
//!
//! After a deliberate change to the generator, write the golden files again:
//! `COGNATE_UPDATE_GOLDEN=1 cargo test -p cognate-bridge-gen --test adapters`.

use std::path::PathBuf;

use cognate_bridge_gen::generate_adapters;
use serde_json::{Value, json};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn check(manifest: &str, golden: &str) {
    let manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(fixture(manifest)).unwrap()).unwrap();
    let files = generate_adapters(&manifest).unwrap();
    let directory = fixture(golden);

    if std::env::var_os("COGNATE_UPDATE_GOLDEN").is_some() {
        std::fs::create_dir_all(&directory).unwrap();
        for file in &files {
            std::fs::write(directory.join(&file.name), &file.content).unwrap();
        }
        return;
    }
    for file in &files {
        let golden = std::fs::read_to_string(directory.join(&file.name))
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert!(
            golden == file.content,
            "{} changed; if that's intended, run COGNATE_UPDATE_GOLDEN=1 cargo test -p cognate-bridge-gen --test adapters\n{}",
            file.name,
            file.content
        );
    }
    let mut names: Vec<_> = std::fs::read_dir(&directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    let mut expected: Vec<_> = files.iter().map(|file| file.name.clone()).collect();
    expected.sort();
    assert_eq!(names, expected, "the golden directory has stale files");
}

#[test]
fn the_fixture_matches_the_golden_files() {
    check("adapters.json", "adapters");
}

#[test]
fn the_example_matches_its_generated_adapters() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/medialibrary/cognate/bridge-adapters.json");
    let manifest: Value =
        serde_json::from_str(&std::fs::read_to_string(manifest).unwrap()).unwrap();
    let files = generate_adapters(&manifest).unwrap();
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/medialibrary/php/app/Cognate/Adapters");
    if std::env::var_os("COGNATE_UPDATE_GOLDEN").is_some() {
        std::fs::create_dir_all(&directory).unwrap();
        for file in &files {
            std::fs::write(directory.join(&file.name), &file.content).unwrap();
        }
        return;
    }
    for file in &files {
        let current = std::fs::read_to_string(directory.join(&file.name))
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert!(current == file.content, "{} is stale", file.name);
    }
}

fn adapter(method: Value) -> Value {
    json!({
        "format": "cognate.bridge-adapters/1",
        "namespace": "App\\Cognate\\Adapters",
        "adapters": [{ "service": "pkg", "class": "PkgAdapter", "methods": [method] }]
    })
}

fn refused(method: Value) -> String {
    generate_adapters(&adapter(method))
        .expect_err("the manifest must be refused")
        .to_string()
}

#[test]
fn the_grammar_refuses_what_it_does_not_have() {
    let call = json!({ "on": { "param": "post" }, "chain": [{ "method": "touch" }] });
    let post = json!([{ "name": "post", "type": "App\\Models\\Post" }]);

    let error = refused(
        json!({ "name": "run", "call": { "on": { "function": "system", "args": [{ "value": "id" }] } } }),
    );
    assert!(error.contains("never called"), "{error}");
    let error = refused(json!({ "name": "run", "call": { "on": { "function": "\\exec" } } }));
    assert!(error.contains("never called"), "{error}");
    let error = refused(json!({ "name": "run", "call": { "on": { "function": "a b" } } }));
    assert!(error.contains("isn't a function name"), "{error}");

    let error = refused(
        json!({ "name": "run", "params": post, "call": { "on": { "param": "other" }, "chain": [{ "method": "touch" }] } }),
    );
    assert!(
        error.contains("isn't one of the method's parameters"),
        "{error}"
    );
    let error = refused(
        json!({ "name": "run", "params": post, "call": { "on": { "param": "post" }, "chain": [{ "method": "__destruct" }] } }),
    );
    assert!(error.contains("isn't a method name"), "{error}");
    let error = refused(
        json!({ "name": "run", "params": post, "call": { "on": { "param": "post" }, "chain": [{ "method": "a(); evil" }] } }),
    );
    assert!(error.contains("isn't a method name"), "{error}");
    let error = refused(
        json!({ "name": "run", "params": post, "call": { "on": { "param": "post" }, "chain": [{ "method": "touch", "args": [{ "value": [1] }] }] } }),
    );
    assert!(error.contains("a literal is"), "{error}");
    let error = refused(
        json!({ "name": "run", "params": post, "call": { "on": { "class": "App\\Models\\Post" } } }),
    );
    assert!(error.contains("static method"), "{error}");
    let error = refused(
        json!({ "name": "run", "params": [{ "name": "x", "type": "mixed" }], "call": call }),
    );
    assert!(error.contains("isn't a type"), "{error}");
    let error = refused(
        json!({ "name": "run", "params": [{ "name": "x", "type": "string", "default": "a" }, { "name": "post", "type": "App\\Models\\Post" }], "call": call }),
    );
    assert!(error.contains("can't follow"), "{error}");
    let error = refused(json!({ "name": "__construct", "params": post, "call": call }));
    assert!(error.contains("isn't a method name"), "{error}");
    let error = refused(
        json!({ "name": "run", "params": post, "call": { "on": { "param": "post" }, "chain": [{ "method": "touch", "args": [{ "param": "post", "named": "a" }, { "value": 1 }] }] } }),
    );
    assert!(error.contains("positional argument"), "{error}");
    let error = refused(
        json!({ "name": "run", "params": post, "call": call, "returns": { "kind": "fields", "class": "PkgAdapter", "fields": [{ "name": "id", "type": "int" }] } }),
    );
    assert!(error.contains("adapter's own"), "{error}");
    let error = refused(
        json!({ "name": "run", "params": post, "call": call, "returns": { "kind": "fields", "class": "R", "fields": [{ "name": "id", "type": "App\\Models\\Post" }] } }),
    );
    assert!(error.contains("a field is"), "{error}");

    let bad_format = json!({ "format": "other", "namespace": "App", "adapters": [] });
    assert!(generate_adapters(&bad_format).is_err());
    let bad_namespace =
        json!({ "format": "cognate.bridge-adapters/1", "namespace": "App\\class", "adapters": [] });
    assert!(generate_adapters(&bad_namespace).is_err());
}

#[test]
fn a_v2_manifest_writes_only_its_php_hosted_adapters() {
    let php = json!({ "service": "clock", "class": "ClockAdapter", "host": "php", "methods": [{ "name": "now", "call": { "on": { "function": "now" } }, "returns": { "kind": "value", "type": "string" } }] });
    let go = json!({
        "service": "textkit",
        "host": "go",
        "package": { "module": "example.com/textkit", "version": "v1.0.0" },
        "imports": { "textkit": "example.com/textkit" },
        "methods": [{ "name": "shout", "params": [{ "name": "text", "type": "string" }], "call": { "function": "textkit.Shout", "args": [{ "param": "text" }] }, "returns": { "kind": "value", "type": "string" } }],
    });
    let manifest = json!({ "format": "cognate.bridge-adapters/2", "namespace": "App\\Cognate\\Adapters", "adapters": [php, go] });
    let files = generate_adapters(&manifest).unwrap();
    let names: Vec<&str> = files.iter().map(|file| file.name.as_str()).collect();
    assert_eq!(names, ["ClockAdapter.php", "services.php"]);
    assert!(files[0].content.contains("(cognate.bridge-adapters/2)"));
    assert!(!files[1].content.contains("Textkit"));

    let go_only = json!({ "format": "cognate.bridge-adapters/2", "adapters": [manifest["adapters"][1].clone()] });
    let error = generate_adapters(&go_only).unwrap_err().to_string();
    assert!(error.contains("no PHP-hosted adapters"), "{error}");
}
