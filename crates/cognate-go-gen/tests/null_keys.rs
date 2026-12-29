//! The query of a has-many relation by the parent's own key column, which may hold a null, for each
//! type of the column on PostgreSQL: Laravel asks for a foreign key that isn't null too, so a null
//! key finds no row. A type the generators don't read is refused by name.

use std::path::Path;

use cognate_gen::{Options, SchemaSource};
use cognate_go_gen::LaravelGo;
use serde_json::Value;

/// Each object in `v` that has `name` as its name or its class.
fn each(v: &mut Value, name: &str, f: &mut dyn FnMut(&mut Value)) {
    let found = ["name", "class"].iter().any(|k| v[*k] == name);
    if found {
        return f(v);
    }
    match v {
        Value::Array(all) => all.iter_mut().for_each(|v| each(v, name, f)),
        Value::Object(all) => all.values_mut().for_each(|v| each(v, name, f)),
        _ => {}
    }
}

#[test]
fn a_relation_by_a_key_that_may_be_null_finds_no_row_by_a_null() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../cognate-gen/tests/fixtures/tenant-app");
    let read = |name: &str| -> Value {
        serde_json::from_slice(&std::fs::read(fixture.join(name)).unwrap()).unwrap()
    };
    let mut bad = Vec::new();
    for (ty, translated) in [
        ("character varying(255)", true),
        ("bigint", true),
        ("integer", true),
        ("uuid", false),
    ] {
        for nullable in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let (mut schema, mut facts) = (read("schema.json"), read("php-facts.json"));
            let mut set = |column: &mut Value| {
                column["type"] = ty.into();
                column["nullable"] = nullable.into();
            };
            each(&mut schema, "key_index", &mut |t| {
                each(&mut t["columns"], "tenant_id", &mut set);
            });
            for class in [r"App\Models\KeyIndex", r"App\Models\KeyOwner"] {
                each(&mut facts["laravel"]["models"], class, &mut |m| {
                    each(&mut m["raw"]["attributes"], "tenant_id", &mut set);
                });
            }
            let path = |name: &str, v: &Value| {
                let path = dir.path().join(name);
                std::fs::write(&path, v.to_string()).unwrap();
                path
            };
            let options = Options {
                app_dir: fixture.join("app"),
                php_facts: path("php-facts.json", &facts),
                audit: None,
                schema: SchemaSource::File(path("schema.json", &schema)),
                package: Some("keys-fixture".to_owned()),
                cognate: Default::default(),
                decisions: None,
                php_session: false,
                untranslated: cognate_gen::Untranslated::Stub,
                php: None,
                diff: None,
            };
            let rust = cognate_gen::generate(&options).unwrap();
            let (facts, db) = cognate_gen::load(&options).unwrap();
            let ir = cognate_gen::analyze(&options, facts, db).unwrap();
            let go = cognate_go_gen::render(ir, &LaravelGo::new(None));
            for (report, files, query) in [
                (
                    &rust.report,
                    &rust.files,
                    "KeyOwner::tenant_id.is_not_null()",
                ),
                (&go.report, &go.files, "WhereNotNull(\"tenant_id\")"),
            ] {
                const ID: &str = r"handler:App\Http\Controllers\KeyOwnerController@keys";
                let unit = report.units.iter().find(|u| u.id == ID).unwrap();
                let gaps: Vec<&str> = unit.gaps.iter().map(|g| g.construct.as_str()).collect();
                let right = if translated {
                    // A key that is never null needs no second question on the Rust target.
                    let asked = files.iter().any(|f| f.contents.contains(query));
                    gaps.is_empty() && (asked || !nullable)
                } else {
                    gaps == ["query on a relation keyed on a column of this type"]
                };
                if !right {
                    bad.push(format!("{query}: {ty}, nullable {nullable}: {gaps:?}"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
