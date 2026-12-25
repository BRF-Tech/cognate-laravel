//! The same saved MySQL schema must select the correct driver and DDL on both targets.
use std::path::Path;

use cognate_gen::{Generated, Options, SchemaSource};
use cognate_go_gen::LaravelGo;

fn file<'a>(app: &'a Generated, path: &str) -> &'a str {
    &app.files.iter().find(|f| f.path == path).unwrap().contents
}

fn copy_app(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for item in std::fs::read_dir(src).unwrap() {
        let item = item.unwrap();
        let target = dst.join(item.file_name());
        if item.file_type().unwrap().is_dir() {
            copy_app(&item.path(), &target);
        } else {
            std::fs::copy(item.path(), target).unwrap();
        }
    }
}

fn strict(app: &Path) {
    std::fs::create_dir_all(app.join("config")).unwrap();
    std::fs::write(
        app.join("config/database.php"),
        "<?php return ['connections'=>['mysql'=>['strict'=>true]]];",
    )
    .unwrap();
}

#[test]
fn mysql_schema_and_connection_are_shared_by_both_targets() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../cognate-gen/tests/fixtures/routes-app");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("schema.json");
    let schema = serde_json::json!({
        "schema": "cognate.db-schema/1",
        "driver": "mysql",
        "tables": [{
            "name": "barges",
            "mysql_collation": "utf8mb4_unicode_ci",
            "columns": [
                {"name":"id","type":"bigint unsigned","nullable":false,"auto_increment":true},
                {"name":"name","type":"varchar(255)","nullable":false,"default":"draft"},
                {"name":"created_at","type":"timestamp","nullable":true},
                {"name":"updated_at","type":"timestamp","nullable":true}
            ],
            "primary_key": ["id"],
            "indexes": [{"name":"name_unique","columns":["name"],"unique":true,"primary":false}]
        }]
    });
    std::fs::write(&path, serde_json::to_vec(&schema).unwrap()).unwrap();
    let app_dir = dir.path().join("app");
    copy_app(&fixture.join("app"), &app_dir);
    strict(&app_dir);
    let options = Options {
        app_dir,
        php_facts: fixture.join("php-facts.json"),
        audit: None,
        schema: SchemaSource::File(path.clone()),
        package: Some("mysql-fixture".to_owned()),
        cognate: Default::default(),
        decisions: None,
        diff: None,
    };
    let rust = cognate_gen::generate(&options).unwrap();
    let (facts, db) = cognate_gen::load(&options).unwrap();
    let ir = cognate_gen::analyze(&options, facts, db).unwrap();
    let statements = &ir.app.migration.mysql.as_ref().unwrap().statements;
    assert_eq!(statements.len(), 1);
    let ddl = statements[0].clone();
    assert!(ddl.contains("UNIQUE KEY `name_unique` (`name`)"));
    assert!(ddl.contains("bigint unsigned NOT NULL AUTO_INCREMENT"));
    assert!(ir.app.models.iter().all(|m| m.table == "barges"));
    let go = cognate_go_gen::render(ir, &LaravelGo::new(None));
    assert_eq!(go.schema, rust.schema);
    assert!(file(&rust, "Cargo.toml").contains("database-mysql"));
    assert!(file(&rust, "src/mysql.rs").contains(".initialize("));
    assert!(file(&rust, "src/app.rs").contains("crate::mysql::configure"));
    assert!(
        file(
            &rust,
            "database/migrations/0001_01_01_000000_cognate_base_schema.rs"
        )
        .contains(&ddl)
    );
    assert!(file(&go, "database/migrations/migrations.go").contains(&ddl));
    assert!(file(&go, "go.mod").contains("github.com/go-sql-driver/mysql"));
    let boot = file(&go, "bootstrap/app.go");
    assert!(boot.contains("mysql.Driver"));
    assert!(boot.contains("mysqlSession("));
    assert_eq!(boot.matches("clientFoundRows=false").count(), 2);
    let models = file(&go, "php/models.go");
    assert!(models.contains("InsertGetID(ctx, values)"));
    assert!(!models.contains(".InsertReturning["));
    assert!(!boot.contains("return \"sqlite:"));
    for app in [&go, &rust] {
        assert!(file(app, ".env.example").contains("DB_CONNECTION=mysql"));
    }

    for generated in [&rust, &go] {
        for (action, reason) in [
            ("BargeController@rename", "route model binding"),
            ("ChestController@store", "unique validation"),
        ] {
            let id = format!(r"handler:App\Http\Controllers\{action}");
            let handler = generated.report.units.iter().find(|u| u.id == id).unwrap();
            assert_eq!(handler.status, cognate_gen::report::Status::Partial);
            assert!(
                handler
                    .gaps
                    .iter()
                    .any(|gap| gap.construct == format!("unverified MySQL {reason}")),
                "{id}: {:?}",
                handler.gaps
            );
        }
    }

    let mut bad = schema;
    bad["tables"][0]["columns"][1]["type"] = serde_json::json!("enum('draft','live')");
    std::fs::write(&path, serde_json::to_vec(&bad).unwrap()).unwrap();
    let error = cognate_gen::generate(&options).err().unwrap().to_string();
    assert!(
        error.contains("barges") && error.contains("enum"),
        "{error}"
    );
}

#[test]
fn mysql_only_uses_models_in_whole_read_actions() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../cognate-gen/tests/fixtures/routes-app");
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    strict(app);
    std::fs::create_dir_all(app.join("app/Http/Controllers")).unwrap();
    std::fs::create_dir_all(app.join("app/Models")).unwrap();
    std::fs::write(
        app.join("composer.json"),
        r#"{"autoload":{"psr-4":{"App\\":"app/"}}}"#,
    )
    .unwrap();
    std::fs::write(
        app.join("app/Models/Barge.php"),
        r#"<?php
namespace App\Models;
class Barge extends \Illuminate\Database\Eloquent\Model {}
"#,
    )
    .unwrap();
    std::fs::write(
        app.join("app/Http/Controllers/BargeController.php"),
        r#"<?php
namespace App\Http\Controllers;
use App\Models\Barge;
class BargeController {
    public function show(Barge $barge) { return response()->json($barge); }
    public function index() { return Barge::all(); }
    public function write() { Barge::where('id', 1)->delete(); return Barge::all(); }
    public function builderDelete() { Barge::where('email', 'a')->delete(); return response()->noContent(); }
    public function countChanges() { return Barge::where('id', 1)->update(['name'=>'new']); }
    public function batch() { return Barge::upsert([['name'=>'new']], ['id']); }
    private function get() { return Barge::where('name', 5)->delete(); }
    public function helper() { return response()->json($this->get()); }
    public function service(\App\Lookup $lookup) { return response()->json($lookup->get()); }
    public function relation(\Illuminate\Http\Request $request) { return $request->user()->docs()->count(); }
    public function form(\App\Filtered $request) { return response()->json(['ok'=>true]); }
}
"#,
    )
    .unwrap();
    std::fs::write(
        app.join("app/Lookup.php"),
        r#"<?php
namespace App;
class Lookup {
    public function get() { return Models\Barge::where('name', 5)->delete(); }
}
"#,
    )
    .unwrap();
    std::fs::write(
        app.join("app/Filtered.php"),
        r#"<?php
namespace App;
class Filtered extends \Illuminate\Foundation\Http\FormRequest {
    public function authorize(): bool { return Models\Barge::where('name', 5)->exists(); }
    public function rules(): array { return []; }
}
"#,
    )
    .unwrap();
    let mut facts: serde_json::Value =
        serde_json::from_slice(&std::fs::read(fixture.join("php-facts.json")).unwrap()).unwrap();
    let route = facts["laravel"]["routes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["action"] == r"App\Http\Controllers\BargeController@rename")
        .unwrap()
        .clone();
    facts["laravel"]["routes"] = serde_json::Value::Array(
        [
            "show",
            "index",
            "write",
            "countChanges",
            "batch",
            "builderDelete",
            "helper",
            "service",
            "relation",
            "form",
        ]
        .into_iter()
        .enumerate()
        .map(|(i, action)| {
            let mut item = route.clone();
            item["action"] = format!(r"App\Http\Controllers\BargeController@{action}").into();
            item["method"] = "GET|HEAD".into();
            item["order"] = i.into();
            if i != 0 {
                item["uri"] = format!("api/{action}").into();
                item["bindings"] = serde_json::json!([]);
            }
            item
        })
        .collect(),
    );
    facts["laravel"]["models"]
        .as_array_mut()
        .unwrap()
        .retain(|m| m["class"] == r"App\Models\Barge");
    let path = app.join("facts.json");
    std::fs::write(&path, serde_json::to_vec(&facts).unwrap()).unwrap();
    let schema = app.join("schema.json");
    std::fs::write(
        &schema,
        r#"{"schema":"cognate.db-schema/1","driver":"mysql","tables":[{
        "name":"barges","mysql_collation":"utf8mb4_unicode_ci",
        "columns":[{"name":"id","type":"bigint unsigned","nullable":false,"auto_increment":true},
        {"name":"name","type":"varchar(255)","nullable":false},
        {"name":"created_at","type":"timestamp","nullable":true},
        {"name":"updated_at","type":"timestamp","nullable":true}],"primary_key":["id"]}]}"#,
    )
    .unwrap();
    let options = Options {
        app_dir: app.to_owned(),
        php_facts: path,
        schema: SchemaSource::File(schema),
        audit: None,
        package: Some("checked-reads".into()),
        cognate: Default::default(),
        decisions: None,
        diff: None,
    };
    let rust = cognate_gen::generate(&options).unwrap();
    let (facts, db) = cognate_gen::load(&options).unwrap();
    let go = cognate_go_gen::render(
        cognate_gen::analyze(&options, facts, db).unwrap(),
        &LaravelGo::new(None),
    );
    for out in [rust, go] {
        let model = out
            .report
            .units
            .iter()
            .find(|u| u.id == r"model:App\Models\Barge")
            .unwrap();
        assert_ne!(
            model.status,
            cognate_gen::report::Status::KeptInPhp,
            "{:?} {:?}",
            model.reasons,
            model.gaps
        );
        for action in [
            "show",
            "index",
            "write",
            "countChanges",
            "batch",
            "builderDelete",
            "helper",
            "service",
            "relation",
            "form",
        ] {
            let id = format!(r"handler:App\Http\Controllers\BargeController@{action}");
            let unit = out.report.units.iter().find(|u| u.id == id).unwrap();
            if matches!(action, "show" | "index") {
                assert_eq!(
                    unit.status,
                    cognate_gen::report::Status::Generated,
                    "{id} {:?}",
                    unit.gaps
                );
            } else {
                assert_eq!(unit.status, cognate_gen::report::Status::Partial);
                assert!(
                    unit.gaps
                        .iter()
                        .any(|g| g.construct.contains("unverified MySQL"))
                );
            }
        }
    }
}
