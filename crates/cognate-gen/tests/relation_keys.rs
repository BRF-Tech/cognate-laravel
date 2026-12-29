//! A relation is generated on the keys PHP joins on, or it isn't modelled and what reads it
//! answers 501 (`common/relation_app.rs`, a synthetic app written to a temporary directory).

#[path = "common/relation_app.rs"]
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
        package: Some("relations-fixture-rust".to_owned()),
        cognate: cognate_gen::ir::CognateDep::default(),
        decisions: None,
        php_session: false,
        untranslated: cognate_gen::Untranslated::Stub,
        php: None,
        diff: None,
    };
    cognate_gen::generate(&options).expect("generate")
}

#[test]
fn a_relation_joins_on_phps_keys_or_answers_501() {
    let report = serde_json::to_value(&generated().report).unwrap();
    relation_app::check(&relation_app::rows(&report), true);
}

#[test]
fn the_models_name_phps_key_columns() {
    let generated = generated();
    let model = |name: &str| {
        let path = format!("src/models/{name}.rs");
        generated
            .files
            .iter()
            .find(|f| f.path == path)
            .map(|f| f.contents.clone())
    };
    let post = model("post").expect("post");
    for line in [
        "#[belongs_to(foreign_key = \"author_code\", owner_key = \"code\")]\n    pub writer:",
        "#[belongs_to(foreign_key = \"author_code\", owner_key = \"code\")]\n    pub signer:",
        "#[belongs_to_many]\n    pub tags:",
        "#[belongs_to_many]\n    pub spelled:",
    ] {
        assert!(post.contains(line), "{line}\n{post}");
    }
    for gone in ["editor:", "helped:", "labels:", "ghosts:"] {
        assert!(!post.contains(gone), "{gone}\n{post}");
    }
    let slat = model("slat").expect("slat");
    let bin = "#[belongs_to(foreign_key = \"bin_code\", owner_key = \"code\")]\n    pub bin:";
    assert!(slat.contains(bin), "{slat}");
    let author = model("author").expect("author");
    assert!(author.contains("#[morph_many(Mark::markable)]"), "{author}");
    // The child has no field for these morphs, so no attribute may name one.
    for child in ["Pin::", "Seal::"] {
        assert!(!author.contains(child), "{author}");
    }
    // A composite key without `id`: PHP keeps the model.
    assert_eq!(model("seat"), None);
}
