//! The session PHP's SQLite or PostgreSQL connection opens (config/database.php), in both targets:
//! each setting is kept, checked at startup, reported or refused.

use std::path::Path;

use cognate_gen::{Options, SchemaSource};
use cognate_go_gen::LaravelGo;

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}

/// src/app.rs, bootstrap/app.go and what the report says of config/database.php.
struct Made {
    rust: String,
    go: String,
    notes: Vec<String>,
}

/// `connection`: the settings of the app's own connection beside its driver; none without it.
fn made(driver: &str, connection: Option<&str>) -> Result<Made, String> {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../cognate-gen/tests/fixtures/routes-app");
    let dir = tempfile::tempdir().unwrap();
    let app_dir = dir.path().join("app");
    copy(&fixture.join("app"), &app_dir);
    std::fs::create_dir_all(app_dir.join("config")).unwrap();
    let own = connection
        .map(|c| format!("'{driver}'=>['driver'=>'{driver}', {c}]"))
        .unwrap_or_default();
    std::fs::write(
        app_dir.join("config/database.php"),
        format!("<?php return ['default'=>'{driver}', 'connections'=>[{own}]];"),
    )
    .unwrap();
    let id = if driver == "sqlite" {
        "integer"
    } else {
        "bigint"
    };
    let schema = dir.path().join("schema.json");
    let tables = serde_json::json!({
        "schema": "cognate.db-schema/1",
        "driver": driver,
        "tables": [{
            "name": "barges",
            "columns": [{"name":"id","type":id,"nullable":false,"auto_increment":true}],
            "primary_key": ["id"],
            "indexes": []
        }],
        "views": []
    });
    std::fs::write(&schema, serde_json::to_vec(&tables).unwrap()).unwrap();
    let options = Options {
        app_dir,
        php_facts: fixture.join("php-facts.json"),
        audit: None,
        schema: SchemaSource::File(schema),
        package: Some("connection-fixture".to_owned()),
        cognate: Default::default(),
        decisions: None,
        php_session: false,
        untranslated: cognate_gen::Untranslated::Stub,
        php: None,
        diff: None,
    };
    let rust = cognate_gen::generate(&options).map_err(|e| e.to_string())?;
    let (facts, db) = cognate_gen::load(&options).unwrap();
    let ir = cognate_gen::analyze(&options, facts, db).unwrap();
    let go = cognate_go_gen::render(ir, &LaravelGo::new(None));
    let file = |all: &[cognate_gen::target::OutFile], path: &str| {
        let found = all.iter().find(|f| f.path == path);
        found
            .unwrap_or_else(|| panic!("no {path}"))
            .contents
            .clone()
    };
    let units = &rust.report.units;
    let unit = units.iter().find(|u| u.id == "config:database").unwrap();
    Ok(Made {
        rust: file(&rust.files, "src/app.rs"),
        go: file(&go.files, "bootstrap/app.go"),
        notes: unit.reasons.clone(),
    })
}

#[test]
fn sqlite_enforces_foreign_keys_where_php_does() {
    const OFF: &str = "PRAGMA foreign_keys = OFF";
    const VARIABLE: &str = r#""DB_FOREIGN_KEYS""#;
    for (connection, off, variable) in [
        (None, true, true),
        (
            Some("'foreign_key_constraints'=>env('DB_FOREIGN_KEYS', true)"),
            true,
            true,
        ),
        (Some("'foreign_key_constraints'=>true"), false, false),
        (Some("'foreign_key_constraints'=>false"), true, false),
        (Some("'prefix'=>''"), true, false),
    ] {
        let made = made("sqlite", connection).unwrap();
        for text in [&made.rust, &made.go] {
            assert_eq!(text.contains(OFF), off, "{connection:?}");
            assert_eq!(text.contains(VARIABLE), variable, "{connection:?}");
        }
    }
}

#[test]
fn postgresql_has_phps_search_path_and_no_weaker_tls() {
    const UTF8: &str = "'charset'=>'utf8'";
    let stock = made("pgsql", None).unwrap();
    for text in [&stock.rust, &stock.go] {
        assert!(text.contains(r#"SET search_path TO \"public\""#), "{text}");
        assert!(text.contains(r#""DB_CHARSET""#), "{text}");
    }
    let made_with = |rest: &str| made("pgsql", Some(&format!("{UTF8}, {rest}"))).unwrap();
    let two = made_with("'search_path'=>'public, shared'");
    for text in [&two.rust, &two.go] {
        assert!(
            text.contains(r#"SET search_path TO \"public\", \"shared\""#),
            "{text}"
        );
    }
    let named = made_with("'search_path'=>env('DB_PATH', 'public')");
    for text in [&named.rust, &named.go] {
        assert!(text.contains(r#""DB_PATH""#), "{text}");
    }
    let tls = made_with("'sslmode'=>'verify-full'");
    for text in [&tls.rust, &tls.go] {
        assert!(text.contains("add it to DATABASE_URL"), "{text}");
    }
    assert!(tls.notes.iter().any(|n| n.contains("sslmode=verify-full")));
}

#[test]
fn postgresql_asks_for_the_servers_zone_where_php_keeps_it() {
    for (connection, asks, variable) in [
        (None, true, false),
        (Some("'charset'=>'utf8', 'timezone'=>null"), true, false),
        (Some("'charset'=>'utf8', 'timezone'=>'UTC'"), false, false),
        (
            Some("'charset'=>'utf8', 'timezone'=>env('DB_ZONE')"),
            true,
            true,
        ),
        (
            Some("'charset'=>'utf8', 'timezone'=>env('DB_ZONE', 'UTC')"),
            false,
            true,
        ),
    ] {
        let made = made("pgsql", connection).unwrap();
        for (text, asked) in [
            (&made.rust, "crate::postgres::SERVER_ZONE"),
            (&made.go, "php.CheckServerZone("),
        ] {
            assert_eq!(text.contains(asked), asks, "{connection:?}: {text}");
            assert_eq!(text.contains("DB_ZONE"), variable, "{connection:?}");
        }
    }
    let sqlite = made("sqlite", None).unwrap();
    assert!(!sqlite.rust.contains("SERVER_ZONE") && !sqlite.go.contains("CheckServerZone"));
}

#[test]
fn a_setting_that_changes_answers_is_refused_and_one_that_does_not_is_reported() {
    for (driver, connection, key) in [
        ("sqlite", "'prefix'=>'app_'", "prefix"),
        (
            "sqlite",
            "'options'=>[\\PDO::ATTR_STRINGIFY_FETCHES=>true]",
            "options",
        ),
        ("pgsql", "'prefix'=>''", "charset"),
        (
            "pgsql",
            "'charset'=>'utf8', 'timezone'=>'Asia/Tokyo'",
            "timezone",
        ),
        (
            "pgsql",
            "'charset'=>'utf8', 'isolation_level'=>'serializable'",
            "isolation_level",
        ),
    ] {
        let error = made(driver, Some(connection)).err().unwrap_or_default();
        let start =
            format!("unsupported config/database.php setting: connections.{driver}.{key}. ");
        assert!(error.starts_with(&start), "{connection}: {error}");
    }
    for (driver, connection, key) in [
        ("sqlite", "'busy_timeout'=>5000", "busy_timeout"),
        (
            "pgsql",
            "'charset'=>'utf8', 'synchronous_commit'=>'off'",
            "synchronous_commit",
        ),
    ] {
        let notes = made(driver, Some(connection)).unwrap().notes;
        let key = format!("connections.{driver}.{key}`");
        assert!(notes.iter().any(|n| n.contains(&key)), "{notes:?}");
    }
    let stock = made("sqlite", Some("'journal_mode'=>null, 'pragmas'=>[]")).unwrap();
    assert!(
        !stock.notes.iter().any(|n| n.contains("DB_JOURNAL_MODE")),
        "{:?}",
        stock.notes
    );
}
