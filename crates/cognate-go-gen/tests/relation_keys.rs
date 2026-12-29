//! A relation is generated on the keys PHP joins on, or it isn't modelled and what reads it
//! answers 501: the Go side of cognate-gen's `tests/relation_keys.rs`, on the same synthetic app.

#[path = "../../cognate-gen/tests/common/relation_app.rs"]
mod relation_app;

use cognate_gen::{Options, SchemaSource};

fn generated() -> cognate_gen::Generated {
    let dir = tempfile::tempdir().unwrap();
    relation_app::write(dir.path());
    let options = Options {
        app_dir: dir.path().join("app"),
        php_facts: dir.path().join("php-facts.json"),
        audit: None,
        schema: SchemaSource::File(dir.path().join("schema.json")),
        package: Some("relations-fixture-go".to_owned()),
        cognate: cognate_gen::ir::CognateDep::default(),
        decisions: None,
        php_session: false,
        untranslated: cognate_gen::Untranslated::Stub,
        php: None,
        diff: None,
    };
    let (facts, db) = cognate_gen::load(&options).expect("load");
    let analysis = cognate_gen::analyze(&options, facts, db).expect("analyze");
    cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo02::new(None))
}

#[test]
fn a_relation_joins_on_phps_keys_or_answers_501_on_go() {
    let report = serde_json::to_value(&generated().report).unwrap();
    relation_app::check(&relation_app::rows(&report), false);
}

#[test]
fn the_go_models_name_phps_key_columns() {
    let generated = generated();
    let model = |name: &str| {
        let path = format!("models/{name}.go");
        generated
            .files
            .iter()
            .find(|f| f.path == path)
            .map(|f| f.contents.clone())
    };
    let post = model("post").expect("post");
    let tag = "`model:\"belongs_to,foreign_key=author_code,owner_key=code\"`";
    assert_eq!(post.matches(tag).count(), 2, "{post}");
    let slat = model("slat").expect("slat");
    assert!(
        slat.contains("`model:\"belongs_to,foreign_key=bin_code,owner_key=code\"`"),
        "{slat}"
    );
    // A composite key without `id`: PHP keeps the model.
    assert_eq!(model("seat"), None);
}
