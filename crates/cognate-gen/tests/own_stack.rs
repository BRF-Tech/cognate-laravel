//! How deep the app's PHP nests doesn't depend on the stack of the thread that calls the
//! generator (`src/own_stack.rs`).

use std::path::Path;

use cognate_gen::{Options, SchemaSource};

#[path = "common/deep_expression.rs"]
mod deep_expression;

#[test]
fn a_deep_expression_is_translated_whatever_the_callers_stack() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/translate-app");
    let dir = tempfile::tempdir().unwrap();
    let options = Options {
        app_dir: deep_expression::write(&fixture, dir.path()),
        php_facts: fixture.join("php-facts.json"),
        audit: None,
        schema: SchemaSource::File(fixture.join("schema.json")),
        package: Some("deep-rust".to_owned()),
        cognate: cognate_gen::ir::CognateDep::default(),
        decisions: None,
        php_session: false,
        untranslated: cognate_gen::Untranslated::Stub,
        php: None,
        diff: None,
    };
    let caller = std::thread::Builder::new().stack_size(512 * 1024);
    let generated = caller
        .spawn(move || cognate_gen::generate(&options).unwrap())
        .unwrap()
        .join()
        .unwrap();
    let handler = generated
        .files
        .iter()
        .find(|f| f.path == "src/http/handlers/post_controller.rs")
        .unwrap();
    assert_eq!(
        handler.contents.matches(".to_ascii_uppercase()").count(),
        deep_expression::DEPTH
    );
}
