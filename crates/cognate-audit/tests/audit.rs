//! The auditor against the synthetic app in `tests/fixtures/laravel-app`. No network: the
//! audit runs `--offline` against recorded crates.io responses in `tests/fixtures/crates-cache`.
//!
//! `COGNATE_BLESS=1 cargo test -p cognate-audit` rewrites `tests/golden/audit.json`; review the
//! diff before committing it.

use std::fs;
use std::path::PathBuf;

use cognate_audit::report::{PhpFacts, Report};
use cognate_audit::{Options, audit, html, write_outputs};

/// 2026-12-02T00:00:00Z: the day the crates.io fixtures were recorded.
const NOW: u64 = 1_796_169_600;

fn dir(rel: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel)
}

fn options() -> Options {
    Options {
        app_dir: dir("tests/fixtures/laravel-app"),
        php_facts: None,
        offline: true,
        crates_cache: Some(dir("tests/fixtures/crates-cache")),
        now: Some(NOW),
    }
}

fn run(options: &Options) -> Report {
    audit(options).expect("the fixture app audits")
}

#[test]
fn json_matches_the_golden_file() {
    let report = run(&options());
    let json = serde_json::to_string_pretty(&report).unwrap() + "\n";
    let golden = dir("tests/golden/audit.json");
    if std::env::var_os("COGNATE_BLESS").is_some() {
        fs::write(&golden, &json).unwrap();
        return;
    }
    // Git may check the golden file out with CRLF line endings on Windows.
    let expected = fs::read_to_string(&golden)
        .expect("tests/golden/audit.json: run with COGNATE_BLESS=1")
        .replace("\r\n", "\n");
    if json != expected {
        let line = json
            .lines()
            .zip(expected.lines())
            .position(|(a, b)| a != b)
            .map_or_else(
                || {
                    format!(
                        "lengths differ ({} vs {} lines)",
                        json.lines().count(),
                        expected.lines().count()
                    )
                },
                |i| {
                    format!(
                        "first difference at line {}:\n  got:      {}\n  expected: {}",
                        i + 1,
                        json.lines().nth(i).unwrap(),
                        expected.lines().nth(i).unwrap()
                    )
                },
            );
        panic!(
            "audit.json no longer matches tests/golden/audit.json; {line}\nRe-bless with COGNATE_BLESS=1 after reviewing."
        );
    }
}

#[test]
fn counts_each_construct_outside_skipped_directories_and_tests() {
    let r = run(&options());
    let c = &r.constructs;
    assert_eq!(c.raw_sql.count, 7, "{:#?}", c.raw_sql.locations);
    assert_eq!(c.process.count, 5, "{:#?}", c.process.locations);
    assert_eq!(c.dynamic.count, 7, "{:#?}", c.dynamic.locations);
    assert_eq!(c.magic_methods.count, 3, "{:#?}", c.magic_methods.locations);
    assert_eq!(
        c.inline_validation.count, 3,
        "{:#?}",
        c.inline_validation.locations
    );
    assert_eq!(
        (c.form_requests.count, c.form_requests.authorize_true),
        (1, 1)
    );
    assert_eq!(c.lazy_loading.count, 5, "{:#?}", c.lazy_loading.locations);
    assert_eq!(c.global_scopes.count, 2, "{:#?}", c.global_scopes.locations);
    assert_eq!(c.soft_deletes.count, 2, "{:#?}", c.soft_deletes.locations);
    assert_eq!(c.morph.count, 5, "{:#?}", c.morph.locations);

    // vendor/, storage/, bootstrap/cache/ and tests/ hold an exec() each; none is counted.
    let files: Vec<&str> = c
        .process
        .locations
        .iter()
        .map(|l| l.file.as_str())
        .collect();
    assert!(
        files
            .iter()
            .all(|f| *f == "app/Http/Controllers/ReportController.php"),
        "{files:?}"
    );
    assert!(
        r.inventory
            .units
            .iter()
            .all(|u| !u.file.starts_with("vendor/") && !u.file.starts_with("storage/"))
    );
    assert!(
        r.inventory
            .units
            .iter()
            .all(|u| u.file != "bootstrap/cache/services.php")
    );

    // The eager-loaded `featured()` action isn't a lazy-loading candidate; `index()` is.
    let lazy: Vec<(&str, u32)> = c
        .lazy_loading
        .locations
        .iter()
        .map(|l| (l.file.as_str(), l.line))
        .collect();
    assert!(
        lazy.contains(&("app/Http/Controllers/PostController.php", 15)),
        "{lazy:?}"
    );
    assert!(
        !lazy.contains(&("app/Http/Controllers/PostController.php", 25)),
        "{lazy:?}"
    );
}

#[test]
fn sorts_files_into_layers_and_modules() {
    let r = run(&options());
    let layer = |file: &str| {
        r.inventory
            .units
            .iter()
            .find(|u| u.file == file)
            .map(|u| u.layer.as_str())
    };
    assert_eq!(
        layer("app/Filament/Resources/PostResource.php"),
        Some("filament_resource")
    );
    assert_eq!(
        layer("app/Filament/Resources/PostResource/Pages/ListPosts.php"),
        Some("filament_page")
    );
    assert_eq!(
        layer("app/Filament/Widgets/PostStats.php"),
        Some("filament_widget")
    );
    assert_eq!(layer("app/Livewire/Counter.php"), Some("livewire"));
    assert_eq!(layer("app/Models/User.php"), Some("model"));
    assert_eq!(
        layer("app/Http/Requests/StorePostRequest.php"),
        Some("form_request")
    );
    assert_eq!(layer("app/Jobs/ProcessPodcast.php"), Some("job"));
    assert_eq!(
        layer("database/migrations/2026_01_01_000000_create_posts_table.php"),
        Some("migration")
    );
    assert_eq!(
        layer("Modules/Blog/app/Http/Controllers/ArticleController.php"),
        Some("controller")
    );
    assert_eq!(
        layer("resources/views/filament/post-stats.blade.php"),
        Some("view_filament_livewire")
    );
    assert_eq!(layer("tests/Feature/PostTest.php"), Some("test"));
    assert_eq!(r.inventory.modules.len(), 1);
    assert_eq!(r.inventory.modules[0].name, "Blog");
    assert_eq!(r.inventory.totals.files, 29);
    assert_eq!(r.inventory.totals.files_with_parse_errors, 0);
}

#[test]
fn maps_packages_from_the_seed_table_and_the_crates_io_cache() {
    let r = run(&options());
    let package = |name: &str| {
        r.packages
            .direct
            .iter()
            .find(|p| p.name == name)
            .unwrap_or_else(|| panic!("{name}"))
    };
    assert_eq!(package("laravel/framework").category, "builtin");
    assert_eq!(package("filament/filament").category, "gap");
    assert_eq!(package("spatie/laravel-medialibrary").category, "bridge");
    assert_eq!(package("phpunit/phpunit").category, "dev-tooling");
    assert_eq!(package("acme/dev-helper").category, "dev-tooling");
    let permission = package("spatie/laravel-permission");
    assert_eq!(
        (permission.lookup.as_str(), permission.query.as_deref()),
        ("cache", Some("permission"))
    );
    assert!(!permission.candidates.is_empty());
    assert!(
        permission
            .candidates
            .iter()
            .all(|c| c.name != "authentik-client"),
        "unrelated results are filtered"
    );
    let dompdf = package("barryvdh/laravel-dompdf");
    assert_eq!(
        (dompdf.category.as_str(), dompdf.lookup.as_str()),
        ("bridge", "cache")
    );
    let evil = r
        .packages
        .direct
        .iter()
        .find(|p| p.name.contains("script"))
        .unwrap();
    assert_eq!(
        (evil.category.as_str(), evil.lookup.as_str()),
        ("bridge", "offline-miss")
    );

    let transitive = |name: &str| {
        r.packages
            .transitive
            .iter()
            .find(|p| p.name == name)
            .unwrap()
    };
    assert_eq!(transitive("symfony/string").category, "builtin");
    assert_eq!(transitive("symfony/string").via, ["laravel/framework"]);
    assert_eq!(transitive("dompdf/dompdf").category, "bridge");
    assert_eq!(transitive("sebastian/diff").category, "dev-tooling");
    assert_eq!(r.app.laravel_version.as_deref(), Some("v12.40.0"));
}

#[test]
fn html_escapes_text_from_the_audited_app() {
    let mut r = run(&options());
    let page = html::render(&r);
    assert!(page.contains("acme/x&quot;&gt;&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(
        !page.contains("<script"),
        "no script element, from the app or otherwise"
    );

    r.app.name = "<b>app</b>".to_owned();
    r.constructs.form_requests.classes[0].class = "App\\<img src=x onerror=alert(1)>".to_owned();
    r.constructs.lazy_loading.locations[0].relation = "<iframe>".to_owned();
    r.inventory.layers[0].layer = "\"><svg onload=alert(1)>".to_owned();
    r.constructs.raw_sql.locations[0].file = "app/'onmouseover='alert(1).php".to_owned();
    let page = html::render(&r);
    assert!(page.contains("<title>Cognate audit: &lt;b&gt;app&lt;/b&gt;</title>"));
    assert!(page.contains("&quot;&gt;&lt;svg onload=alert(1)&gt;"));
    assert!(page.contains("app/&#39;onmouseover=&#39;alert(1).php"));
    assert!(page.contains("App\\&lt;img src=x onerror=alert(1)&gt;"));
    assert!(page.contains("&lt;iframe&gt;"));
    for raw in ["<b>app</b>", "<svg", "<img", "<iframe"] {
        assert!(!page.contains(raw), "{raw}");
    }
}

#[test]
fn html_is_self_contained() {
    let page = html::render(&run(&options()));
    assert!(page.starts_with("<!DOCTYPE html>"));
    for forbidden in [
        "<script",
        "<link",
        "@import",
        "url(",
        "src=\"http",
        "<iframe",
    ] {
        assert!(!page.contains(forbidden), "{forbidden}");
    }
    assert!(page.contains("prefers-color-scheme:dark"));
}

#[test]
fn php_facts_are_merged() {
    let mut options = options();
    options.php_facts = Some(dir("tests/fixtures/php-facts.json"));
    let r = run(&options);
    let PhpFacts::Collected(facts) = &r.php_facts else {
        panic!("php facts not collected")
    };
    assert!(facts.schema_ok);
    assert!(
        r.warnings.iter().all(|w| !w.contains("schema")),
        "{:?}",
        r.warnings
    );

    let types = facts.types.as_ref().unwrap();
    assert_eq!(types.mixed_pct, 20.0);
    let worst: Vec<&str> = types.worst_files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(
        worst,
        ["app/Services/DynamicService.php", "app/Models/Post.php"]
    );

    let routes = facts.routes.as_ref().unwrap();
    assert_eq!((routes.total, routes.without_auth), (5, 3));
    let uris: Vec<&str> = routes
        .anyone_candidates
        .iter()
        .map(|r| r.uri.as_str())
        .collect();
    assert_eq!(uris, ["/", "admin/login", "posts"]);

    let models = facts.models.as_ref().unwrap();
    assert_eq!((models.count, models.relations), (3, 4));
    assert_eq!(models.relations_by_type.get("MorphMany"), Some(&1));

    let lazy = facts.lazy_loading.as_ref().unwrap();
    assert!(lazy.recorded);
    assert_eq!(lazy.violations[0].relation, "author");
    assert_eq!(facts.errors.len(), 1);

    let page = html::render(&r);
    assert!(page.contains("Types: 20% <code>mixed</code>"));
    assert!(page.contains("3 of 5 without authentication middleware"));
}

#[test]
fn php_facts_with_another_schema_warn_and_still_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("facts.json");
    fs::write(
        &path,
        r#"{"schema": "cognate.php-facts/2", "new": 1,
            "types": {"summary": {"functions": 0, "params": 0, "returns": 0, "properties": 0}},
            "laravel": {"routes": [{"method": "GET|HEAD", "uri": "up", "middleware": []}], "models": []},
            "errors": [{"stage": "phpstan", "message": "PHPStan is not installed"}]}"#,
    )
    .unwrap();
    let mut options = options();
    options.php_facts = Some(path);
    let r = run(&options);
    assert!(
        r.warnings.iter().any(|w| w.contains("cognate.php-facts/2")),
        "{:?}",
        r.warnings
    );
    let PhpFacts::Collected(facts) = &r.php_facts else {
        panic!("php facts not collected")
    };
    assert!(!facts.schema_ok);
    let routes = facts.routes.as_ref().unwrap();
    assert_eq!((routes.total, routes.without_auth), (1, 1));
    // An all-zero types summary and an empty model list mean the step failed: not reported.
    assert!(facts.types.is_none() && facts.models.is_none() && facts.lazy_loading.is_none());
    assert_eq!(facts.errors.len(), 1);
}

#[test]
fn without_php_facts_the_report_says_not_collected() {
    let r = run(&options());
    let PhpFacts::NotCollected { how_to_collect } = &r.php_facts else {
        panic!("expected not collected")
    };
    assert!(how_to_collect.contains("--php-facts"));
    assert!(html::render(&r).contains("Not collected."));
}

#[test]
fn never_writes_into_the_audited_app() {
    let r = run(&options());
    let app = dir("tests/fixtures/laravel-app");
    let inside = app.join("cognate-audit-out");
    let error = write_outputs(&r, &app, &inside, true, true).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("refusing to write into the audited app"),
        "{error}"
    );
    assert!(!inside.exists());

    let out = tempfile::tempdir().unwrap();
    let written = write_outputs(&r, &app, out.path(), true, true).unwrap();
    assert_eq!(written.len(), 2);
    let json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&written[0]).unwrap()).unwrap();
    assert_eq!(json["schema"], "cognate.audit/1");
}
