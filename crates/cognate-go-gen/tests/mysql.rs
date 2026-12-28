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
        "<?php return ['connections'=>['mysql'=>['charset'=>'utf8mb4','collation'=>'utf8mb4_unicode_ci','strict'=>true]]];",
    )
    .unwrap();
}

/// Laravel gives the connection its own settings where the app's file has none of that name, and
/// none of them where it has: a setting that is left out there is the server's to decide.
#[test]
fn mysql_settings_the_app_leaves_out_are_laravels_or_named() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../cognate-gen/tests/fixtures/routes-app");
    let dir = tempfile::tempdir().unwrap();
    let schema = dir.path().join("schema.json");
    let tables = serde_json::json!({
        "schema": "cognate.db-schema/1",
        "driver": "mysql",
        "tables": [{
            "name": "barges",
            "mysql_collation": "utf8mb4_unicode_ci",
            "columns": [
                {"name":"id","type":"bigint unsigned","nullable":false,"auto_increment":true}
            ],
            "primary_key": ["id"],
            "indexes": []
        }],
        "views": []
    });
    std::fs::write(&schema, serde_json::to_vec(&tables).unwrap()).unwrap();
    let app_dir = dir.path().join("app");
    copy_app(&fixture.join("app"), &app_dir);
    std::fs::create_dir_all(app_dir.join("config")).unwrap();
    let options = Options {
        app_dir: app_dir.clone(),
        php_facts: fixture.join("php-facts.json"),
        audit: None,
        schema: SchemaSource::File(schema),
        package: Some("mysql-fixture".to_owned()),
        cognate: Default::default(),
        decisions: None,
        php_session: false,
        untranslated: cognate_gen::Untranslated::Stub,
        php: None,
        diff: None,
    };
    let config = app_dir.join("config/database.php");
    let generate = || -> Result<[String; 2], String> {
        let rust = cognate_gen::generate(&options).map_err(|e| e.to_string())?;
        let (facts, db) = cognate_gen::load(&options).unwrap();
        let ir = cognate_gen::analyze(&options, facts, db).unwrap();
        let go = cognate_go_gen::render(ir, &LaravelGo::new(None));
        Ok([
            file(&rust, "src/app.rs").to_owned(),
            file(&go, "bootstrap/app.go").to_owned(),
        ])
    };
    let laravels = |made: Result<[String; 2], String>, of: &str| {
        let [rust, go] = made.unwrap_or_else(|e| panic!("{of}: {e}"));
        let read =
            r#""", env.get::<String>("DB_COLLATION").as_deref().unwrap_or("utf8mb4_unicode_ci"));"#;
        assert!(rust.contains(read), "{of}: {rust}");
        let read = r#"mysqlSession("", env.String("DB_COLLATION", "utf8mb4_unicode_ci"))"#;
        assert!(go.contains(read), "{of}: {go}");
    };
    laravels(generate(), "no file");
    for text in [
        "['default' => 'mysql']",
        "['connections' => []]",
        "['connections' => ['other' => ['driver' => 'sqlite']]]",
    ] {
        std::fs::write(&config, format!("<?php return {text};")).unwrap();
        laravels(generate(), text);
    }
    // Laravel's own files aren't merged into the app's.
    let boot = app_dir.join("bootstrap/app.php");
    let text = std::fs::read_to_string(&boot).unwrap();
    assert!(text.contains("->create();"));
    let alone = text.replace(
        "->create();",
        "->create()->dontMergeFrameworkConfiguration();",
    );
    std::fs::write(&boot, alone).unwrap();
    let e = generate().unwrap_err();
    assert!(e.contains("connections.mysql.strict. "), "{e}");
    std::fs::write(&boot, text).unwrap();

    const REST: &str = "'charset'=>'utf8mb4', 'collation'=>'utf8mb4_unicode_ci'";
    const MODES: &str = "'modes'=>['NO_ENGINE_SUBSTITUTION', 'ONLY_FULL_GROUP_BY', \
                         'STRICT_TRANS_TABLES', 'NO_ZERO_IN_DATE', 'NO_ZERO_DATE', \
                         'ERROR_FOR_DIVISION_BY_ZERO']";
    const STRICT: &str = "'strict' => true";
    const CHARSET: &str = "'charset' => 'utf8mb4'";
    const COLLATION: &str = "'collation' => 'utf8mb4_unicode_ci'";
    let whole = format!("{REST}, 'strict'=>true");
    let own = |settings: &str| {
        let text = format!("<?php return ['connections'=>['mysql'=>[{settings}]]];");
        std::fs::write(&config, text).unwrap();
        generate()
    };
    for settings in [
        whole.clone(),
        format!("{REST}, {MODES}"),
        format!("{REST}, 'strict'=>false, {MODES}"),
        format!("{whole}, 'modes'=>null, 'isolation_level'=>null, 'timezone'=>null"),
        format!("{whole}, 'prefix'=>null, 'engine'=>'InnoDB', 'options'=>null"),
        format!("{whole}, 'url'=>null, 'unix_socket'=>null"),
    ] {
        own(&settings).unwrap_or_else(|e| panic!("{settings}: {e}"));
    }
    let strict = |rest: &str| format!("'strict'=>true, {rest}");
    let unicode = "'collation'=>'utf8mb4_unicode_ci'";
    for (settings, key, todo) in [
        (REST.to_owned(), "strict", STRICT),
        (format!("{REST}, 'strict'=>null"), "strict", STRICT),
        (format!("{REST}, 'strict'=>false"), "strict", STRICT),
        (format!("{whole}, 'modes'=>[]"), "modes", STRICT),
        (strict(unicode), "charset", CHARSET),
        (
            strict(&format!("'charset'=>null, {unicode}")),
            "charset",
            CHARSET,
        ),
        (strict("'charset'=>'utf8mb4'"), "collation", COLLATION),
        (
            strict("'charset'=>'utf8mb4', 'collation'=>null"),
            "collation",
            COLLATION,
        ),
        (format!("{whole}, 'prefix'=>'p_'"), "prefix", "prefix"),
        (format!("{whole}, 'engine'=>'MyISAM'"), "engine", "InnoDB"),
    ] {
        let e = own(&settings).unwrap_err();
        let named = format!("unsupported config/database.php setting: connections.mysql.{key}. ");
        let told = e.split_once(&named).map(|(_, told)| told);
        assert!(told.is_some_and(|t| t.contains(todo)), "{settings}: {e}");
    }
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
        }],
        "views": [{"name": "chests", "definition": ""}]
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
        php_session: false,
        untranslated: cognate_gen::Untranslated::Stub,
        php: None,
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
        // A view stops neither the reading nor the migration: only the model on it has no code.
        let unit = |id: &str| generated.report.units.iter().find(|u| u.id == id).unwrap();
        let migration = unit("migration:base");
        assert_eq!(migration.status, cognate_gen::report::Status::Partial);
        assert!(
            migration
                .reasons
                .iter()
                .any(|r| r.contains("`chests` left out: a view")),
            "{:?}",
            migration.reasons
        );
        let model = unit(r"model:App\Models\Chest");
        assert!(
            model
                .reasons
                .iter()
                .any(|r| r.contains("its table `chests`")),
            "{:?}",
            model.reasons
        );
        for action in ["BargeController@rename", "ChestController@store"] {
            let handler = unit(&format!(r"handler:App\Http\Controllers\{action}"));
            assert!(
                handler.gaps.iter().all(|g| !g.construct.contains("MySQL")),
                "{action}: {:?}",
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
fn mysql_translates_a_query_or_names_what_it_would_answer_otherwise() {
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
        php_session: false,
        untranslated: cognate_gen::Untranslated::Stub,
        php: None,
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
            if matches!(action, "countChanges" | "helper" | "service" | "form") {
                // Whatever else no database translates, the query is PHP's.
                assert!(
                    unit.gaps.iter().all(|g| !g.construct.contains("MySQL")),
                    "{id} {:?}",
                    unit.gaps
                );
            } else if matches!(action, "show" | "index" | "write") {
                assert_eq!(
                    unit.status,
                    cognate_gen::report::Status::Generated,
                    "{id} {:?}",
                    unit.gaps
                );
            } else {
                assert_eq!(unit.status, cognate_gen::report::Status::Partial, "{id}");
            }
        }
    }
}

/// The generated reports of an app of two models on `driver`: `middleware` (a class and its
/// `handle()`) on a route each, `actions` of one controller, and the views they show.
fn reports(
    driver: &str,
    middleware: &[(&str, &str)],
    actions: &[(&str, &str)],
    views: &[(&str, &str)],
) -> [Generated; 2] {
    reports_of(driver, middleware, actions, views, None)
}

/// `required`: `entries.barge_id` holds a value in every row, with a constraint or without one.
fn reports_of(
    driver: &str,
    middleware: &[(&str, &str)],
    actions: &[(&str, &str)],
    views: &[(&str, &str)],
    required: Option<bool>,
) -> [Generated; 2] {
    let both = reports_with(driver, middleware, actions, views, required, "", "");
    for out in &both {
        for model in ["Barge", "Entry"] {
            let id = format!(r"model:App\Models\{model}");
            let unit = out.report.units.iter().find(|u| u.id == id).unwrap();
            assert_ne!(
                unit.status,
                cognate_gen::report::Status::KeptInPhp,
                "{:?} {:?}",
                unit.reasons,
                unit.gaps
            );
        }
    }
    both
}

/// `default` is the setting of the default connection, `''` for a file without one, and `barge` is
/// more code in that class.
fn reports_with(
    driver: &str,
    middleware: &[(&str, &str)],
    actions: &[(&str, &str)],
    views: &[(&str, &str)],
    required: Option<bool>,
    default: &str,
    barge: &str,
) -> [Generated; 2] {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../cognate-gen/tests/fixtures/routes-app");
    let dir = tempfile::tempdir().unwrap();
    // Its name is in the generated Cargo.toml.
    let app = &dir.path().join("app");
    strict(app);
    let write = |path: String, text: String| {
        let path = app.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    if !default.is_empty() {
        let file = std::fs::read_to_string(app.join("config/database.php")).unwrap();
        let file = file.replacen("return [", &format!("return ['default'=>{default},"), 1);
        write("config/database.php".to_owned(), file);
    }
    write(
        "composer.json".to_owned(),
        r#"{"autoload":{"psr-4":{"App\\":"app/"}}}"#.to_owned(),
    );
    write(
        "app/Models/Barge.php".to_owned(),
        r#"<?php
namespace App\Models;
class Barge extends \Illuminate\Database\Eloquent\Model {
    // more
    public function entries() { return $this->hasMany(Entry::class); }
    public function namesakes() { return $this->hasMany(Entry::class, 'name', 'name'); }
    public function namesake() { return $this->hasOne(Entry::class, 'name', 'name'); }
}
"#
        .replacen("    // more\n", barge, 1),
    );
    write(
        "app/Models/Entry.php".to_owned(),
        r#"<?php
namespace App\Models;
class Entry extends \Illuminate\Database\Eloquent\Model {
    protected $fillable = ['name', 'payload'];
    protected $casts = ['payload' => 'array'];
    public function barge() { return $this->belongsTo(Barge::class); }
    public function named() { return $this->belongsTo(Barge::class, 'name', 'name'); }
}
"#
        .to_owned(),
    );
    write(
        "app/Lookup.php".to_owned(),
        r#"<?php
namespace App;
class Lookup {
    public function known($name) { return Models\Barge::where('name', $name)->exists(); }
}
"#
        .to_owned(),
    );
    for (name, body) in [
        (
            "Sweeps",
            "public function terminate($request, $response) { Models\\Barge::where('name', 5)->delete(); }",
        ),
        ("Cleans", "use Sweeps;"),
        (
            "Renames",
            "public function sweep($request, $response) { Models\\Barge::where('name', 5)->delete(); }",
        ),
    ] {
        write(
            format!("app/{name}.php"),
            format!("<?php\nnamespace App;\ntrait {name} {{\n{body}\n}}\n"),
        );
    }
    let bodies: String = actions.iter().map(|(_, body)| *body).collect();
    write(
        "app/Http/Controllers/BargeController.php".to_owned(),
        format!(
            r"<?php
namespace App\Http\Controllers;
use App\Models\Barge;
use App\Models\Entry;
use Illuminate\Http\Request;
class BargeController {{
    public function plain() {{ return response()->json(['ok' => true]); }}
{bodies}}}
"
        ),
    );
    for (class, body) in middleware {
        write(
            format!("app/Http/Middleware/{class}.php"),
            format!(
                r"<?php
namespace App\Http\Middleware;
use App\Models\Barge;
use Closure;
use Illuminate\Http\Request;
class {class} {{
{body}
}}
"
            ),
        );
    }
    for (view, text) in views {
        write(
            format!("resources/views/{view}.blade.php"),
            (*text).to_owned(),
        );
    }
    let mut facts: serde_json::Value =
        serde_json::from_slice(&std::fs::read(fixture.join("php-facts.json")).unwrap()).unwrap();
    let route = facts["laravel"]["routes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["action"] == r"App\Http\Controllers\BargeController@rename")
        .unwrap()
        .clone();
    let binds = |action: &str| action.starts_with("one");
    let mut routes: Vec<serde_json::Value> = Vec::new();
    for (uri, action, class) in middleware
        .iter()
        .map(|(class, _)| (class.to_lowercase(), "plain", Some(class)))
        .chain(actions.iter().map(|(a, _)| (a.to_lowercase(), *a, None)))
    {
        let mut item = route.clone();
        item["order"] = routes.len().into();
        item["action"] = format!(r"App\Http\Controllers\BargeController@{action}").into();
        item["method"] = "POST".into();
        if binds(action) {
            item["uri"] = format!("api/{uri}/{{barge}}").into();
        } else {
            item["uri"] = format!("api/{uri}").into();
            item["bindings"] = serde_json::json!([]);
        }
        if let Some(class) = class {
            let class = format!(r"App\Http\Middleware\{class}");
            for list in ["middleware", "middleware_expanded"] {
                item[list]
                    .as_array_mut()
                    .unwrap()
                    .push(class.clone().into());
            }
        }
        routes.push(item);
    }
    facts["laravel"]["routes"] = routes.into();
    let barge = facts["laravel"]["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["class"] == r"App\Models\Barge")
        .unwrap()
        .clone();
    let relation = |name: &str, kind: &str, related: &str| serde_json::json!({"name": name, "type": kind, "related": format!(r"App\Models\{related}")});
    let mut entry = barge.clone();
    let mut barge = barge;
    barge["raw"]["relations"] = serde_json::json!([
        relation("entries", "HasMany", "Entry"),
        relation("namesakes", "HasMany", "Entry"),
        relation("namesake", "HasOne", "Entry"),
    ]);
    entry["class"] = r"App\Models\Entry".into();
    entry["raw"]["class"] = r"App\Models\Entry".into();
    entry["raw"]["table"] = "entries".into();
    entry["raw"]["relations"] = serde_json::json!([
        relation("barge", "BelongsTo", "Barge"),
        relation("named", "BelongsTo", "Barge"),
    ]);
    let columns = entry["raw"]["attributes"].as_array_mut().unwrap();
    for (name, ty, cast) in [
        ("barge_id", "integer", None),
        ("payload", "text", Some("array")),
    ] {
        let mut column = columns[1].clone();
        column["name"] = name.into();
        column["type"] = ty.into();
        column["nullable"] = true.into();
        column["cast"] = serde_json::json!(cast);
        columns.push(column);
    }
    facts["laravel"]["models"] = serde_json::json!([barge, entry]);
    let path = app.join("facts.json");
    std::fs::write(&path, serde_json::to_vec(&facts).unwrap()).unwrap();
    let (key, text, json, time) = match driver {
        "mysql" => ("bigint unsigned", "varchar(255)", "json", "timestamp"),
        "pgsql" => (
            "bigint",
            "character varying(255)",
            "json",
            "timestamp(0) without time zone",
        ),
        _ => ("integer", "varchar", "text", "datetime"),
    };
    let table = |name: &str, more: &[(&str, &str)]| {
        let mut columns = vec![
            serde_json::json!({"name":"id","type":key,"nullable":false,"auto_increment":true}),
            serde_json::json!({"name":"name","type":text,"nullable":false}),
        ];
        for (name, ty) in more
            .iter()
            .chain(&[("created_at", time), ("updated_at", time)])
        {
            columns.push(serde_json::json!({"name":name,"type":ty,"nullable":true}));
        }
        let mut table =
            serde_json::json!({"name": name, "columns": columns, "primary_key": ["id"]});
        if driver == "mysql" {
            table["mysql_collation"] = "utf8mb4_unicode_ci".into();
        }
        if driver == "pgsql" {
            table["schema"] = "public".into();
        }
        table
    };
    let mut entries = table("entries", &[("barge_id", key), ("payload", json)]);
    if let Some(constraint) = required {
        entries["columns"][2]["nullable"] = false.into();
        if constraint {
            entries["foreign_keys"] = serde_json::json!([{
                "name": "entries_barge_id_foreign", "columns": ["barge_id"],
                "foreign_table": "barges", "foreign_columns": ["id"],
                "on_delete": "cascade", "on_update": "no action",
            }]);
        }
    }
    let schema = app.join("schema.json");
    let tables = serde_json::json!({
        "schema": "cognate.db-schema/1",
        "driver": driver,
        "tables": [table("barges", &[]), entries],
    });
    std::fs::write(&schema, serde_json::to_vec(&tables).unwrap()).unwrap();
    let options = Options {
        app_dir: app.to_owned(),
        php_facts: path,
        schema: SchemaSource::File(schema),
        audit: None,
        package: Some("checked-paths".into()),
        cognate: Default::default(),
        decisions: None,
        php_session: false,
        untranslated: cognate_gen::Untranslated::Stub,
        php: None,
        diff: None,
    };
    let rust = cognate_gen::generate(&options).unwrap();
    let (facts, db) = cognate_gen::load(&options).unwrap();
    let go = cognate_go_gen::render(
        cognate_gen::analyze(&options, facts, db).unwrap(),
        &LaravelGo::new(None),
    );
    [rust, go]
}

/// What a model may be asked for where no tenant takes the place of the connection.
const OF_A_BARGE: &[(&str, &str)] = &[
    (
        "listed",
        "public function listed() { return Barge::orderBy('id')->get(); }\n",
    ),
    (
        "oneread",
        "public function oneread(Barge $barge) { return response()->json($barge); }\n",
    ),
    (
        "made",
        "public function made() { Barge::create(['name' => 'made']); return response()->noContent(); }\n",
    ),
    (
        "onesaved",
        "public function onesaved(Barge $barge) { $barge->name = 'saved'; $barge->save(); return response()->noContent(); }\n",
    ),
    (
        "onechanged",
        "public function onechanged(Barge $barge) { $barge->update(['name' => 'changed']); return response()->noContent(); }\n",
    ),
    (
        "onegone",
        "public function onegone(Barge $barge) { $barge->delete(); return response()->noContent(); }\n",
    ),
    (
        "onecounted",
        "public function onecounted(Barge $barge) { return response()->json(['n' => $barge->entries()->count()]); }\n",
    ),
    (
        "loaded",
        "public function loaded() { return Entry::with('barge')->orderBy('id')->get(); }\n",
    ),
    (
        "undone",
        r"public function undone() { \Illuminate\Support\Facades\DB::transaction(function () { Barge::where('id', 1)->delete(); abort(409); }); return response()->noContent(); }
",
    ),
];

/// `protected $connection = 'mysql'` says what is so anyway where the app has no tenants: both
/// targets write the same code as for a model without it, whichever way the app's file has the
/// default connection.
#[test]
fn a_model_that_names_the_mysql_connection_is_like_any_other() {
    const FILLABLE: &str = "    protected $fillable = ['name'];\n";
    // On the same line, so that the lines the generated comments name stay the same.
    let named = FILLABLE.replace(";\n", "; protected $connection = 'mysql';\n");
    let mut bad = Vec::new();
    for default in [
        "",
        "'mysql'",
        "env('DB_CONNECTION', 'sqlite')",
        "env('DB_CONNECTION', 'mysql')",
        "env('DB_CONNECTION')",
    ] {
        let code = |barge: &str| {
            reports_with("mysql", &[], OF_A_BARGE, &[], None, default, barge).map(|out| {
                let gaps: Vec<_> = OF_A_BARGE
                    .iter()
                    .map(|(action, _)| {
                        let unit =
                            format!(r"handler:App\Http\Controllers\BargeController@{action}");
                        (*action, gaps(&out, &unit))
                    })
                    .collect();
                let files: Vec<_> = out
                    .files
                    .into_iter()
                    .filter(|f| !f.path.starts_with("cognate/"))
                    .map(|f| (f.path, f.contents))
                    .collect();
                (gaps, files)
            })
        };
        for (n, (plain, named)) in code(FILLABLE).into_iter().zip(code(&named)).enumerate() {
            let open: Vec<_> = plain
                .0
                .iter()
                .filter(|(_, gaps)| !gaps.is_empty())
                .collect();
            if !open.is_empty() || plain.0 != named.0 {
                bad.push(format!(
                    "target {n}, {default}: without the name {open:?}, with it {:?}",
                    named.0
                ));
            }
            let paths = |files: &[(String, String)]| -> Vec<String> {
                files.iter().map(|(path, _)| path.clone()).collect()
            };
            if paths(&plain.1) != paths(&named.1) {
                bad.push(format!("target {n}, {default}: other files"));
                continue;
            }
            for ((path, plain), (_, named)) in plain.1.iter().zip(&named.1) {
                if plain != named {
                    let (was, is) = plain
                        .lines()
                        .zip(named.lines())
                        .find(|(was, is)| was != is)
                        .unwrap_or(("", "one of them goes on"));
                    bad.push(format!("target {n}, {default}: {path}\n  {was}\n  {is}"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The same model where a tenant, or the application's own code, may put another connection in the
/// default one's place: its queries name the connection, and what isn't translated there says so.
/// The application has no tenancy package and no model of a tenant: any one sign of it is enough.
#[test]
fn a_model_that_names_the_default_connection_stays_there_in_a_tenant() {
    const HANDLER: &str = r"handler:App\Http\Controllers\BargeController";
    const OWN: &str = "use of a model with a connection of its own without a query of its own";
    const ENTERS: &str = "public function handle(Request $request, Closure $next) { $barge = Barge::where('name', 'north')->first(); if (! $barge) { abort(404); } tenancy()->initialize($barge); return $next($request); }";
    let action = |code: &'static str| -> Vec<(&str, &str)> {
        let more = (!code.is_empty()).then_some(("moves", code));
        OF_A_BARGE.iter().copied().chain(more).collect()
    };
    let mut bad = Vec::new();
    for (driver, default) in [
        ("mysql", "env('DB_CONNECTION', 'sqlite')"),
        ("mysql", "'mysql'"),
        ("pgsql", "'pgsql'"),
    ] {
        let barge =
            format!("    protected $fillable = ['name']; protected $connection = '{driver}';\n");
        for (sign, middleware, code) in [
            ("", &[][..], ""),
            ("a middleware", &[("Enters", ENTERS)][..], ""),
            (
                "central()",
                &[][..],
                "public function moves() { tenancy()->central(function () { Barge::where('id', 1)->delete(); }); return response()->noContent(); }\n",
            ),
            (
                "the tenant",
                &[][..],
                "public function moves() { return response()->json(['id' => tenant('id')]); }\n",
            ),
            (
                "the default connection",
                &[][..],
                "public function moves() { \\Illuminate\\Support\\Facades\\DB::setDefaultConnection('other'); return response()->noContent(); }\n",
            ),
            (
                "its settings",
                &[][..],
                "public function moves() { config(['database.default' => 'other']); return response()->noContent(); }\n",
            ),
        ] {
            let outs = reports_with(
                driver,
                middleware,
                &action(code),
                &[],
                None,
                default,
                &barge,
            );
            for (n, out) in outs.iter().enumerate() {
                let listed = gaps(out, &format!("{HANDLER}@listed"));
                let made = gaps(out, &format!("{HANDLER}@made"));
                let on = [
                    "laravel::db::using_connection(laravel::config().database.default.clone(), "
                        .to_owned(),
                    "php.OnCentral(r, ".to_owned(),
                ];
                let named = out
                    .files
                    .iter()
                    .any(|f| f.path.contains("barge_controller") && f.contents.contains(&on[n]));
                let refused = made.iter().any(|g| g.starts_with(OWN));
                let stays = !sign.is_empty();
                if !listed.is_empty() || named != stays || refused != stays {
                    bad.push(format!(
                        "target {n}: {driver}, {default}, {sign}: named {named}, {listed:?}, {made:?}"
                    ));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// `firstOrCreate()` of a model without timestamps that gives nothing beyond what it looks for: the
/// whole handler is refused before it writes, with tenants or without them.
#[test]
fn a_find_or_create_of_its_find_alone_is_named() {
    const UNDONE: &str = "public function undone() { \\Illuminate\\Support\\Facades\\DB::transaction(function () { Barge::where('id', 2)->update(['name' => 'kept']); Barge::firstOrCreate(['name' => 'too']); throw new \\RuntimeException('undone'); }); return response()->noContent(); }\n";
    const TENANT: &str =
        "public function tenant() { return response()->json(['id' => tenant('id')]); }\n";
    let barge = "    public $timestamps = false; protected $fillable = ['name']; protected $connection = 'mysql';\n";
    let driver = "mysql";
    let mut bad = Vec::new();
    for actions in [
        &[("undone", UNDONE)][..],
        &[("undone", UNDONE), ("tenant", TENANT)],
    ] {
        let outs = reports_with(driver, &[], actions, &[], None, "", barge);
        for (n, out) in outs.iter().enumerate() {
            let found = gaps(out, r"handler:App\Http\Controllers\BargeController@undone");
            if !matches!(&found[..], [g] if g.starts_with("firstOrCreate() that sets nothing beyond its find"))
            {
                let names: Vec<_> = actions.iter().map(|(name, _)| *name).collect();
                bad.push(format!("target {n}: {driver}, {names:?}: {found:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Another connection, one that code names, and `mysql` where it isn't known to be the default one:
/// the model stays in PHP, and the report says which of them it is.
#[test]
fn a_model_of_a_connection_that_isnt_checked_stays_in_php() {
    let method =
        |value: &str| format!("    public function getConnectionName() {{ return {value}; }}\n");
    let property = |value: &str| format!("    protected $connection = {value};\n");
    let mut bad = Vec::new();
    for (default, barge, why) in [
        (
            "",
            property("'reporting'"),
            "the connection `reporting`: the settings of `mysql` alone are read",
        ),
        (
            "",
            property("'mysql2'"),
            "the connection `mysql2`: the settings of `mysql` alone are read",
        ),
        (
            "",
            property("self::MAIN"),
            "a connection that code computes (app/Models/Barge.php:",
        ),
        (
            "",
            property("null"),
            "a `$connection` without a name (app/Models/Barge.php:",
        ),
        (
            "",
            method("'mysql'"),
            "a connection that `getConnectionName()` gives",
        ),
        (
            "",
            method("config('database.reporting')"),
            "a connection that `getConnectionName()` gives",
        ),
        (
            "'reporting'",
            property("'mysql'"),
            "the connection `mysql`, which isn't known to be the app's default",
        ),
        (
            "env('DB_CONNECTION', 'reporting')",
            property("'mysql'"),
            "the connection `mysql`, which isn't known to be the app's default",
        ),
        (
            "env('DB_MAIN', 'mysql')",
            property("'mysql'"),
            "the connection `mysql`, which isn't known to be the app's default",
        ),
    ] {
        let outs = reports_with("mysql", &[], &OF_A_BARGE[..1], &[], None, default, &barge);
        for (n, out) in outs.iter().enumerate() {
            let mut units = out.report.units.iter();
            let model = units.find(|u| u.id == r"model:App\Models\Barge").unwrap();
            let said = format!("{:?} {:?}", model.reasons, model.gaps);
            let listed = gaps(out, r"handler:App\Http\Controllers\BargeController@listed");
            if model.status != cognate_gen::report::Status::KeptInPhp
                || !said.contains(&format!("unverified MySQL model values: {why}"))
                || listed.is_empty()
            {
                bad.push(format!("target {n}: {default}, {barge}: {said} {listed:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// The unit's gaps; none for one that is generated.
fn gaps(out: &Generated, id: &str) -> Vec<String> {
    let unit = out
        .report
        .units
        .iter()
        .find(|u| u.id == id)
        .unwrap_or_else(|| panic!("no unit {id}"));
    let gaps: Vec<String> = unit
        .gaps
        .iter()
        .map(|g| format!("{}: {}", g.construct, g.evidence))
        .collect();
    let generated = unit.status == cognate_gen::report::Status::Generated;
    assert_eq!(
        generated,
        gaps.is_empty(),
        "{id} {:?} {gaps:?}",
        unit.status
    );
    gaps
}

const QUERIES: &[(&str, &str, &str)] = &[
    (
        "Sent",
        "public function handle(Request $request, Closure $next) { if (Barge::where('name', $request->input('q'))->exists()) { abort(403); } return $next($request); }",
        "",
    ),
    (
        "Number",
        "public function handle(Request $request, Closure $next) { if (Barge::where('name', 5)->count() > 0) { abort(403); } return $next($request); }",
        "",
    ),
    (
        "Helped",
        "private function known($name) { return Barge::where('name', $name)->exists(); }
        public function handle(Request $request, Closure $next) { if ($this->known($request->input('q'))) { abort(403); } return $next($request); }",
        "",
    ),
    (
        "Served",
        r"public function __construct(private \App\Lookup $lookup) {}
        public function handle(Request $request, Closure $next) { if ($this->lookup->known($request->input('q'))) { abort(403); } return $next($request); }",
        "",
    ),
    (
        "Late",
        "public function handle(Request $request, Closure $next) { return $next($request); }
        public function terminate($request, $response) { Barge::where('name', 5)->delete(); }",
        "middleware with a `terminate()` method",
    ),
    (
        "Swept",
        r"use \App\Sweeps;
        public function handle(Request $request, Closure $next) { return $next($request); }",
        "middleware with a `terminate()` method",
    ),
    (
        "Nested",
        r"use \App\Cleans;
        public function handle(Request $request, Closure $next) { return $next($request); }",
        "middleware with a `terminate()` method",
    ),
    (
        "Renamed",
        r"use \App\Renames { sweep as terminate; }
        public function handle(Request $request, Closure $next) { return $next($request); }",
        "middleware with a `terminate()` method",
    ),
    (
        "Packed",
        r"use \Acme\Tools\Sweeps;
        public function handle(Request $request, Closure $next) { return $next($request); }",
        "middleware with a `terminate()` method",
    ),
    // The route gives a parameter as text; PHP converts it to the declared type.
    (
        "Typed",
        "public function handle(Request $request, Closure $next, int $q) { if (Barge::where('name', $q)->exists()) { abort(403); } return $next($request); }",
        "",
    ),
    (
        "Mixed",
        "public function handle(Request $request, Closure $next, int|float $q) { if (Barge::where('name', $q)->exists()) { abort(403); } return $next($request); }",
        "",
    ),
    (
        "Counted",
        "public function handle(Request $request, Closure $next, $q = 5) { if (Barge::where('name', $q)->exists()) { abort(403); } return $next($request); }",
        "",
    ),
    (
        "Each",
        "public function handle(Request $request, Closure $next) { $q = 'x'; foreach ([5] as $q) { if (Barge::where('name', $q)->exists()) { abort(403); } } return $next($request); }",
        "",
    ),
    (
        "Unpacked",
        "public function handle(Request $request, Closure $next) { $q = 'x'; [$q] = [5]; if (Barge::where('name', $q)->exists()) { abort(403); } return $next($request); }",
        "",
    ),
    (
        "Listed",
        "public function handle(Request $request, Closure $next) { $q = 'x'; list($q) = [5]; if (Barge::where('name', $q)->exists()) { abort(403); } return $next($request); }",
        "",
    ),
    (
        "Shared",
        "public function handle(Request $request, Closure $next) { $q = 'x'; $r = &$q; $r = 5; if (Barge::where('name', $q)->exists()) { abort(403); } return $next($request); }",
        "",
    ),
    (
        "Extracted",
        "public function handle(Request $request, Closure $next) { $q = 'x'; extract(['q' => 5]); if (Barge::where('name', $q)->exists()) { abort(403); } return $next($request); }",
        "",
    ),
    (
        "Filled",
        "public function handle(Request $request, Closure $next) { $q = 'x'; preg_match('/x/', 'x', $q); if (Barge::where('name', $q)->exists()) { abort(403); } return $next($request); }",
        "",
    ),
    (
        "Inner",
        "public function handle(Request $request, Closure $next) { $q = 'x'; if (collect([5])->contains(fn ($q) => Barge::where('name', $q)->exists())) { abort(403); } return $next($request); }",
        "",
    ),
    (
        "Checked",
        "public function handle(Request $request, Closure $next) { $request->validate(['q' => 'exists:barges,name']); return $next($request); }",
        "",
    ),
];

/// The request's own value: read as the text it is, so a JSON number answers 501 as it is read.
const HELD: (&str, &str) = (
    "Held",
    "public function handle(Request $request, Closure $next) { $q = $request->input('q'); if (! $q) { abort(400); } if (Barge::where('name', $q)->exists()) { abort(403); } return $next($request); }",
);

const PASSED: &[(&str, &str)] = &[
    (
        "Named",
        "public function handle(Request $request, Closure $next, string $q = 'x') { if (Barge::where('name', $q)->exists()) { abort(403); } return $next($request); }",
    ),
    (
        "Kept",
        "public function handle(Request $request, Closure $next) { $q = 'x'; if (Barge::where('name', $q)->exists()) { abort(403); } return $next($request); }",
    ),
    (
        "Bare",
        "public function handle(Request $request, Closure $next) { if (! $request->header('X-Key')) { abort(401); } return $next($request); }",
    ),
    // The class's own method takes the trait's place.
    (
        "Emptied",
        r"use \App\Sweeps;
        public function handle(Request $request, Closure $next) { return $next($request); }
        public function terminate($request, $response) {}",
    ),
    (
        "Asked",
        "public function handle(Request $request, Closure $next) { if ($request->input('q') === 'no') { abort(403); } return $next($request); }",
    ),
    (
        "Titled",
        "public function handle(Request $request, Closure $next) { $name = $request->header('X-Name'); if (! $name) { abort(401); } if (Barge::where('name', $name)->exists()) { abort(403); } return $next($request); }",
    ),
    (
        "Fixed",
        "public function handle(Request $request, Closure $next) { if (Barge::where('name', '5')->count() > 0) { abort(403); } return $next($request); }",
    ),
];

#[test]
fn a_middleware_query_binds_what_php_binds_or_answers_501() {
    let mut classes: Vec<(&str, &str)> = QUERIES.iter().map(|(c, b, _)| (*c, *b)).collect();
    classes.extend(PASSED);
    classes.push(HELD);
    for out in reports("mysql", &classes, &[], &[]) {
        let read = out
            .files
            .iter()
            .any(|f| f.contents.contains("sent_opt_text(") || f.contents.contains("SentOptText("));
        assert!(read, "{HELD:?} doesn't tell a number from a text");
        for (class, _, why) in QUERIES {
            let found = gaps(&out, &format!(r"middleware:App\Http\Middleware\{class}"));
            assert!(
                found.iter().any(|g| g.starts_with(why)),
                "{class}: {found:?}"
            );
        }
        for (class, _) in PASSED {
            let found = gaps(&out, &format!(r"middleware:App\Http\Middleware\{class}"));
            assert!(found.is_empty(), "{class}: {found:?}");
        }
    }
}

// Laravel Rust has no comparison of a column with a value of another type or an optional one:
// the generated code didn't compile, on any database.
#[test]
fn a_middleware_query_compares_values_of_the_column_type() {
    let picked = |name: &&(&str, &str, &str)| matches!(name.0, "Sent" | "Number");
    let mut classes: Vec<(&str, &str)> = QUERIES
        .iter()
        .filter(picked)
        .map(|(c, b, _)| (*c, *b))
        .collect();
    classes.extend(PASSED);
    for out in reports("sqlite", &classes, &[], &[]) {
        for (class, why) in [
            ("Sent", "middleware query with a value that may be null"),
            (
                "Number",
                "middleware query with a value of another type than the column",
            ),
        ] {
            let found = gaps(&out, &format!(r"middleware:App\Http\Middleware\{class}"));
            assert!(
                found.iter().any(|g| g.starts_with(why)),
                "{class}: {found:?}"
            );
        }
        for (class, _) in PASSED {
            let found = gaps(&out, &format!(r"middleware:App\Http\Middleware\{class}"));
            assert!(found.is_empty(), "{class}: {found:?}");
        }
    }
}

const LAZY: &str = "view reads an unloaded MySQL relation without integer keys";

// PHP reads each relation a view uses with a query of its own, by the column's collation. Rows
// that `with()` loads are matched by their exact text, in PHP too.
#[test]
fn a_view_reads_a_text_keyed_relation_only_when_it_is_loaded() {
    let views = [
        (
            "namesakes",
            "@foreach ($barges as $barge)\n@foreach ($barge->namesakes as $entry)\n{{ $entry->id }}\n@endforeach\n@endforeach\n",
        ),
        (
            "single",
            "@foreach ($barges as $barge)\n{{ $barge->namesake?->id }}\n@endforeach\n",
        ),
        (
            "entries",
            "@foreach ($barges as $barge)\n@foreach ($barge->entries as $entry)\n{{ $entry->id }}\n@endforeach\n@endforeach\n",
        ),
        ("one", "{{ $barge->namesake?->id }}\n"),
        (
            "named",
            "@foreach ($entries as $entry)\n{{ $entry->named?->id }}\n@endforeach\n",
        ),
        (
            "deep",
            "@foreach ($entries as $entry)\n{{ $entry->barge?->namesake?->id }}\n@endforeach\n",
        ),
        (
            "outer",
            "@foreach ($entries as $entry)\n@include('inner')\n@endforeach\n",
        ),
        ("inner", "{{ $entry->named?->id }}\n"),
    ];
    let actions = [
        (
            "lazyMany",
            "public function lazyMany() { return view('namesakes', ['barges' => Barge::orderBy('name')->get()]); }\n",
        ),
        (
            "lazyOne",
            "public function lazyOne() { return view('single', ['barges' => Barge::orderBy('name')->get()]); }\n",
        ),
        (
            "oneBound",
            "public function oneBound(Barge $barge) { return view('one', ['barge' => $barge]); }\n",
        ),
        (
            "lazyOwner",
            "public function lazyOwner() { return view('named', ['entries' => Entry::with('barge')->orderBy('id')->get()]); }\n",
        ),
        (
            "lazyDeep",
            "public function lazyDeep() { return view('deep', ['entries' => Entry::with('barge')->orderBy('id')->get()]); }\n",
        ),
        (
            "lazyPart",
            "public function lazyPart() { return view('outer', ['entries' => Entry::with('barge')->orderBy('id')->get()]); }\n",
        ),
        (
            "integers",
            "public function integers() { return view('entries', ['barges' => Barge::orderBy('name')->get()]); }\n",
        ),
        (
            "loadedMany",
            "public function loadedMany() { return view('namesakes', ['barges' => Barge::with('namesakes')->orderBy('id')->get()]); }\n",
        ),
        (
            "loadedOwner",
            "public function loadedOwner() { return view('named', ['entries' => Entry::with('named')->orderBy('id')->get()]); }\n",
        ),
    ];
    for out in reports("mysql", &[], &actions, &views) {
        for (action, _) in &actions {
            let id = format!(r"handler:App\Http\Controllers\BargeController@{action}");
            let found = gaps(&out, &id);
            if *action == "lazyPart" {
                // An included view's own variable: no database translates it.
                let why = "view reads a relation on a value a component or the view itself sets";
                assert!(
                    found.iter().any(|g| g.starts_with(why)),
                    "{action}: {found:?}"
                );
            } else if action.starts_with("lazy") || action.starts_with("one") {
                assert!(
                    found.iter().any(|g| g.starts_with(LAZY)),
                    "{action}: {found:?}"
                );
            } else {
                assert!(found.is_empty(), "{action}: {found:?}");
            }
        }
    }
    for out in reports("sqlite", &[], &actions, &views) {
        for unit in &out.report.units {
            assert!(
                unit.gaps.iter().all(|g| g.construct != LAZY),
                "{} {:?}",
                unit.id,
                unit.gaps
            );
        }
    }
}

// MySQL and `jsonb` give a JSON column's keys back in their own order. PHP's model keeps the
// value it was given.
#[test]
fn a_created_model_keeps_the_json_the_request_left_optional() {
    let actions = [
        (
            "optional",
            "public function optional(Request $request) { $data = $request->validate(['name' => 'required|string', 'payload' => 'nullable|array']); return response()->json(Entry::create($data)); }\n",
        ),
        (
            "saved",
            "public function saved(Request $request) { $data = $request->validate(['name' => 'required|string', 'payload' => 'required|array']); $entry = new Entry(); $entry->name = $data['name']; $entry->payload = $data['payload']; $entry->save(); return response()->json($entry); }\n",
        ),
    ];
    let [rust, _] = reports("mysql", &[], &actions, &[]);
    for (action, _) in &actions {
        let id = format!(r"handler:App\Http\Controllers\BargeController@{action}");
        let found = gaps(&rust, &id);
        assert!(found.is_empty(), "{action}: {found:?}");
    }
    let code: String = rust
        .files
        .iter()
        .filter(|f| f.path.ends_with("barge_controller.rs"))
        .map(|f| f.contents.as_str())
        .collect();
    assert_eq!(code.matches("cognate_row.payload = ").count(), 2, "{code}");
}

/// Why `App\Models\Barge` stays in PHP on both targets, with one more column of type `ty` and
/// the cast `cast`; `None`: both generate the model and the action that shows it.
fn column_kept(ty: &str, shown: &str, cast: Option<&str>) -> Option<String> {
    named_column_kept("level", ty, shown, cast)
}

fn named_column_kept(name: &str, ty: &str, shown: &str, cast: Option<&str>) -> Option<String> {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../cognate-gen/tests/fixtures/routes-app");
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    strict(app);
    for path in ["app/Http/Controllers", "app/Models"] {
        std::fs::create_dir_all(app.join(path)).unwrap();
    }
    let casts = cast.map_or(String::new(), |c| {
        format!("protected $casts = ['{name}' => '{c}'];")
    });
    for (path, text) in [
        (
            "composer.json",
            r#"{"autoload":{"psr-4":{"App\\":"app/"}}}"#.to_owned(),
        ),
        (
            "app/Models/Barge.php",
            format!(
                "<?php\nnamespace App\\Models;\nclass Barge extends \\Illuminate\\Database\\Eloquent\\Model {{ {casts} }}\n"
            ),
        ),
        (
            "app/Http/Controllers/BargeController.php",
            "<?php\nnamespace App\\Http\\Controllers;\nuse App\\Models\\Barge;\nclass BargeController {\npublic function show(Barge $barge) { return response()->json($barge); }\n}\n".to_owned(),
        ),
    ] {
        std::fs::write(app.join(path), text).unwrap();
    }
    let mut facts: serde_json::Value =
        serde_json::from_slice(&std::fs::read(fixture.join("php-facts.json")).unwrap()).unwrap();
    let mut route = facts["laravel"]["routes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["action"] == r"App\Http\Controllers\BargeController@rename")
        .unwrap()
        .clone();
    route["action"] = r"App\Http\Controllers\BargeController@show".into();
    route["method"] = "GET|HEAD".into();
    facts["laravel"]["routes"] = serde_json::json!([route]);
    let models = facts["laravel"]["models"].as_array_mut().unwrap();
    models.retain(|m| m["class"] == r"App\Models\Barge");
    let columns = models[0]["raw"]["attributes"].as_array_mut().unwrap();
    let mut column = columns
        .iter()
        .find(|c| c["name"] == "name")
        .unwrap()
        .clone();
    column["name"] = name.into();
    column["type"] = shown.into();
    column["nullable"] = true.into();
    column["cast"] = serde_json::json!(cast);
    columns.push(column);
    let path = app.join("facts.json");
    std::fs::write(&path, serde_json::to_vec(&facts).unwrap()).unwrap();
    let schema = app.join("schema.json");
    let tables = serde_json::json!({"schema":"cognate.db-schema/1","driver":"mysql","tables":[{
        "name":"barges","mysql_collation":"utf8mb4_unicode_ci","columns":[
            {"name":"id","type":"bigint unsigned","nullable":false,"auto_increment":true},
            {"name":"name","type":"varchar(255)","nullable":false},
            {"name":name,"type":ty,"nullable":true},
            {"name":"created_at","type":"timestamp","nullable":true},
            {"name":"updated_at","type":"timestamp","nullable":true}],"primary_key":["id"]}]});
    std::fs::write(&schema, serde_json::to_vec(&tables).unwrap()).unwrap();
    let options = Options {
        app_dir: app.to_owned(),
        php_facts: path,
        schema: SchemaSource::File(schema),
        audit: None,
        package: Some("checked-columns".into()),
        cognate: Default::default(),
        decisions: None,
        php_session: false,
        untranslated: cognate_gen::Untranslated::Stub,
        php: None,
        diff: None,
    };
    let rust = cognate_gen::generate(&options).unwrap();
    let (facts, db) = cognate_gen::load(&options).unwrap();
    let go = cognate_go_gen::render(
        cognate_gen::analyze(&options, facts, db).unwrap(),
        &LaravelGo::new(None),
    );
    let [rust, go] = [rust, go].map(|out| {
        let unit = |id: &str| out.report.units.iter().find(|u| u.id == id).unwrap();
        let model = unit(r"model:App\Models\Barge");
        let shown = unit(r"handler:App\Http\Controllers\BargeController@show");
        let kept = model.status == cognate_gen::report::Status::KeptInPhp;
        if kept {
            assert_ne!(shown.status, cognate_gen::report::Status::Generated);
        }
        kept.then(|| format!("{:?} {:?}", model.reasons, model.gaps))
    });
    assert_eq!(rust.is_some(), go.is_some(), "{name} {ty} {cast:?}");
    rust
}

// PHP answers `null` for the related row that isn't there. Laravel Rust fails to load it, unless
// the relation is an `Option`: only a constraint rules it out, and on MySQL one on whole numbers.
#[test]
fn a_required_foreign_key_without_a_constraint_may_have_no_row() {
    let action = (
        "loaded",
        "public function loaded() { return Entry::with('barge')->with('named')->orderBy('id')->get(); }\n",
    );
    for (driver, constraint, barge) in [
        ("mysql", false, "BelongsTo<Option<Barge>>"),
        ("mysql", true, "BelongsTo<Barge>"),
        ("sqlite", false, "BelongsTo<Option<Barge>>"),
        ("sqlite", true, "BelongsTo<Barge>"),
    ] {
        let [rust, go] = reports_of(driver, &[], &[action], &[], Some(constraint));
        for out in [&rust, &go] {
            let found = gaps(out, r"handler:App\Http\Controllers\BargeController@loaded");
            assert!(found.is_empty(), "{driver} {constraint}: {found:?}");
        }
        let code: String = rust
            .files
            .iter()
            .filter(|f| f.path.ends_with(".rs"))
            .map(|f| f.contents.as_str())
            .collect();
        for line in [
            format!("pub barge: {barge},"),
            "pub named: BelongsTo<Option<Barge>>,".to_owned(),
        ] {
            assert!(code.contains(&line), "{driver} {constraint}: {line}");
        }
    }
}

#[test]
fn mysql_reads_whole_number_and_boolean_columns() {
    for ty in ["tinyint", "smallint", "mediumint", "int", "bigint"] {
        for ty in [ty.to_owned(), format!("{ty} unsigned")] {
            for cast in [None, Some("integer"), Some("boolean")] {
                assert_eq!(column_kept(&ty, &ty, cast), None, "{ty} {cast:?}");
            }
        }
    }
    for cast in [None, Some("boolean")] {
        assert_eq!(column_kept("tinyint(1)", "tinyint(1)", cast), None);
    }
}

#[test]
fn mysql_reads_times_and_long_text_columns_of_any_name() {
    for ty in ["timestamp", "timestamp(6)", "datetime", "datetime(6)"] {
        for cast in [None, Some("datetime")] {
            assert_eq!(column_kept(ty, ty, cast), None, "{ty} {cast:?}");
        }
    }
    for ty in ["tinytext", "text", "mediumtext", "longtext", "char(36)"] {
        assert_eq!(column_kept(ty, ty, None), None, "{ty}");
    }
}

#[test]
fn mysql_reads_decimal_float_and_date_columns() {
    for (ty, casts) in [
        (
            "decimal(8,2)",
            &[None, Some("float"), Some("decimal:2")][..],
        ),
        ("double", &[None, Some("float")]),
        ("float", &[None, Some("float")]),
        ("date", &[None, Some("date")]),
    ] {
        for cast in casts {
            assert_eq!(column_kept(ty, ty, *cast), None, "{ty} {cast:?}");
        }
    }
}

/// The field of such a column has another name than the column: every rule of the row's columns
/// is about the column.
#[test]
fn mysql_reads_columns_whose_name_is_no_rust_field_name() {
    let types = [
        ("varchar(255)", None),
        ("text", None),
        ("char(36)", None),
        ("int", None),
        ("tinyint(1)", Some("boolean")),
        ("decimal(8,2)", None),
        ("double", None),
        ("date", Some("date")),
        ("timestamp", Some("datetime")),
        ("json", Some("array")),
    ];
    for name in ["type", "match", "levelType"] {
        for (ty, cast) in types {
            assert_eq!(named_column_kept(name, ty, ty, cast), None, "{name} {ty}");
        }
    }
    let names = "abstract as async await become box break const continue crate do dyn else enum \
                 extern false final fn for gen if impl in let loop macro mod move mut override \
                 priv pub ref return self Self static struct super trait true try typeof union \
                 unsafe unsized use virtual where while yield";
    for (name, (ty, cast)) in names.split_whitespace().zip(types.into_iter().cycle()) {
        assert_eq!(named_column_kept(name, ty, ty, cast), None, "{name} {ty}");
    }
}

/// `NoteController@board` with this body, in an app whose tenant extends `parent`, on MySQL with
/// stancl/tenancy `version` in the lock file. The app has no `vendor`: the package's source is
/// never read.
fn tenant_board(parent: &str, version: &str, body: &str) -> [Generated; 2] {
    tenant_board_and_job(parent, version, body, "")
}

/// The same with `job` before the statements of the fixture's job.
fn tenant_board_and_job(parent: &str, version: &str, body: &str, job: &str) -> [Generated; 2] {
    tenant_board_on("mysql", parent, version, &[body], job, "")
}

/// The same on `database`, `mysql` or the fixture's own `pgsql`, with `note` in the class of the
/// notes. The setting `tenancy.notes_connection` names the database's connection. Each body after the
/// first is one of an action of its own, `board1` and on.
fn tenant_board_on(
    database: &str,
    parent: &str,
    version: &str,
    bodies: &[&str],
    job: &str,
    note: &str,
) -> [Generated; 2] {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../cognate-gen/tests/fixtures/tenant-app");
    let dir = tempfile::tempdir().unwrap();
    let app_dir = dir.path().join("app");
    copy_app(&fixture.join("app"), &app_dir);
    let mysql = database == "mysql";
    if mysql {
        strict(&app_dir);
    }
    let change = |path: &str, from: &str, to: &str| {
        let path = app_dir.join(path);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{from}");
        std::fs::write(&path, text.replacen(from, to, 1)).unwrap();
    };
    change(
        "app/Models/Tenant.php",
        r"Stancl\Tenancy\Database\Models\Tenant",
        parent,
    );
    change(
        "composer.lock",
        "\"name\": \"stancl/tenancy\",\n            \"version\": \"v3.10.1\"",
        &format!("\"name\": \"stancl/tenancy\",\n            \"version\": \"{version}\""),
    );
    // The package's own configuration makes the tenant's key a text. The fixture's names the
    // central connection.
    change(
        "config/tenancy.php",
        "return [",
        &format!(
            r"return ['id_generator' => \Stancl\Tenancy\UUIDGenerator::class, 'notes_connection' => '{database}',"
        ),
    );
    change(
        "app/Models/Note.php",
        "class Note extends Model\n{\n",
        &format!("class Note extends Model\n{{\n{note}"),
    );
    change(
        "app/Http/Middleware/TenantFromSignedToken.php",
        "Tenant::on('pgsql')",
        &format!("Tenant::on('{database}')"),
    );
    let handle = "        $note = Note::query()->find($this->noteId);";
    change(
        "app/Jobs/MarkNoteSeen.php",
        handle,
        &format!("{job}{handle}"),
    );
    let controller = app_dir.join("app/Http/Controllers/NoteController.php");
    let text = std::fs::read_to_string(&controller).unwrap();
    let start = text
        .find("        $found = Tenant::find($tenant);")
        .unwrap();
    let end = start + text[start..].find("\n    }").unwrap();
    let body = bodies[0];
    let more: String = bodies[1..]
        .iter()
        .zip(1..)
        .map(|(body, n)| {
            format!(
                "\n    }}\n\n    public function board{n}(string $tenant)\n    {{\n        {body}"
            )
        })
        .collect();
    std::fs::write(
        &controller,
        format!("{}        {body}{more}{}", &text[..start], &text[end..]).replacen(
            "use App\\Models\\Tenant;",
            "use App\\Models\\Tenant;\nuse Illuminate\\Support\\Facades\\DB;",
            1,
        ),
    )
    .unwrap();
    let times =
        |name: &str| serde_json::json!({"name": name, "type": "timestamp", "nullable": true});
    let schema = serde_json::json!({
        "schema": "cognate.db-schema/1",
        "driver": "mysql",
        "schemas": ["central", "tenant"],
        "tables": [
            {
                "name": "tenants",
                "mysql_collation": "utf8mb4_unicode_ci",
                "columns": [
                    {"name": "id", "type": "varchar(255)", "nullable": false},
                    times("created_at"),
                    times("updated_at"),
                    {"name": "data", "type": "json", "nullable": true}
                ],
                "primary_key": ["id"]
            },
            {
                "schema": "tenant",
                "name": "notes",
                "mysql_collation": "utf8mb4_unicode_ci",
                "columns": [
                    {"name": "id", "type": "bigint unsigned", "nullable": false, "auto_increment": true},
                    {"name": "title", "type": "varchar(255)", "nullable": false},
                    times("created_at"),
                    times("updated_at")
                ],
                "primary_key": ["id"]
            }
        ]
    });
    let path = dir.path().join("schema.json");
    if mysql {
        std::fs::write(&path, serde_json::to_vec(&schema).unwrap()).unwrap();
    } else {
        std::fs::copy(fixture.join("schema.json"), &path).unwrap();
    }
    // The models as the facts have them with this database: on the default connection.
    let facts = dir.path().join("php-facts.json");
    let text = std::fs::read_to_string(fixture.join("php-facts.json")).unwrap();
    let text = text.replace(
        r#""database": "pgsql""#,
        &format!(r#""database": "{database}""#),
    );
    let mut read: serde_json::Value = serde_json::from_str(&text).unwrap();
    let routes = read["laravel"]["routes"].as_array_mut().unwrap();
    let board = r"App\Http\Controllers\NoteController@board";
    let board = routes
        .iter()
        .find(|r| r["action"] == board)
        .unwrap()
        .clone();
    for n in 1..bodies.len() {
        let mut route = board.clone();
        route["action"] = format!("{}{n}", board["action"].as_str().unwrap()).into();
        route["uri"] = format!("{}/{n}", board["uri"].as_str().unwrap()).into();
        routes.push(route);
    }
    std::fs::write(&facts, serde_json::to_vec(&read).unwrap()).unwrap();
    let options = Options {
        app_dir,
        php_facts: facts,
        audit: None,
        schema: SchemaSource::File(path),
        package: Some("mysql-fixture".to_owned()),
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
    [rust, cognate_go_gen::render(ir, &LaravelGo::new(None))]
}

/// A tenant's row is in the central database. Where that is known of a package whose source isn't
/// read, the query names the central connection; where it isn't, the handler answers 501. Neither
/// reads the tenant's own database.
#[test]
fn a_tenant_of_an_unread_package_is_never_read_in_the_tenants_database() {
    const PACKAGE: &str = r"Stancl\Tenancy\Database\Models\Tenant";
    const BOARD: &str = r"handler:App\Http\Controllers\NoteController@board";
    let find = "return response()->json(['id' => Tenant::findOrFail($tenant)->id]);";
    let mut bad = Vec::new();
    for (n, out) in tenant_board(PACKAGE, "v3.10.1", find).iter().enumerate() {
        let central = ["laravel::db::using_connection(", "php.OnNamed("][n];
        let found = gaps(out, BOARD);
        let named = out
            .files
            .iter()
            .any(|f| f.path.contains("note_controller") && f.contents.contains(central));
        if !found.is_empty() || !named {
            bad.push(format!("target {n}: a known package: {found:?}"));
        }
    }
    // `on()` names a connection PHP doesn't use for a tenant: the package's `getConnectionName()`
    // wins. The middleware that starts the tenant finds it so.
    let on = "$found = Tenant::on('mysql')->find($tenant); return response()->json(['found' => $found !== null]);";
    for (n, out) in tenant_board(PACKAGE, "v3.10.1", on).iter().enumerate() {
        let central = [
            r#"laravel::db::using_connection(crate::php::connection_name(crate::php::config_text("tenancy.database.central_connection")?, "tenancy.database.central_connection")?,"#,
            r#"php.OnNamed(r, "tenancy.database.central_connection", "DB_CONNECTION", "#,
        ][n];
        for (id, file) in [
            (BOARD, "note_controller"),
            (
                r"middleware:App\Http\Middleware\TenantFromSignedToken",
                ["tenant_from_signed_token", "handlers/middleware.go"][n],
            ),
        ] {
            let found = gaps(out, id);
            let named = out
                .files
                .iter()
                .any(|f| f.path.contains(file) && f.contents.contains(central));
            if !found.is_empty() || !named {
                bad.push(format!("target {n}: {id}, on(): {found:?}, {named}"));
            }
        }
    }
    // Refused, and for the package: another reason would hide that nothing asks about it.
    for (parent, version, body, why) in [
        (PACKAGE, "v3.9.0", find, "v3.9.0"),
        (
            r"Harbour\Tenancy\BaseTenant",
            "v3.10.1",
            find,
            r"`Harbour\Tenancy\BaseTenant`: its source isn't in the app, and no checked package class",
        ),
        (
            PACKAGE,
            "v3.10.1",
            "Tenant::findOrFail($tenant)->delete(); return response()->noContent();",
            r"its parent `Stancl\Tenancy\Database\Models\Tenant` isn't the app's",
        ),
    ] {
        for (n, out) in tenant_board(parent, version, body).iter().enumerate() {
            let found = gaps(out, BOARD);
            if !found.iter().any(|g| g.contains(why)) {
                bad.push(format!("target {n}: {parent} {version}: {body}: {found:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// After an error left the callback of `$tenant->run()` or `tenancy()->central()`, stancl/tenancy
/// stays in the callback's tenant (`cognate-gen/tests/fixtures/tenant-errors.json`) and the
/// generated scope doesn't. What may read the tenant then is a gap: in the `catch`, after a method
/// that caught it, in a middleware around the request, in a job's `failed()`. The rest translates.
#[test]
fn what_reads_the_tenant_after_a_caught_error_of_another_tenants_callback_is_a_gap() {
    const PACKAGE: &str = r"Stancl\Tenancy\Database\Models\Tenant";
    const BOARD: &str = r"handler:App\Http\Controllers\NoteController@board";
    const JOB: &str = r"job:App\Jobs\MarkNoteSeen";
    const GAP: &str = "code after a caught error of $tenant->run() or tenancy()->central()";
    const FAIL: &str = "abort_if($tenant === 'gone', 409);";
    let central = format!("tenancy()->central(function () use ($tenant) {{ {FAIL} }});");
    let run = format!("$other->run(function () use ($tenant) {{ {FAIL} }});");
    let transaction = format!(
        "tenancy()->central(function () use ($tenant) {{ DB::transaction(function () use ($tenant) {{ {FAIL} }}); }});"
    );
    let reads = "return response()->json(['notes' => Note::query()->count()]);";
    let quiet = "return response()->json(['tenant' => $tenant]);";
    let own = "return response()->json(['id' => Tenant::findOrFail($tenant)->id]);";
    let caught = |inside: &str, then: &str| {
        format!(
            "$other = Tenant::findOrFail($tenant); try {{ {inside} }} catch (\\Throwable $e) {{ {then} }} return response()->noContent();"
        )
    };
    let method = |then: &str| {
        format!(
            "$gone = $this->gone($tenant); {then}\n    }}\n\n    private function gone(string $tenant): bool\n    {{\n        try {{ {central} }} catch (\\Throwable $e) {{ return true; }} return false;"
        )
    };
    // The `catch` throws the exception a method makes of the caught one.
    let mapped = |first: &str, text: &str| {
        format!(
            r#"try {{ {central} }} catch (\RuntimeException $e) {{ throw $this->refused($e); }} {quiet}
    }}

    private function refused(\RuntimeException $e): \App\Exceptions\NoteException
    {{
        {first}
        $code = $e->getMessage();
        $status = $code === 'closed' || $code === 'used_up' ? 409 : 422;

        return new \App\Exceptions\NoteException({text}, $code, $status);"#
        )
    };
    let words = "match ($code) { 'closed' => 'It is closed.', 'used_up' => 'None is left.', default => 'It failed.' }";
    let mut bad = Vec::new();
    for (name, body, gap) in [
        ("an exception of the caught one", mapped("", words), false),
        (
            "an exception of the caught one, after a query",
            mapped("$left = Note::query()->count();", words),
            true,
        ),
        (
            "an exception of the caught one, with a query",
            mapped("", "'Of '.Note::query()->count()"),
            true,
        ),
        (
            "an exception of the caught one, after the tenant's key",
            mapped("$key = tenant()?->getTenantKey();", words),
            true,
        ),
        // A model with a connection of its own is read there, whatever the tenant.
        ("central(), a central model", caught(&central, own), false),
        ("run(), a central model", caught(&run, own), false),
        (
            "central(), a central model, then a query",
            caught(
                &central,
                &format!("$id = Tenant::findOrFail($tenant)->id; {reads}"),
            ),
            true,
        ),
        ("central(), a query", caught(&central, reads), true),
        ("central(), nothing", caught(&central, quiet), false),
        ("run(), a query", caught(&run, reads), true),
        ("run(), nothing", caught(&run, quiet), false),
        (
            "a transaction in central()",
            caught(&transaction, reads),
            true,
        ),
        (
            "a transaction in central(), nothing",
            caught(&transaction, quiet),
            false,
        ),
        ("no other tenant", caught(FAIL, reads), false),
        (
            "the tenant's key",
            caught(
                &central,
                "return response()->json(['key' => tenant()?->getTenantKey()]);",
            ),
            true,
        ),
        (
            "a job",
            caught(
                &central,
                "MarkNoteSeen::dispatch(1); return response()->noContent();",
            ),
            true,
        ),
        (
            "back in a tenant",
            caught(
                &central,
                "$n = $other->run(function () { return Note::query()->count(); }); return response()->json(['notes' => $n]);",
            ),
            false,
        ),
        ("a method caught it", method(reads), true),
        ("a method caught it, nothing", method(quiet), false),
        ("not caught", format!("{central} {reads}"), false),
    ] {
        for (n, out) in tenant_board(PACKAGE, "v3.10.1", &body).iter().enumerate() {
            let found = gaps(out, BOARD);
            let ok = if gap {
                found.iter().any(|g| g.starts_with(GAP))
            } else {
                found.is_empty()
            };
            if !ok {
                bad.push(format!("target {n}: {name}: {found:?}"));
            }
        }
    }
    // A handler with a later gap keeps what is before it, but not such a `catch`.
    for (then, kept) in [(reads, false), (quiet, true)] {
        let body = caught(&central, then).replace(
            "return response()->noContent();",
            "DB::table('notes')->truncate(); return response()->noContent();",
        );
        for (n, out) in tenant_board(PACKAGE, "v3.10.1", &body).iter().enumerate() {
            let found = gaps(out, BOARD);
            let runs = out.files.iter().any(|f| {
                f.path.contains("note_controller")
                    && f.contents
                        .split("NoteController@")
                        .any(|of| of.starts_with("board`") && of.contains("Translated up to `"))
            });
            if found.is_empty() || found.iter().any(|g| g.starts_with(GAP)) == kept || runs != kept
            {
                bad.push(format!(
                    "target {n}: before a gap, {kept}: {runs}, {found:?}"
                ));
            }
        }
    }
    // The route's middleware counts the tenant's notes after the handler; the job's `failed()`
    // reads one.
    for (body, job, gap) in [
        (
            format!("{central} {quiet}"),
            "tenancy()->central(function () { \\App\\Models\\Tenant::findOrFail('gone'); });",
            true,
        ),
        (quiet.to_owned(), "", false),
    ] {
        for (n, out) in tenant_board_and_job(PACKAGE, "v3.10.1", &body, job)
            .iter()
            .enumerate()
        {
            let routes: Vec<&str> = out
                .report
                .routes
                .route_gaps
                .iter()
                .filter(|g| g.route.contains("v1/boards/"))
                .map(|g| g.gap.as_str())
                .collect();
            if routes
                .iter()
                .any(|g| g.contains("StampNoteTitles after an error of"))
                != gap
            {
                bad.push(format!("target {n}: the middleware, {gap}: {routes:?}"));
            }
            let found = gaps(out, JOB);
            if found.iter().any(|g| g.starts_with(GAP)) != gap || (!gap && !found.is_empty()) {
                bad.push(format!("target {n}: failed(), {gap}: {found:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// After such an error a query on a connection the model names itself (`$connection`) is the same in
/// every tenant, and so is one on a connection `on()` names: both translate. The tenant's own
/// connection by its name, one a setting names and, on MySQL, any other than `mysql` are refused with
/// or without such an error: the generated application doesn't set them up.
#[test]
fn a_query_on_a_named_connection_after_a_caught_error_of_another_tenants_callback() {
    const PACKAGE: &str = r"Stancl\Tenancy\Database\Models\Tenant";
    const BOARD: &str = r"handler:App\Http\Controllers\NoteController@board";
    const GAP: &str = "code after a caught error of $tenant->run() or tenancy()->central()";
    const FIXED: &str = "    protected $connection = 'pgsql';\n";
    const ON_MYSQL: &str = "    protected $connection = 'mysql';\n";
    const TENANTS: &str = "    protected $connection = 'tenant';\n";
    const SETTING: &str = "    public function getConnectionName()\n    {\n        return config('tenancy.notes_connection');\n    }\n";
    let reads = "return response()->json(['notes' => Note::query()->count()]);";
    let on = |name: &str| {
        format!(
            "$found = Note::on('{name}')->find(1); return response()->json(['found' => $found !== null]);"
        )
    };
    let (mysql, pgsql) = (on("mysql"), on("pgsql"));
    let mut bad = Vec::new();
    // One application for each class of the notes, with an action for each question. The last value
    // says whether both targets refuse the same query without such an error.
    let own = "the model's own connection";
    let named = "a connection on() names";
    for (database, note, asked, refused) in [
        ("pgsql", FIXED, &[(own, reads)][..], None),
        ("pgsql", "", &[(named, pgsql.as_str())][..], None),
        ("mysql", "", &[(named, mysql.as_str())][..], None),
        ("mysql", ON_MYSQL, &[(own, reads)][..], Some(false)),
        ("pgsql", TENANTS, &[][..], Some(true)),
        ("pgsql", SETTING, &[][..], Some(true)),
        ("mysql", TENANTS, &[][..], Some(true)),
        ("mysql", SETTING, &[][..], Some(true)),
    ] {
        // The query itself is the first action.
        let mut bodies = vec![reads.to_owned()];
        let mut cases = Vec::new();
        for (name, then) in asked {
            for (callback, open) in [
                ("central()", "tenancy()->central("),
                ("run()", "$other->run("),
            ] {
                cases.push((*name, callback));
                bodies.push(format!(
                    "$other = Tenant::findOrFail($tenant); try {{ {open}function () use ($tenant) {{ abort_if($tenant === 'gone', 409); }}); }} catch (\\Throwable $e) {{ {then} }} return response()->noContent();"
                ));
            }
        }
        let bodies: Vec<&str> = bodies.iter().map(String::as_str).collect();
        let outs = tenant_board_on(database, PACKAGE, "v3.10.1", &bodies, "", note);
        for (n, out) in outs.iter().enumerate() {
            for (i, (name, callback)) in cases.iter().enumerate() {
                let found = gaps(out, &format!("{BOARD}{}", i + 1));
                if !found.is_empty() {
                    bad.push(format!(
                        "target {n}: {callback}, {name}, {database}: {found:?}"
                    ));
                }
            }
            let found = gaps(out, BOARD);
            if let Some(refused) = refused
                && (found.is_empty() == refused || found.iter().any(|g| g.starts_with(GAP)))
            {
                bad.push(format!(
                    "target {n}: no error, {database}, {note}: {found:?}"
                ));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Whether the setting names a connection the generated application knows is seen when it runs. An
/// action asks before its first write. A queued job can't, so the report names it and its route.
#[test]
fn the_connection_a_setting_names_is_asked_for_before_the_first_write() {
    const PACKAGE: &str = r"Stancl\Tenancy\Database\Models\Tenant";
    const WHY: &str = "the connection `config('tenancy.database.central_connection')` names";
    let write = "Note::query()->where('title', 'a')->update(['title' => 'b']);";
    let body =
        format!("{write} return response()->json(['id' => Tenant::findOrFail($tenant)->id]);");
    let job = format!(
        "{write} if (\\App\\Models\\Tenant::query()->where('id', 'gone')->exists()) {{ return; }}\n"
    );
    let mut bad = Vec::new();
    for database in ["pgsql", "mysql"] {
        let outs = tenant_board_on(database, PACKAGE, "v3.10.1", &[&body], &job, "");
        for (n, out) in outs.iter().enumerate() {
            let [open, check] = [
                [
                    "pub async fn board(",
                    "only_stops(crate::php::connection_name(",
                ],
                ["func NoteControllerBoard(", "php.ConnectionNamed("],
            ][n];
            let file = (out.files.iter())
                .find(|f| f.path.contains("handlers/note_controller"))
                .unwrap();
            let board = file.contents.split_once(open).unwrap().1;
            let board = board.split("\n}\n").next().unwrap();
            let first = match (board.find(check), board.find("title")) {
                (Some(check), Some(write)) => check < write,
                _ => false,
            };
            if !first {
                bad.push(format!("target {n}, {database}: {board}"));
            }
            let late = |id: &str| {
                let unit = out.report.units.iter().find(|u| u.id == id);
                let unit = serde_json::to_value(unit.unwrap_or_else(|| panic!("no unit {id}")));
                unit.unwrap()["details"]["stops_after_write"].to_string()
            };
            for (id, named) in [
                (r"handler:App\Http\Controllers\NoteController@board", false),
                (r"job:App\Jobs\MarkNoteSeen", true),
                (r"handler:App\Http\Controllers\NoteController@seen", true),
            ] {
                let found = late(id);
                if found.contains(WHY) != named {
                    bad.push(format!("target {n}, {database}: {id}: {found}"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// The same in an application without a tenant model: whatever may throw in the callback, and
/// whatever the `catch` writes then on the current connection.
#[test]
fn a_write_after_a_caught_error_of_central_is_a_gap_without_a_tenant_model() {
    const STORE: &str = r"handler:App\Http\Controllers\BerthController@store";
    const GAP: &str = "code after a caught error of $tenant->run() or tenancy()->central()";
    const ABORT: &str = "if (Berth::query()->where('id', 2)->exists()) { abort(409); }";
    const UPDATE: &str = "Mark::query()->where('id', 1)->update(['name' => 'lost']);";
    let mut bad = Vec::new();
    // Each of these may throw; the last three may have a gap of their own.
    let sources = [
        ("abort()", ABORT, false),
        ("findOrFail()", "Berth::query()->findOrFail(2);", false),
        (
            "a query",
            "Berth::query()->where('id', 2)->update(['name' => 'b']);",
            false,
        ),
        ("throw", "if (Berth::query()->where('id', 2)->exists()) { throw new \\RuntimeException('lost'); }", false),
        ("a method", "$this->leave();", true),
        (
            "validate()",
            "request()->validate(['name' => 'required']);",
            true,
        ),
        (
            "authorize()",
            "\\Illuminate\\Support\\Facades\\Gate::authorize('moor');",
            true,
        ),
    ]
    .map(|(name, inside, own)| (name, inside, UPDATE, Some(own)));
    let writes = [
        ("delete()", "Mark::query()->where('id', 1)->delete();"),
        ("create()", "Mark::query()->create(['name' => 'lost']);"),
        (
            "updateOrCreate()",
            "Mark::query()->updateOrCreate(['name' => 'lost'], ['name' => 'lost']);",
        ),
        (
            "save()",
            "$mark = Mark::query()->where('id', 1)->firstOrFail(); $mark->name = 'lost'; $mark->save();",
        ),
    ]
    .map(|(name, write)| (name, ABORT, write, Some(false)));
    // The central database is the same one either way.
    let central = [(
        "a central model",
        ABORT,
        "Berth::query()->where('id', 1)->update(['name' => 'kept']);",
        None,
    )];
    for (name, inside, write, gap) in sources.into_iter().chain(writes).chain(central) {
        let store = format!(
            "try {{ tenancy()->central(function () {{ {inside} }}); }} catch (\\Throwable $e) {{ {write} return response()->noContent(); }} return response()->noContent();"
        );
        for (n, out) in berth_app("mysql", true, "", &store).iter().enumerate() {
            let found = gaps(out, STORE);
            let named = found.iter().any(|g| g.starts_with(GAP));
            let ok = match gap {
                Some(own) => named || (own && !found.is_empty()),
                None => found.is_empty(),
            };
            if !ok {
                bad.push(format!("target {n}: {name}: {found:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// A controller's `store` (updateOrCreate) and `draft` (firstOrNew and save) of a model whose
/// observer has `created` and `updated` with this body. The model is a central one, or the
/// controller names its connection with `on()`.
fn observed_berth(central: bool, body: &str) -> [Generated; 2] {
    observed_berth_on("mysql", central, body)
}

fn observed_berth_on(driver: &str, central: bool, body: &str) -> [Generated; 2] {
    berth_app(
        driver,
        central,
        body,
        "BERTH->updateOrCreate(['name' => 'a'], ['name' => 'b']); return response()->noContent();",
    )
}

/// The same with this body of `store`.
fn berth_app(driver: &str, central: bool, body: &str, store: &str) -> [Generated; 2] {
    let (id, text, time) = if driver == "mysql" {
        ("bigint unsigned", "varchar(255)", "timestamp")
    } else {
        (
            "bigint",
            "character varying(255)",
            "timestamp(0) without time zone",
        )
    };
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../cognate-gen/tests/fixtures/routes-app");
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    strict(app);
    let write = |path: &str, text: &str| {
        let path = app.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "composer.json",
        r#"{"autoload":{"psr-4":{"App\\":"app/"}}}"#,
    );
    write(
        "config/tenancy.php",
        &format!(
            "<?php return ['bootstrappers' => [], 'database' => ['central_connection' => env('DB_CONNECTION', '{driver}')]];"
        ),
    );
    let (connection, berth) = if central {
        (
            "public function getConnectionName(): ?string { return config('tenancy.database.central_connection'); }",
            "Berth::query()",
        )
    } else {
        ("", "Berth::on('mysql')")
    };
    write(
        "config/queue.php",
        "<?php return ['default' => 'sync', 'connections' => ['sync' => ['driver' => 'sync']]];",
    );
    write(
        "app/Models/Berth.php",
        &format!(
            r"<?php
namespace App\Models;
use Illuminate\Database\Eloquent\Attributes\ObservedBy;
#[ObservedBy(\App\Observers\BerthObserver::class)]
class Berth extends \Illuminate\Database\Eloquent\Model {{
    protected $table = 'barges';
    protected $fillable = ['name'];
    {connection}
}}
"
        ),
    );
    write(
        "app/Models/Mark.php",
        r"<?php
namespace App\Models;
class Mark extends \Illuminate\Database\Eloquent\Model {
    protected $table = 'barges';
    protected $fillable = ['name'];
}
",
    );
    write(
        "app/Jobs/Report.php",
        r"<?php
namespace App\Jobs;
use Illuminate\Contracts\Queue\ShouldQueue;
use Illuminate\Foundation\Bus\Dispatchable;
class Report implements ShouldQueue {
    use Dispatchable;
    public function handle(): void { \App\Models\Mark::query()->create(['name' => 'reported']); }
}
",
    );
    write(
        "app/Support/Named.php",
        r"<?php
namespace App\Support;
interface Named { public function name(): string; }
",
    );
    write(
        "app/Support/Plain.php",
        r"<?php
namespace App\Support;
class Plain implements Named { public function name(): string { return 'plain'; } }
",
    );
    write(
        "app/Support/Trail.php",
        r"<?php
namespace App\Support;
use App\Models\Berth;
use App\Models\Mark;
final class Trail {
    private const HIDDEN = ['secret'];
    public static function log(Berth $berth): void { self::write(['name' => $berth->name, 'secret' => 'x']); }
    public static function named(Berth $berth): void { Mark::query()->create(['name' => self::of(new Plain)]); }
    public static function report(Berth $berth): void { \App\Jobs\Report::dispatch(); }
    public static function enter(Berth $berth): \Illuminate\Http\Response { tenancy()->initialize($berth); return response()->noContent(); }
    private static function write(array $row): void { Mark::query()->create(['name' => self::label($row)]); }
    private static function label(array $row): string { return implode(' ', self::clean($row)); }
    private static function clean(array $row): array { return array_diff_key($row, array_flip(self::HIDDEN)); }
    private static function of(Named $named): string { return $named->name(); }
}
",
    );
    write(
        "app/Observers/BerthObserver.php",
        &format!(
            r"<?php
namespace App\Observers;
use App\Models\Berth;
use App\Models\Mark;
use App\Support\Trail;
class BerthObserver {{
    public function created(Berth $berth): void {{ {body} }}
    public function updated(Berth $berth): void {{ {body} }}
}}
"
        ),
    );
    write(
        "app/Http/Controllers/BerthController.php",
        &r"<?php
namespace App\Http\Controllers;
use App\Models\Berth;
use App\Models\Mark;
class BerthController {
    public function store() { STORE }
    private function leave(): void { abort(409); }
    public function draft() { $berth = BERTH->firstOrNew(['name' => 'a']); $berth->name = 'b'; $berth->save(); return response()->noContent(); }
}
"
        .replace("STORE", store)
        .replace("BERTH", berth),
    );
    let mut facts: serde_json::Value =
        serde_json::from_slice(&std::fs::read(fixture.join("php-facts.json")).unwrap()).unwrap();
    let route = facts["laravel"]["routes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["action"] == r"App\Http\Controllers\BargeController@rename")
        .unwrap()
        .clone();
    let routes: Vec<_> = ["store", "draft"]
        .iter()
        .enumerate()
        .map(|(n, action)| {
            let mut item = route.clone();
            item["order"] = n.into();
            item["action"] = format!(r"App\Http\Controllers\BerthController@{action}").into();
            item["method"] = "POST".into();
            item["uri"] = format!("api/{action}").into();
            item["bindings"] = serde_json::json!([]);
            item
        })
        .collect();
    facts["laravel"]["routes"] = routes.into();
    let barge = facts["laravel"]["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["class"] == r"App\Models\Barge")
        .unwrap()
        .clone();
    let models = ["Berth", "Mark"].map(|name| {
        let mut model = barge.clone();
        let class = format!(r"App\Models\{name}");
        model["class"] = class.clone().into();
        model["raw"]["class"] = class.into();
        model["raw"]["relations"] = serde_json::json!([]);
        if name == "Berth" {
            model["raw"]["observers"] = serde_json::json!([
                {"event": "created", "observer": [r"App\Observers\BerthObserver@created"]},
                {"event": "updated", "observer": [r"App\Observers\BerthObserver@updated"]},
            ]);
        }
        model
    });
    facts["laravel"]["models"] = serde_json::json!(models);
    let path = app.join("facts.json");
    std::fs::write(&path, serde_json::to_vec(&facts).unwrap()).unwrap();
    let schema = app.join("schema.json");
    let mut tables = serde_json::json!({
        "schema": "cognate.db-schema/1",
        "driver": driver,
        "tables": [{
            "name": "barges",
            "schema": "public",
            "columns": [
                {"name": "id", "type": id, "nullable": false, "auto_increment": true},
                {"name": "name", "type": text, "nullable": false},
                {"name": "created_at", "type": time, "nullable": true},
                {"name": "updated_at", "type": time, "nullable": true},
            ],
            "primary_key": ["id"],
        }],
    });
    if driver == "mysql" {
        let table = &mut tables["tables"][0];
        table["mysql_collation"] = "utf8mb4_unicode_ci".into();
        table.as_object_mut().unwrap().remove("schema");
    }
    std::fs::write(&schema, serde_json::to_vec(&tables).unwrap()).unwrap();
    let options = Options {
        app_dir: app.to_owned(),
        php_facts: path,
        schema: SchemaSource::File(schema),
        audit: None,
        package: Some("observed-berth".into()),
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
    [rust, cognate_go_gen::render(ir, &LaravelGo::new(None))]
}

/// PHP runs an observer on the connection that was current before the write went to the model's own:
/// inside a tenant the row it writes is the tenant's (mysql-tenants.go and .rs ask a real server).
#[test]
fn an_observer_of_a_central_model_writes_on_the_current_connection() {
    const STORE: &str = r"handler:App\Http\Controllers\BerthController@store";
    const DRAFT: &str = r"handler:App\Http\Controllers\BerthController@draft";
    const MOVED: &str = "query inside one on a named connection";
    const WRITES: &str = "Mark::query()->create(['name' => $berth->name]);";
    let mut bad = Vec::new();
    let made = observed_berth(true, WRITES);
    for (n, out) in made.iter().enumerate() {
        let found = gaps(out, STORE);
        let back = [
            "laravel::db::using_connection(cognate_current.clone(), ",
            "php.InCurrent(r, ",
        ][n];
        // One for the row that was created and one for the row that was found.
        let times = out
            .files
            .iter()
            .filter(|f| f.path.contains("berth_controller"))
            .map(|f| f.contents.matches(back).count())
            .sum::<usize>();
        // Go has no save() of a model firstOrNew() gave.
        if !found.is_empty() || times != [4, 2][n] {
            bad.push(format!("target {n}: {found:?}, {times} times"));
        }
        let found = gaps(out, DRAFT);
        if found.is_empty() != (n == 0) || found.iter().any(|g| g.contains(MOVED)) {
            bad.push(format!("target {n}: save(): {found:?}"));
        }
    }
    // The array a method of the app's services computes is a value like any other.
    for (n, out) in observed_berth(true, "Trail::log($berth);")
        .iter()
        .enumerate()
    {
        let found = gaps(out, STORE);
        if !found.is_empty() {
            bad.push(format!("target {n}: a service's array: {found:?}"));
        }
    }
    // No test asks a PostgreSQL server which schema has the row, so the observer is a gap there.
    for (n, out) in observed_berth_on("pgsql", true, WRITES).iter().enumerate() {
        for id in [STORE, DRAFT] {
            let found = gaps(out, id);
            if !found.iter().any(|g| g.contains(MOVED)) {
                bad.push(format!("target {n}: {id} on PostgreSQL: {found:?}"));
            }
        }
    }
    // PHP's job waits for whichever transaction is open, the central one's too. A model on another
    // connection than the central one takes it along: a save() or a relation of it in the observer
    // would leave it. A call of an interface's method may run any class's. None is translated.
    let refused = [
        (true, r"\App\Jobs\Report::dispatch();", MOVED),
        (true, "Trail::report($berth);", MOVED),
        (true, "Trail::named($berth);", MOVED),
        (false, WRITES, MOVED),
        // The tenant an observer starts or ends is the request's from there on.
        (true, "tenancy()->end();", MOVED),
        (true, "Trail::enter($berth);", MOVED),
        (
            true,
            "tenancy()->initialize($berth);",
            "tenancy()->initialize() in a function that doesn't return a response",
        ),
    ];
    for (central, body, why) in refused {
        for (n, out) in observed_berth(central, body).iter().enumerate() {
            for id in [STORE, DRAFT] {
                let found = gaps(out, id);
                // Go may name its own reason first for the save() of a model on() gave.
                let own = !central && n == 1 && id == DRAFT && !found.is_empty();
                if !own && !found.iter().any(|g| g.contains(why)) {
                    bad.push(format!(
                        "target {n}: {id}: central {central}: {body} {found:?}"
                    ));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
