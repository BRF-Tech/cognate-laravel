//! The golden tests: the Laravel Go target on Cognate's own synthetic fixtures must write exactly
//! the files under `tests/golden/<fixture>`, and the same bytes twice in a row. The fixtures'
//! inputs are Cognate's own, read from this checkout (`crates/cognate-gen/tests/fixtures`,
//! `php/tests/fixtures`), never copied; `COGNATE_FIXTURES_DIR` can name another checkout. `COGNATE_GO_BLESS=1` rewrites the golden files (and says
//! which stale ones it removes). Every golden app must also pass
//! `gofmt -l` (empty), `go vet ./...` and `go build ./...` with the provided go.sum, and
//! `go test -run TestTheAppStarts .` (main_test.go: the app built as main builds it serves one
//! request, so a route table Go's ServeMux refuses or any other startup problem fails).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cognate_gen::{Options, SchemaSource};

#[path = "../../cognate-gen/tests/common/api_tokens.rs"]
mod api_tokens;
#[path = "../../cognate-gen/tests/common/enum_json.rs"]
mod enum_json;
#[path = "../../cognate-gen/tests/common/form_requests.rs"]
mod form_requests;
#[path = "../../cognate-gen/tests/common/framework_routes.rs"]
mod framework_routes;
#[path = "../../cognate-gen/tests/common/load_order.rs"]
mod load_order;
#[path = "../../cognate-gen/tests/common/load_shapes.rs"]
mod load_shapes;
#[path = "../../cognate-gen/tests/common/login.rs"]
mod login;
#[path = "../../cognate-gen/tests/common/model_events.rs"]
mod model_events;
#[path = "../../cognate-gen/tests/common/model_json.rs"]
mod model_json;
#[path = "../../cognate-gen/tests/common/model_rows.rs"]
mod model_rows;
#[path = "../../cognate-gen/tests/common/model_writes.rs"]
mod model_writes;
#[path = "../../cognate-gen/tests/common/objects.rs"]
mod objects;
#[path = "../../cognate-gen/tests/common/output_terms.rs"]
mod output_terms;
#[path = "../../cognate-gen/tests/common/package_middleware.rs"]
mod package_middleware;
#[path = "../../cognate-gen/tests/common/page_token.rs"]
mod page_token;
#[path = "../../cognate-gen/tests/common/policy_reach.rs"]
mod policy_reach;
#[path = "../../cognate-gen/tests/common/queue_drivers.rs"]
mod queue_drivers;
#[path = "../../cognate-gen/tests/common/report_counts.rs"]
mod report_counts;
#[path = "../../cognate-gen/tests/common/route_middleware.rs"]
mod route_middleware;

#[test]
fn translation_groups_stop_before_the_first_writer() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("routes-app");
    route_middleware::translation_keys(&mut opts, dir.path());
    let out = outputs_of(&opts, false);
    let guard = out["php/cognate.go"]
        .split_once("return next(r)")
        .unwrap()
        .0;
    route_middleware::check_translation_keys(
        &serde_json::from_str(&out["cognate/report.json"]).unwrap(),
        guard,
    );
    assert!(guard.contains("InputOpt(") && guard.contains("QueryCast("));
    assert!(guard.contains("QueryText("));
    let body = out["handlers/loom_controller.go"]
        .split_once("func LoomControllerAsked(")
        .unwrap()
        .1;
    let before = body.split_once("php.Create[").unwrap().0;
    assert!(before.contains("OnlyStops(") && before.contains("QueryCast("));
}
#[path = "../../cognate-gen/tests/common/scope_guard.rs"]
mod scope_guard;
#[path = "../../cognate-gen/tests/common/session_user.rs"]
mod session_user;
#[path = "../../cognate-gen/tests/common/soft_deletes.rs"]
mod soft_deletes;

#[path = "../../cognate-gen/tests/common/request_changes.rs"]
mod request_changes;

#[test]
fn request_changes_and_scoped_writes() {
    let opts = options("errors-app");
    let generate = |app: &std::path::Path, facts: &std::path::Path| {
        let mut opts = options("errors-app");
        (opts.app_dir, opts.php_facts) = (app.to_owned(), facts.to_owned());
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None))
    };
    request_changes::check(&generate, &opts.app_dir, &opts.php_facts);
}
#[path = "../../cognate-gen/tests/common/stub_reach.rs"]
mod stub_reach;
#[path = "../../cognate-gen/tests/common/throttled_routes.rs"]
mod throttled_routes;
#[path = "../../cognate-gen/tests/common/unparsed_files.rs"]
mod unparsed_files;

/// Cognate's fixtures the Laravel Go target is checked on: the first six since the start, then
/// the ones with application services, tenants and try/catch, then the differential-test apps of
/// the app-fn-tenant fix (a tenant one of the app's functions starts), of what the app's own functions
/// return to a handler, and of the php-bound-values fix (values PHP binds in its own way).
/// `granary-app` is the differential-test app of try/catch in a handler.
const FIXTURES: &[&str] = &[
    "diff-app",
    "translate-app",
    "errors-app",
    "bridge-app",
    "tx-app",
    "coll-app",
    "services-app",
    "tenant-app",
    "events-app",
    "apiary-app",
    "herbarium-app",
    "kiln-app",
    "granary-app",
    "routes-app",
    "handles-app",
    "keyed-app",
    "writes-app",
    "yard-app",
    "cellar-app",
    "lodge-app",
    "desk-app",
    "courier-app",
];

/// The fixtures whose app is a whole Laravel app under Cognate's `php/tests/fixtures/<name>`
/// (the differential test's), not `crates/cognate-gen/tests/fixtures/<name>/app`.
const PHP_APPS: &[&str] = &[
    "diff-app",
    "apiary-app",
    "herbarium-app",
    "kiln-app",
    "granary-app",
    "keyed-app",
    "lodge-app",
];

/// The checkout Cognate's fixtures are read from: this repository (two levels above this crate),
/// unless `COGNATE_FIXTURES_DIR` names another one.
fn cognate_dir() -> PathBuf {
    match std::env::var_os("COGNATE_FIXTURES_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => root().join("..").join(".."),
    }
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn options(fixture: &str) -> Options {
    let cognate = cognate_dir();
    let fixtures = cognate
        .join("crates/cognate-gen/tests/fixtures")
        .join(fixture);
    let app_dir = if PHP_APPS.contains(&fixture) {
        cognate.join("php/tests/fixtures").join(fixture)
    } else {
        fixtures.join("app")
    };
    let package = format!("{}-fixture-go", fixture.trim_end_matches("-app"));
    Options {
        app_dir,
        php_facts: fixtures.join("php-facts.json"),
        audit: None,
        schema: SchemaSource::File(fixtures.join("schema.json")),
        package: Some(package),
        cognate: cognate_gen::ir::CognateDep::default(),
        decisions: Some(fixtures.join("decisions.json")).filter(|p| p.is_file()),
        php_session: fixture == "lodge-app",
        untranslated: cognate_gen::Untranslated::Stub,
        php: None,
        diff: Some(fixtures.join("diff.json")).filter(|p| p.is_file()),
    }
}

/// Every generated file, plus the report, by path.
fn outputs(fixture: &str) -> BTreeMap<String, String> {
    outputs_with(fixture, false)
}

/// The same, with `--all-gaps` on or off.
fn outputs_with(fixture: &str, all_gaps: bool) -> BTreeMap<String, String> {
    outputs_of(&options(fixture), all_gaps)
}

/// Every generated file, plus the report, from `options`, with `--all-gaps` on or off.
fn outputs_of(options: &Options, all_gaps: bool) -> BTreeMap<String, String> {
    let (facts, db) = cognate_gen::load(options).expect("load");
    let analysis = cognate_gen::analyze(options, facts, db).expect("analyze");
    let target = cognate_go_gen::LaravelGo::new(Some("../../../../../go".to_owned()))
        .with_all_gaps(all_gaps);
    let generated = cognate_go_gen::render(analysis, &target);
    let mut out: BTreeMap<String, String> = generated
        .files
        .iter()
        .map(|f| (f.path.clone(), f.contents.clone()))
        .collect();
    out.insert(
        "cognate/report.json".to_owned(),
        serde_json::to_string_pretty(&generated.report).unwrap() + "\n",
    );
    out
}

/// By default the app requires the bridge's Go module at the generator's own version, and nothing
/// replaces it; `--cognate-go-path` is written as given.
#[test]
fn the_bridge_module_is_the_generators_own_version_or_the_given_path() {
    let module = cognate_go_gen::COGNATE_GO_MODULE;
    for (path, lines) in [
        (
            None,
            vec![format!("require {module} v{}", env!("CARGO_PKG_VERSION"))],
        ),
        (
            Some("../go"),
            vec![
                format!("require {module} v0.0.0"),
                format!("replace {module} => ../go"),
            ],
        ),
    ] {
        let options = options("bridge-app");
        let (facts, db) = cognate_gen::load(&options).expect("load");
        let analysis = cognate_gen::analyze(&options, facts, db).expect("analyze");
        let target = cognate_go_gen::LaravelGo::new(path.map(str::to_owned));
        let generated = cognate_go_gen::render(analysis, &target);
        let file = generated.files.iter().find(|f| f.path == "go.mod").unwrap();
        let named: Vec<&str> = file
            .contents
            .lines()
            .filter(|l| l.contains(module) && !l.starts_with("//"))
            .collect();
        assert_eq!(named, lines);
    }
}

#[test]
fn sqlite_tinyint_reads_are_runtime_gaps_only_where_used() {
    let options = options("tx-app");
    let (facts, mut db) = cognate_gen::load(&options).expect("load");
    let orders = db.tables.iter_mut().find(|t| t.name == "orders").unwrap();
    let total = orders
        .columns
        .iter_mut()
        .find(|c| c.name == "total")
        .unwrap();
    total.ty = "TINYINT(1)".to_owned();
    let analysis = cognate_gen::analyze(&options, facts, db).expect("analyze");
    let generated = cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo02::new(None));
    let file = |path: &str| {
        generated
            .files
            .iter()
            .find(|f| f.path == path)
            .unwrap()
            .contents
            .as_str()
    };
    let model = file("models/order.go");
    assert!(model.contains("cognate:\"sqlite_tiny_int\""));
    assert!(model.contains("m.CognateTiny_Total.JSON(m.Total)"));
    assert!(!model.contains("CognateTiny_Revision"));
    assert!(file("handlers/order_controller.go").contains("order.CognateTiny_Total.Check()"));
    let route = |name: &str| {
        let id = format!("route:GET|HEAD api/orders/{name}");
        let unit = generated.report.units.iter().find(|u| u.id == id).unwrap();
        serde_json::to_string(unit).unwrap()
    };
    let lookup = route("lookup");
    assert!(lookup.contains("SQLite tinyint(1)"));
    assert!(lookup.contains("orders.total"));
    assert!(!route("queue").contains("SQLite tinyint(1)"));
}

fn read_tree(dir: &Path, base: &Path, out: &mut BTreeMap<String, String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            read_tree(&path, base, out);
        } else {
            let rel = path
                .strip_prefix(base)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            out.insert(rel, std::fs::read_to_string(&path).unwrap());
        }
    }
}

/// A 501 at run time comes before the first write where the request's value decides it. The report
/// names the routes where it may come later, each with its place and reason, and a `validate()`
/// after a write is a gap.
#[test]
fn a_501_that_may_follow_a_write_is_named() {
    let out = outputs("routes-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let unit = |id: String| {
        let units = report["units"].as_array().unwrap();
        units.iter().find(|u| u["id"] == id.as_str()).unwrap()
    };
    let controller = "app/Http/Controllers/HamperController.php";
    let source = include_str!(
        "../../cognate-gen/tests/fixtures/routes-app/app/app/Http/Controllers/HamperController.php"
    );
    let line = 1 + source[..source.find("trim(").unwrap()]
        .matches('\n')
        .count();
    let why = "a value for an integer column that isn't written as a whole number";
    for (action, reasons) in [
        ("ship", None),
        ("crew", None),
        ("book", None),
        ("seal", None),
        (
            "pack",
            Some(serde_json::json!([format!("{controller}:{line}: {why}")])),
        ),
    ] {
        for id in [
            format!("route:POST api/hampers/{action}"),
            format!("handler:App\\Http\\Controllers\\HamperController@{action}"),
        ] {
            let unit = unit(id);
            // `book` writes a date the request sends as text: a form only PHP's parser reads
            // answers 501, before the first write.
            let status = if action == "book" {
                "partial"
            } else {
                "generated"
            };
            assert_eq!(unit["status"], status, "{unit}");
            assert_eq!(
                unit["details"].get("stops_after_write"),
                reasons.as_ref(),
                "{unit}"
            );
        }
    }
    let book = unit("handler:App\\Http\\Controllers\\HamperController@book".to_owned());
    let gaps = book["gaps"].as_array().unwrap();
    assert_eq!(gaps.len(), 1, "{book}");
    assert_eq!(gaps[0]["construct"], DATE_TEXT_GAP, "{book}");
    let late = unit("handler:App\\Http\\Controllers\\HamperController@recheck".to_owned());
    assert_eq!(late["status"], "partial", "{late}");
    assert_eq!(
        late["gaps"][0]["construct"], "validate() after a write",
        "{late}"
    );
}

#[test]
fn generated_files_name_only_their_own_target() {
    output_terms::check("laravel-go");
}

/// TenantFromAccessKey writes last_used_at before calling the action. An unsupported
/// controller must stop even before that lookup. A runtime gap instead names the writer.
#[test]
fn a_stub_precedes_the_middleware_write() {
    let out = outputs("tenant-app");
    let check = &out["php/cognate.go"];
    let first = check.split_once("var RouteCheck =").unwrap().1;
    let (guard, _) = first.split_once("r, refused := parseCheck(r)").unwrap();
    assert!(guard.contains("\"GET|HEAD api/v1/access-keys\""));
    assert!(guard.contains("return NotTranslated()"));
    assert!(!guard.contains("\"GET|HEAD api/v1/notes\""));
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let reason = |id: &str| {
        report["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == id)
            .unwrap()["details"]["stops_after_write"]
            .clone()
    };
    assert!(reason("route:GET|HEAD api/v1/access-keys").is_null());
    assert!(
        reason("route:POST api/v1/coffers/pass")
            .to_string()
            .contains("TenantFromAccessKey")
    );
}

/// One action has both a writing and a read-only registration. Match its method,
/// domain and URI before middleware, leaving the other registration's check in place.
#[test]
fn queue_readiness_follows_the_registration() {
    use cognate_gen::ir::ConfigText;
    use cognate_gen::report::Status;
    let options = options("tenant-app");
    for fixed in [false, true] {
        let (facts, db) = cognate_gen::load(&options).unwrap();
        let mut analysis = cognate_gen::analyze(&options, facts, db).unwrap();
        let app = &mut analysis.app;
        let routes = &mut app.routes.api;
        let mut plain = routes
            .iter()
            .find(|r| r.php_uri == "api/v1/notes/{id}/seen")
            .unwrap()
            .clone();
        plain.domain = Some("read.example".to_owned());
        plain.middleware.clear();
        routes.push(plain.clone());
        plain.methods = vec!["PUT".to_owned()];
        plain.domain = None;
        routes.push(plain);
        let early = cognate_gen::queue_sites::early(app);
        let id = "POST api/v1/notes/{id}/seen";
        assert!(early.contains_key(id));
        assert!(!early.contains_key("POST //read.example/api/v1/notes/{id}/seen"));
        assert!(!early.contains_key("PUT api/v1/notes/{id}/seen"));
        if fixed {
            app.queue.as_mut().unwrap().default = ConfigText::Literal("database".to_owned());
        }
        let target = cognate_go_gen::LaravelGo::new(None);
        let generated = cognate_go_gen::render(analysis, &target);
        let file = |path: &str| {
            &generated
                .files
                .iter()
                .find(|f| f.path == path)
                .unwrap()
                .contents
        };
        let guard = file("php/cognate.go")
            .split_once("var RouteCheck =")
            .unwrap()
            .1
            .split_once("r, refused := parseCheck(r)")
            .unwrap()
            .0;
        assert!(guard.contains("case \"POST api/v1/notes/{id}/seen\":\n\t\tif err := QueueReady("));
        assert!(!guard.contains("read.example"));
        assert!(!guard.contains("PUT api/v1/notes/{id}/seen"));
        let handler = file("handlers/note_controller.go");
        assert_eq!(handler.matches("if !php.QueueChecked(").count(), 1);
        let route = generated
            .report
            .units
            .iter()
            .find(|u| u.id == format!("route:{id}"))
            .unwrap();
        // Jobs run in their tenant, so only what is installed is left to check.
        assert_eq!(route.status, Status::Generated);
        let depends = if fixed {
            "own database queue tables"
        } else {
            "QUEUE_CONNECTION"
        };
        assert!(
            route.details["run_time_guards"]
                .to_string()
                .contains(depends)
        );
    }
}

#[test]
fn output_matches_the_golden_files() {
    for fixture in FIXTURES {
        let golden = root().join("tests/golden").join(fixture);
        let out = outputs(fixture);
        if std::env::var_os("COGNATE_GO_BLESS").is_some() {
            let mut existing = BTreeMap::new();
            read_tree(&golden, &golden, &mut existing);
            for stale in existing.keys().filter(|k| !out.contains_key(*k)) {
                eprintln!("bless {fixture}: removing the stale golden file {stale}");
                std::fs::remove_file(golden.join(stale)).unwrap();
            }
            for (path, contents) in &out {
                let p = golden.join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, contents).unwrap();
            }
        }
        let mut expected = BTreeMap::new();
        read_tree(&golden, &golden, &mut expected);
        assert_eq!(
            out.keys().collect::<Vec<_>>(),
            expected.keys().collect::<Vec<_>>(),
            "{fixture}: the set of generated files changed; rerun with COGNATE_GO_BLESS=1 and read the diff"
        );
        for (path, contents) in &out {
            assert_eq!(
                contents, &expected[path],
                "{fixture}/{path} differs from the golden file; rerun with COGNATE_GO_BLESS=1 and read the diff"
            );
        }
    }
}

#[test]
fn output_is_deterministic() {
    for fixture in FIXTURES {
        assert_eq!(outputs(fixture), outputs(fixture), "{fixture}");
    }
}

#[test]
fn every_file_is_lf_and_every_go_file_names_its_package() {
    for fixture in FIXTURES {
        for (path, contents) in outputs(fixture) {
            assert!(!contents.contains('\r'), "{fixture}/{path} has a CR");
            if path.ends_with(".go") {
                assert!(
                    contents.lines().any(|l| l.starts_with("package ")),
                    "{fixture}/{path} has no package clause"
                );
            }
        }
    }
}

/// Where generated code stops because it doesn't do what PHP does, it answers 501 through one
/// constructor, `php.NotTranslatedHere` (`php.NotTranslated` for a whole handler): an error no PHP
/// `catch` takes. No other file names its class or its status, or throws a PHP exception whose
/// message says the code stops.
#[test]
fn what_isnt_translated_answers_through_one_helper() {
    let mut bad = Vec::new();
    for fixture in FIXTURES {
        for (path, text) in outputs(fixture) {
            if !path.ends_with(".go") || path.ends_with("_test.go") || path == "php/errors.go" {
                continue;
            }
            for (i, line) in text.lines().enumerate() {
                let code = line.trim();
                if code.starts_with("//") {
                    continue;
                }
                let throws = code.contains("Throw(") || code.contains("Thrown(");
                let stops = ["isn't translated", "fails closed", "cognate-go"]
                    .iter()
                    .any(|says| code.contains(says));
                if code.contains("HTTP(501")
                    || code.contains("`Cognate\\NotTranslated`")
                    || code.contains("[]string{NotTranslatedClass}")
                    || throws && stops
                {
                    bad.push(format!("{fixture}/{path}:{}: {code}", i + 1));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} places:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn both_legacy_go_imports_refer_to_the_current_target() {
    use cognate_gen::target::Target;
    use cognate_go_gen::target::laravel_go::LaravelGo;
    use cognate_go_gen::target::laravel_go_0_2::LaravelGo02;

    let from_module: LaravelGo = LaravelGo02::new(None);
    let from_root: cognate_go_gen::LaravelGo02 = cognate_go_gen::LaravelGo::new(None);
    assert_eq!(from_module.version(), from_root.laravel_rust());
    assert_eq!(from_module.id(), "laravel-go");
}

#[test]
fn the_report_names_the_laravel_go_target() {
    let options = options("diff-app");
    let (facts, db) = cognate_gen::load(&options).expect("load");
    let analysis = cognate_gen::analyze(&options, facts, db).expect("analyze");
    let generated = cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None));
    assert_eq!(generated.report.target.id, "laravel-go");
    let release = generated.report.target.version();
    assert_eq!(release, cognate_go_gen::target::laravel_go::LARAVEL_GO);
    let json = serde_json::to_value(&generated.report).unwrap();
    assert_eq!(json["schema"], "cognate.generate/2");
    assert_eq!(
        json["target"],
        serde_json::json!({"id": "laravel-go", "version": release})
    );
    let summary = cognate_gen::summary(&generated.report);
    assert!(summary.starts_with(&format!("target laravel-go ({release})\n")));
    for manifest in ["go/go.mod", "crates/cognate-go-gen/tests/app-tests/go.mod"] {
        let deps = std::fs::read_to_string(cognate_dir().join(manifest)).unwrap();
        assert!(
            deps.lines().any(|line| line.trim() == release),
            "{manifest}"
        );
    }
    // No unit keeps a Rust file of Cognate's target.
    for u in &generated.report.units {
        if let Some(f) = &u.file {
            assert!(!f.ends_with(".rs"), "{}: {f}", u.id);
        }
    }
}

#[test]
fn the_replay_shims_header_lists_are_the_shared_vectors() {
    let template = include_str!("../templates/laravel-go/php/replay.go");
    let list = |name: &str| -> Vec<String> {
        let start = template
            .find(&format!("{name} = []string{{"))
            .unwrap_or_else(|| panic!("no {name}"));
        let rest = &template[start..];
        let end = rest.find('}').unwrap();
        rest[..end]
            .split('"')
            .skip(1)
            .step_by(2)
            .map(str::to_owned)
            .collect()
    };
    let path = cognate_dir().join("php/tests/fixtures/connector-vectors.json");
    let shared: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    for (name, family) in [("replayHeaders", "replay"), ("bridgeHeaders", "bridge")] {
        let expected: Vec<String> = shared["headers"][family]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_ascii_lowercase())
            .collect();
        assert_eq!(list(name), expected, "{name}");
    }
}

/// Generated applications cannot read Cognate's fixtures. Check the embedded copy against
/// the shared app key, the route headers and every route mismatch for this audience.
#[test]
fn the_route_checks_copy_of_the_shared_vectors_is_current() {
    let template = include_str!("../templates/laravel-go/php/php_test.go");
    let copy = template
        .split_once("const cognateSharedVectors = `")
        .and_then(|(_, rest)| rest.split_once('`'))
        .map(|(copy, _)| copy)
        .expect("the template's cognateSharedVectors");
    let copy: serde_json::Value = serde_json::from_str(copy).unwrap();
    let path = cognate_dir().join("php/tests/fixtures/connector-vectors.json");
    let shared: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let signing = &shared["signing"];
    let mismatches: Vec<_> = signing["directive"]["route_mismatch"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["audience"] == "laravel-go")
        .collect();
    assert!(!mismatches.is_empty());
    assert_eq!(
        copy,
        serde_json::json!({
            "app_key": signing["app_key"],
            "route_mismatch": mismatches,
            "route_header": signing["route_header"],
        }),
        "python3 tools/vectors/generate.py --write"
    );
}

/// A text as a Go string literal, as php_test.go's error JSON table writes it: `"`, `\` and a
/// newline escaped; the table's texts are ASCII (PHP escaped everything past it).
fn go_literal(s: &str) -> String {
    assert!(s.is_ascii(), "{s:?}");
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A text as the runtimes' secure-casts tables write it: a Rust literal, or with `go` a Go one,
/// a character past printable ASCII escaped.
fn secure_literal(s: &str, go: bool) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            ' '..='~' => out.push(c),
            c if !go => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c if (c as u32) <= 0xFFFF => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push_str(&format!("\\U{:08x}", c as u32)),
        }
    }
    out.push('"');
    out
}

/// php/tests/fixtures/secure-casts.json as the runtimes' tables write it: its app key, its
/// `encrypted` rows (case, the stored text, the plaintext, or the message of PHP's
/// `DecryptException`) and its `hashed` rows with a text given (case, the value set, the text PHP
/// stored, kept as given, the message of PHP's `RuntimeException`), each a line of the table.
fn secure_casts_rows(path: PathBuf, go: bool) -> (String, Vec<String>, Vec<String>) {
    let t: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let lit = |s: &str| secure_literal(s, go);
    let row = |items: Vec<String>| {
        if go {
            format!("\t{{{}}},", items.join(", "))
        } else {
            format!("        ({}),", items.join(", "))
        }
    };
    let text = |v: &serde_json::Value| v.as_str().unwrap_or("").to_owned();
    let mut encrypted = Vec::new();
    for w in t["writes"].as_array().unwrap() {
        if w["cast"] == "encrypted" && w["raw"].is_string() && w["thrown"].is_null() {
            encrypted.push(row(vec![
                lit(&text(&w["label"])),
                lit(&text(&w["raw"])),
                lit(&text(&w["plain"])),
                lit(""),
            ]));
        }
    }
    for r in t["reads"].as_array().unwrap() {
        if r["cast"] != "encrypted" {
            continue;
        }
        let (plain, thrown) = if r["thrown"].is_null() {
            (
                serde_json::from_str::<String>(r["read"].as_str().unwrap()).unwrap(),
                String::new(),
            )
        } else {
            (String::new(), text(&r["thrown"]["message"]))
        };
        encrypted.push(row(vec![
            lit(&text(&r["label"])),
            lit(&text(&r["stored"])),
            lit(&plain),
            lit(&thrown),
        ]));
    }
    let mut hashed = Vec::new();
    for w in t["writes"].as_array().unwrap() {
        if w["cast"] != "hashed" || w["given_kind"] != "string" {
            continue;
        }
        let given: String = serde_json::from_str(w["given"].as_str().unwrap()).unwrap();
        hashed.push(row(vec![
            lit(&text(&w["label"])),
            lit(&given),
            lit(&text(&w["raw"])),
            (w["hash"]["kept"] == true).to_string(),
            lit(&text(&w["thrown"]["message"])),
        ]));
    }
    assert!(encrypted.len() >= 6 && hashed.len() >= 8);
    (lit(t["app_key"].as_str().unwrap()), encrypted, hashed)
}
/// The security-cast fixtures: errors-app's `App\Models\Locker` (SQLite: a column per cast whose
/// write Eloquent transforms for security, and `label` without one) and `App\Models\Card` (a
/// `hashed` column PHP serializes and a `$hidden` one), and tenant-app's `App\Models\Safe`
/// (PostgreSQL: `encrypted` on a `text` and a `jsonb` column, the `AsEncrypted*` casts on `text`,
/// and `token` and `stash`, which model:show lists without the casts the model's source
/// declares, so the model leaves them out). PHP's answers at run time are
/// php/tests/fixtures/secure-casts.json's. Per column: its cast, and per controller
/// method what each target translates: `exact` (in full, through the cast's own read or write)
/// or `501` (a stub whose report names the cast).
const SECURE_COLUMNS: &[SecureColumn] = &[
    (
        "errors-app",
        "secret",
        "`encrypted`",
        &[
            ("read", "exact"),
            ("find", "exact"),
            ("pluck", "exact"),
            ("create", "exact"),
            ("save", "501"),
            ("update", "501"),
            ("upsert", "501"),
            ("queryUpdate", "501"),
        ],
    ),
    (
        "errors-app",
        "tags",
        "`encrypted:array`",
        SECURE_NOT_MODELLED,
    ),
    (
        "errors-app",
        "jnote",
        "`encrypted:json`",
        SECURE_NOT_MODELLED,
    ),
    (
        "errors-app",
        "items",
        "`encrypted:collection`",
        SECURE_NOT_MODELLED,
    ),
    (
        "errors-app",
        "shape",
        "`encrypted:object`",
        SECURE_NOT_MODELLED,
    ),
    (
        "errors-app",
        "vault",
        "AsEncryptedArrayObject",
        SECURE_NOT_MODELLED,
    ),
    (
        "errors-app",
        "bag",
        "AsEncryptedCollection",
        SECURE_NOT_MODELLED,
    ),
    (
        "errors-app",
        "pin",
        "`hashed`",
        &[
            ("read", "exact"),
            ("find", "exact"),
            ("pluck", "exact"),
            ("create", "exact"),
            ("save", "exact"),
            ("update", "exact"),
            ("upsert", "exact"),
            ("queryUpdate", "501"),
        ],
    ),
    (
        "tenant-app",
        "secret",
        "`encrypted`",
        &[("read", "exact"), ("create", "exact")],
    ),
    (
        "tenant-app",
        "token",
        "`encrypted`",
        &[("read", "501"), ("create", "501")],
    ),
    (
        "tenant-app",
        "vault",
        "AsEncryptedArrayObject",
        &[("read", "501"), ("create", "501")],
    ),
    (
        "tenant-app",
        "bag",
        "AsEncryptedCollection",
        &[("read", "501"), ("create", "501")],
    ),
    (
        "tenant-app",
        "doc",
        "`encrypted`",
        &[("read", "501"), ("create", "501")],
    ),
    (
        "tenant-app",
        "stash",
        "AsEncryptedCollection",
        &[("read", "501"), ("create", "501")],
    ),
];

/// A column of the security-cast fixtures: its fixture, its name, its cast, and per controller
/// method what each target translates (`exact` or `501`).
type SecureColumn = (
    &'static str,
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);

/// Every path of a column whose cast isn't modelled yet (errors-app's `Locker`).
const SECURE_NOT_MODELLED: &[(&str, &str)] = &[
    ("read", "501"),
    ("find", "501"),
    ("pluck", "501"),
    ("create", "501"),
    ("createText", "501"),
    ("save", "501"),
    ("update", "501"),
    ("upsert", "501"),
    ("queryUpdate", "501"),
];

/// The serializing methods: `show` (a `Locker`, every cast) and tenant-app's `show` (a `Safe`)
/// answer 501 and their reports name the `encrypted` cast; `showArray` answers 501 (neither target
/// translates `->toArray()`); `showCard` answers 501 naming `hashed`: PHP serializes the hash of
/// the column not in `$hidden`, which laravel-rust's model never serializes (the lowering both
/// targets share fails closed); tenant-app's `secrets` (`get()` of the `encrypted` column, whose
/// JSON PHP shows decrypted) answers 501 naming the hidden column's `get()`. The last field is
/// what the 501's report must name.
const SECURE_SERIALIZING: &[(&str, &str, &str, &str, &str)] = &[
    (
        "errors-app",
        "LockerController",
        "show",
        "501",
        "`encrypted`",
    ),
    (
        "errors-app",
        "LockerController",
        "showArray",
        "501",
        "->toArray()",
    ),
    (
        "errors-app",
        "LockerController",
        "showCard",
        "501",
        "`hashed`",
    ),
    ("tenant-app", "SafeController", "show", "501", "`encrypted`"),
    (
        "tenant-app",
        "SafeController",
        "secrets",
        "501",
        "get() of a hidden model column",
    ),
];

/// A column's method as the fixture's controller names it: `read` of `secret` is `readSecret`.
fn secure_method(path: &str, column: &str) -> String {
    let column = column[..1].to_uppercase() + &column[1..];
    match path.strip_suffix("Text") {
        Some(p) => format!("{p}{column}Text"),
        None => format!("{path}{column}"),
    }
}

fn secure_controller(fixture: &str) -> &'static str {
    if fixture == "tenant-app" {
        "SafeController"
    } else {
        "LockerController"
    }
}

/// The cast's own write and read in a line of generated code, and whether the column is only
/// to be named through them (`encrypted`) or not at all (a cast not modelled).
fn secure_cast_kind(cast: &str, fixture: &str, column: &str) -> &'static str {
    match (cast, fixture, column) {
        ("`hashed`", _, _) => "hashed",
        ("`encrypted`", "tenant-app", "doc") => "unnamed",
        ("`encrypted`", _, _) => "encrypted",
        _ => "unnamed",
    }
}

/// The text of a value written in a line from `at` on: up to the first `,`, `;`, `}` or `)` at
/// its own depth (or the line's end).
fn secure_value(line: &str, at: usize) -> &str {
    let mut depth = 0i32;
    let mut in_str = false;
    let mut prev = ' ';
    for (i, c) in line[at..].char_indices() {
        if in_str {
            if c == '"' && prev != '\\' {
                in_str = false;
            }
            prev = c;
            continue;
        }
        match c {
            '"' => in_str = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth == 0 => return line[at..at + i].trim(),
            ')' | ']' | '}' => depth -= 1,
            ',' | ';' if depth == 0 => return line[at..at + i].trim(),
            _ => {}
        }
        prev = c;
    }
    line[at..].trim()
}

/// Whether `word` is at `at` of `line` with no identifier character right after it.
fn secure_word_end(line: &str, end: usize) -> bool {
    !line[end..]
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The positions where `token` is in `line` as a whole word (a token ending in an identifier
/// character: none right after it, and not a method call, a `(` right after it).
fn secure_positions(line: &str, token: &str) -> Vec<usize> {
    let word = token.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = line[from..].find(token) {
        let at = from + i;
        let end = at + token.len();
        if !word || (secure_word_end(line, end) && !line[end..].starts_with('(')) {
            out.push(at);
        }
        from = end;
    }
    out
}

/// Whether a value written to the column is the cast's own write (`write`), directly or through
/// the variables (and model fields) it was copied from, earlier in `body`.
fn secure_traced(body: &str, value: &str, write: &str, depth: usize) -> bool {
    if value.contains(write) {
        return true;
    }
    if depth == 0 {
        return false;
    }
    let mut v = value.trim();
    for wrap in ["Some(", "php.Ptr(", "&"] {
        if let Some(inner) = v.strip_prefix(wrap) {
            v = inner.strip_suffix(')').unwrap_or(inner);
        }
    }
    for tail in [".clone()", ".into()"] {
        v = v.strip_suffix(tail).unwrap_or(v);
    }
    if v.is_empty()
        || !v
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
    {
        return false;
    }
    let bindings = [
        format!("let {v} = "),
        format!("let mut {v} = "),
        format!("{v} = "),
        format!("{v} := "),
        format!("{v}, err := "),
        format!("{v}, err = "),
    ];
    // A binding at a line's start or inside a one-line block (`{ let v = ...; ... }`).
    body.lines().any(|line| {
        bindings.iter().any(|b| {
            line.match_indices(b.as_str()).any(|(at, _)| {
                !line[..at]
                    .chars()
                    .last()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
                    && secure_traced(body, secure_value(line, at + b.len()), write, depth - 1)
            })
        })
    })
}
/// A known gap of the Go target on a path of a security-cast fixture that isn't the cast's: the
/// unit answers 501 there whatever the column's cast.
const SECURE_GO_UNRELATED: &[&str] = &["updatePin"];

/// Each security cast per path on the Go target (`SECURE_COLUMNS`, `SECURE_SERIALIZING`): the unit
/// is translated in full or is a 501 whose report names the cast; and in every handler of the
/// fixtures' controllers no line writes a secure column but through its cast's write
/// (`php.Encrypt`, `php.HashedCast`) and none reads an `encrypted` one but through `php.Decrypt`
/// (on its line, or into a variable only `php.Decrypt` reads); a column whose cast isn't modelled
/// is named nowhere. A model's PHPArray leaves them out. A failure lists every check that
/// failed.
#[test]
fn the_security_casts_never_write_plain_or_read_raw() {
    let mut checked = 0;
    let mut bad: Vec<String> = Vec::new();
    for fixture in ["errors-app", "tenant-app"] {
        let out = outputs(fixture);
        let controller = secure_controller(fixture);
        let file = format!(
            "handlers/{}.go",
            if fixture == "tenant-app" {
                "safe_controller"
            } else {
                "locker_controller"
            }
        );
        let src = &out[&file];
        let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
        let unit = |method: &str| {
            let id = format!("handler:App\\Http\\Controllers\\{controller}@{method}");
            report["units"]
                .as_array()
                .unwrap()
                .iter()
                .find(|u| u["id"] == id.as_str())
                .unwrap_or_else(|| panic!("{id}"))
                .clone()
        };
        let body = |method: &str| -> String {
            let pascal = method[..1].to_uppercase() + &method[1..];
            let from = format!("func {controller}{pascal}(");
            let at = src
                .find(&from)
                .unwrap_or_else(|| panic!("{fixture}: {from}"));
            let end = at + src[at..].find("\n}\n").unwrap();
            src[at..end].to_owned()
        };
        let mut expect: Vec<(String, &str, &str)> = Vec::new();
        for &(f, column, cast, paths) in SECURE_COLUMNS {
            if f == fixture {
                for &(path, want) in paths {
                    expect.push((secure_method(path, column), want, cast));
                }
            }
        }
        for &(f, _, method, want, word) in SECURE_SERIALIZING {
            if f == fixture {
                expect.push((method.to_owned(), want, word));
            }
        }
        for (method, want, word) in &expect {
            let u = unit(method);
            let b = body(method);
            let status = u["status"].as_str().unwrap_or("").to_owned();
            let stub = b.contains("php.NotTranslated()");
            if *want == "exact" && SECURE_GO_UNRELATED.contains(&method.as_str()) {
                // A gap of the Go target that isn't the cast's: whatever it is, not one naming it.
                if status != "generated" && u.to_string().contains(word) {
                    bad.push(format!(
                        "{fixture} {method}: {status}, a gap naming {word}: {}",
                        u["gaps"]
                    ));
                }
            } else if *want == "exact" {
                if status != "generated" || stub {
                    bad.push(format!(
                        "{fixture} {method}: {status}, want translated in full: {}",
                        u["gaps"]
                    ));
                }
            } else if status != "partial" || !stub {
                bad.push(format!("{fixture} {method}: {status}, want a 501"));
            } else if !u.to_string().contains(word) {
                bad.push(format!(
                    "{fixture} {method}: a 501 whose report doesn't name {word}: {}",
                    u["gaps"]
                ));
            }
            checked += 1;
        }
        let handlers: Vec<String> = src
            .match_indices("\nfunc ")
            .map(|(at, _)| {
                let end = at + 1 + src[at + 1..].find("\n}\n").unwrap();
                src[at + 1..end].to_owned()
            })
            .collect();
        assert!(handlers.len() > 10, "{fixture}");
        for &(f, column, cast, _) in SECURE_COLUMNS {
            if f != fixture {
                continue;
            }
            let kind = secure_cast_kind(cast, fixture, column);
            let (write, read) = match kind {
                "hashed" => ("php.HashedCast", ""),
                _ => ("php.Encrypt", "php.Decrypt"),
            };
            let field = format!(".{}{}", column[..1].to_uppercase(), &column[1..]);
            let key = format!("\"{column}\"");
            for h in &handlers {
                let name = h["func ".len()..].split('(').next().unwrap_or("");
                for line in h.lines() {
                    if line.trim_start().starts_with("//") {
                        continue;
                    }
                    let named = secure_positions(line, &field);
                    let keys: Vec<usize> =
                        line.match_indices(key.as_str()).map(|(at, _)| at).collect();
                    if named.is_empty() && keys.is_empty() {
                        continue;
                    }
                    checked += 1;
                    if kind == "unnamed" {
                        bad.push(format!(
                            "{fixture} {name}: `{column}` ({cast}) is named: {}",
                            line.trim()
                        ));
                        continue;
                    }
                    let mut writes = 0;
                    for &at in &keys {
                        let rest = &line[at + key.len()..];
                        if let Some(v) = rest.strip_prefix(": ") {
                            let value = secure_value(v, 0);
                            if !secure_traced(h, value, write, 6) {
                                bad.push(format!(
                                    "{fixture} {name}: `{column}` written without {write}: {}",
                                    line.trim()
                                ));
                            }
                            writes += 1;
                        }
                    }
                    let assigns = secure_positions(line, &format!("{field} = "));
                    for &at in &assigns {
                        let value = secure_value(line, at + field.len() + 3);
                        if !secure_traced(h, value, write, 6) {
                            bad.push(format!(
                                "{fixture} {name}: `{column}` set without {write}: {}",
                                line.trim()
                            ));
                        }
                    }
                    if kind == "encrypted"
                        && !line.contains(read)
                        && !line.contains(write)
                        && !(named.len() == assigns.len() && keys.len() == writes)
                    {
                        // A read into a variable that only `php.Decrypt` reads (the Go target
                        // lowers a call into statements: `x = m.Secret`, then `php.DecryptOpt(r, x)`).
                        let lhs = line
                            .trim()
                            .split([' ', ','])
                            .next()
                            .unwrap_or("")
                            .to_owned();
                        let decrypted_only = !lhs.is_empty()
                            && [
                                format!("{lhs} = "),
                                format!("{lhs} := "),
                                format!("{lhs}, err := "),
                            ]
                            .iter()
                            .any(|b| line.trim_start().starts_with(b.as_str()))
                            && h.lines()
                                .filter(|l| *l != line && !secure_positions(l, &lhs).is_empty())
                                .filter(|l| !l.trim_start().starts_with(&format!("var {lhs} ")))
                                .all(|l| l.contains(read));
                        if !decrypted_only {
                            bad.push(format!(
                                "{fixture} {name}: `{column}` read without {read}: {}",
                                line.trim()
                            ));
                        }
                    }
                }
            }
        }
        // The models' PHPArray: a secure column left out (`hashed` too, as the Rust model does).
        let models: &[&str] = if fixture == "tenant-app" {
            &["safe"]
        } else {
            &["locker", "card"]
        };
        for file in models {
            let m = &out[&format!("models/{file}.go")];
            let array = &m[m.find(") PHPArray() php.Object {").expect("PHPArray")..];
            let array = &array[..array.find("\n}\n").unwrap()];
            let card: &[&str] = if *file == "card" {
                &["pin", "code"]
            } else {
                &[]
            };
            let columns = SECURE_COLUMNS
                .iter()
                .filter(|&&(f, _, _, _)| f == fixture && *file != "card")
                .map(|&(_, c, _, _)| c)
                .chain(card.iter().copied());
            for column in columns {
                checked += 1;
                if array.contains(&format!("Key: \"{column}\"")) {
                    bad.push(format!(
                        "{fixture} model {file}.{column}: in PHPArray, its value isn't PHP's"
                    ));
                }
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{} of {checked} checks failed:\n{}",
        bad.len(),
        bad.join("\n")
    );
    assert!(checked > 80, "{checked}");
}

/// The Go runtime's secure-casts tables (php/php_test.go's secureEncryptedCases and
/// secureHashedCases) are the shared ones PHP wrote (php/tests/fixtures/secure-casts.json).
#[test]
fn the_go_runtimes_secure_casts_tables_are_the_shared_ones() {
    let template = include_str!("../templates/laravel-go/php/php_test.go");
    let (key, encrypted, hashed) = secure_casts_rows(
        cognate_dir().join("php/tests/fixtures/secure-casts.json"),
        true,
    );
    assert!(
        template.contains(&format!("const secureCastsKey = {key}\n")),
        "copy php/tests/fixtures/secure-casts.json's app key into php_test.go"
    );
    for (var, shared) in [
        ("var secureEncryptedCases = ", encrypted),
        ("var secureHashedCases = ", hashed),
    ] {
        let at = template.find(var).expect(var);
        let start = at + template[at..].find("}{\n").unwrap() + 3;
        let rows: Vec<&str> = template[start..start + template[start..].find("\n}\n").unwrap()]
            .lines()
            .collect();
        assert_eq!(
            rows, shared,
            "copy php/tests/fixtures/secure-casts.json into php_test.go"
        );
    }
}

/// The Go runtime's Cache-Control table (php/php_test.go's cacheControlCases) is the shared one
/// PHP wrote (php/tests/fixtures/cache-control.json).
#[test]
fn the_go_runtimes_cache_control_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-go/php/php_test.go");
    let from = "\texpires   string\n}{\n";
    let start = template.find(from).expect("cacheControlCases") + from.len();
    let rows: Vec<&str> = template[start..start + template[start..].find("\n}").unwrap()]
        .lines()
        .collect();
    let path = cognate_dir().join("php/tests/fixtures/cache-control.json");
    let table: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let text = |v: &serde_json::Value| go_literal(v.as_str().unwrap_or(""));
    // The one case with another answer since Symfony's releases of `AttachmentStaysPrivate`.
    let since: Vec<String> = table["cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| !c["cache_control_since"].is_null())
        .map(|c| {
            format!(
                "var cacheControlSince = [2]string{{{}, {}}}\n",
                text(&c["name"]),
                text(&c["cache_control_since"])
            )
        })
        .collect();
    assert_eq!(since.len(), 1);
    assert!(template.contains(&since[0]), "{}", since[0]);
    let shared: Vec<String> = table["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            let sets: Vec<String> = c["sets"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| format!("{{{}, {}}}", go_literal(k), text(v)))
                .collect();
            format!(
                "\t{{{}, [][2]string{{{}}}, {}, {}, {}, {}, {}, {}, {}, {}}},",
                text(&c["name"]),
                sets.join(", "),
                text(&c["protocol"]),
                c["https"].as_bool().unwrap(),
                text(&c["user_agent"]),
                c["error_page"].as_bool().unwrap(),
                c["status"].as_u64().unwrap(),
                text(&c["cache_control"]),
                text(&c["pragma"]),
                text(&c["expires"])
            )
        })
        .collect();
    assert!(!shared.is_empty());
    assert_eq!(
        rows, shared,
        "copy php/tests/fixtures/cache-control.json into php_test.go"
    );
}

/// A route-methods case's body encoding as the boot test's column has it: none (`""`) or
/// `base64`, the table's only encoding (a body that isn't UTF-8 text). Any other value fails the
/// copy check; it is never copied as text.
fn route_methods_encoding(encoding: &serde_json::Value) -> &'static str {
    match encoding.as_str() {
        None if encoding.is_null() => "",
        Some("base64") => "base64",
        _ => panic!("body_encoding {encoding}, which the boot tests don't know"),
    }
}

/// The copy check refuses a body encoding the boot tests don't know.
#[test]
#[should_panic(expected = "body_encoding \"gzip\", which the boot tests don't know")]
fn the_route_methods_copy_check_refuses_an_unknown_body_encoding() {
    route_methods_encoding(&serde_json::json!("gzip"));
}

/// The Go boot test's copy of php/tests/fixtures/route-methods.json
/// (templates/laravel-go/route_methods_test.go's routeMethodsCases) is the table PHP wrote (a
/// character past printable ASCII escaped; a body that isn't UTF-8 text in base64, with its
/// encoding), and only an app with the table's routes (the routes-app fixture) gets that test.
#[test]
fn the_go_boot_tests_route_methods_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-go/route_methods_test.go");
    let from = "\tbody         string\n}{\n";
    let start = template.find(from).expect("routeMethodsCases") + from.len();
    let rows: Vec<&str> = template[start..start + template[start..].find("\n}").unwrap()]
        .lines()
        .collect();
    let path = cognate_dir().join("php/tests/fixtures/route-methods.json");
    let table: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    // A table of another format may mean something else by its fields: refused.
    assert_eq!(table["format"], "cognate.route-methods/2");
    let text = |v: &serde_json::Value| secure_literal(v.as_str().unwrap_or(""), true);
    let shared: Vec<String> = table["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            format!(
                "\t{{{}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}}},",
                text(&c["method"]),
                text(&c["path"]),
                text(&c["request"]["content_type"]),
                text(&c["request"]["body"]),
                secure_literal(route_methods_encoding(&c["request"]["body_encoding"]), true),
                c["status"].as_u64().unwrap(),
                text(&c["allow"]),
                text(&c["content_type"]),
                text(&c["cache_control"]),
                text(&c["route"]),
                text(&c["body"])
            )
        })
        .collect();
    assert!(!shared.is_empty());
    assert_eq!(
        rows, shared,
        "copy php/tests/fixtures/route-methods.json into route_methods_test.go"
    );
    for fixture in FIXTURES {
        assert_eq!(
            outputs(fixture).contains_key("route_methods_test.go"),
            *fixture == "routes-app",
            "{fixture}"
        );
    }
}

/// The Go runtime's router errors table (php/php_test.go's routerErrorsCases) is the shared one
/// PHP wrote (php/tests/fixtures/router-errors.json).
#[test]
fn the_go_runtimes_router_errors_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-go/php/php_test.go");
    let from = "\tbody, htmlTitle                string\n}{\n";
    let start = template.find(from).expect("routerErrorsCases") + from.len();
    let rows: Vec<&str> = template[start..start + template[start..].find("\n}").unwrap()]
        .lines()
        .collect();
    let path = cognate_dir().join("php/tests/fixtures/router-errors.json");
    let table: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let text = |v: &serde_json::Value| go_literal(v.as_str().unwrap_or(""));
    let shared: Vec<String> = table["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            format!(
                "\t{{{}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}}},",
                text(&c["method"]),
                text(&c["path"]),
                text(&c["accept"]),
                text(&c["protocol"]),
                c["status"].as_u64().unwrap(),
                text(&c["allow"]),
                text(&c["content_type"]),
                text(&c["cache_control"]),
                text(&c["pragma"]),
                text(&c["expires"]),
                text(&c["body"]),
                text(&c["html_title"])
            )
        })
        .collect();
    assert!(!shared.is_empty());
    assert_eq!(
        rows, shared,
        "copy php/tests/fixtures/router-errors.json into php_test.go"
    );
}

/// The Go runtime's error JSON table (php/php_test.go's errorJSONCases) is the shared one PHP
/// wrote (php/tests/fixtures/error-json.json).
#[test]
fn the_go_runtimes_error_json_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-go/php/php_test.go");
    let from = "\tbody                      string\n}{\n";
    let start = template.find(from).expect("errorJSONCases") + from.len();
    let rows: Vec<&str> = template[start..start + template[start..].find("\n}").unwrap()]
        .lines()
        .collect();
    let path = cognate_dir().join("php/tests/fixtures/error-json.json");
    let table: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let shared: Vec<String> = table["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            format!(
                "\t{{{}, {}, {}, {}, {}, {}}},",
                go_literal(c["name"].as_str().unwrap()),
                go_literal(c["render"].as_str().unwrap()),
                c["status"].as_u64().unwrap(),
                go_literal(c["content_type"].as_str().unwrap_or("")),
                go_literal(c["cache_control"].as_str().unwrap_or("")),
                go_literal(c["body"].as_str().unwrap())
            )
        })
        .collect();
    assert!(!shared.is_empty());
    assert_eq!(
        rows, shared,
        "copy php/tests/fixtures/error-json.json into php_test.go"
    );
}

/// The Go runtime's ModelNotFoundException table (php/php_test.go's modelNotFoundCases) is the
/// shared one PHP wrote (php/tests/fixtures/model-not-found.json).
#[test]
fn the_go_runtimes_model_not_found_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-go/php/php_test.go");
    let from = "var modelNotFoundCases = []struct{ call, class, kind, key, message string }{\n";
    let start = template.find(from).expect("modelNotFoundCases");
    let rest = &template[start + from.len()..];
    let rows: Vec<Vec<String>> = rest[..rest.find("\n}").unwrap()]
        .lines()
        .map(|l| l.split('`').skip(1).step_by(2).map(str::to_owned).collect())
        .collect();
    let path = cognate_dir().join("php/tests/fixtures/model-not-found.json");
    let table: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let shared: Vec<Vec<String>> = table["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            ["call", "class", "key_kind", "key", "message"]
                .iter()
                .map(|k| c[*k].as_str().unwrap().to_owned())
                .collect()
        })
        .collect();
    assert!(!shared.is_empty());
    assert_eq!(
        rows, shared,
        "copy php/tests/fixtures/model-not-found.json into php_test.go"
    );
}

#[test]
fn only_fresh_and_refresh_use_the_writer() {
    let files = outputs("tx-app");
    let reload = handler_fn(&files, "OrderController", "reload").unwrap();
    assert!(files["handlers/order_controller.go"].contains("\"go.laravel.com/db\""));
    assert!(
        reload.contains("php.IntKey(r, order_key, 64, \"eq\")")
            && reload.contains(
                "php.QueryFirstOrMissing(r, model.Query[models.Order]().Where(\"id\", \"=\", "
            ),
        "{reload}"
    );
    assert_eq!(reload.matches("db.Writer(r)").count(), 2, "{reload}");
    assert!(
        reload.contains("php.Find[models.Order](db.Writer(r), (order).ID)"),
        "{reload}"
    );
    assert!(
        reload.contains(
            r#"php.FirstOrFail(db.Writer(r), model.Query[models.Order]().Where("id", "=", order.ID), "App\\Models\\Order")"#
        ),
        "{reload}"
    );
    let lookup = handler_fn(&files, "OrderController", "lookup").unwrap();
    assert!(lookup.contains("php.FirstOrFail(r, "), "{lookup}");
    assert!(!lookup.contains("db.Writer("), "{lookup}");
}

#[test]
fn a_reload_uses_the_transactions_request_and_leaves_the_next_read_alone() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("tx-app");
    let app = dir.path().join("app");
    copy_tree(&opts.app_dir, &app);
    let file = app.join("app/Http/Controllers/OrderController.php");
    let source = std::fs::read_to_string(&file).unwrap();
    let old = "$copy = $order->fresh();\n        $order->refresh();";
    assert_eq!(source.matches(old).count(), 1);
    let body = r#"DB::transaction(function () use ($order) {
            $inside = Order::findOrFail($order->id);
            $snapshot = $inside->fresh();
            $inside->refresh();
        });
        $copy = Order::query()->where('id', $order->id)->first();"#;
    std::fs::write(file, source.replace(old, body)).unwrap();
    opts.app_dir = app;
    let files = outputs_of(&opts, false);
    let reload = handler_fn(&files, "OrderController", "reload").unwrap();
    let (_, callback) = reload
        .split_once("r := r.WithContext(ctx)")
        .expect("transaction");
    let (inside, after) = callback
        .split_once("}); err != nil {")
        .expect("transaction end");
    assert!(
        inside.contains("php.Find[models.Order](db.Writer(r), "),
        "{inside}"
    );
    assert!(
        inside.contains("php.FirstOrFail(db.Writer(r), "),
        "{inside}"
    );
    assert!(inside.contains("inside.PHPLoadedRelations()"), "{inside}");
    assert!(inside.contains("php.Load(r, "), "{inside}");
    assert!(!inside.contains("php.Load(db.Writer("), "{inside}");
    assert!(after.contains("php.First(r, "), "{after}");
    assert!(!after.contains("db.Writer("), "{after}");
}

#[test]
fn refresh_reloads_only_the_relations_marked_on_the_old_model() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("tx-app");
    let app = dir.path().join("app");
    copy_tree(&opts.app_dir, &app);
    let file = app.join("app/Http/Controllers/OrderController.php");
    let source = std::fs::read_to_string(&file).unwrap();
    let old = r#"$copy = $order->fresh();
        $order->refresh();

        return response()->json(['status' => $order->status, 'copy' => $copy]);"#;
    assert_eq!(source.matches(old).count(), 1);
    let body = r#"$loaded = $order->load('invoices');
        $loaded->refresh();

        return response()->json(['model' => $loaded]);"#;
    std::fs::write(file, source.replace(old, body)).unwrap();
    opts.app_dir = app;
    let files = outputs_of(&opts, false);
    let order = &files["models/order.go"];
    // The name list survives a nil relation or an empty collection. Nested
    // loads record only their first step on the root model.
    assert!(order.contains("func (m *Order) PHPLoadedRelations() []string"));
    assert!(order.contains("return slices.Clone(m.cognate_goLoaded)"));

    let reload = handler_fn(&files, "OrderController", "reload").unwrap();
    assert_eq!(reload.matches("db.Writer(r)").count(), 1, "{reload}");
    let (prefix, tail) = reload
        .split_once(", err := php.FirstOrFail(db.Writer(r), ")
        .expect("reload the parent from the writer");
    assert!(prefix.contains(r#"php.Load(r, order, "invoices")"#));
    let row = prefix.lines().last().unwrap().trim();
    let (checked, rest) = tail
        .split_once(" := loaded.PHPLoadedRelations(); ")
        .expect("remember the old model's relations");
    assert!(checked.contains("return web.Fail(err)"), "{reload}");
    let names = checked.split_whitespace().last().unwrap();
    let call = format!("php.Load(r, {row}, {names}...)");
    assert!(rest.starts_with(&format!("len({names}) != 0 {{")));
    let (_, loaded) = rest.split_once(call.as_str()).expect("use the new row");
    assert!(loaded.contains(&format!("loaded = {row}\n")), "{reload}");
    assert_eq!(reload.matches("php.Load(").count(), 2, "{reload}");
}

#[test]
fn loaded_relation_getter_avoids_column_and_relation_names() {
    let opts = options("tx-app");
    let (facts, db) = cognate_gen::load(&opts).unwrap();
    let mut analysis = cognate_gen::analyze(&opts, facts, db).unwrap();
    let order = analysis
        .app
        .models
        .iter_mut()
        .find(|m| m.name == "Order")
        .unwrap();
    let mut column = order
        .fields
        .iter()
        .find(|f| f.name == "total")
        .unwrap()
        .clone();
    column.name = "p_h_p_loaded_relations".to_owned();
    order.fields.push(column);
    let mut relation = order.relations[0].clone();
    relation.field = "p_h_p_loaded_relations2".to_owned();
    relation.php_name = relation.field.clone();
    order.relations.push(relation);

    let generated = cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo02::new(None));
    let files: BTreeMap<_, _> = generated
        .files
        .into_iter()
        .map(|f| (f.path, f.contents))
        .collect();
    assert!(files["models/order.go"].contains("func (m *Order) PHPLoadedRelations3() []string"));
    let reload = handler_fn(&files, "OrderController", "reload").unwrap();
    assert!(reload.contains("order.PHPLoadedRelations3()"));
}

/// firstOrFail()/findOrFail() behind a null guard (tx-app's OrderController@parent): where no row
/// can match, the generated code throws the ModelNotFoundException the query's own no-row path
/// throws. php.ModelNotFound gives the shared table's messages (php_test.go's modelNotFoundCases,
/// checked above against php/tests/fixtures/model-not-found.json):
/// - firstOrFail(): no key (the table's keyless rows);
/// - findOrFail(null), an optional key that is null: no key either (the table's `null` row), so
///   the key goes as nil when it is null;
/// - findOrFail($order->id) behind another null guard: the key as the app gave it (the table's
///   `int` rows).
#[test]
fn a_null_guard_throws_the_tables_model_not_found() {
    let table =
        std::fs::read_to_string(cognate_dir().join("php/tests/fixtures/model-not-found.json"))
            .unwrap();
    let table: serde_json::Value = serde_json::from_str(&table).unwrap();
    let row = |kind: &str| {
        table["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["call"] == "findOrFail" && c["key_kind"] == kind)
            .map(|c| c["message"].as_str().unwrap().to_owned())
            .unwrap()
    };
    assert!(row("null").ends_with("].") && row("int").ends_with("] 9"));

    let files = outputs("tx-app");
    let handlers = &files["handlers/order_controller.go"];
    let start = handlers
        .find("func OrderControllerParent(")
        .expect("parent rendered");
    let body = &handlers[start..start + handlers[start..].find("\n}\n").unwrap()];
    assert!(!body.contains("NotTranslated"), "{body}");
    assert!(!body.contains("php.HTTP(404"), "{body}");
    let call = "php.ModelNotFound(\"App\\\\Models\\\\Order\", ";
    let args: Vec<&str> = body
        .match_indices(call)
        .map(|(i, _)| {
            let rest = &body[i + call.len()..];
            &rest[..rest.find(')').unwrap()]
        })
        // Not the route binding's own 404 for a parameter that isn't a key.
        .filter(|arg| *arg != "params[0]")
        .collect();
    assert_eq!(args.len(), 3, "{body}");
    // firstOrFail(): keyless.
    assert_eq!(args[0], "nil", "{body}");
    // findOrFail(null): the optional key, nil when it is null.
    let key = args[1];
    assert!(body.contains(&format!("var {key} any")), "{body}");
    assert!(body.contains(&format!("\t{key} = *")), "{body}");
    // findOrFail($order->id): the key as given, bound before the query.
    let given = args[2];
    assert!(given.starts_with("cognate_go"), "{body}");
    assert!(body.contains(&format!("{given} := order.ID")), "{body}");
}

/// `--all-gaps` (`LaravelGo::with_all_gaps`) changes the report only:
/// - every generated file is byte for byte the same as without it;
/// - each unit's gaps start with the ones it had without it, in the same order;
/// - a body that fails closed at a statement goes on past it, so the gaps of its later statements
///   are listed too.
#[test]
fn all_gaps_lists_every_statements_gap_and_changes_no_code() {
    let mut gained = 0;
    for fixture in FIXTURES {
        let plain = outputs_with(fixture, false);
        let all = outputs_with(fixture, true);
        let hits = output_terms::inspect(
            "laravel-go",
            &format!("{fixture}/cognate/report.json (--all-gaps)"),
            &all["cognate/report.json"],
        );
        assert!(hits.is_empty(), "{}", hits.join("\n"));
        let code = |o: &BTreeMap<String, String>| {
            o.iter()
                .filter(|(p, _)| p.as_str() != "cognate/report.json")
                .map(|(p, c)| (p.clone(), c.clone()))
                .collect::<BTreeMap<_, _>>()
        };
        assert_eq!(code(&plain), code(&all), "{fixture}: the code differs");
        let units = |o: &BTreeMap<String, String>| -> BTreeMap<String, Vec<String>> {
            let report: serde_json::Value =
                serde_json::from_str(&o["cognate/report.json"]).unwrap();
            report["units"]
                .as_array()
                .unwrap()
                .iter()
                .map(|u| {
                    let gaps = u["gaps"]
                        .as_array()
                        .map(|g| {
                            g.iter()
                                .map(|x| format!("{} | {}", x["construct"], x["evidence"]))
                                .collect()
                        })
                        .unwrap_or_default();
                    (u["id"].as_str().unwrap().to_owned(), gaps)
                })
                .collect()
        };
        let (plain, all) = (units(&plain), units(&all));
        assert_eq!(
            plain.keys().collect::<Vec<_>>(),
            all.keys().collect::<Vec<_>>(),
            "{fixture}: the units differ"
        );
        for (id, gaps) in &plain {
            let more = &all[id];
            assert!(
                more.len() >= gaps.len() && more[..gaps.len()] == gaps[..],
                "{fixture} {id}: {gaps:?} is not the start of {more:?}"
            );
            gained += more.len() - gaps.len();
        }
    }
    assert!(gained > 0, "no fixture body has a gap after its first");
}

/// The Go runtime's `encrypted` and `hashed` cast tests (php/php_test.go's encryptedCastCases and
/// hashedCastCases) read what PHP wrote: each row is the compatibility kit's own
/// (compat/fixtures/php/encryption.json and hashing.json), so a refreshed kit can't leave a stale
/// copy behind.
#[test]
fn the_go_runtimes_cast_vectors_are_the_kits() {
    let template = include_str!("../templates/laravel-go/php/php_test.go");
    let rows = |from: &str| -> Vec<Vec<String>> {
        let start = template.find(from).expect(from);
        let rest = &template[start + from.len()..];
        rest[..rest.find("\n}").unwrap()]
            .lines()
            .map(|l| l.split('`').skip(1).step_by(2).map(str::to_owned).collect())
            .collect()
    };
    let kit = |file: &str| -> serde_json::Value {
        let path = cognate_dir().join("compat/fixtures/php").join(file);
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    };
    let encryption = kit("encryption.json");
    let encrypted =
        rows("var encryptedCastCases = []struct{ name, key, plaintext, payload string }{\n");
    assert!(!encrypted.is_empty());
    for row in &encrypted {
        let case = encryption["strings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == row[0].as_str())
            .unwrap_or_else(|| panic!("{} isn't in the kit", row[0]));
        let want: Vec<String> = ["name", "key", "plaintext", "payload"]
            .iter()
            .map(|k| case[*k].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            row, &want,
            "copy compat/fixtures/php/encryption.json into php_test.go"
        );
    }
    let hashing = kit("hashing.json");
    let hashed =
        rows("var hashedCastCases = []struct{ name, algorithm, password, hash string }{\n");
    assert!(!hashed.is_empty());
    for row in &hashed {
        let case = hashing["hashes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == row[0].as_str())
            .unwrap_or_else(|| panic!("{} isn't in the kit", row[0]));
        let want: Vec<String> = ["name", "algorithm", "password", "hash"]
            .iter()
            .map(|k| case[*k].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            row, &want,
            "copy compat/fixtures/php/hashing.json into php_test.go"
        );
    }
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            copy_dir(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

/// Whether a job sent in a transaction is part of it isn't known then, and it answers 501.
fn computed_jobs_connection(app: &Path) {
    let config = app.join("config/queue.php");
    let text = std::fs::read_to_string(&config).unwrap();
    let from = "'connection' => env('DB_QUEUE_CONNECTION'),";
    assert_eq!(text.matches(from).count(), 1, "{text}");
    let edited = text.replace(from, "'connection' => strtolower('Main'),");
    std::fs::write(&config, edited).unwrap();
}

/// `--all-gaps` goes past a failed statement inside a closure too: tx-app's
/// OrderController@confirm runs a `DB::transaction()` callback. In a copy of the app its two
/// statements (a variable that starts as null, which the Go target doesn't render yet, and the
/// dispatch after it of a job whose `handle()` has another) both have a gap.
/// The flag adds the second gap and the job's variable that caused it.
#[test]
fn all_gaps_goes_past_a_failed_statement_in_a_closure() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("tx-app");
    let app = dir.path().join("app");
    copy_dir(&opts.app_dir, &app);
    let orders = app.join("app/Http/Controllers/OrderController.php");
    let text = std::fs::read_to_string(&orders).unwrap();
    let write = "            $order->update(['status' => 'confirmed']);\n";
    assert!(text.contains(write), "{text}");
    std::fs::write(&orders, text.replace(write, "            $none = null;\n")).unwrap();
    let job = app.join("app/Jobs/IssueInvoice.php");
    let text = std::fs::read_to_string(&job).unwrap();
    let first = "        $issued = Invoice::";
    assert!(text.contains(first), "{text}");
    std::fs::write(
        &job,
        text.replace(first, &format!("        $unset = null;\n{first}")),
    )
    .unwrap();
    opts.app_dir = app;
    let gaps = |all_gaps: bool| -> Vec<String> {
        let out = outputs_of(&opts, all_gaps);
        let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
        report["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == "handler:App\\Http\\Controllers\\OrderController@confirm")
            .expect("the confirm handler's unit")["gaps"]
            .as_array()
            .unwrap()
            .iter()
            // The shared analysis names the job too, and doesn't translate it.
            .filter(|g| g["construct"] != "a queued job that isn't translated")
            .map(|g| format!("{} | {}", g["construct"], g["evidence"]))
            .collect()
    };
    let (plain, all) = (gaps(false), gaps(true));
    assert_eq!(plain.len(), 1, "{plain:?}");
    assert_eq!(all.len(), 3, "{all:?}");
    assert_eq!(all[0], plain[0]);
    assert!(all[1].contains("IssueInvoice"), "{all:?}");
    assert!(all[2].contains("unset"), "{all:?}");
}

/// A handler that sends a job asks `php.QueueReady` before anything else, naming the dispatches
/// inside a transaction and those of the jobs it sends; one whose job isn't generated answers 501
/// before it writes. An app that sends no job has none of the queue's files.
#[test]
fn a_job_that_cannot_be_sent_stops_the_request_first() {
    let files = outputs("courier-app");
    let handler = |name: &str| handler_fn(&files, "ParcelController", name).unwrap();
    for name in [
        "send", "route", "drop", "later", "nested", "undo", "stop", "weigh", "lost", "reject",
        "relay", "notify", "ask", "call", "poll",
    ] {
        let code = handler(name);
        let (_, body) = code.split_once("*web.Response {\n").expect(name);
        assert!(
            body.starts_with("\tif err := php.QueueReady(r, php.QueueSite{"),
            "{code}"
        );
    }
    // config/queue.php names the jobs' connection, so one sent in a transaction is no 501.
    assert!(!handler("drop").contains("Inside: true"));
    assert!(handler("relay").contains("Then: []php.QueueSite{"));
    let seal = handler("seal");
    assert!(!seal.contains("php.Dispatch("), "{seal}");
    assert!(!files["handlers/jobs.go"].contains("JobSealParcel"));
    let report: serde_json::Value = serde_json::from_str(&files["cognate/report.json"]).unwrap();
    let gaps = |id: &str| {
        let unit = report["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == id)
            .unwrap_or_else(|| panic!("no unit {id}"));
        unit["gaps"].to_string()
    };
    let named = gaps("handler:App\\Http\\Controllers\\ParcelController@seal");
    assert!(
        named.contains("dispatch of `SealParcel`, whose job isn't generated"),
        "{named}"
    );
    // What a job may stop at after a write is named under the job and the routes that send it.
    for id in [
        "job:App\\Jobs\\NotifyPartner",
        "handler:App\\Http\\Controllers\\ParcelController@notify",
        "route:POST api/parcels/{parcel}/notify/{partner}",
    ] {
        let unit = report["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == id)
            .unwrap_or_else(|| panic!("no unit {id}"));
        let stops = unit["details"]["stops_after_write"].to_string();
        assert!(
            stops.contains("app/Jobs/NotifyPartner.php:38: a URL with a `{name}` in it"),
            "{id}: {stops}"
        );
    }
    let plain = outputs("routes-app");
    for file in [
        "handlers/jobs.go",
        "php/queueing.go",
        "php/queues_app.go",
        "php/worker.go",
        "php/http_client.go",
    ] {
        assert!(files.contains_key(file), "{file}");
        assert!(!plain.contains_key(file), "{file}");
    }
}

/// `--all-gaps` lists a failed function's calls of functions dropped in the same round. tx-app's
/// `Checkout::reopen` calls `bump`. Here a copy of the app makes both fail on their own (a
/// variable that starts as null, which the Go target doesn't render yet), so both are dropped in
/// the first round, when the call itself still rendered. The report must still name the call,
/// after `reopen`'s own gaps.
#[test]
fn all_gaps_lists_calls_of_functions_dropped_in_the_same_round() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("tx-app");
    let app = dir.path().join("app");
    copy_dir(&opts.app_dir, &app);
    let checkout = app.join("app/Services/Checkout.php");
    let text = std::fs::read_to_string(&checkout).unwrap();
    let call = "        if (! $order->wasRecentlyCreated) {\n            $this->bump($order);";
    assert!(text.contains(call), "{text}");
    let bump = "        $order->revision += 1;";
    assert!(text.contains(bump), "{text}");
    let unrendered = "        $none = null;\n";
    std::fs::write(
        &checkout,
        text.replace(call, &format!("{unrendered}{call}"))
            .replace(bump, &format!("{unrendered}{bump}")),
    )
    .unwrap();
    opts.app_dir = app;
    let gaps = |all_gaps: bool| -> Vec<(String, String)> {
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        let target = cognate_go_gen::LaravelGo::new(None).with_all_gaps(all_gaps);
        let generated = cognate_go_gen::render(analysis, &target);
        if all_gaps {
            let find = |id: &str| {
                generated
                    .report
                    .units
                    .iter()
                    .find(|u| u.id == id)
                    .expect("unit")
            };
            let caller = find("handler:App\\Http\\Controllers\\OrderController@reopen");
            let leaf = find("function:App\\Services\\Checkout::bump");
            let cause = leaf.gaps.first().expect("bump's own gap");
            assert!(cause.location.is_some());
            assert_eq!(
                caller.gaps.iter().filter(|g| *g == cause).count(),
                1,
                "reopen should report the original gap in bump: {:?}",
                caller.gaps
            );
        }
        let unit = generated
            .report
            .units
            .iter()
            .find(|u| u.id == "function:App\\Services\\Checkout::reopen")
            .expect("reopen's unit");
        unit.gaps
            .iter()
            .map(|g| (g.construct.clone(), g.evidence.clone()))
            .collect()
    };
    let call_gap = |g: &(String, String)| {
        g.0.ends_with("a call of an app function the target doesn't render")
            && g.1 == "checkout_bump"
    };
    let plain = gaps(false);
    let all = gaps(true);
    assert!(!plain.is_empty() && !call_gap(&plain[0]), "{plain:?}");
    assert_eq!(all[0], plain[0], "{all:?}");
    assert!(all.iter().any(call_gap), "{all:?}");
}

/// The Go runtime's CSRF table (php/php_test.go's csrfRules) is the shared one PHP wrote
/// (php/tests/fixtures/csrf-rules.json).
#[test]
fn the_go_runtimes_csrf_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-go/php/php_test.go");
    let from =
        "var csrfRules = []struct{ config, method, site, token, laravel12, laravel13 string }{\n";
    let start = template.find(from).expect("csrfRules");
    let rest = &template[start + from.len()..];
    let rows: Vec<Vec<String>> = rest[..rest.find("\n}").unwrap()]
        .lines()
        .map(|l| l.split('"').skip(1).step_by(2).map(str::to_owned).collect())
        .collect();
    let path = cognate_dir().join("php/tests/fixtures/csrf-rules.json");
    let rules: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let text = |v: &serde_json::Value, none: &str| v.as_str().unwrap_or(none).to_owned();
    let shared: Vec<Vec<String>> = rules["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            vec![
                text(&c["config"], ""),
                text(&c["method"], ""),
                text(&c["sec_fetch_site"], ""),
                text(&c["token"], ""),
                text(&c["laravel12"], "-"),
                text(&c["laravel13"], "-"),
            ]
        })
        .collect();
    assert_eq!(
        rows, shared,
        "copy php/tests/fixtures/csrf-rules.json into php_test.go"
    );
}

/// An app whose visitors' session is its own checks with the PHP app's CSRF configuration too.
#[test]
fn the_native_go_csrf_check_takes_the_apps_configuration() {
    let opts = options("routes-app");
    let render = |change: &dyn Fn(&mut cognate_gen::ir::App)| -> (String, String) {
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let mut analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        change(&mut analysis.app);
        let target = cognate_go_gen::LaravelGo::new(Some("../../../../../go".to_owned()));
        let generated = cognate_go_gen::render(analysis, &target);
        let file = |path: &str| {
            let found = generated.files.iter().find(|f| f.path == path);
            found.unwrap_or_else(|| panic!("{path}")).contents.clone()
        };
        (file("bootstrap/app.go"), file("routes/web.go"))
    };

    let (app, web) = render(&|_| {});
    assert!(
        app.contains("\tphp.WrapNativeCSRF(m.Web, php.CSRFRules{})\n"),
        "{app}"
    );
    assert!(
        !app.contains("m.Web.Replace(middleware.ValidateCSRFToken"),
        "{app}"
    );
    assert!(!web.contains("php.NativeCSRF"), "{web}");

    let (app, web) = render(&|app| {
        let write = |r: &&cognate_gen::ir::Route| r.methods == ["POST"];
        let route = app
            .routes
            .web
            .iter()
            .find(write)
            .expect("a POST route")
            .clone();
        app.csrf.except = vec!["hooks/*".to_owned()];
        app.csrf.allow_same_site = true;
        app.csrf.add_http_cookie = false;
        app.csrf.evidence = vec!["bootstrap/app.php:9: preventRequestForgery(..)".to_owned()];
        app.csrf.excluded_routes = vec![cognate_gen::ir::CsrfExcludedRoute {
            methods: route.methods.clone(),
            domain: route.domain.clone(),
            uri: route.uri.clone(),
            php: format!("{} {}", route.methods.join("|"), route.php_uri),
        }];
    });
    let set = "\tm.Web.Replace(middleware.ValidateCSRFToken{Except: []string{\"hooks/*\"}, AllowSameSite: true})\n";
    let at = app.find(set).unwrap_or_else(|| panic!("{app}"));
    // The replay's exclusion comes after the app's settings, and the adapted check last.
    let replay = app
        .find("m.Replace(middleware.ValidateCSRFToken{Except: []string{\"*\"}})")
        .unwrap();
    let wrap = app
        .find("\tphp.WrapNativeCSRF(m.Web, php.CSRFRules{NoCookie: true})\n")
        .unwrap();
    assert!(at < replay && replay < wrap, "{app}");
    assert!(web.contains("php.NativeCSRF{}"), "{web}");

    let (app, _) = render(&|app| app.csrf.class = None);
    assert!(
        app.contains("\tm.Web.Remove(middleware.ValidateCSRFToken{})\n"),
        "{app}"
    );

    let (app, _) =
        render(&|app| app.csrf.unread = vec!["bootstrap/app.php:9: computed".to_owned()]);
    assert!(
        app.contains("php.CSRFRules{Unread: \"bootstrap/app.php:9: computed\"}"),
        "{app}"
    );
}

/// The web group's PreventRequestForgery takes Laravel 13's origin step only when php-facts
/// records Laravel 13; Laravel 12 and an unrecorded major get the token only.
#[test]
fn the_go_csrf_check_follows_the_recorded_laravel_major() {
    let fixture = "translate-app";
    let facts_path = options(fixture).php_facts;
    let base: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&facts_path).unwrap()).unwrap();
    let app_go = |version: Option<&str>| -> String {
        let dir = tempfile::tempdir().unwrap();
        let mut facts = base.clone();
        match version {
            Some(v) => facts["generator"]["laravel"] = v.into(),
            None => {
                facts["generator"]
                    .as_object_mut()
                    .unwrap()
                    .remove("laravel");
            }
        }
        let path = dir.path().join("php-facts.json");
        std::fs::write(&path, facts.to_string()).unwrap();
        let mut opts = options(fixture);
        opts.php_facts = path;
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        let target = cognate_go_gen::LaravelGo::new(Some("../../../../../go".to_owned()));
        let generated = cognate_go_gen::render(analysis, &target);
        generated
            .files
            .iter()
            .find(|f| f.path == "bootstrap/app.go")
            .map(|f| f.contents.clone())
            .expect("bootstrap/app.go")
    };
    // Js::from() and isJson() read the major; a range or no version sets none.
    for (version, line) in [
        (Some("13.45.0"), Some("\tphp.LaravelMajor = 13\n")),
        (Some("v12.76.0"), Some("\tphp.LaravelMajor = 12\n")),
        (Some("^12.0|^13.0"), None),
        (None, None),
    ] {
        let app = app_go(version);
        match line {
            Some(line) => assert!(app.contains(line), "{version:?}: {app}"),
            None => assert!(!app.contains("php.LaravelMajor"), "{version:?}: {app}"),
        }
    }
    let app = app_go(Some("13.45.0"));
    assert!(
        app.contains("bridgeapp.PreventRequestForgery{OriginCheck: true}"),
        "{app}"
    );
    assert!(app.contains("// php-facts records Laravel 13.45.0: PreventRequestForgery's rules"));
    for (version, why) in [
        (
            Some("12.75.0"),
            "// php-facts records Laravel 12.75.0: VerifyCsrfToken's rules",
        ),
        (
            None,
            "// php-facts records no Laravel version (`generator.laravel`): the token only",
        ),
    ] {
        let app = app_go(version);
        assert!(
            app.contains("bridgeapp.PhpSession{}, bridgeapp.PreventRequestForgery{})"),
            "{version:?}: {app}"
        );
        assert!(app.contains(why), "{version:?}");
    }
}

/// Laravel's error pages for an app without `vendor/`, on the Go target: the copy of the major
/// php-facts records (Laravel 12's `minimal` page differs from 13's in its classes); with another
/// major, or none, the pages that extend `minimal` answer 501 (`php.RefusedViews`).
#[test]
fn the_error_pages_are_the_recorded_laravel_majors() {
    let fixture = "kiln-app";
    let base: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(options(fixture).php_facts).unwrap())
            .unwrap();
    let files = |version: Option<&str>| -> BTreeMap<String, String> {
        let dir = tempfile::tempdir().unwrap();
        let mut facts = base.clone();
        match version {
            Some(v) => facts["generator"]["laravel"] = v.into(),
            None => {
                facts["generator"]
                    .as_object_mut()
                    .unwrap()
                    .remove("laravel");
            }
        }
        let path = dir.path().join("php-facts.json");
        std::fs::write(&path, facts.to_string()).unwrap();
        let mut opts = options(fixture);
        opts.php_facts = path;
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        let target = cognate_go_gen::LaravelGo::new(Some("../../../../../go".to_owned()));
        cognate_go_gen::render(analysis, &target)
            .files
            .iter()
            .map(|f| (f.path.clone(), f.contents.clone()))
            .collect()
    };
    for (version, body, not) in [
        (
            "13.45.0",
            "<body class=\"antialiased bg-white text-black\">",
            "<body class=\"antialiased\">",
        ),
        (
            "12.76.0",
            "<body class=\"antialiased\">",
            "<body class=\"antialiased bg-white text-black\">",
        ),
    ] {
        let out = files(Some(version));
        let minimal = out.get("resources/errors/minimal.tmpl").expect(version);
        assert!(minimal.contains(body), "{version}: {minimal}");
        assert!(!minimal.contains(not), "{version}: {minimal}");
        let app = &out["bootstrap/app.go"];
        assert!(
            app.contains(
                "\tphp.ErrorViews[\"404\"] = php.ErrorView{Before: \"\\n\\n\", After: \"\\n\"}"
            ),
            "{version}: {app}"
        );
        assert!(!app.contains("RefusedViews"), "{version}");
    }
    for version in [None, Some("11.48.0")] {
        let out = files(version);
        assert!(
            !out.contains_key("resources/errors/minimal.tmpl"),
            "{version:?}"
        );
        let app = &out["bootstrap/app.go"];
        assert!(
            app.contains("\tphp.RefusedViews = []string{\"401\", \"402\", \"403\", \"404\", \"419\", \"429\", \"500\", \"503\"}"),
            "{version:?}: {app}"
        );
        assert!(!app.contains("php.ErrorViews[\"404\"]"), "{version:?}");
    }
}

/// JSON columns (an `array` cast) and `?->` on a model that may be null (coll-app's
/// ShelfController `card`, `note` and `relabel`, and `Trail::note`) render with no gap of the Go
/// target's own, and so does the observer that calls `Trail::note` with them:
/// - `$shelf->labels` read without `?->` on a model that may be null, its decoded value;
/// - `$shelf?->books()->...->get() ?? collect()`: the query runs only when the model is there,
///   else the empty list;
/// - an `array` cast written by create() and by an attribute set + save(), as json_encode()
///   writes it with no flags (php.JSONCast), the created model holding that text, save()
///   comparing the decoded values (php.JSONChanged).
#[test]
fn json_columns_and_nullsafe_chains_render() {
    let out = outputs("coll-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let units = report["units"].as_array().unwrap();
    for id in [
        "handler:App\\Http\\Controllers\\ShelfController@card",
        "handler:App\\Http\\Controllers\\ShelfController@note",
        "handler:App\\Http\\Controllers\\ShelfController@relabel",
        "function:App\\Http\\Controllers\\ShelfController::cardOf",
        "function:App\\Support\\Trail::note<Book>",
        "function:App\\Support\\Trail::note<Shelf>",
        "function:App\\Observers\\BookObserver::created<Book>",
    ] {
        let unit = units
            .iter()
            .find(|u| u["id"] == id)
            .unwrap_or_else(|| panic!("{id}"));
        let own: Vec<&serde_json::Value> = unit["gaps"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|g| {
                g["construct"]
                    .as_str()
                    .is_some_and(|c| c.starts_with("laravel-go:"))
            })
            .collect();
        assert!(own.is_empty(), "{id}: {own:?}");
    }
    let code: String = out
        .iter()
        .filter(|(p, _)| p.ends_with(".go"))
        .map(|(_, c)| c.as_str())
        .collect();
    for call in [
        "php.JSONColumnPtr(",
        "php.JSONCastPtr(",
        "\"App\\\\Models\\\\TrailEntry\", \"changes\")",
        "php.JSONChangedPtr(",
    ] {
        assert!(code.contains(call), "{call}");
    }
}

/// A JSON column whose cast isn't `array` or `json` isn't modelled exactly on either target, so
/// the model leaves the column out (coll-app): create() of a Locker with one (a `collection` cast,
/// which reads a Collection; the column is hidden, `LockerController@store`), and of Badge's
/// (`object`, which reads `{}` as an object where `array` reads a list) a read (`@perks`) and the
/// model as JSON, whose toArray() shows it (`@badge`), answer 501 naming the column and the cast.
#[test]
fn a_json_column_of_another_cast_answers_501() {
    let out = outputs("coll-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let units = report["units"].as_array().unwrap();
    for (id, column, cast) in [
        ("store", "`Locker::contents`", "cast `collection`"),
        ("perks", "`badges.perks`", "cast `object`"),
        ("badge", "`badges.perks`", "cast `object`"),
    ] {
        let id = &format!("handler:App\\Http\\Controllers\\LockerController@{id}");
        let named = unit_gaps(units, id).iter().any(|g| {
            let evidence = g["evidence"].as_str().unwrap_or("");
            evidence.contains(column) && evidence.contains(cast)
        });
        assert!(named, "{id}: {:?}", unit_gaps(units, id));
    }
}

/// The gaps of a report unit (none: an empty list).
fn unit_gaps<'r>(units: &'r [serde_json::Value], id: &str) -> Vec<&'r serde_json::Value> {
    let unit = units
        .iter()
        .find(|u| u["id"] == id)
        .unwrap_or_else(|| panic!("{id}"));
    unit["gaps"].as_array().into_iter().flatten().collect()
}

/// A JSON column whose `array` cast only the model's own source declares renders on the Go
/// target, through the same php.JSONColumn / php.JSONCast as a cast model:show reports
/// (tenant-app's Sketch: `$casts = ['layers' => 'array']` on a tenant table, so model:show gives
/// no attributes and php-facts no cast): a read of `layers`, the model as JSON, whose toArray()
/// shows it, and create() with an array value, each with no gap.
#[test]
fn a_json_column_cast_only_in_the_model_s_own_source_renders() {
    let out = outputs("tenant-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let units = report["units"].as_array().unwrap();
    for id in [
        "handler:App\\Http\\Controllers\\SketchController@layers",
        "handler:App\\Http\\Controllers\\SketchController@show",
        "handler:App\\Http\\Controllers\\SketchController@store",
    ] {
        let gaps = unit_gaps(units, id);
        assert!(gaps.is_empty(), "{id}: {gaps:?}");
    }
    let handlers = &out["handlers/sketch_controller.go"];
    assert!(handlers.contains("php.JSONColumnPtr("), "read");
    assert!(handlers.contains("php.JSONCastPtr("), "create()");
    assert!(
        out["models/sketch.go"].contains("php.JSONColumnPtr("),
        "toArray()"
    );
}

/// A JSON column whose cast a trait declares answers 501 on the Go target: tenant-app's Mural takes
/// `layers`' `'array'` from the HasLayerCasts trait's casts(), which model:show doesn't report for
/// a tenant table, so the model's cast set isn't provable and the model leaves out every column
/// model:show didn't list. A read of `layers`, the model as JSON and create() answer 501 naming
/// that.
#[test]
fn a_json_column_whose_cast_a_trait_declares_answers_501() {
    let out = outputs("tenant-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let units = report["units"].as_array().unwrap();
    for id in [
        "handler:App\\Http\\Controllers\\MuralController@layers",
        "handler:App\\Http\\Controllers\\MuralController@show",
        "handler:App\\Http\\Controllers\\MuralController@store",
    ] {
        let gaps = unit_gaps(units, id);
        let named = gaps.iter().any(|g| {
            let text = format!("{} {}", g["construct"], g["evidence"]);
            text.contains("cast set not provable")
        });
        assert!(named, "{id}: {gaps:?}");
    }
}

/// A `$hidden` column leaves the model's JSON only (`toArray()`): PHP's `where()` and `orderBy()`
/// on one are plain SQL. tenant-app's `AccessKey::digest` is hidden; the access-key middleware
/// finds its key by it (where and orderBy) and renders on the Go target, as a handler's query
/// does (`AccessKeyController@byDigest`). A query that returns the column's values answers 501:
/// `pluck()` and `get()` of the column, whose JSON PHP leaves it out of.
#[test]
fn a_query_filters_and_orders_by_a_hidden_column() {
    let out = outputs("tenant-app");
    let mw = &out["handlers/middleware.go"];
    assert!(
        mw.contains(
            r#"php.First(r, model.Query[models.AccessKey]().Where("digest", "=", digest).OrderBy("digest"))"#
        ),
        "{mw}"
    );
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let units = report["units"].as_array().unwrap();
    for id in [
        "middleware:App\\Http\\Middleware\\TenantFromAccessKey",
        "handler:App\\Http\\Controllers\\AccessKeyController@byDigest",
    ] {
        let unit = units
            .iter()
            .find(|u| u["id"] == id)
            .unwrap_or_else(|| panic!("{id}"));
        assert_eq!(unit["status"], "generated", "{unit}");
        let gaps = unit_gaps(units, id);
        assert!(gaps.is_empty(), "{id}: {gaps:?}");
    }
    for (method, construct) in [
        ("digests", "pluck() of a hidden model column"),
        ("listing", "get() of a hidden model column"),
    ] {
        let id = format!("handler:App\\Http\\Controllers\\AccessKeyController@{method}");
        let gaps = unit_gaps(units, &id);
        assert!(
            gaps.iter()
                .any(|g| g["construct"] == construct && g["evidence"] == "`AccessKey::digest`"),
            "{id}: {gaps:?}"
        );
    }
    let handlers = &out["handlers/access_key_controller.go"];
    assert!(!handlers.contains("php.Pluck("), "{handlers}");
    assert!(!handlers.contains(r#"Key: "digest""#), "{handlers}");
}

/// A query by a `$hidden` column on a model that leaves out another `$hidden` column
/// (tenant-app's `TideController`), on the Go target: the left-out column stays out of the
/// model's JSON, as PHP's JSON leaves it out. Both hidden flags are php-facts' (`model:show`'s
/// attributes).
/// - `Driftlog` filters and orders by its hidden `serial` (`driftBySerial`): translated in full;
///   its PHPArray() has neither `serial` (hidden) nor `sealed_at` (left out, no field).
/// - The same query on `Kelpbed` (`kelpBySerial`), whose own `reveal()` calls
///   `makeVisible('sealed_at')`, answers 501 naming the column and `makeVisible`.
/// - A query ordered by the left-out `sealed_at` (`driftBySeal`) stays a gap naming it: a hidden
///   column a query may use is a field of the model, and a left-out column isn't one.
#[test]
fn a_left_out_hidden_column_stays_out_of_json_after_a_hidden_column_query() {
    let out = outputs("tenant-app");
    let model = &out["models/driftlog.go"];
    assert!(model.contains(r#"`db:"serial"`"#), "{model}");
    assert!(!model.contains(r#"Key: "serial""#), "{model}");
    assert!(!model.contains("sealed_at"), "{model}");
    let tide = &out["handlers/tide_controller.go"];
    assert!(
        tide.contains(r#"model.Query[models.Driftlog]().Where("serial", "=", "#),
        "{tide}"
    );
    assert!(tide.contains(r#".OrderBy("serial")"#), "{tide}");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let units = report["units"].as_array().unwrap();
    let id = |method: &str| format!("handler:App\\Http\\Controllers\\TideController@{method}");
    let drift = units
        .iter()
        .find(|u| u["id"] == id("driftBySerial").as_str())
        .unwrap_or_else(|| panic!("driftBySerial"));
    assert_eq!(drift["status"], "generated", "{drift}");
    let gaps = unit_gaps(units, &id("driftBySerial"));
    assert!(gaps.is_empty(), "driftBySerial: {gaps:?}");
    let gaps = unit_gaps(units, &id("kelpBySerial"));
    assert!(
        gaps.iter().any(|g| {
            g["construct"] == "JSON of a model with a column the model leaves out"
                && g["evidence"].as_str().is_some_and(|e| {
                    e.contains("`kelpbeds.sealed_at`") && e.contains("makeVisible")
                })
        }),
        "kelpBySerial: {gaps:?}"
    );
    let gaps = unit_gaps(units, &id("driftBySeal"));
    assert!(
        gaps.iter().any(|g| {
            g["construct"] == "query on a column the model doesn't map"
                && g["evidence"] == "`Driftlog::sealed_at`"
        }),
        "driftBySeal: {gaps:?}"
    );
}

/// errors-app's `ChronletController`: each date column of `Chronlet` changed by an attribute and
/// `save()`, by `update()` and by `updateOrCreate()` (php/tests/fixtures/date-changes.json,
/// PHP's answers). (method, what the Go target writes, the word): `exact`, translated in full
/// with the change check the word names; `text`, the same with text parsed at run time (its
/// runtime gap only); `501`, a 501 whose report names the word.
/// The `Chronset` rows are a model model:show reported no attributes for whose cast set isn't
/// provable (`ystamp`'s cast comes from a trait's casts()): the model leaves out every column and
/// each write answers 501 naming that. The `wstamp` rows are a column model:show lists without
/// the `datetime` cast the model's own `casts()` declares: left out too, 501. The `qday` rows are
/// a `date` cast model:show reports on a `datetime` column, which the generator doesn't model
/// exactly: left out, 501 naming the cast.
const DATE_CHANGE_PATHS: &[(&str, &str, &str)] = &[
    ("saveJstamp", "exact", "php.OptTimeChanged("),
    ("updateJstamp", "exact", "php.OptHeldTimeChanged("),
    ("upsertJstamp", "exact", "php.OptHeldTimeChanged("),
    ("saveKstamp", "exact", "php.TimeChanged("),
    ("updateKstamp", "exact", "php.HeldTimeChanged("),
    ("upsertKstamp", "exact", "php.HeldTimeChanged("),
    ("saveCreatedAt", "exact", "php.OptTimeChanged("),
    ("updateCreatedAt", "exact", "php.OptHeldTimeChanged("),
    ("upsertCreatedAt", "exact", "php.OptHeldTimeChanged("),
    ("updateJstampNull", "exact", "php.OptHeldTimeChanged("),
    ("updateLabelJstamp", "exact", "php.OptHeldTimeChanged("),
    ("saveJstampText", "text", "php.OptTimeChanged("),
    ("updateJstampText", "text", "php.OptHeldTimeChanged("),
    ("saveWstamp", "501", "without a cast"),
    ("updateWstamp", "501", "without a cast"),
    ("upsertWstamp", "501", "without a cast"),
    ("savePstamp", "501", "no date cast"),
    ("updatePstamp", "501", "no date cast"),
    ("upsertPstamp", "501", "no date cast"),
    ("saveFstamp", "501", "cast `datetime:Y-m-d H:i`"),
    ("updateFstamp", "501", "cast `datetime:Y-m-d H:i`"),
    ("upsertFstamp", "501", "cast `datetime:Y-m-d H:i`"),
    ("saveTstamp", "501", "cast `timestamp`"),
    ("updateTstamp", "501", "cast `timestamp`"),
    ("upsertTstamp", "501", "cast `timestamp`"),
    ("saveVstamp", "501", "model:show's cast is stale"),
    ("updateVstamp", "501", "model:show's cast is stale"),
    ("upsertVstamp", "501", "model:show's cast is stale"),
    ("saveQday", "501", "cast `date`"),
    ("updateQday", "501", "cast `date`"),
    ("upsertQday", "501", "cast `date`"),
    ("saveQrate", "501", "F64"),
    ("updateQrate", "501", "F64"),
    ("upsertQrate", "501", "F64"),
    ("updateLabelQrate", "501", "F64"),
    ("saveXstamp", "501", "cast set not provable"),
    ("updateXstamp", "501", "cast set not provable"),
    ("upsertXstamp", "501", "cast set not provable"),
    ("saveYstamp", "501", "cast set not provable"),
    ("updateYstamp", "501", "cast set not provable"),
    ("upsertYstamp", "501", "cast set not provable"),
    ("saveChronsetCreatedAt", "501", "cast set not provable"),
    ("updateChronsetCreatedAt", "501", "cast set not provable"),
    ("upsertChronsetCreatedAt", "501", "cast set not provable"),
    ("saveZstamp", "501", "cast set not provable"),
    ("updateZstamp", "501", "cast set not provable"),
    ("upsertZstamp", "501", "cast set not provable"),
];

/// The runtime gap of text written to a date column (php.DateFromText).
const DATE_TEXT_GAP: &str = "text written to a date column in a form only strtotime() reads";

/// A date column's change check is generated only for a `datetime` or `immutable_datetime` cast
/// model:show reported, or the model's own when model:show reported no attributes for the model
/// (Eloquent compares `fromDateTime()` of both, whole seconds); any other
/// date column, and any column whose change check isn't generated, answers 501 naming it: an
/// `update()` never writes every value without the check.
#[test]
fn the_change_check_of_a_date_compares_whole_seconds_of_a_reported_date_cast() {
    let out = outputs("errors-app");
    let src = &out["handlers/chronlet_controller.go"];
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let mut bad: Vec<String> = Vec::new();
    for &(method, want, word) in DATE_CHANGE_PATHS {
        let id = format!("handler:App\\Http\\Controllers\\ChronletController@{method}");
        let u = report["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == id.as_str())
            .unwrap_or_else(|| panic!("{id}"));
        let from = format!(
            "func ChronletController{}{}(",
            method[..1].to_uppercase(),
            &method[1..]
        );
        let at = src.find(&from).unwrap_or_else(|| panic!("{from}"));
        let body = &src[at..at + src[at..].find("\n}\n").unwrap()];
        let status = u["status"].as_str().unwrap_or("");
        let stub = body.contains("php.NotTranslated()");
        let gaps: Vec<&str> = u["gaps"]
            .as_array()
            .map(|g| g.iter().filter_map(|g| g["construct"].as_str()).collect())
            .unwrap_or_default();
        match want {
            "exact" if status != "generated" || stub || !body.contains(word) => bad.push(format!(
                "{method}: {status}, want translated with {word}: {}",
                u["gaps"]
            )),
            "text"
                if stub
                    || !body.contains(word)
                    || !body.contains("php.OptDateFromText(")
                    || gaps.iter().any(|g| *g != DATE_TEXT_GAP) =>
            {
                bad.push(format!(
                    "{method}: {status}, want translated with {word} and the text's runtime gap: {}",
                    u["gaps"]
                ));
            }
            "501" if status != "partial" || !stub || !u.to_string().contains(word) => {
                bad.push(format!(
                    "{method}: {status}, want a 501 naming {word}: {}",
                    u["gaps"]
                ));
            }
            _ => {}
        }
    }
    assert!(
        bad.is_empty(),
        "{} of {} paths:\n{}",
        bad.len(),
        DATE_CHANGE_PATHS.len(),
        bad.join("\n")
    );
}

/// php/tests/fixtures/date-changes.json's change rows of its `datetime` column (`update()`) as
/// the Go runtime's table writes them: (the app's zone, case, the text the row held, how the
/// value is given, the value, the zone of a Carbon given, whether PHP wrote the row). `save()`,
/// the `immutable_datetime` column and `created_at` decide every case the same, which this
/// checks.
fn date_changes_rows(path: PathBuf) -> Vec<String> {
    let t: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let lit = |v: &serde_json::Value| secure_literal(v.as_str().unwrap_or(""), true);
    let changes = t["changes"].as_array().unwrap();
    let mut rows = Vec::new();
    for c in changes {
        if c["column"] != "c_datetime" || c["op"] != "update" {
            continue;
        }
        assert!(c["thrown"].is_null(), "{c}");
        let same: Vec<&serde_json::Value> = changes
            .iter()
            .filter(|o| {
                o["zone"] == c["zone"]
                    && o["label"] == c["label"]
                    && ["c_datetime", "c_immutable", "created_at"]
                        .contains(&o["column"].as_str().unwrap_or(""))
            })
            .collect();
        assert!(same.len() >= 2, "{c}");
        for o in same {
            assert_eq!(o["writes"], c["writes"], "{o}");
        }
        let g = &c["given"];
        let items = [
            lit(&c["zone"]),
            lit(&c["label"]),
            lit(&c["stored_before"]),
            lit(&g["kind"]),
            lit(&g["value"]),
            lit(&g["zone"]),
            (c["writes"] != 0).to_string(),
        ]
        .join(", ");
        rows.push(format!("\t{{{items}}},"));
    }
    rows
}

/// The Go runtime's date change-check table (php/php_test.go's dateChangesCases) is the shared
/// one PHP wrote (php/tests/fixtures/date-changes.json).
#[test]
fn the_go_runtimes_date_changes_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-go/php/php_test.go");
    let at = template
        .find("var dateChangesCases = ")
        .expect("dateChangesCases");
    let start = at + template[at..].find("}{\n").unwrap() + 3;
    let rows: Vec<&str> = template[start..start + template[start..].find("\n}\n").unwrap()]
        .lines()
        .collect();
    let shared = date_changes_rows(cognate_dir().join("php/tests/fixtures/date-changes.json"));
    assert_eq!(rows.len(), 15);
    assert_eq!(
        rows, shared,
        "copy php/tests/fixtures/date-changes.json into php_test.go"
    );
}

/// php/tests/fixtures/time-writes.json's rows the Go runtime's tests take, as php/php_test.go
/// writes them: `timeZoneWrites` (a Carbon in another zone than the app's, written to `c_cast`
/// and `c_plain`) and `uncastTextCases` (text written to `c_plain`).
fn time_writes_go_rows(path: PathBuf) -> (Vec<String>, Vec<String>) {
    let t: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let s = |v: &serde_json::Value| go_literal(v.as_str().unwrap_or(""));
    let creates = t["creates"].as_array().unwrap();
    let zones = creates
        .iter()
        .filter(|c| {
            c["given"]["kind"] == "carbon"
                && c["given"]["zone"] != c["zone"]
                && (c["column"] == "c_cast" || c["column"] == "c_plain")
        })
        .map(|c| {
            assert!(c["thrown"].is_null(), "{c}");
            let items = [
                s(&c["driver"]),
                s(&c["zone"]),
                s(&c["column"]),
                s(&c["label"]),
                s(&c["given"]["value"]),
                s(&c["given"]["zone"]),
                s(&c["stored"]),
            ]
            .join(", ");
            format!("\t{{{items}}},")
        })
        .collect();
    let texts = creates
        .iter()
        .filter(|c| c["column"] == "c_plain" && c["given"]["kind"] == "text")
        .map(|c| {
            let thrown = !c["thrown"].is_null();
            let stored = if thrown {
                go_literal("")
            } else {
                s(&c["stored"])
            };
            let items = [
                s(&c["driver"]),
                s(&c["zone"]),
                s(&c["label"]),
                s(&c["given"]["value"]),
                thrown.to_string(),
                stored,
            ]
            .join(", ");
            format!("\t{{{items}}},")
        })
        .collect();
    (zones, texts)
}

/// The Go runtime's time tables of the zone a time is written in and of text written to a time
/// column without a date cast (php/php_test.go's timeZoneWrites and uncastTextCases) are the
/// shared one PHP wrote (php/tests/fixtures/time-writes.json).
#[test]
fn the_go_runtimes_time_writes_tables_are_the_shared_one() {
    let template = include_str!("../templates/laravel-go/php/php_test.go");
    let block = |name: &str| -> Vec<&str> {
        let at = template
            .find(&format!("var {name} = "))
            .unwrap_or_else(|| panic!("{name}"));
        let start = at + template[at..].find("}{\n").unwrap() + 3;
        template[start..start + template[start..].find("\n}\n").unwrap()]
            .lines()
            .collect()
    };
    let (zones, texts) =
        time_writes_go_rows(cognate_dir().join("php/tests/fixtures/time-writes.json"));
    assert_eq!(zones.len(), 8);
    assert_eq!(texts.len(), 32);
    assert_eq!(
        block("timeZoneWrites"),
        zones,
        "copy php/tests/fixtures/time-writes.json into php_test.go"
    );
    assert_eq!(
        block("uncastTextCases"),
        texts,
        "copy php/tests/fixtures/time-writes.json into php_test.go"
    );
}

/// tenant-app's `TideController`: central models with a PostgreSQL `timestamp(0) with time zone`
/// column a migration adds with `DB::statement` (the type is the migrated database's, schema.json),
/// in an app whose zone comes from the environment, so the models leave the column out. (method,
/// `exact` or `501`, the words its report gives): `Tidemark` as JSON (PHP renders `noted_at`), a
/// read and a write of `noted_at`; `Kelpbed` as JSON (`sealed_at` is in `$hidden`, but the model's
/// own method calls `makeVisible()`); `Driftlog` as JSON (`sealed_at` is in `$hidden` and nothing
/// makes it visible: PHP's JSON hasn't got it either).
const TIDE_PATHS: &[(&str, &str, &[&str])] = &[
    (
        "markShow",
        "501",
        &[
            "`tidemarks.noted_at`",
            "`timestamp(0) with time zone`",
            "not a fixed UTC literal",
        ],
    ),
    ("markNoted", "501", &["noted_at"]),
    ("markCreate", "501", &["noted_at"]),
    ("kelpShow", "501", &["`kelpbeds.sealed_at`", "makeVisible"]),
    ("driftShow", "exact", &[]),
];

/// The Go target, from the same lowering: a model's JSON whose table has a column the model
/// leaves out (a type the generator doesn't map, a `timestamp with time zone` column outside a
/// fixed-UTC app, a user-defined type, a column missing from the schema) answers 501 naming the
/// column, the table and why, unless PHP's JSON leaves it out too (`$hidden`, `$visible`) and
/// nothing can change that at run time; a read or a write of such a column answers 501 as before.
#[test]
fn a_model_with_a_left_out_column_is_never_serialized_without_it_on_go() {
    let out = outputs("tenant-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let units = report["units"].as_array().unwrap();
    let mut bad: Vec<String> = Vec::new();
    for &(method, want, words) in TIDE_PATHS {
        let id = format!("handler:App\\Http\\Controllers\\TideController@{method}");
        let unit = units
            .iter()
            .find(|u| u["id"] == id.as_str())
            .unwrap_or_else(|| panic!("{id}"));
        let gaps: Vec<&serde_json::Value> = unit["gaps"].as_array().into_iter().flatten().collect();
        let text = gaps
            .iter()
            .map(|g| format!("{} {}", g["construct"], g["evidence"]))
            .collect::<Vec<_>>()
            .join("\n");
        match want {
            "exact" if !gaps.is_empty() => bad.push(format!("{method}: gaps {text}")),
            "501" if gaps.is_empty() => bad.push(format!("{method}: translated")),
            "501" => {
                for w in words {
                    if !text.contains(w) {
                        bad.push(format!("{method}: no {w:?} in {text}"));
                    }
                }
            }
            _ => {}
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A row of `GLAZE_PATHS`: (method, `exact` or `501`, the words its report gives).
type GlazePath = (&'static str, &'static str, &'static [&'static str]);

/// events-app's `GlazeController`: models whose JSON PHP builds beyond the values of their
/// columns. `Quillon` has an accessor on `motto` and an `Attribute` mutator on `crest`, so the
/// model leaves both columns out: its JSON, a read of `motto` and a write of `crest` answer 501,
/// and a read of `gloss` (no accessor) is translated. `Tessel` appends `gleam`, `Ormolu` has its
/// own `serializeDate()` and `Corbel` its own `toArray()`; `Finial`'s accessor and `$appends` are
/// only in its source (model:show gave it no attributes); `Lintel`'s `booted()` hides a column on
/// every model a query gives. `Plinth`'s accessor isn't appended, so its JSON is translated, and
/// each call that changes at run time what a model shows answers 501 naming the call. None of it
/// depends on the Laravel major.
const GLAZE_PATHS: &[GlazePath] = &[
    (
        "quillon",
        "501",
        &[
            "`quillons.motto`",
            "`quillons.crest`",
            "accessor or mutator",
        ],
    ),
    ("quillonMotto", "501", &["motto"]),
    ("quillonCrest", "501", &["crest"]),
    ("quillonGloss", "exact", &[]),
    ("tessel", "501", &["`Tessel::gleam`", "$appends"]),
    ("ormolu", "501", &["`Ormolu::serializeDate()`"]),
    ("corbel", "501", &["`Corbel::toArray()`"]),
    ("finial", "501", &["`Finial::gleam`", "`finials.gloss`"]),
    ("finialGloss", "501", &["gloss"]),
    ("lintel", "501", &["`Lintel`", "`retrieved`"]),
    ("plinth", "exact", &[]),
    ("plinthHidden", "501", &["makeHidden"]),
    ("plinthVisible", "501", &["makeVisible"]),
    ("plinthSetHidden", "501", &["setHidden"]),
    ("plinthSetVisible", "501", &["setVisible"]),
    ("plinthAppend", "501", &["append"]),
    ("plinthsHidden", "501", &["makeHidden"]),
];

/// A row of `ACCESSOR_MODELS`: (model, the construct and a word of each gap its unit gives).
type AccessorModel = (&'static str, &'static [(&'static str, &'static str)]);

/// events-app's models (`GLAZE_PATHS`) and the gaps of their model units: a column a PHP accessor
/// or mutator computes is left out, an appended attribute is named as one, and an accessor that
/// isn't appended (`Plinth`'s `shimmer`, model:show's `appended: false`) isn't called appended.
/// `Finial`'s come from its source. A model's own `serializeDate()`, `toArray()` or `booted()`
/// leaves its unit alone: its JSON answers 501 where a handler builds it.
const ACCESSOR_MODELS: &[AccessorModel] = &[
    (
        "Quillon",
        &[
            ("column with a PHP accessor or mutator", "`quillons.motto`"),
            ("column with a PHP accessor or mutator", "`quillons.crest`"),
        ],
    ),
    (
        "Tessel",
        &[("appended attribute (accessor in $appends)", "`gleam`")],
    ),
    (
        "Finial",
        &[
            ("column with a PHP accessor or mutator", "`finials.gloss`"),
            ("appended attribute (accessor in $appends)", "`gleam`"),
        ],
    ),
    ("Plinth", &[("attribute accessor/mutator", "`shimmer`")]),
    ("Ormolu", &[]),
    ("Corbel", &[]),
    ("Lintel", &[]),
];

/// Each row's handler unit against what it should be: `exact` (generated, no gap) or `501` (gaps
/// whose constructs and evidence give every word); the rows that aren't.
fn handler_rows(report: &serde_json::Value, controller: &str, rows: &[GlazePath]) -> Vec<String> {
    let units = report["units"].as_array().unwrap();
    let mut bad: Vec<String> = Vec::new();
    for &(method, want, words) in rows {
        let id = format!("handler:App\\Http\\Controllers\\{controller}@{method}");
        let Some(unit) = units.iter().find(|u| u["id"] == id.as_str()) else {
            bad.push(format!("{method}: no unit"));
            continue;
        };
        let gaps: Vec<&serde_json::Value> = unit["gaps"].as_array().into_iter().flatten().collect();
        let text = gaps
            .iter()
            .map(|g| format!("{} {}", g["construct"], g["evidence"]))
            .collect::<Vec<_>>()
            .join("\n");
        match want {
            "exact" if !gaps.is_empty() || unit["status"] != "generated" => {
                bad.push(format!("{method}: {} {text}", unit["status"]))
            }
            "501" if gaps.is_empty() => bad.push(format!("{method}: translated")),
            "501" => {
                for w in words {
                    if !text.contains(w) {
                        bad.push(format!("{method}: no {w:?} in {text}"));
                    }
                }
            }
            _ => {}
        }
    }
    bad
}

/// Each model's unit against its `ACCESSOR_MODELS` row: exactly those gaps; the rows that aren't.
fn accessor_models(report: &serde_json::Value) -> Vec<String> {
    let units = report["units"].as_array().unwrap();
    let mut bad: Vec<String> = Vec::new();
    for &(model, want) in ACCESSOR_MODELS {
        let id = format!("model:App\\Models\\{model}");
        let Some(unit) = units.iter().find(|u| u["id"] == id.as_str()) else {
            bad.push(format!("{model}: no unit"));
            continue;
        };
        let gaps: Vec<(&str, &str)> = unit["gaps"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|g| {
                (
                    g["construct"].as_str().unwrap_or(""),
                    g["evidence"].as_str().unwrap_or(""),
                )
            })
            .collect();
        if gaps.len() != want.len() {
            bad.push(format!("{model}: {} gaps {gaps:?}", gaps.len()));
        }
        for &(construct, word) in want {
            if !gaps
                .iter()
                .any(|&(c, e)| c == construct && e.contains(word))
            {
                bad.push(format!(
                    "{model}: no {construct:?} naming {word} in {gaps:?}"
                ));
            }
        }
    }
    bad
}

/// The Go target, from the same lowering: PHP's JSON of a model can hold more than its columns'
/// values (an accessor's or a mutator's value, an appended attribute, the model's own serializer,
/// a call that hides or shows a column at run time). Each answers 501 naming it (`GLAZE_PATHS`),
/// and the rest is translated.
#[test]
fn a_model_s_json_php_builds_beyond_its_columns_answers_501_on_go() {
    let out = outputs("events-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let bad = handler_rows(&report, "GlazeController", GLAZE_PATHS);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The model units name each accessor by what PHP does with it (`ACCESSOR_MODELS`), and the Go
/// models have no field for a column an accessor or a mutator computes.
#[test]
fn a_model_names_its_accessors_by_what_php_does_with_them_on_go() {
    let out = outputs("events-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let bad = accessor_models(&report);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    let quillon = &out["models/quillon.go"];
    assert!(
        !quillon.contains("motto") && !quillon.contains("crest"),
        "{quillon}"
    );
    assert!(quillon.contains(r#"`db:"gloss"`"#), "{quillon}");
    let finial = &out["models/finial.go"];
    assert!(!finial.contains("gloss"), "{finial}");
}

#[test]
fn session_id_reads_are_reported_on_the_affected_handler_only() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("diff-app");
    let app = dir.path().join("app");
    copy_tree(&opts.app_dir, &app);
    opts.app_dir = app;
    let file = opts
        .app_dir
        .join("app/Http/Controllers/NotePageController.php");
    let original = std::fs::read_to_string(&file).unwrap();
    let original = original.replace(
        "use Illuminate\\Support\\Str;",
        "use Illuminate\\Support\\Str;\nuse Illuminate\\Support\\Facades\\Session;",
    );
    let old = "return view('notes.show', ['note' => $note, 'nonce' => Str::random(16)]);";
    assert_eq!(original.matches(old).count(), 1);
    for body in [
        "return session()->getId();",
        "return $request->session()->getId();",
        "return Session::getId();",
        "if (session()->getId() === 'known') { return 'yes'; } return 'no';",
    ] {
        let source = original.replace(
            "show(Note $note): View",
            "show(Request $request, Note $note)",
        );
        std::fs::write(&file, source.replace(old, body)).unwrap();
        let out = outputs_of(&opts, false);
        let file = &out["handlers/note_page_controller.go"];
        assert!(
            go_func(file, "NotePageControllerShow").contains("php.NotTranslated()"),
            "{body}"
        );
        assert!(
            go_func(file, "NotePageControllerCreate").contains("php.View("),
            "{body}"
        );
        let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
        let units = report["units"].as_array().unwrap();
        let unit = |id: &str| units.iter().find(|u| u["id"] == id).unwrap();
        let handler = unit(r"handler:App\Http\Controllers\NotePageController@show");
        assert_eq!(handler["status"], "partial", "{body}");
        assert!(
            handler["gaps"].to_string().contains("getId"),
            "{body}: {handler}"
        );
        assert_eq!(
            unit("route:GET|HEAD notes/{note}")["status"],
            "partial",
            "{body}"
        );
        assert_eq!(
            unit("route:GET|HEAD notes/create")["status"],
            "generated",
            "{body}"
        );
    }
}

#[test]
fn a_session_put_stops_the_handler_on_a_rejected_value() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("bridge-app");
    let app = dir.path().join("app");
    copy_tree(&opts.app_dir, &app);
    let file = app.join("app/Http/Controllers/OrderController.php");
    let source = std::fs::read_to_string(&file).unwrap();
    let old = "session()->forget('acting_for');";
    assert_eq!(source.matches(old).count(), 1);
    let put = "session()->put('acting_for', 1.25);";
    std::fs::write(&file, source.replace(old, put)).unwrap();
    opts.app_dir = app;
    let out = outputs_of(&opts, false);
    let handler = go_func(&out["handlers/order_controller.go"], "OrderControllerLeave");
    let mut lines = handler.lines().map(str::trim);
    let put = lines
        .find(|line| line.starts_with("if err := cognate_goSession.Put("))
        .expect("session Put must be checked");
    assert!(put.ends_with("err != nil {"), "{handler}");
    assert_eq!(lines.next(), Some("return web.Fail(err)"));
}

/// bridge-app's `OrderController@conceal` on Go: `makeHiddenIf()` is Eloquent's, not the
/// package's, so it isn't a bridge call to the package; it answers 501 naming the call.
#[test]
fn an_eloquent_call_on_a_model_with_a_package_trait_isn_t_a_package_call_on_go() {
    let out = outputs("bridge-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let units = report["units"].as_array().unwrap();
    let gaps = unit_gaps(
        units,
        "handler:App\\Http\\Controllers\\OrderController@conceal",
    );
    assert!(
        gaps.iter().any(|g| g["construct"]
            .as_str()
            .is_some_and(|c| c.contains("makeHiddenIf"))),
        "{gaps:?}"
    );
    assert!(gaps.iter().all(|g| g["bridge"].is_null()), "{gaps:?}");
}

type UncastRow = (String, String, String, String, Vec<String>);

/// cognate-gen's rows of time and `date` columns without a date cast
/// (tests/fixtures/uncast-time-paths.json, its generate.rs reads them too), on the Go target:
/// `text` rows write or compare text through `php.UncastTimeText` / `php.OptUncastTimeText` (the
/// Go app's driver is compiled in).
fn uncast_time_paths() -> Vec<UncastRow> {
    serde_json::from_str(include_str!(
        "../../cognate-gen/tests/fixtures/uncast-time-paths.json"
    ))
    .unwrap()
}

/// The runtime gap of text written to (or compared with) a time column without a date cast.
const UNCAST_TEXT_GAP: &str =
    "text for a time column without a date cast in a form the time table doesn't prove";

/// cognate-gen's `time_columns_without_a_date_cast_answer_501_where_php_shows_the_text` on the
/// Go target: every use of the value of a time or `date` column without a date cast answers 501
/// naming the column, text is written or compared only through the table-proven op, and a
/// column model:show didn't report takes the model's own literal `datetime` cast only when
/// nothing else can change it.
#[test]
fn time_columns_without_a_date_cast_answer_501_where_php_shows_the_text() {
    let rows = uncast_time_paths();
    assert!(rows.len() > 30, "{} rows", rows.len());
    let mut bad: Vec<String> = Vec::new();
    let mut outs: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for (fixture, controller, method, want, words) in &rows {
        let out = outs
            .entry(fixture.clone())
            .or_insert_with(|| outputs(fixture));
        let file = format!(
            "handlers/{}_controller.go",
            cognate_gen::names::snake(controller)
        );
        let src = &out[&file];
        let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
        let id = format!("handler:App\\Http\\Controllers\\{controller}Controller@{method}");
        let u = report["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == id.as_str())
            .unwrap_or_else(|| panic!("{id}"));
        let from = format!(
            "func {controller}Controller{}{}(",
            method[..1].to_uppercase(),
            &method[1..]
        );
        let at = src.find(&from).unwrap_or_else(|| panic!("{from}"));
        let body = &src[at..at + src[at..].find("\n}\n").unwrap()];
        let status = u["status"].as_str().unwrap_or("");
        let stub = body.contains("php.NotTranslated()");
        let gaps: Vec<&serde_json::Value> = u["gaps"].as_array().into_iter().flatten().collect();
        let constructs: Vec<&str> = gaps
            .iter()
            .filter_map(|g| g["construct"].as_str())
            .collect();
        let text = gaps
            .iter()
            .map(|g| {
                format!(
                    "{} | {}",
                    g["construct"].as_str().unwrap_or(""),
                    g["evidence"].as_str().unwrap_or("")
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let missing: Vec<&String> = words
            .iter()
            .filter(|w| !text.contains(w.as_str()))
            .collect();
        let row = format!("{fixture} {controller}Controller@{method}");
        match want.as_str() {
            "exact" if status != "generated" || stub || !gaps.is_empty() => {
                bad.push(format!("{row}: {status}, want translated: {text}"))
            }
            "text" => {
                let call = if words[0].starts_with("opt_") {
                    "php.OptUncastTimeText("
                } else {
                    "php.UncastTimeText("
                };
                if stub
                    || !body.contains(call)
                    || constructs.is_empty()
                    || constructs.iter().any(|g| *g != UNCAST_TEXT_GAP)
                {
                    bad.push(format!(
                        "{row}: {status}, want translated with {call} and the text's runtime gap only: {text}"
                    ));
                }
            }
            "501" | "left" if status != "partial" || !stub || !missing.is_empty() => bad.push(
                format!("{row}: {status}, want a 501 naming {missing:?}: {text}"),
            ),
            "left" if text.contains("cast status") || text.contains("without a date cast") => bad
                .push(format!(
                    "{row}: the left-out column reached the cast rule: {text}"
                )),
            _ => {}
        }
    }
    assert!(
        bad.is_empty(),
        "{} of {} paths:\n{}",
        bad.len(),
        rows.len(),
        bad.join("\n")
    );
}

/// tenant-app's models with casts only their own source declares, on Go (the same rows as
/// cognate-gen's `UNCONFIRMED_PATHS`): `Meter`'s casts aren't modelled exactly on their columns'
/// types, so its JSON, a read of `reading` (`float` on `numeric(8,2)`) and a write of it answer
/// 501 naming the cast and the column type, while `caption` is read and written; `Cairn`'s table
/// isn't in the schema, so the model is kept in PHP and its JSON answers 501.
/// `Spindle`'s key `id` (bigint) has the `string` cast: the model leaves its key out and each
/// handler of it answers 501. `Crate`'s `DELETED_AT` names `archived_at`, `character
/// varying(255)`: `SoftDeletes`' `datetime` cast isn't modelled exactly there, so the column is
/// left out; the model keeps that gap, and as `SoftDeletes` adds a global scope, PHP keeps the
/// model and its handlers answer 501 naming the scope. `Coffer`'s security casts on `text`
/// are adopted and their own rules decide:
/// `encrypted` and `hashed` are read and written through the cast, `AsEncryptedCollection` and
/// `encrypted:array` answer 501.
const UNCONFIRMED_PATHS: &[(&str, &str, &str, &[&str])] = &[
    (
        "MeterController",
        "show",
        "501",
        &[
            "`meters.reading`",
            "`meters.ballast`",
            "`meters.code`",
            "`meters.latched`",
            "`meters.stamp`",
            "`meters.remarks`",
            "`meters.mode`",
            "`meters.opts`",
            "`meters.seen`",
        ],
    ),
    (
        "MeterController",
        "reading",
        "501",
        &["`meters.reading`", "`float`", "`numeric(8,2)`"],
    ),
    ("MeterController", "caption", "exact", &[]),
    (
        "MeterController",
        "storeReading",
        "501",
        &["reading", "`float`", "`numeric(8,2)`"],
    ),
    ("MeterController", "storeCaption", "exact", &[]),
    ("CairnController", "show", "501", &["Cairn"]),
    ("SpindleController", "show", "501", &["Spindle"]),
    ("SpindleController", "fiber", "501", &["Spindle"]),
    ("SpindleController", "store", "501", &["Spindle"]),
    (
        "CrateController",
        "show",
        "501",
        &["global scope", "Eloquent\\SoftDeletes"],
    ),
    (
        "CrateController",
        "archivedAt",
        "501",
        &["global scope", "Eloquent\\SoftDeletes"],
    ),
    ("CofferController", "cipher", "exact", &[]),
    ("CofferController", "storeCipher", "exact", &[]),
    (
        "CofferController",
        "bundle",
        "501",
        &["AsEncryptedCollection"],
    ),
    (
        "CofferController",
        "storeBundle",
        "501",
        &["AsEncryptedCollection"],
    ),
    ("CofferController", "pass", "exact", &[]),
    ("CofferController", "storePass", "exact", &[]),
    ("CofferController", "ledger", "501", &["encrypted:array"]),
    (
        "CofferController",
        "storeLedger",
        "501",
        &["encrypted:array"],
    ),
];

/// The gap a model unit gives a column whose cast only its own source declares and the generator
/// doesn't model exactly on the column's type.
const UNCONFIRMED_CAST: &str = "cast model:show didn't confirm, not modelled on the column's type";

/// `Meter`'s columns the model leaves out, with a word of the cast each gap names.
const METER_LEFT_OUT: &[(&str, &str)] = &[
    ("reading", "`float`"),
    ("ballast", "`decimal:2`"),
    ("code", "`string`"),
    ("latched", "`boolean`"),
    ("stamp", "`datetime`"),
    ("remarks", "`array`"),
    ("mode", "MeterMode"),
    ("opts", "`object`"),
    ("seen", "`timestamp`"),
];

/// `Gauge`'s columns, each with the cast its own `casts()` declares, modelled exactly on the
/// column's type.
const GAUGE_EXACT: &[(&str, &str)] = &[
    ("pitch", "float"),
    ("tally", "integer"),
    ("caption", "string"),
    ("armed", "boolean"),
    ("logged_at", "datetime"),
    ("logged_on", "date"),
    ("ballast", "decimal:2"),
];

/// The handler rows of `rows` that aren't what they should be: `exact` (no gap) or `501` (gaps
/// whose constructs and evidence give every word).
fn cast_path_rows(report: &serde_json::Value, rows: &[(&str, &str, &str, &[&str])]) -> Vec<String> {
    let units = report["units"].as_array().unwrap();
    let mut bad: Vec<String> = Vec::new();
    for &(controller, method, want, words) in rows {
        let id = format!("handler:App\\Http\\Controllers\\{controller}@{method}");
        let Some(unit) = units.iter().find(|u| u["id"] == id.as_str()) else {
            bad.push(format!("{controller}@{method}: no unit"));
            continue;
        };
        let gaps: Vec<&serde_json::Value> = unit["gaps"].as_array().into_iter().flatten().collect();
        let text = gaps
            .iter()
            .map(|g| {
                format!(
                    "{} {}",
                    g["construct"].as_str().unwrap_or(""),
                    g["evidence"].as_str().unwrap_or("")
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        match want {
            "exact" if !gaps.is_empty() || unit["status"] != "generated" => {
                bad.push(format!("{controller}@{method}: {} {text}", unit["status"]))
            }
            "501" if gaps.is_empty() => bad.push(format!(
                "{controller}@{method}: {} without a gap",
                unit["status"]
            )),
            "501" => {
                for w in words {
                    if !text.contains(w) {
                        bad.push(format!("{controller}@{method}: no {w:?} in {text}"));
                    }
                }
            }
            _ => {}
        }
    }
    bad
}

/// A model unit's gaps: (construct, evidence).
fn model_gaps(report: &serde_json::Value, class: &str) -> Option<Vec<(String, String)>> {
    let id = format!("model:App\\Models\\{class}");
    let unit = report["units"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["id"] == id.as_str())?;
    Some(
        unit["gaps"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|g| {
                (
                    g["construct"].as_str().unwrap_or("").to_owned(),
                    g["evidence"].as_str().unwrap_or("").to_owned(),
                )
            })
            .collect(),
    )
}

/// On Go: a cast only the model's own source declares is generated only where the generator
/// models it exactly on the column's type (`Gauge`); any other is a gap naming the cast and the
/// column, and the model leaves the column out (`Meter`, `UNCONFIRMED_PATHS`). No such column
/// keeps its bare column type: `numeric(8,2)` with `float` was `*string`, which renders PHP's
/// `12.5` as `"12.50"`. A model whose table the schema hasn't got is kept in PHP (`Cairn`).
#[test]
fn an_unconfirmed_cast_is_generated_only_where_it_is_modelled_exactly_on_go() {
    let out = outputs("tenant-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let mut bad = cast_path_rows(&report, UNCONFIRMED_PATHS);
    match model_gaps(&report, "Meter") {
        None => bad.push("Meter: no unit".to_owned()),
        Some(gaps) => {
            if gaps.len() != METER_LEFT_OUT.len() {
                bad.push(format!("Meter: {} gaps {gaps:?}", gaps.len()));
            }
            for &(column, cast) in METER_LEFT_OUT {
                let at = format!("`meters.{column}`");
                if !gaps
                    .iter()
                    .any(|(c, e)| c == UNCONFIRMED_CAST && e.contains(&at) && e.contains(cast))
                {
                    bad.push(format!(
                        "Meter: no {UNCONFIRMED_CAST:?} naming {at} and {cast} in {gaps:?}"
                    ));
                }
            }
        }
    }
    for class in ["Gauge", "Shelf"] {
        match model_gaps(&report, class) {
            None => bad.push(format!("{class}: no unit")),
            Some(gaps) if !gaps.is_empty() => bad.push(format!("{class}: gaps {gaps:?}")),
            Some(_) => {}
        }
    }
    match model_gaps(&report, "Spindle") {
        None => bad.push("Spindle: no unit".to_owned()),
        Some(gaps) => {
            if !gaps.iter().any(|(c, e)| {
                c == UNCONFIRMED_CAST && e.contains("`spindles.id`") && e.contains("`string`")
            }) {
                bad.push(format!(
                    "Spindle: no {UNCONFIRMED_CAST:?} naming `spindles.id` in {gaps:?}"
                ));
            }
        }
    }
    let spindle = out.get("models/spindle.go").map_or("", String::as_str);
    if spindle.contains("`db:\"id\"`") {
        bad.push(format!("the Spindle model has an `id` field:\n{spindle}"));
    }
    let crates = model_gaps(&report, "Crate").unwrap_or_default();
    let archived = crates.iter().any(|(c, e)| {
        c == UNCONFIRMED_CAST && e.contains("`crates.archived_at`") && e.contains("`datetime`")
    });
    if !archived || crates.iter().any(|(_, e)| e.contains("deleted_at")) {
        bad.push(format!("Crate: gaps {crates:?}"));
    }
    let cipher = handler_fn(&out, "CofferController", "cipher").unwrap_or_default();
    let store = handler_fn(&out, "CofferController", "storeCipher").unwrap_or_default();
    if !cipher.contains("php.Decrypt") || !store.contains("php.Encrypt") {
        bad.push(format!(
            "Coffer: `cipher` isn't read and written through its cast:\n{cipher}\n{store}"
        ));
    }
    let pass = handler_fn(&out, "CofferController", "storePass").unwrap_or_default();
    if !pass.contains("php.HashedCast") {
        bad.push(format!(
            "Coffer: `pass` isn't written through its cast:\n{pass}"
        ));
    }
    let cairn = report["units"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["id"] == "model:App\\Models\\Cairn");
    match cairn {
        None => bad.push("Cairn: no unit".to_owned()),
        Some(u) => {
            if u["status"] != "kept-in-PHP" || !u["reasons"].to_string().contains("`cairns`") {
                bad.push(format!("Cairn: {u}"));
            }
        }
    }
    let meter = &out["models/meter.go"];
    for &(column, _) in METER_LEFT_OUT {
        if meter.contains(&format!("`db:\"{column}\"`")) {
            bad.push(format!("meter.go has a `{column}` field:\n{meter}"));
        }
    }
    if !meter.contains("`db:\"caption\"`") {
        bad.push(format!("meter.go has no `caption` field:\n{meter}"));
    }
    let gauge = &out["models/gauge.go"];
    for &(column, _) in GAUGE_EXACT {
        if !gauge.contains(&format!("`db:\"{column}\"`")) {
            bad.push(format!("gauge.go has no `{column}` field:\n{gauge}"));
        }
    }
    if out.contains_key("models/cairn.go") {
        bad.push("models/cairn.go is generated".to_owned());
    }
    for (path, text) in &out {
        if path != "cognate/report.json" && text.contains("Cairn") && !path.starts_with("routes/") {
            for line in text.lines().filter(|l| {
                l.contains("Cairn")
                    && (l.contains("depth") || l.contains("built_at") || l.contains("open"))
            }) {
                bad.push(format!("{path} names a Cairn cast: {line}"));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// On Go: the rows of `a_cast_from_a_trait_is_read_as_model_show_reports_it_on_go`, errors-app's
/// `HeirletController` (its model takes every cast from a trait). The Go target doesn't render
/// `firstOrNew()`'s draft or a query's `update()` yet; a create gives the observer the row's raw
/// attributes, the text of a JSON cast and the encrypted text among them (a date given as text,
/// `createAt`, too: `go_report_distinguishes_runtime_checks_from_whole_stubs`).
const TRAIT_CAST_PATHS: &[(&str, &str, &str, &[&str])] = &[
    ("HeirletController", "freshNote", "501", &[]),
    ("HeirletController", "freshPin", "501", &[]),
    ("HeirletController", "freshList", "501", &[]),
    (
        "HeirletController",
        "keepNote",
        "501",
        &["`hnote` (cast `encrypted`)"],
    ),
    (
        "HeirletController",
        "keepPin",
        "501",
        &["`hpin` (cast `hashed`)"],
    ),
    ("HeirletController", "keepList", "exact", &[]),
    ("HeirletController", "keepAt", "501", &["`Heirlet::hat`"]),
    ("HeirletController", "createNote", "exact", &[]),
    ("HeirletController", "createList", "exact", &[]),
    ("HeirletController", "saveNote", "501", &["hnote"]),
    ("HeirletController", "saveNoteSame", "501", &["hnote"]),
    ("HeirletController", "savePin", "exact", &[]),
    ("HeirletController", "savePinSame", "exact", &[]),
    ("HeirletController", "savePinSamePlain", "exact", &[]),
    (
        "HeirletController",
        "queryNote",
        "501",
        &["`Heirlet::hnote` (cast `encrypted`)", "binds the raw value"],
    ),
    ("HeirletController", "queryAt", "501", &["`Heirlet::hat`"]),
];

/// On Go: a cast the model takes from a trait (errors-app `Heirlet`) is the cast every rule reads
/// (`TRAIT_CAST_PATHS`). `save()` writes the `hashed` column, bumps `updated_at` and calls the
/// `updated` observer exactly when the hash changed (`originalIsEquivalent` compares the hashes:
/// php/tests/fixtures/secure-casts.json's `dirty`), and the observer's call leaves no `_ = nil`,
/// which doesn't build.
#[test]
fn a_cast_from_a_trait_is_read_as_model_show_reports_it_on_go() {
    let out = outputs("errors-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let mut bad = cast_path_rows(&report, TRAIT_CAST_PATHS);
    for method in ["savePin", "savePinSame", "savePinSamePlain"] {
        let b = handler_fn(&out, "HeirletController", method).unwrap_or_default();
        let at = |part: &str| b.find(part);
        match (
            at("if php.PtrChanged(heirlet.Hpin, "),
            at(".Update(r, db.Values{\"hpin\": heirlet.Hpin, \"updated_at\": "),
            at("AppHeirletObserverUpdated(r, heirlet)"),
        ) {
            (Some(check), Some(write), Some(observer)) if check < write && write < observer => {}
            _ => bad.push(format!(
                "{method}: the write, `updated_at` and the `updated` observer aren't inside the hash's change check\n{b}"
            )),
        }
        if b.lines().any(|l| l.trim() == "_ = nil") {
            bad.push(format!("{method}: `_ = nil`\n{b}"));
        }
    }
    // What getAttributes() has for a cast is the column's own text: PHP logs the JSON text of the
    // list and the encrypted note, not the list or the note.
    for (method, set) in [
        (
            "createList",
            "{Key: \"hlist\", Value: php.OptJSON(heirlet.Hlist)}",
        ),
        (
            "createNote",
            "{Key: \"hnote\", Value: php.OptJSON(heirlet.Hnote)}",
        ),
    ] {
        let b = handler_fn(&out, "HeirletController", method).unwrap_or_default();
        if !b.contains(set) {
            bad.push(format!("{method}: no `{set}`\n{b}"));
        }
    }
    let model = &out["models/heirlet.go"];
    for field in ["Hlist", "Hnote"] {
        if !model
            .lines()
            .any(|l| l.split_whitespace().take(2).eq([field, "*string"]))
        {
            bad.push(format!(
                "heirlet.go: {field} isn't the column's text\n{model}"
            ));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A row of `CONFIRM_PAIRS`: (fixture, model, column, the cast the model's own source declares,
/// the controller and its methods that read, write or show the column).
type ConfirmPair = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static [&'static str],
);

/// The casts only a model's own source declares, or Eloquent adds, that the generator models
/// exactly on their columns' types (cognate-gen's `CONFIRM_PAIRS`).
const CONFIRM_PAIRS: &[ConfirmPair] = &[
    (
        "tenant-app",
        "Gauge",
        "pitch",
        "float",
        "GaugeController",
        &["pitch", "storePitch", "show"],
    ),
    (
        "tenant-app",
        "Gauge",
        "tally",
        "integer",
        "GaugeController",
        &["tally", "storeTally", "show"],
    ),
    (
        "tenant-app",
        "Gauge",
        "caption",
        "string",
        "GaugeController",
        &["caption", "storeCaption", "show"],
    ),
    (
        "tenant-app",
        "Gauge",
        "armed",
        "boolean",
        "GaugeController",
        &["armed", "storeArmed", "show"],
    ),
    (
        "tenant-app",
        "Gauge",
        "logged_at",
        "datetime",
        "GaugeController",
        &["loggedAt", "storeLoggedAt", "show"],
    ),
    (
        "tenant-app",
        "Gauge",
        "logged_on",
        "date",
        "GaugeController",
        &["loggedOn", "storeLoggedOn", "show"],
    ),
    (
        "tenant-app",
        "Gauge",
        "ballast",
        "decimal:2",
        "GaugeController",
        &["ballast", "storeBallast", "show"],
    ),
    (
        "tenant-app",
        "Sketch",
        "layers",
        "array",
        "SketchController",
        &["layers", "store", "show"],
    ),
    (
        "tenant-app",
        "Coffer",
        "cipher",
        "encrypted",
        "CofferController",
        &["cipher", "storeCipher"],
    ),
    (
        "tenant-app",
        "Coffer",
        "bundle",
        "Illuminate\\Database\\Eloquent\\Casts\\AsEncryptedCollection",
        "CofferController",
        &["bundle", "storeBundle"],
    ),
    (
        "tenant-app",
        "Coffer",
        "pass",
        "hashed",
        "CofferController",
        &["pass", "storePass"],
    ),
    (
        "tenant-app",
        "Coffer",
        "ledger",
        "encrypted:array",
        "CofferController",
        &["ledger", "storeLedger"],
    ),
];

/// The columns model:show reports with the `datetime` cast on the models of `CONFIRM_PAIRS` it
/// reported no attributes for: Eloquent's dates (`getDates()`: the timestamps, when they are on).
const CONFIRM_DATES: &[(&str, &str, &[&str])] =
    &[("tenant-app", "Sketch", &["created_at", "updated_at"])];

/// The fixture's php-facts.json with each of `casts` (column, cast) of `class` confirmed. A model
/// php-facts lists no attributes for gets them as model:show lists them when it reads the table
/// first: each column of the schema's table, the auto-increment key cast `int`, the dates of
/// `CONFIRM_DATES` cast `datetime`, the others without a cast.
fn facts_confirming(fixture: &str, class: &str, casts: &[(&str, &str)]) -> serde_json::Value {
    let opts = options(fixture);
    let read = |path: &Path| -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    };
    let mut facts = read(&opts.php_facts);
    let schema = match &opts.schema {
        SchemaSource::File(path) => read(path),
        _ => panic!("{fixture}: no schema file"),
    };
    let fqn = format!("App\\Models\\{class}");
    let model = facts["laravel"]["models"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|m| m["class"] == fqn.as_str())
        .unwrap_or_else(|| panic!("{fqn}"));
    let raw = &mut model["raw"];
    if raw["attributes"].as_array().is_none_or(|a| a.is_empty()) {
        let table = raw["table"].as_str().unwrap().to_owned();
        let columns = schema["tables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == table.as_str())
            .unwrap_or_else(|| panic!("{table}"))["columns"]
            .as_array()
            .unwrap()
            .clone();
        raw["attributes"] = columns
            .iter()
            .map(|c| {
                let increments = c["auto_increment"].as_bool().unwrap_or(false);
                let name = c["name"].as_str().unwrap_or_default();
                let dated = CONFIRM_DATES
                    .iter()
                    .any(|&(f, m, dates)| f == fixture && m == class && dates.contains(&name));
                let cast = if increments {
                    serde_json::json!("int")
                } else if dated {
                    serde_json::json!("datetime")
                } else {
                    serde_json::Value::Null
                };
                serde_json::json!({
                    "name": c["name"],
                    "type": c["type"],
                    "increments": increments,
                    "nullable": c["nullable"],
                    "default": null,
                    "unique": increments,
                    "fillable": true,
                    "hidden": false,
                    "appended": null,
                    "cast": cast,
                })
            })
            .collect();
    }
    for &(column, cast) in casts {
        let attrs = raw["attributes"].as_array_mut().unwrap();
        let a = attrs
            .iter_mut()
            .find(|a| a["name"] == column)
            .unwrap_or_else(|| panic!("{class}.{column}"));
        a["cast"] = cast.into();
    }
    facts
}

/// Every generated Go file, plus the report, from the fixture with `facts` for its
/// php-facts.json.
fn outputs_with_facts(fixture: &str, facts: &serde_json::Value) -> BTreeMap<String, String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("php-facts.json");
    std::fs::write(&path, facts.to_string()).unwrap();
    let mut opts = options(fixture);
    opts.php_facts = path;
    let (facts, db) = cognate_gen::load(&opts).expect("load");
    let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
    let target = cognate_go_gen::LaravelGo::new(Some("../../../../../go".to_owned()));
    let generated = cognate_go_gen::render(analysis, &target);
    let mut out: BTreeMap<String, String> = generated
        .files
        .iter()
        .map(|f| (f.path.clone(), f.contents.clone()))
        .collect();
    out.insert(
        "cognate/report.json".to_owned(),
        serde_json::to_string_pretty(&generated.report).unwrap() + "\n",
    );
    out
}

/// A model whose column PHP decrypts is not written as JSON without it where a relation brings it,
/// nor shown empty by a view: the handler answers 501 and names the column. A `$hidden` column is
/// in neither PHP's JSON nor ours.
#[test]
fn an_encrypted_column_of_a_related_model_is_a_named_501() {
    let unit = |out: &BTreeMap<String, String>, id: &str| -> serde_json::Value {
        let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
        let units = report["units"].as_array().unwrap();
        let mut units = units.iter();
        let unit = units.find(|u| u["id"].as_str().unwrap().ends_with(id));
        unit.cloned().unwrap()
    };
    let mut bad = Vec::new();
    let confirmed = |fixture: &str, class: &str, hidden: bool| {
        let mut facts = facts_confirming(fixture, class, &[("name", "encrypted")]);
        for model in facts["laravel"]["models"].as_array_mut().unwrap() {
            if model["class"] == format!("App\\Models\\{class}").as_str() {
                for column in model["raw"]["attributes"].as_array_mut().unwrap() {
                    if column["name"] == "name" {
                        column["hidden"] = hidden.into();
                    }
                }
            }
        }
        facts
    };
    let yard = ["eager", "valued", "inlined"].map(|m| format!("YardController@{m}"));
    for hidden in [false, true] {
        let out = outputs_with_facts("yard-app", &confirmed("yard-app", "Berth", hidden));
        for id in &yard {
            let unit = unit(&out, id);
            let gaps = unit["gaps"].to_string();
            let named = gaps.contains("`Berth::name` (cast `encrypted`)");
            if named == hidden || (unit["status"] == "generated") != hidden {
                bad.push(format!("PostgreSQL, hidden {hidden}: {unit}"));
            }
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("routes-app");
    opts.php_facts = dir.path().join("php-facts.json");
    let app = dir.path().join("app");
    copy_tree(&opts.app_dir, &app);
    opts.app_dir = app.clone();
    let controller = app.join("app/Http/Controllers/LedgerController.php");
    let text = std::fs::read_to_string(&controller).unwrap();
    let anchors = "\\App\\Models\\Anchor::with('barge')->orderBy('id')->get()";
    let was = format!("return view('ledger.anchors', ['anchors' => {anchors}]);");
    assert_eq!(text.matches(&was).count(), 1);
    for (what, class, hidden, named, now) in [
        (
            "JSON",
            "Barge",
            false,
            "`Barge::name` (cast `encrypted`)",
            format!("return response()->json({anchors});"),
        ),
        // A page may read what `$hidden` keeps out of JSON.
        ("a view", "Anchor", true, "`Anchor::name`", was.clone()),
    ] {
        let facts = confirmed("routes-app", class, hidden);
        std::fs::write(&opts.php_facts, facts.to_string()).unwrap();
        std::fs::write(&controller, text.replace(&was, &now)).unwrap();
        std::fs::write(
            app.join("resources/views/ledger/anchors.blade.php"),
            "@php($first = $anchors[0])\n<p>{{ $first->name }}</p>\n",
        )
        .unwrap();
        let unit = unit(&outputs_of(&opts, true), "LedgerController@anchors");
        if unit["status"] == "generated" || !unit["gaps"].to_string().contains(named) {
            bad.push(format!("SQLite, {what}: {unit}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// `GaugeController` -> `gauge_controller`.
fn snake_name(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0 {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// A handler's generated Go function, its comment lines included, from the controller's handler
/// file (`None`: not there).
fn handler_fn(out: &BTreeMap<String, String>, controller: &str, method: &str) -> Option<String> {
    let text = out.get(&format!("handlers/{}.go", snake_name(controller)))?;
    let lines: Vec<&str> = text.lines().collect();
    let mut name = method.to_owned();
    if let Some(first) = name.get(..1) {
        name = first.to_ascii_uppercase() + &name[1..];
    }
    let head = format!("func {controller}{name}(");
    let at = lines.iter().position(|l| l.starts_with(&head))?;
    let mut start = at;
    while start > 0 && lines[start - 1].starts_with("//") {
        start -= 1;
    }
    let end = lines[at..]
        .iter()
        .position(|l| *l == "}")
        .map_or(lines.len(), |e| at + e + 1);
    Some(lines[start..end].join("\n"))
}

/// A unit of the report, as JSON text (`None`: not there).
fn unit_text(out: &BTreeMap<String, String>, id: &str) -> Option<String> {
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    report["units"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["id"] == id)
        .map(|u| u.to_string())
}

/// What a column's cast reaches in a generated Go app: the lines of the model's file that name
/// the column, and each method's handler function and report unit.
fn cast_reach(
    out: &BTreeMap<String, String>,
    class: &str,
    column: &str,
    controller: &str,
    methods: &[&str],
) -> Vec<(String, Option<String>)> {
    let model = out
        .get(&format!("models/{}.go", snake_name(class)))
        .map(|t| {
            t.lines()
                .filter(|l| l.contains(column))
                .collect::<Vec<_>>()
                .join("\n")
        });
    let mut parts = vec![(
        format!("models/{}.go {column} lines", snake_name(class)),
        model,
    )];
    for m in methods {
        parts.push((
            format!("func {controller}@{m}"),
            handler_fn(out, controller, m),
        ));
        let id = format!("handler:App\\Http\\Controllers\\{controller}@{m}");
        parts.push((format!("unit {controller}@{m}"), unit_text(out, &id)));
    }
    parts
}

/// The column's type in the fixture's schema.
fn column_type(fixture: &str, class: &str, column: &str) -> String {
    let opts = options(fixture);
    let read = |path: &Path| -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    };
    let facts = read(&opts.php_facts);
    let schema = match &opts.schema {
        SchemaSource::File(path) => read(path),
        _ => return "?".to_owned(),
    };
    let fqn = format!("App\\Models\\{class}");
    let table = facts["laravel"]["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["class"] == fqn.as_str())
        .and_then(|m| m["raw"]["table"].as_str())
        .unwrap_or_default()
        .to_owned();
    schema["tables"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == table.as_str())
        .and_then(|t| t["columns"].as_array())
        .and_then(|cs| cs.iter().find(|c| c["name"] == column))
        .and_then(|c| c["type"].as_str())
        .unwrap_or("?")
        .to_owned()
}

/// On Go: a cast only the model's own source declares, modelled exactly on its column's type, is
/// generated as if model:show had confirmed it. Each model of `CONFIRM_PAIRS` is generated from its
/// fixture as it is and with model:show confirming its casts there; per pair, the model's lines
/// naming the column and each handler that reads, writes or shows it (function and report unit) are
/// the same in both, and `Gauge`'s and `Coffer`'s whole model and handler files are too.
/// The table it prints goes in the push request.
#[test]
fn an_exact_unconfirmed_cast_generates_what_a_confirmed_one_does_on_go() {
    let mut bad: Vec<String> = Vec::new();
    let mut table: Vec<String> = Vec::new();
    let mut done: Vec<(&str, &str)> = Vec::new();
    for &(fixture, class, _, _, _, _) in CONFIRM_PAIRS {
        if done.contains(&(fixture, class)) {
            continue;
        }
        done.push((fixture, class));
        let casts: Vec<(&str, &str)> = CONFIRM_PAIRS
            .iter()
            .filter(|p| p.0 == fixture && p.1 == class)
            .map(|p| (p.2, p.3))
            .collect();
        let as_is = outputs(fixture);
        let confirmed = outputs_with_facts(fixture, &facts_confirming(fixture, class, &casts));
        for &(_, _, column, cast, controller, methods) in CONFIRM_PAIRS
            .iter()
            .filter(|p| p.0 == fixture && p.1 == class)
        {
            let a = cast_reach(&as_is, class, column, controller, methods);
            let b = cast_reach(&confirmed, class, column, controller, methods);
            let differs: Vec<String> = a
                .iter()
                .zip(&b)
                .filter(|(x, y)| x.1 != y.1 || x.1.is_none())
                .map(|(x, y)| match (&x.1, &y.1) {
                    (None, None) => format!("{} (missing)", x.0),
                    _ => x.0.clone(),
                })
                .collect();
            table.push(format!(
                "go | {fixture} {class}.{column} | `{cast}` | `{}` | {}",
                column_type(fixture, class, column),
                if differs.is_empty() {
                    "identical".to_owned()
                } else {
                    format!("DIFFERS: {}", differs.join(", "))
                }
            ));
            if !differs.is_empty() {
                bad.push(format!("{class}.{column} `{cast}`: {}", differs.join(", ")));
            }
        }
        if matches!(class, "Gauge" | "Coffer") {
            let snake = snake_name(class);
            for path in [
                format!("models/{snake}.go"),
                format!("handlers/{snake}_controller.go"),
            ] {
                if as_is.get(&path) != confirmed.get(&path) {
                    bad.push(format!("{path} differs"));
                }
            }
        }
    }
    eprintln!("{}", table.join("\n"));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// errors-app's `Chronlet`: model:show lists `wstamp` without a cast while the model's own
/// `casts()` declares `datetime`. Which of the two PHP runs can't be told (stale facts make the
/// source right, a cast set at run time makes model:show right), so the model leaves the column
/// out: a read, the model's JSON and each write of `wstamp` answer 501 naming both sides.
/// (controller, method, `exact` or `501`, the words its report gives.)
const LISTED_WITHOUT_PATHS: &[(&str, &str, &str, &[&str])] = &[
    (
        "ChronletReadController",
        "wstamp",
        "501",
        &["`chronlets.wstamp`", "without a cast", "`datetime`"],
    ),
    (
        "ChronletReadController",
        "show",
        "501",
        &["`chronlets.wstamp`"],
    ),
    (
        "ChronletController",
        "saveWstamp",
        "501",
        &["wstamp", "without a cast"],
    ),
    (
        "ChronletController",
        "updateWstamp",
        "501",
        &["wstamp", "without a cast"],
    ),
    (
        "ChronletController",
        "upsertWstamp",
        "501",
        &["wstamp", "without a cast"],
    ),
];

/// The gap a model unit gives a column model:show lists without the cast its own source declares.
const LISTED_WITHOUT_CAST: &str = "column model:show lists without the cast its source declares";

/// A column model:show lists without the cast the model's own source declares is left out, with
/// a gap naming both sides: neither the cast nor its absence is generated (`LISTED_WITHOUT_PATHS`).
#[test]
fn a_column_model_show_lists_without_its_source_cast_is_left_out_on_go() {
    let out = outputs("errors-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let mut bad = cast_path_rows(&report, LISTED_WITHOUT_PATHS);
    match model_gaps(&report, "Chronlet") {
        None => bad.push("Chronlet: no unit".to_owned()),
        Some(gaps) => {
            if !gaps.iter().any(|(c, e)| {
                c == LISTED_WITHOUT_CAST
                    && e.contains("`chronlets.wstamp`")
                    && e.contains("`datetime`")
            }) {
                bad.push(format!(
                    "Chronlet: no {LISTED_WITHOUT_CAST:?} naming wstamp in {gaps:?}"
                ));
            }
        }
    }
    let chronlet = out.get("models/chronlet.go").map_or("", String::as_str);
    if chronlet.is_empty() || chronlet.contains("`db:\"wstamp\"`") {
        bad.push(format!(
            "the Chronlet model has a `wstamp` field or isn't generated:\n{chronlet}"
        ));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Models whose cast set isn't provable, so model:show's silence on a column isn't "no cast":
/// (fixture, model, table, the columns model:show didn't list, the reason the gap names).
/// tenant-app's `Ledger` uses an app trait named like Eloquent's `SoftDeletes` that merges a cast,
/// `Bin` extends an app model, not Eloquent's, `Mural` takes a cast from a trait's casts(), `Quill`
/// uses an app trait that declares an accessor on `handle` (`getHandleAttribute()`) and `Ingot`
/// extends an app model that declares an accessor and a mutator on `title` (an `Attribute`):
/// neither model's own class declares one, so only this rule leaves the column out; errors-app's
/// `Chronset` too (its date-change rows are in `DATE_CHANGE_PATHS`). PHP 8.4's hooked properties
/// are read default-deny: tenant-app's `Camail` (a hooked `$hidden`) isn't provable either. A model
/// carrying an attribute the generator doesn't read exactly stays in PHP (`KEPT_MODELS`).
const NOT_PROVABLE: &[(&str, &str, &str, &[&str], &str)] = &[
    (
        "tenant-app",
        "Ledger",
        "ledgers",
        &["id", "title", "closed_at"],
        "trait `App\\Models\\Concerns\\SoftDeletes`",
    ),
    (
        "tenant-app",
        "Bin",
        "bins",
        &["id", "weight"],
        "parent `App\\Models\\BaseRecord`",
    ),
    (
        "tenant-app",
        "Mural",
        "murals",
        &["id", "title", "layers", "created_at", "updated_at"],
        "trait `App\\Models\\Concerns\\HasLayerCasts`",
    ),
    (
        "tenant-app",
        "Quill",
        "quills",
        &["id", "handle"],
        "trait `App\\Models\\Concerns\\ShoutsHandle`",
    ),
    (
        "tenant-app",
        "Ingot",
        "ingots",
        &["id", "title"],
        "parent `App\\Models\\TitledRecord`",
    ),
    (
        "tenant-app",
        "Camail",
        "camails",
        &["id", "label", "code"],
        "hooked property `$hidden`",
    ),
    (
        "errors-app",
        "Chronset",
        "chronsets",
        &[
            "id",
            "label",
            "xstamp",
            "ystamp",
            "zstamp",
            "created_at",
            "updated_at",
        ],
        "trait `App\\Models\\Concerns\\HasChronsetCasts`",
    ),
];

/// The gap a model unit gives each column model:show didn't list when the model's cast set isn't
/// provable.
const NOT_PROVABLE_CAST: &str = "cast set not provable";

/// tenant-app's handlers of those models: each answers 501 naming the cast set and the trait or
/// parent that makes it unprovable.
const NOT_PROVABLE_PATHS: &[(&str, &str, &str, &[&str])] = &[
    (
        "LedgerController",
        "show",
        "501",
        &["cast set not provable", "Concerns\\SoftDeletes"],
    ),
    (
        "LedgerController",
        "closedAt",
        "501",
        &["cast set not provable", "Concerns\\SoftDeletes"],
    ),
    (
        "LedgerController",
        "storeClosedAt",
        "501",
        &["cast set not provable", "Concerns\\SoftDeletes"],
    ),
    (
        "BinController",
        "show",
        "501",
        &["cast set not provable", "BaseRecord"],
    ),
    (
        "BinController",
        "weight",
        "501",
        &["cast set not provable", "BaseRecord"],
    ),
    (
        "BinController",
        "storeWeight",
        "501",
        &["cast set not provable", "BaseRecord"],
    ),
    (
        "MuralController",
        "layers",
        "501",
        &["cast set not provable", "HasLayerCasts"],
    ),
    (
        "MuralController",
        "show",
        "501",
        &["cast set not provable", "HasLayerCasts"],
    ),
    (
        "MuralController",
        "store",
        "501",
        &["cast set not provable", "HasLayerCasts"],
    ),
    (
        "QuillController",
        "show",
        "501",
        &["cast set not provable", "ShoutsHandle"],
    ),
    (
        "QuillController",
        "handle",
        "501",
        &["cast set not provable", "ShoutsHandle"],
    ),
    (
        "QuillController",
        "storeHandle",
        "501",
        &["cast set not provable", "ShoutsHandle"],
    ),
    (
        "IngotController",
        "show",
        "501",
        &["cast set not provable", "TitledRecord"],
    ),
    (
        "IngotController",
        "title",
        "501",
        &["cast set not provable", "TitledRecord"],
    ),
    (
        "IngotController",
        "storeTitle",
        "501",
        &["cast set not provable", "TitledRecord"],
    ),
    (
        "CamailController",
        "show",
        "501",
        &["cast set not provable", "hooked property `$hidden`"],
    ),
    (
        "CamailController",
        "code",
        "501",
        &["cast set not provable", "hooked property `$hidden`"],
    ),
];

/// A report unit's gap constructs and evidence and its reasons, as one text (`None`: no unit).
fn unit_words(report: &serde_json::Value, id: &str) -> Option<String> {
    let unit = report["units"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["id"] == id)?;
    let mut words: Vec<&str> = Vec::new();
    for g in unit["gaps"].as_array().into_iter().flatten() {
        words.extend(g["construct"].as_str());
        words.extend(g["evidence"].as_str());
    }
    for r in unit["reasons"].as_array().into_iter().flatten() {
        words.extend(r.as_str());
    }
    Some(words.join("\n"))
}

/// The path of the generated model file of `class`.
fn cast_model_file(class: &str) -> String {
    format!("models/{}.go", snake_name(class))
}

/// Whether a generated model has a field for `column`.
fn cast_has_field(model: &str, column: &str) -> bool {
    model.contains(&format!("`db:\"{column}\"`"))
}

/// A model whose cast set isn't provable (`NOT_PROVABLE`): it extends a class other than
/// Eloquent's `Model`, `User` or `Pivot`, uses a trait off the allow-list (by full name), calls
/// mergeCasts() or computes its casts. Every column model:show didn't list is left out with a gap
/// naming why, which says its visibility isn't provable either (`VISIBILITY_NOT_PROVABLE`), and
/// each handler of the model answers 501 (`NOT_PROVABLE_PATHS`).
#[test]
fn a_model_whose_cast_set_isn_t_provable_leaves_out_the_columns_model_show_didn_t_list_on_go() {
    let mut bad: Vec<String> = Vec::new();
    for fixture in ["tenant-app", "errors-app"] {
        let out = outputs(fixture);
        let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
        if fixture == "tenant-app" {
            bad.extend(cast_path_rows(&report, NOT_PROVABLE_PATHS));
        }
        for &(_, class, table, columns, why) in NOT_PROVABLE.iter().filter(|r| r.0 == fixture) {
            let id = format!("model:App\\Models\\{class}");
            let words = unit_words(&report, &id).unwrap_or_default();
            if !words.contains(NOT_PROVABLE_CAST) || !words.contains(why) {
                bad.push(format!(
                    "{class}: no {NOT_PROVABLE_CAST:?} naming {why}: {words}"
                ));
            }
            if !words.contains(VISIBILITY_NOT_PROVABLE) {
                bad.push(format!("{class}: no {VISIBILITY_NOT_PROVABLE:?}: {words}"));
            }
            let model = out.get(&cast_model_file(class)).map_or("", String::as_str);
            for column in columns {
                if !words.contains(&format!("`{table}.{column}`")) {
                    bad.push(format!(
                        "{class}: no gap naming `{table}.{column}`: {words}"
                    ));
                }
                if cast_has_field(model, column) {
                    bad.push(format!(
                        "{class}: the model has a `{column}` field:\n{model}"
                    ));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// tenant-app's `Pennant`: model:show lists `tone` with its enum cast by the enum's full name
/// (`App\Enums\MeterMode`), while the model's own `casts()` names it through an aliased import
/// (`Tone::class`). Both name the same class, so the column is no contradiction: the model keeps
/// it, with no gap, and its JSON is translated, on Go.
#[test]
fn a_listed_enum_cast_named_through_an_alias_is_kept_on_go() {
    let out = outputs("tenant-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let mut bad: Vec<String> = Vec::new();
    match model_gaps(&report, "Pennant") {
        None => bad.push("Pennant: no unit".to_owned()),
        Some(gaps) if !gaps.is_empty() => bad.push(format!("Pennant: gaps {gaps:?}")),
        Some(_) => {}
    }
    let pennant = out.get("models/pennant.go").map_or("", String::as_str);
    if !pennant.contains("`db:\"tone\"`") {
        bad.push(format!("the Pennant model has no `tone` field:\n{pennant}"));
    }
    let id = "handler:App\\Http\\Controllers\\PennantController@show";
    let unit = unit_text(&out, id).unwrap_or_default();
    if !unit.contains("\"status\":\"generated\"") {
        bad.push(format!("PennantController@show: {unit}"));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// tenant-app's models whose table model:show reported no attributes for, with a literal
/// `$hidden` (`Veil`: `pin`) or `$visible` (`Mask`: `code` outside it), or with Laravel 13's
/// `#[Hidden]` (`Gambeson`: `password` and `remember_token`) or `#[Visible]` (`Jupon`: `code`
/// outside it): (model, the columns PHP's JSON leaves out, the casts model:show would report).
type VisibilityLiteral = (
    &'static str,
    &'static [&'static str],
    &'static [(&'static str, &'static str)],
);
const VISIBILITY_LITERAL: &[VisibilityLiteral] = &[
    ("Veil", &["pin"], &[]),
    ("Mask", &["code"], &[]),
    (
        "Gambeson",
        &["password", "remember_token"],
        &[("password", "hashed")],
    ),
    ("Jupon", &["code"], &[]),
];

/// Their handlers: the JSON and a read of the column PHP's JSON leaves out, each translated.
const VISIBILITY_PATHS: &[(&str, &str, &str, &[&str])] = &[
    ("VeilController", "show", "exact", &[]),
    ("VeilController", "pin", "exact", &[]),
    ("MaskController", "show", "exact", &[]),
    ("MaskController", "code", "exact", &[]),
    ("GambesonController", "show", "exact", &[]),
    ("GambesonController", "name", "exact", &[]),
    ("JuponController", "show", "exact", &[]),
    ("JuponController", "code", "exact", &[]),
];

/// Whether a generated model keeps `column` as a field its JSON leaves out.
fn json_skips(model: &str, column: &str) -> bool {
    model.contains(&format!("`db:\"{column}\"`"))
        && !model.contains(&format!("php.Pair{{Key: \"{column}\""))
}

/// A column model:show didn't list takes its visibility from the model's own literal `$hidden` or
/// `$visible` when the model's source proves them, as model:show reports it: each model of
/// `VISIBILITY_LITERAL` is generated as it is and with model:show listing its columns (the one
/// PHP's JSON leaves out hidden), and its model and handler files are the same in both; the column
/// is a field the JSON leaves out, and the handlers are translated (`VISIBILITY_PATHS`). A column
/// model:show lists keeps model:show's flag: `Kelpbed`'s `serial`, in its `$hidden`, stays a field
/// the JSON leaves out, though the model's own `reveal()` calls `makeVisible()`.
#[test]
fn an_unlisted_column_takes_its_visibility_from_the_model_s_literal_hidden_or_visible_on_go() {
    let as_is = outputs("tenant-app");
    let report: serde_json::Value = serde_json::from_str(&as_is["cognate/report.json"]).unwrap();
    let mut bad = cast_path_rows(&report, VISIBILITY_PATHS);
    for &(class, columns, casts) in VISIBILITY_LITERAL {
        let mut facts = facts_confirming("tenant-app", class, casts);
        let fqn = format!("App\\Models\\{class}");
        let entry = facts["laravel"]["models"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|m| m["class"] == fqn.as_str())
            .unwrap();
        let attrs = entry["raw"]["attributes"].as_array_mut().unwrap();
        for column in columns {
            let attr = attrs.iter_mut().find(|a| a["name"] == *column).unwrap();
            attr["hidden"] = true.into();
        }
        let listed = outputs_with_facts("tenant-app", &facts);
        let snake = snake_name(class);
        for path in [
            format!("models/{snake}.go"),
            format!("handlers/{snake}_controller.go"),
        ] {
            if !as_is.contains_key(&path) || as_is.get(&path) != listed.get(&path) {
                bad.push(format!("{path} isn't what model:show's listing generates"));
            }
        }
        let model = as_is
            .get(&cast_model_file(class))
            .map_or("", String::as_str);
        for column in columns {
            if !json_skips(model, column) {
                bad.push(format!(
                    "{class}: `{column}` isn't a field its JSON leaves out:\n{model}"
                ));
            }
        }
    }
    let kelpbed = as_is
        .get(&cast_model_file("Kelpbed"))
        .map_or("", String::as_str);
    if !json_skips(kelpbed, "serial") {
        bad.push(format!(
            "Kelpbed: `serial` isn't a field its JSON leaves out:\n{kelpbed}"
        ));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// tenant-app's `Coif`, which model:show reported no attributes for, appends its `badge`
/// accessor with Laravel 13's `#[Appends]`, as a literal `$appends` does: (controller, method,
/// `exact` or `501`, the words its report gives).
const APPENDS_ATTRIBUTE_PATHS: &[(&str, &str, &str, &[&str])] = &[
    ("CoifController", "show", "501", &["`Coif::badge`"]),
    ("CoifController", "label", "exact", &[]),
];

/// A model's `#[Appends]` is read as its `$appends` is: the model names the appended attribute,
/// its JSON answers 501 naming it, and a read of a column is translated (`APPENDS_ATTRIBUTE_PATHS`), on Go.
#[test]
fn an_appends_attribute_is_read_as_appends_is_on_go() {
    let out = outputs("tenant-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let mut bad = cast_path_rows(&report, APPENDS_ATTRIBUTE_PATHS);
    let words = unit_words(&report, "model:App\\Models\\Coif").unwrap_or_default();
    if !words.contains("appended attribute") || !words.contains("`badge`") {
        bad.push(format!("Coif: no appended `badge`: {words}"));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// tenant-app's models that override how their visibility is read or set, one per method of
/// Eloquent's `HidesAttributes` (`Shroud` `getHidden()`, `Cowl` `getVisible()`, `Hood`
/// `setHidden()`, `Visor` `setVisible()`, `Cloak` `makeHidden()`, `Beacon` `makeVisible()`, `Drape`
/// `mergeHidden()`, `Prism` `mergeVisible()`, `Vane` `makeVisibleIf()`, `Mantle` `makeHiddenIf()`),
/// or how `toArray()` picks the keys it shows, one per helper (`Sash` `getArrayableAttributes()`,
/// `Tabard` `getArrayableItems()`, `Gorget` `getArrayableAppends()`, `Pennon`
/// `getArrayableRelations()`), and `Rack`, listed, whose `shrouds` relation loads them:
/// (controller, method, `exact` or `501`, the words its report gives). Every way PHP serializes
/// such a model goes through the override, so each answers 501: the model returned, a collection of
/// it returned or put into an array, its `toArray()`, `toJson()`, `attributesToArray()`,
/// `json_encode()` and `response()->json()`, a paginator, a `JsonResource` and its collection (the
/// default `toArray()`), and a listed model's JSON that embeds it through a loaded relation. A read
/// of a column isn't serialization: it is translated. Of these, `toArray()`, `toJson()`,
/// `attributesToArray()`, `json_encode()`, a paginator and a `JsonResource` aren't translated on
/// either target yet, so those answer 501 with their own gap, which the row names: the day one is
/// translated, its row fails until its gap names the override.
const OVERRIDE_PATHS: &[(&str, &str, &str, &[&str])] = &[
    ("ShroudController", "show", "501", &["getHidden()"]),
    ("ShroudController", "code", "exact", &[]),
    ("ShroudController", "listed", "501", &["getHidden()"]),
    ("ShroudController", "wrapped", "501", &["getHidden()"]),
    ("ShroudController", "asArray", "501", &["toArray()"]),
    ("ShroudController", "asJson", "501", &["toJson()"]),
    ("ShroudController", "attrs", "501", &["attributesToArray()"]),
    ("ShroudController", "encoded", "501", &["json_encode()"]),
    ("ShroudController", "responded", "501", &["getHidden()"]),
    ("ShroudController", "paged", "501", &["getHidden()"]),
    ("ShroudController", "resource", "501", &["new JsonResource"]),
    (
        "ShroudController",
        "resources",
        "501",
        &["JsonResource::collection()"],
    ),
    ("RackController", "show", "501", &["getHidden()"]),
    ("CowlController", "show", "501", &["getVisible()"]),
    ("CowlController", "code", "exact", &[]),
    ("HoodController", "show", "501", &["setHidden()"]),
    ("HoodController", "code", "exact", &[]),
    ("VisorController", "show", "501", &["setVisible()"]),
    ("CloakController", "show", "501", &["makeHidden()"]),
    ("BeaconController", "show", "501", &["makeVisible()"]),
    ("DrapeController", "show", "501", &["mergeHidden()"]),
    ("PrismController", "show", "501", &["mergeVisible()"]),
    ("VaneController", "show", "501", &["makeVisibleIf()"]),
    ("MantleController", "show", "501", &["makeHiddenIf()"]),
    (
        "SashController",
        "show",
        "501",
        &["getArrayableAttributes()"],
    ),
    ("TabardController", "show", "501", &["getArrayableItems()"]),
    (
        "GorgetController",
        "show",
        "501",
        &["getArrayableAppends()"],
    ),
    (
        "PennonController",
        "show",
        "501",
        &["getArrayableRelations()"],
    ),
];

/// A model that overrides how its visibility is read or set keeps its columns, whether model:show
/// listed them or not: what PHP's JSON shows changes nothing when a column is read, so each read
/// is translated, while every JSON of the model answers 501 (`OVERRIDE_PATHS`).
#[test]
fn a_visibility_override_makes_every_json_of_the_model_answer_501_and_keeps_its_reads_on_go() {
    let out = outputs("tenant-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let mut bad = cast_path_rows(&report, OVERRIDE_PATHS);
    for class in [
        "Shroud", "Cowl", "Hood", "Visor", "Cloak", "Beacon", "Drape", "Prism", "Vane", "Mantle",
        "Sash", "Tabard", "Gorget", "Pennon",
    ] {
        let model = out.get(&cast_model_file(class)).map_or("", String::as_str);
        for column in ["id", "label", "code"] {
            if !cast_has_field(model, column) {
                bad.push(format!(
                    "{class}: the model has no `{column}` field:\n{model}"
                ));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// tenant-app's models whose visibility data can't be read from their source: `Wimple`'s `$hidden`
/// is a class constant, not a literal array, and `Snood`'s constructor writes `$this->hidden`:
/// (model, table, the columns model:show didn't list, the words the gap gives).
const VISIBILITY_UNREADABLE: &[(&str, &str, &[&str], &str)] = &[
    ("Wimple", "wimples", &["id", "label", "code"], "$hidden"),
    ("Snood", "snoods", &["id", "label", "code"], "__construct"),
];

/// The gap a model unit gives each column model:show didn't list when the model's visibility
/// data (`$hidden`, `$visible`) can't be read from its source.
const VISIBILITY_NOT_PROVABLE: &str = "visibility not provable";

/// Their handlers: each model leaves out its key, so PHP keeps it, and its JSON and a read of
/// `code` answer 501 naming why.
const VISIBILITY_UNREADABLE_PATHS: &[(&str, &str, &str, &[&str])] = &[
    (
        "WimpleController",
        "show",
        "501",
        &["Wimple", "visibility not provable"],
    ),
    (
        "WimpleController",
        "code",
        "501",
        &["Wimple", "visibility not provable"],
    ),
    (
        "SnoodController",
        "show",
        "501",
        &["Snood", "visibility not provable"],
    ),
    (
        "SnoodController",
        "code",
        "501",
        &["Snood", "visibility not provable"],
    ),
];

/// A model whose visibility data can't be read from its source (`VISIBILITY_UNREADABLE`) leaves
/// out every column model:show didn't list, with a gap naming why: whether PHP's JSON has the
/// column isn't known. It leaves out its key too, so PHP keeps it
/// (`VISIBILITY_UNREADABLE_PATHS`).
#[test]
fn unreadable_visibility_data_leaves_out_the_columns_model_show_didn_t_list_on_go() {
    let out = outputs("tenant-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let mut bad = cast_path_rows(&report, VISIBILITY_UNREADABLE_PATHS);
    for &(class, table, columns, why) in VISIBILITY_UNREADABLE {
        let id = format!("model:App\\Models\\{class}");
        let words = unit_words(&report, &id).unwrap_or_default();
        if !words.contains(VISIBILITY_NOT_PROVABLE) || !words.contains(why) {
            bad.push(format!(
                "{class}: no {VISIBILITY_NOT_PROVABLE:?} naming {why}: {words}"
            ));
        }
        let model = out.get(&cast_model_file(class)).map_or("", String::as_str);
        for column in columns {
            if !words.contains(&format!("`{table}.{column}`")) {
                bad.push(format!(
                    "{class}: no gap naming `{table}.{column}`: {words}"
                ));
            }
            if cast_has_field(model, column) {
                bad.push(format!(
                    "{class}: the model has a `{column}` field:\n{model}"
                ));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// tenant-app's `Ferrule`, central and listed by model:show with a cast on each column: one per
/// family the generator doesn't model exactly on the column's type (`boolean` on `integer`,
/// `datetime` and `date` on `character varying(255)`, `array`, `AsArrayObject` and
/// `AsCollection` on `text`, an int-backed enum on `integer`, `json:unicode` on `jsonb`,
/// `AsStringable` and `AsUri` on `character varying(255)`, `datetime:Y-m-d` and `timestamp` on a
/// timestamp, `decimal:2` on `numeric(10,4)`, `string` on `integer`, `integer` on `character
/// varying(255)`), and `decimal:2` on `numeric(8,2)`, which it does: (controller, method, `exact`
/// or `501`, the words its report gives). The model keeps `price`, but its read answers 501 for
/// another reason: a handler doesn't read a `decimal:2` field yet (as `Gauge`'s `ballast`).
const CONFIRMED_CAST_PATHS: &[(&str, &str, &str, &[&str])] = &[
    ("FerruleController", "show", "501", &["`ferrules.flag`"]),
    (
        "FerruleController",
        "flag",
        "501",
        &["`ferrules.flag`", "boolean"],
    ),
    (
        "FerruleController",
        "seenAt",
        "501",
        &["`ferrules.seen_at`", "datetime"],
    ),
    (
        "FerruleController",
        "dueOn",
        "501",
        &["`ferrules.due_on`", "date"],
    ),
    (
        "FerruleController",
        "tags",
        "501",
        &["`ferrules.tags`", "array"],
    ),
    (
        "FerruleController",
        "bag",
        "501",
        &["`ferrules.bag`", "AsArrayObject"],
    ),
    (
        "FerruleController",
        "crowd",
        "501",
        &["`ferrules.crowd`", "AsCollection"],
    ),
    (
        "FerruleController",
        "level",
        "501",
        &["`ferrules.level`", "Enums\\Level"],
    ),
    (
        "FerruleController",
        "meta",
        "501",
        &["`ferrules.meta`", "json:unicode"],
    ),
    (
        "FerruleController",
        "motto",
        "501",
        &["`ferrules.motto`", "AsStringable"],
    ),
    (
        "FerruleController",
        "site",
        "501",
        &["`ferrules.site`", "AsUri"],
    ),
    (
        "FerruleController",
        "openedAt",
        "501",
        &["`ferrules.opened_at`", "datetime:Y-m-d"],
    ),
    (
        "FerruleController",
        "price",
        "501",
        &["read of a model field of an unsupported type"],
    ),
    (
        "FerruleController",
        "rate",
        "501",
        &["`ferrules.rate`", "decimal:2"],
    ),
    (
        "FerruleController",
        "code",
        "501",
        &["`ferrules.code`", "string"],
    ),
    (
        "FerruleController",
        "serial",
        "501",
        &["`ferrules.serial`", "integer"],
    ),
    (
        "FerruleController",
        "stamp",
        "501",
        &["`ferrules.stamp`", "timestamp"],
    ),
];

/// Ferrule's column whose confirmed cast the generator models exactly: the model keeps it.
const FERRULE_EXACT: &str = "price";

/// The note a cast kept as its column type used to give.
const KEPT_AS_COLUMN_TYPE: &[&str] = &[
    "kept as its column type",
    "; kept as text",
    "stays its column type",
];

/// A cast model:show confirms is generated only where the generator models it exactly on the
/// column's type, the same rule as for a cast it didn't confirm: any other is a gap naming the
/// column and the cast, the model leaves the column out, and its JSON and a read answer 501
/// (`CONFIRMED_CAST_PATHS`), while the model keeps `price` (`FERRULE_EXACT`). No column is kept
/// as its column type with a note.
#[test]
fn a_confirmed_cast_is_generated_only_where_it_is_modelled_exactly_on_go() {
    let out = outputs("tenant-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let mut bad = cast_path_rows(&report, CONFIRMED_CAST_PATHS);
    let words = unit_words(&report, "model:App\\Models\\Ferrule").unwrap_or_default();
    let model = out
        .get(&cast_model_file("Ferrule"))
        .map_or("", String::as_str);
    for &(_, method, _, _) in CONFIRMED_CAST_PATHS.iter().filter(|r| r.1 != "show") {
        let column = snake_name(method);
        let at = format!("`ferrules.{column}`");
        let field = cast_has_field(model, &column);
        let exact = column == FERRULE_EXACT;
        if exact != field || (!exact && !words.contains(&at)) {
            bad.push(format!(
                "Ferrule `{column}` (exact {exact}): field {field}, gaps {words}"
            ));
        }
    }
    for (path, text) in &out {
        for note in KEPT_AS_COLUMN_TYPE {
            if text.contains(note) {
                bad.push(format!("{path} has {note:?}"));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Classes carrying an attribute the generator doesn't read (default-deny, `attributes.rs`), one
/// per kind of class it translates: (fixture, unit, the words its report gives). Each unit fails
/// closed the way that kind does for a construct it doesn't translate, its gaps naming the
/// attribute where it stands: a handler (an attribute anywhere in the controller stops each of its
/// handlers, so `plain` too), a middleware, a job, a command, a policy, a service, and a handler
/// dispatching an event whose listener carries one.
const UNREAD_ATTRIBUTE_UNITS: &[(&str, &str, &[&str])] = &[
    (
        "tenant-app",
        "handler:App\\Http\\Controllers\\GreaveController@show",
        &["attribute `App\\Attributes\\Audited` on `show()`"],
    ),
    (
        "tenant-app",
        "handler:App\\Http\\Controllers\\GreaveController@plain",
        &["attribute `App\\Attributes\\Audited` on `show()`"],
    ),
    (
        "tenant-app",
        "middleware:App\\Http\\Middleware\\StampAudit",
        &["attribute `App\\Attributes\\Audited`"],
    ),
    (
        "translate-app",
        "job:App\\Jobs\\CheckDraftCount",
        &["attribute `Illuminate\\Queue\\Attributes\\Tries`"],
    ),
    (
        "translate-app",
        "command:drafts:count",
        &["attribute `Illuminate\\Console\\Attributes\\Description`"],
    ),
    (
        "translate-app",
        "policy:App\\Policies\\DraftPolicy",
        &["attribute `Illuminate\\Container\\Attributes\\Singleton`"],
    ),
    (
        "services-app",
        "service:App\\Services\\Tally\\Abacus",
        &["attribute `Illuminate\\Container\\Attributes\\Scoped`"],
    ),
    (
        "events-app",
        "handler:App\\Http\\Controllers\\RefundController@note",
        &[
            "listener `NoteRefund` with an attribute the generator doesn't read",
            "attribute `Illuminate\\Container\\Attributes\\Singleton`",
        ],
    ),
];

/// An attribute the generator doesn't read stops the class that carries it, naming the attribute
/// (`UNREAD_ATTRIBUTE_UNITS`), on Go.
#[test]
fn an_attribute_the_generator_doesn_t_read_stops_the_class_that_carries_it_on_go() {
    let mut reports: BTreeMap<&str, serde_json::Value> = BTreeMap::new();
    let mut bad = Vec::new();
    for &(fixture, id, words) in UNREAD_ATTRIBUTE_UNITS {
        let report = reports.entry(fixture).or_insert_with(|| {
            serde_json::from_str(&outputs(fixture)["cognate/report.json"]).unwrap()
        });
        let Some(unit) = report["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == id)
        else {
            bad.push(format!("{fixture} {id}: no unit"));
            continue;
        };
        if unit["status"] == "generated" {
            bad.push(format!("{fixture} {id}: generated"));
        }
        let text = unit_words(report, id).unwrap_or_default();
        for w in words {
            if !text.contains(w) {
                bad.push(format!("{fixture} {id}: no {w:?} in {text}"));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// tenant-app's `PingController@show` takes an app form request (`PingRequest`) it never calls:
/// PHP's container runs its `authorize()` and `rules()` when it resolves it, before the handler,
/// so the handler does, and this one refuses everybody, on Go.
#[test]
fn a_form_request_the_handler_never_calls_still_refuses_on_go() {
    let out = outputs("tenant-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let bad = cast_path_rows(&report, &[("PingController", "show", "exact", &[])]);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    let ping = out
        .iter()
        .find(|(name, _)| name.contains("ping_controller"))
        .map(|(_, text)| text)
        .expect("the handler's file");
    assert!(ping.contains("This action is unauthorized."), "{ping}");
}

/// Relations keyed on a column the model leaves out: tenant-app's `Scabbard` and `Tassel` use the
/// app's trait `Sheathed`, so their cast sets aren't provable and the columns model:show didn't
/// list are left out, `scabbards.sword_id` and the morph columns of `tassels` among them. Rows:
/// (model, relation, the column the model's gap names). None is generated, since the model would
/// name a field it hasn't got (Laravel Rust's `#[belongs_to]` checks it when it compiles), and the
/// model's gaps name the relation, the column and why it is left out. Every kind of relation the
/// generator models is here; belongs-to-many keys its rows on a pivot table, which isn't a model,
/// and on the two models' keys, whose model leaving one out stays in PHP.
const LEFT_OUT_KEY_RELATIONS: &[(&str, &str, &str)] = &[
    ("Scabbard", "sword", "scabbards.sword_id"),
    ("Sword", "scabbard", "scabbards.sword_id"),
    ("Sword", "scabbards", "scabbards.sword_id"),
    ("Sword", "tassel", "tassels.tasselable_type"),
    ("Sword", "tassels", "tassels.tasselable_type"),
    ("Tassel", "tasselable", "tassels.tasselable_type"),
];

/// The gap of a relation keyed on a column its model leaves out.
const LEFT_OUT_KEY: &str = "relation whose key column the model leaves out";

/// Why the models of `LEFT_OUT_KEY_RELATIONS` leave the columns out.
const LEFT_OUT_KEY_WHY: &str = "trait `App\\Models\\Concerns\\Sheathed`";

/// The handlers of those relations, eager-loading, querying and reading them: each answers 501.
/// `SwordController@show` shows `Sword` itself, which keeps every column: exact.
const LEFT_OUT_KEY_PATHS: &[(&str, &str, &str, &[&str])] = &[
    ("SwordController", "show", "exact", &[]),
    ("SwordController", "scabbard", "501", &["first()"]),
    ("SwordController", "scabbards", "501", &["get()"]),
    (
        "SwordController",
        "withScabbards",
        "501",
        &["with() of a nested, constrained or unknown relation"],
    ),
    (
        "SwordController",
        "scabbardsLoaded",
        "501",
        &["with() of a nested, constrained or unknown relation"],
    ),
    (
        "SwordController",
        "withTassel",
        "501",
        &["with() of a nested, constrained or unknown relation"],
    ),
    (
        "SwordController",
        "withTassels",
        "501",
        &["with() of a nested, constrained or unknown relation"],
    ),
    (
        "ScabbardController",
        "sword",
        "501",
        &["with() of a nested, constrained or unknown relation"],
    ),
    (
        "TasselController",
        "owner",
        "501",
        &["with() of a nested, constrained or unknown relation"],
    ),
];

/// Models carrying Eloquent's `#[Fillable]` and `#[Guarded]` (`Bracer`) or `#[Unguarded]`
/// (`Vambrace`), model:show listing no attributes: those attributes set only what mass assignment
/// reads, so the cast set and the visibility stay provable and every column is kept, with no gap.
const GUARD_ATTRIBUTE_MODELS: &[(&str, &[&str])] = &[
    ("Bracer", &["id", "label", "weight"]),
    ("Vambrace", &["id", "label", "weight"]),
];

/// Their handlers: exact.
const GUARD_ATTRIBUTE_PATHS: &[(&str, &str, &str, &[&str])] = &[
    ("BracerController", "show", "exact", &[]),
    ("BracerController", "vambrace", "exact", &[]),
];

/// A relation keyed on a column its model leaves out isn't generated (`LEFT_OUT_KEY_RELATIONS`),
/// and the handlers using it answer 501 (`LEFT_OUT_KEY_PATHS`), on Go.
#[test]
fn a_relation_keyed_on_a_left_out_column_isn_t_generated_on_go() {
    let out = outputs("tenant-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let mut bad = cast_path_rows(&report, LEFT_OUT_KEY_PATHS);
    for &(class, relation, column) in LEFT_OUT_KEY_RELATIONS {
        let words = unit_words(&report, &format!("model:App\\Models\\{class}")).unwrap_or_default();
        let at = format!("`{class}::{relation}()`: `{column}` is left out");
        if !words.contains(LEFT_OUT_KEY)
            || !words.contains(&at)
            || !words.contains(LEFT_OUT_KEY_WHY)
        {
            bad.push(format!("{class}::{relation}(): no {LEFT_OUT_KEY:?} naming {at} ({LEFT_OUT_KEY_WHY}): {words}"));
        }
        let model = out.get(&cast_model_file(class)).map_or("", String::as_str);
        if model.is_empty() {
            bad.push(format!("{class}: no model file"));
        }
        if model.contains(&format!("case \"{relation}\":"))
            || model.contains(&format!("\t{} ", go_field(relation)))
        {
            bad.push(format!(
                "{class}: the model has the relation `{relation}`:\n{model}"
            ));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A Go field name of a PHP relation name (`scabbards` -> `Scabbards`).
fn go_field(relation: &str) -> String {
    let mut c = relation.chars();
    c.next()
        .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
        .unwrap_or_default()
}

/// Eloquent's `#[Fillable]`, `#[Guarded]` and `#[Unguarded]` keep a model's cast set and
/// visibility provable (`GUARD_ATTRIBUTE_MODELS`, `GUARD_ATTRIBUTE_PATHS`), on Go.
#[test]
fn a_mass_assignment_attribute_keeps_the_cast_set_and_the_visibility_provable_on_go() {
    let out = outputs("tenant-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let mut bad = cast_path_rows(&report, GUARD_ATTRIBUTE_PATHS);
    for &(class, columns) in GUARD_ATTRIBUTE_MODELS {
        match model_gaps(&report, class) {
            None => bad.push(format!("{class}: no unit")),
            Some(gaps) if !gaps.is_empty() => bad.push(format!("{class}: gaps {gaps:?}")),
            Some(_) => {}
        }
        let model = out.get(&cast_model_file(class)).map_or("", String::as_str);
        for &column in columns {
            if !cast_has_field(model, column) {
                bad.push(format!("{class}: no `{column}` field:\n{model}"));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Whether PHP keeps a model, one switch per row so exact support for an attribute flips its row:
/// (fixture, model, kept in PHP, the words its reasons name). A model PHP keeps has no model file,
/// and its unit's reasons name why; any other has its model file. Kept: a model leaving out its key
/// (errors-app's `Chronset`) or its table's `id` column beside another key (`Besagew`, keyed on
/// `code`), and a model carrying an attribute the generator doesn't read exactly, on its class
/// (`Surcoat`'s `#[WithoutTimestamps]`, `Brigandine`'s `#[Table]` with more than its table,
/// `Pauldron`'s `#[Connection]`, `Cuisse`'s `#[UsePolicy]` naming another policy than the naming
/// convention's, `Aventail`'s attribute of the app's own) or on a method (`Hauberk`'s
/// `#[Initialize]`). Generated: the attributes the generator reads or that
/// change nothing it translates (`#[Hidden]`, `#[Visible]`, `#[Appends]`, `#[Fillable]`,
/// `#[Guarded]`, `#[Unguarded]`, marina-app's `#[ObservedBy]`), a `#[Table]` naming only the
/// table model:show reports (`Tasset`), and a local scope's `#[Scope]` (`Poleyn`).
const KEPT_MODELS: &[(&str, &str, bool, &str)] = &[
    (
        "errors-app",
        "Chronset",
        true,
        "its key `chronsets.id` is left out",
    ),
    (
        "tenant-app",
        "Besagew",
        true,
        "its column `besagews.id` is left out",
    ),
    (
        "tenant-app",
        "Surcoat",
        true,
        "attribute `Illuminate\\Database\\Eloquent\\Attributes\\WithoutTimestamps`",
    ),
    (
        "tenant-app",
        "Brigandine",
        true,
        "attribute `Illuminate\\Database\\Eloquent\\Attributes\\Table`",
    ),
    (
        "tenant-app",
        "Pauldron",
        true,
        "attribute `Illuminate\\Database\\Eloquent\\Attributes\\Connection`",
    ),
    (
        "tenant-app",
        "Cuisse",
        true,
        "attribute `Illuminate\\Database\\Eloquent\\Attributes\\UsePolicy`",
    ),
    (
        "tenant-app",
        "Aventail",
        true,
        "attribute `App\\Attributes\\Audited`",
    ),
    (
        "tenant-app",
        "Hauberk",
        true,
        "attribute `Illuminate\\Database\\Eloquent\\Attributes\\Initialize` on `primeLevel()`",
    ),
    ("tenant-app", "Poleyn", false, ""),
    ("tenant-app", "Gambeson", false, ""),
    ("tenant-app", "Jupon", false, ""),
    ("tenant-app", "Coif", false, ""),
    ("tenant-app", "Bracer", false, ""),
    ("tenant-app", "Vambrace", false, ""),
    ("tenant-app", "Tasset", false, ""),
    ("marina-app", "Warden", false, ""),
];

/// tenant-app's handlers of the models PHP keeps: each answers 501 naming the reason.
const KEPT_PATHS: &[(&str, &str, &str, &[&str])] = &[
    (
        "SurcoatController",
        "show",
        "501",
        &["PHP keeps the model", "Attributes\\WithoutTimestamps"],
    ),
    (
        "SurcoatController",
        "label",
        "501",
        &["PHP keeps the model", "Attributes\\WithoutTimestamps"],
    ),
    (
        "BrigandineController",
        "show",
        "501",
        &["PHP keeps the model", "Attributes\\Table"],
    ),
    (
        "BrigandineController",
        "label",
        "501",
        &["PHP keeps the model", "Attributes\\Table"],
    ),
    (
        "HauberkController",
        "show",
        "501",
        &["PHP keeps the model", "Attributes\\Initialize"],
    ),
    (
        "HauberkController",
        "level",
        "501",
        &["PHP keeps the model", "Attributes\\Initialize"],
    ),
    (
        "AventailController",
        "show",
        "501",
        &["PHP keeps the model", "App\\Attributes\\Audited"],
    ),
    (
        "AventailController",
        "label",
        "501",
        &["PHP keeps the model", "App\\Attributes\\Audited"],
    ),
    (
        "CuisseController",
        "show",
        "501",
        &["PHP keeps the model", "Attributes\\UsePolicy"],
    ),
    (
        "BesagewController",
        "show",
        "501",
        &["PHP keeps the model", "besagews.id"],
    ),
];

/// The rows of `KEPT_MODELS` that `outputs` of one fixture breaks.
fn kept_rows(fixture: &str, out: &BTreeMap<String, String>) -> Vec<String> {
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let mut bad = Vec::new();
    for &(_, class, kept, words) in KEPT_MODELS.iter().filter(|r| r.0 == fixture) {
        let id = format!("model:App\\Models\\{class}");
        let Some(unit) = report["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == id.as_str())
        else {
            bad.push(format!("{class}: no unit"));
            continue;
        };
        let reasons = unit_words(&report, &id).unwrap_or_default();
        let file = out.contains_key(&cast_model_file(class));
        if kept && (unit["status"] != "kept-in-PHP" || !reasons.contains(words) || file) {
            bad.push(format!(
                "{class}: not kept in PHP naming {words:?} (status {}, model file {file}): {reasons}",
                unit["status"]
            ));
        }
        if !kept && (unit["status"] == "kept-in-PHP" || !file) {
            bad.push(format!(
                "{class}: kept in PHP (status {}, model file {file}): {reasons}",
                unit["status"]
            ));
        }
    }
    bad
}

/// tenant-app's `Couter` leaves out `created_at` and `updated_at` (its cast set isn't provable, a
/// trait of the app's own), which Eloquent stamps on its writes: each kind of write answers 501
/// naming the column (`created_at` where it may insert, else `updated_at`), and so does
/// `getAttribute()` of a left-out column. Reads of kept columns are exact.
const STAMP_PATHS: &[(&str, &str, &str, &[&str])] = &[
    ("CouterController", "label", "exact", &[]),
    ("CouterController", "stampLabel", "exact", &[]),
    (
        "CouterController",
        "store",
        "501",
        &[STAMP_GAP, "`couters.created_at` is left out"],
    ),
    (
        "CouterController",
        "keep",
        "501",
        &[STAMP_GAP, "`couters.created_at` is left out"],
    ),
    (
        "CouterController",
        "merge",
        "501",
        &[STAMP_GAP, "`couters.created_at` is left out"],
    ),
    (
        "CouterController",
        "draft",
        "501",
        &[STAMP_GAP, "`couters.created_at` is left out"],
    ),
    (
        "CouterController",
        "rename",
        "501",
        &[STAMP_GAP, "`couters.updated_at` is left out"],
    ),
    (
        "CouterController",
        "save",
        "501",
        &[STAMP_GAP, "`couters.updated_at` is left out"],
    ),
    (
        "CouterController",
        "quietly",
        "501",
        &[STAMP_GAP, "`couters.updated_at` is left out"],
    ),
    (
        "CouterController",
        "raise",
        "501",
        &[STAMP_GAP, "`couters.updated_at` is left out"],
    ),
    (
        "CouterController",
        "bulk",
        "501",
        &[STAMP_GAP, "`couters.updated_at` is left out"],
    ),
    (
        "CouterController",
        "stamp",
        "501",
        &[
            "read of a column the model leaves out",
            "`couters.created_at`",
        ],
    ),
];

/// The gap of a write Eloquent stamps a left-out timestamp column on.
const STAMP_GAP: &str = "write of a model whose timestamp column it leaves out";

/// tenant-app's views of `Bevor`s, which leave out `rating` (model:show lists it hidden, with a
/// `decimal:2` cast on `numeric(10,4)`), so their JSON doesn't need it: the view reading `->rating`
/// inside a `@foreach` answers 501 naming the column. The one reading only `->label` is exact.
const VIEW_LEFT_OUT_PATHS: &[(&str, &str, &str, &[&str])] = &[
    (
        "BevorController",
        "index",
        "501",
        &[
            "view reads a column a model of its data leaves out",
            "`bevors.rating`",
        ],
    ),
    ("BevorController", "labels", "exact", &[]),
];

/// tenant-app's writes of `Scabbard`, which leaves out `sword_id`, with keys that aren't literal
/// (the request's input): each answers 501. The same writes with literal keys or validated input
/// are exact.
const DYNAMIC_WRITE_PATHS: &[(&str, &str, &str, &[&str])] = &[
    (
        "ScabbardController",
        "store",
        "501",
        &["create() with a computed array"],
    ),
    ("ScabbardController", "validatedStore", "exact", &[]),
    (
        "ScabbardController",
        "rename",
        "501",
        &["update() with a computed array"],
    ),
    (
        "ScabbardController",
        "fill",
        "501",
        &["update() with a computed array"],
    ),
    (
        "ScabbardController",
        "keep",
        "501",
        &["firstOrCreate() with a computed array"],
    ),
    (
        "ScabbardController",
        "merge",
        "501",
        &["updateOrCreate() with computed values"],
    ),
    (
        "ScabbardController",
        "draft",
        "501",
        &["firstOrNew() with a computed array"],
    ),
    (
        "ScabbardController",
        "bulk",
        "501",
        &["update() on a query with a computed array"],
    ),
    ("ScabbardController", "storeLabel", "exact", &[]),
    ("ScabbardController", "relabel", "exact", &[]),
];

/// diff-app with its schema read without `users.remember_token`.
const NO_GUARD_WHY: &str = "the app has no session guard: its user model `App\\Models\\User` doesn't derive `Authenticatable`";

/// Whether PHP keeps a model (`KEPT_MODELS`), and the handlers of the models it keeps
/// (`KEPT_PATHS`), on Go.
#[test]
fn a_model_with_an_attribute_the_generator_doesn_t_read_or_without_its_key_stays_in_php_on_go() {
    let mut bad = Vec::new();
    for fixture in ["errors-app", "tenant-app", "marina-app"] {
        let out = outputs(fixture);
        bad.extend(kept_rows(fixture, &out));
        if fixture == "tenant-app" {
            let report: serde_json::Value =
                serde_json::from_str(&out["cognate/report.json"]).unwrap();
            bad.extend(cast_path_rows(&report, KEPT_PATHS));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The models a global scope reaches, and the ones it doesn't, on Go: (fixture, class, want,
/// words), as cognate-gen's `SCOPED_MODELS` (its run-app and campus-app rows have no Go golden).
const SCOPED_MODELS: &[(&str, &str, &str, &[&str])] = &[
    ("errors-app", "Trashlet", "generated", &[]),
    (
        "errors-app",
        "Binlet",
        "kept",
        &["global scope", "Eloquent\\SoftDeletes"],
    ),
    ("errors-app", "Heaplet", "generated", &[]),
    ("errors-app", "Droplet", "generated", &[]),
    (
        "errors-app",
        "Sievelet",
        "kept",
        &["global scope", "addGlobalScope", "App\\Models\\Sievelet"],
    ),
    (
        "errors-app",
        "Sluicelet",
        "kept",
        &["global scope", "addGlobalScope", "App\\Models\\Sluicelet"],
    ),
    ("errors-app", "Scopelet", "kept", &["ScopedBy"]),
    ("errors-app", "Traitscopelet", "kept", &["ScopedBy"]),
    (
        "errors-app",
        "Tracelet",
        "kept",
        &[
            "global scope",
            "addGlobalScope",
            "App\\Models\\Concerns\\LiveOnly",
        ],
    ),
    ("errors-app", "Bootlet", "kept", &["Boot"]),
    (
        "errors-app",
        "Pondlet",
        "kept",
        &[
            "global scope",
            "addGlobalScope",
            "app/Providers/AppServiceProvider.php",
        ],
    ),
    (
        "errors-app",
        "Tenantlet",
        "kept",
        &[
            "global scope",
            "Stancl\\Tenancy\\Database\\Concerns\\BelongsToTenant",
        ],
    ),
    ("errors-app", "Holdlet", "generated", &[]),
    (
        "errors-app",
        "Traitset",
        "kept",
        &["global scope", "Vendor\\Stamps\\HasStamps"],
    ),
    ("tenant-app", "Shelf", "generated", &[]),
    (
        "tenant-app",
        "Crate",
        "kept",
        &["global scope", "Eloquent\\SoftDeletes"],
    ),
    ("tenant-app", "Tenant", "generated", &[]),
    ("tenant-app", "Ledger", "kept-not-scope", &["ledgers.id"]),
    ("keyed-app", "Post", "generated", &[]),
    (
        "bridge-app",
        "Order",
        "kept",
        &["global scope", "Acme\\Attachments\\HasAttachments"],
    ),
    ("apiary-app", "Apiary", "generated", &[]),
    ("herbarium-app", "Herbarium", "generated", &[]),
];

/// Why a package class's scope isn't verified in an app without a composer.lock.
const NO_LOCK: &str = "no composer.lock to verify the package version";

/// errors-app's controllers over the scoped models, and the words their gaps name, on Go.
const SCOPED_CONTROLLERS: &[(&str, &[&str])] = &[
    (
        "BinletController",
        &["global scope", "Eloquent\\SoftDeletes"],
    ),
    ("SieveletController", &["global scope", "addGlobalScope"]),
    ("SluiceletController", &["global scope", "addGlobalScope"]),
    ("ScopeletController", &["ScopedBy"]),
    ("TraitscopeletController", &["ScopedBy"]),
    ("TraceletController", &["global scope", "addGlobalScope"]),
    ("BootletController", &["Boot"]),
    ("PondletController", &["global scope", "addGlobalScope"]),
    ("TenantletController", &["global scope", "BelongsToTenant"]),
];

/// The handlers every controller of `SCOPED_CONTROLLERS` has, on Go.
const SCOPED_METHODS: &[&str] = &[
    "index",
    "bind",
    "save",
    "create",
    "relationQuery",
    "relation",
    "relationWith",
];

/// The other fixtures' handlers of a scoped model, on Go: (fixture, controller, method, words).
const SCOPED_PATHS: &[(&str, &str, &str, &[&str])] = &[
    (
        "tenant-app",
        "CrateController",
        "show",
        &["global scope", "Eloquent\\SoftDeletes"],
    ),
    (
        "tenant-app",
        "CrateController",
        "archivedAt",
        &["global scope", "Eloquent\\SoftDeletes"],
    ),
    (
        "bridge-app",
        "OrderController",
        "show",
        &["global scope", "Acme\\Attachments\\HasAttachments"],
    ),
    (
        "bridge-app",
        "OrderController",
        "label",
        &["global scope", "Acme\\Attachments\\HasAttachments"],
    ),
];

/// The rows of `SCOPED_MODELS` that `out` of one fixture breaks, on Go.
fn scoped_model_rows(fixture: &str, out: &BTreeMap<String, String>) -> Vec<String> {
    let rows: Vec<(&str, &str, &[&str])> = SCOPED_MODELS
        .iter()
        .filter(|r| r.0 == fixture)
        .map(|&(_, class, want, words)| (class, want, words))
        .collect();
    model_rows(fixture, out, &rows)
}

/// The rows (class, want, words) that `out` breaks, each labelled `fixture`: `kept`,
/// `kept-not-scope` and `generated` as in `SCOPED_MODELS`.
fn model_rows(
    fixture: &str,
    out: &BTreeMap<String, String>,
    rows: &[(&str, &str, &[&str])],
) -> Vec<String> {
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let mut bad = Vec::new();
    for &(class, want, words) in rows {
        let id = format!("model:App\\Models\\{class}");
        let Some(reasons) = unit_words(&report, &id) else {
            bad.push(format!("{fixture} {class}: no unit"));
            continue;
        };
        let unit = report["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == id.as_str())
            .unwrap();
        let kept = unit["status"] == "kept-in-PHP";
        let file = out.contains_key(&cast_model_file(class));
        let named = words.iter().all(|w| reasons.contains(w));
        let ok = match want {
            "kept" => kept && named && !file,
            "kept-not-scope" => kept && named && !reasons.contains("global scope"),
            _ => !kept && file,
        };
        if !ok {
            bad.push(format!(
                "{fixture} {class}: want {want} {words:?}, status {} (model file {file}): {reasons}",
                unit["status"]
            ));
        }
    }
    bad
}

/// A model PHP soft-deletes is queried with its scope's condition, on Go (`common/soft_deletes.rs`).
#[test]
fn a_query_of_a_soft_deleted_model_leaves_the_deleted_rows_out_on_go() {
    soft_deletes::check(
        r#"WhereNull("deleted_at")"#,
        r#"WhereNotNull("deleted_at")"#,
        &[],
    );
}

/// A model with an app or package global scope stays in PHP, and every handler, job and command
/// that uses it answers 501 naming the scope, on Go.
#[test]
fn a_model_with_a_global_scope_stays_in_php_naming_it_on_go() {
    let mut bad = Vec::new();
    for fixture in [
        "errors-app",
        "tenant-app",
        "keyed-app",
        "bridge-app",
        "apiary-app",
        "herbarium-app",
    ] {
        let out = outputs(fixture);
        bad.extend(scoped_model_rows(fixture, &out));
        let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
        let mut rows: Vec<(&str, &str, &str, &[&str])> = SCOPED_PATHS
            .iter()
            .filter(|r| r.0 == fixture)
            .map(|&(_, c, m, w)| (c, m, "501", w))
            .collect();
        if fixture == "errors-app" {
            for &(controller, words) in SCOPED_CONTROLLERS {
                rows.extend(
                    SCOPED_METHODS
                        .iter()
                        .map(|&m| (controller, m, "501", words)),
                );
            }
        }
        bad.extend(cast_path_rows(&report, &rows));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Writes every output (path, text) under `dir`.
fn write_outputs(dir: &Path, out: &BTreeMap<String, String>) {
    for (path, text) in out {
        let file = dir.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
}

/// cognate-gen's `a_package_class_without_a_composer_lock_keeps_the_model` on Go: a copy of
/// tenant-app without its composer.lock keeps `Tenant` in PHP and `NoteController@board`
/// answers 501, both naming the missing lock, `Note` stays generated, and the copy's report
/// counts what its Go code runs (`common/report_counts.rs`).
#[test]
fn a_package_class_without_a_composer_lock_keeps_the_model_on_go() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("tenant-app");
    let app = dir.path().join("app");
    copy_tree(&opts.app_dir, &app);
    std::fs::remove_file(app.join("composer.lock")).expect("tenant-app's composer.lock");
    opts.app_dir = app;
    let out = outputs_of(&opts, false);
    let label = "tenant-app without composer.lock";
    let generated: &[&str] = &[];
    let words: &[&str] = &["global scope", NO_LOCK];
    let mut bad = model_rows(
        label,
        &out,
        &[("Tenant", "kept", words), ("Note", "generated", generated)],
    );
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    bad.extend(cast_path_rows(
        &report,
        &[("NoteController", "board", "501", words)],
    ));
    let written = dir.path().join("generated");
    write_outputs(&written, &out);
    bad.extend(report_counts::check(
        label,
        &report,
        &go_whole(&written, &report),
    ));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// What `$refreshes` cases write into the app's models, as (what, the model's text, another
/// file and its text, whether PHP keeps the model).
const REFRESHES: &[(&str, &str, &str, &str, bool)] = &[
    (
        "its own",
        "class Note extends Model { protected array $refreshes = ['total']; }",
        "",
        "",
        true,
    ),
    (
        "its own, empty",
        "class Note extends Model { protected array $refreshes = []; }",
        "",
        "",
        false,
    ),
    (
        "computed",
        "class Note extends Model { protected array $refreshes = self::AGAIN; const AGAIN = ['total']; }",
        "",
        "",
        true,
    ),
    (
        "set in a method",
        "class Note extends Model { public function again() { $this->refreshes[] = 'total'; } }",
        "",
        "",
        true,
    ),
    (
        "a parent's",
        "class Note extends Inkwell { }",
        "Inkwell",
        "abstract class Inkwell extends Model { protected array $refreshes = ['total']; }",
        true,
    ),
    (
        "a parent's, empty",
        "class Note extends Inkwell { }",
        "Inkwell",
        "abstract class Inkwell extends Model { protected array $refreshes = []; }",
        false,
    ),
    (
        "a parent's, emptied",
        "class Note extends Inkwell { protected array $refreshes = []; }",
        "Inkwell",
        "abstract class Inkwell extends Model { protected array $refreshes = ['total']; }",
        false,
    ),
    (
        "a trait's",
        "class Note extends Model { use Inkwell; }",
        "Inkwell",
        "trait Inkwell { protected array $refreshes = ['total']; }",
        true,
    ),
    (
        "a trait's, empty",
        "class Note extends Model { use Inkwell; }",
        "Inkwell",
        "trait Inkwell { protected array $refreshes = []; }",
        false,
    ),
    (
        "the attribute",
        "#[\\Illuminate\\Database\\Eloquent\\Attributes\\Refreshes(['total'])]\nclass Note extends Model { }",
        "",
        "",
        true,
    ),
];

/// Laravel 13.33's `$refreshes` names columns Eloquent reads again after every save. The generated
/// code doesn't, so a model with such a list, its own, a parent's or a trait's, stays in PHP as
/// one with `#[Refreshes]` does; an empty list changes nothing.
#[test]
fn a_model_that_reads_columns_again_after_a_save_stays_in_php_on_go() {
    let mut bad = Vec::new();
    for &(what, note, other, text, kept) in REFRESHES {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = options("tenant-app");
        let app = dir.path().join("app");
        copy_tree(&opts.app_dir, &app);
        let write = |name: &str, text: &str| {
            let head =
                "<?php\n\nnamespace App\\Models;\n\nuse Illuminate\\Database\\Eloquent\\Model;\n\n";
            std::fs::write(
                app.join(format!("app/Models/{name}.php")),
                format!("{head}{text}\n"),
            )
            .unwrap();
        };
        write("Note", note);
        if !other.is_empty() {
            write(other, text);
        }
        opts.app_dir = app.clone();
        let (want, words): (&str, &[&str]) = if kept {
            (
                "kept",
                &["efreshes", "which the generator doesn't read exactly"],
            )
        } else {
            ("generated", &[])
        };
        bad.extend(model_rows(
            what,
            &outputs_of(&opts, false),
            &[("Note", want, words)],
        ));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A write Eloquent stamps a left-out timestamp on, a view reading a left-out column, and a write
/// whose keys aren't literal answer 501 (`STAMP_PATHS`, `VIEW_LEFT_OUT_PATHS`,
/// `DYNAMIC_WRITE_PATHS`), on Go.
#[test]
fn a_left_out_column_fails_closed_where_a_write_a_read_or_a_view_needs_it_on_go() {
    let out = outputs("tenant-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let mut bad = cast_path_rows(&report, STAMP_PATHS);
    bad.extend(cast_path_rows(&report, VIEW_LEFT_OUT_PATHS));
    bad.extend(cast_path_rows(&report, DYNAMIC_WRITE_PATHS));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Change only the model IR so a textual primary key reaches the same
/// renderer as the integer key in the golden app.
#[test]
fn authentication_uses_the_generated_key_and_keeps_hidden_fields_private() {
    use cognate_gen::ir::{FieldType, Model};
    use cognate_gen::target::Target;

    let opts = options("diff-app");
    let (facts, db) = cognate_gen::load(&opts).unwrap();
    let mut app = cognate_gen::analyze(&opts, facts, db).unwrap().app;
    let i = app.models.iter().position(|m| m.authenticatable).unwrap();
    let user = app.models[i].clone();
    let mut render = |model: Model| {
        app.models[i] = model;
        cognate_go_gen::LaravelGo::new(None)
            .render(&app)
            .into_iter()
            .find(|file| file.path == "models/user.go")
            .unwrap()
            .contents
    };

    let code = render(user.clone());
    assert!(code.contains("func (m User) AuthIdentifier() string"));
    assert!(code.contains("return strconv.FormatInt(m.ID, 10)"));
    assert!(code.contains("func (m User) AuthPassword() string {\n\treturn m.Password"));
    assert!(code.contains("func (m User) AuthRememberToken() string"));
    assert!(code.contains("if m.RememberToken == nil {\n\t\treturn \"\""));
    assert!(code.contains("return *m.RememberToken"));
    let array = go_func(&code, "(m User) PHPArray");
    assert!(!array.contains("m.Password"));
    assert!(!array.contains("m.RememberToken"));

    let mut text = user.clone();
    let key = text.fields.iter_mut().find(|f| f.name == "id").unwrap();
    key.name = "account_code".to_owned();
    key.key = true;
    key.ty = FieldType::Text;
    text.fields
        .iter_mut()
        .find(|f| f.name == "remember_token")
        .unwrap()
        .nullable = false;
    let code = render(text);
    assert!(code.contains("db:\"account_code\""));
    assert!(code.contains("func (m User) AuthIdentifier() string {\n\treturn m.ID"));
    assert!(code.contains("func (m User) AuthRememberToken() string {\n\treturn m.RememberToken"));
    assert!(!code.contains("strconv"));

    let mut invalid = user.clone();
    invalid.fields.retain(|f| f.name != "id");
    assert!(!render(invalid).contains("func (m User) AuthIdentifier()"));
    let mut conflict = user.clone();
    let mut extra = conflict.fields[0].clone();
    extra.name = "auth_identifier".to_owned();
    extra.key = false;
    extra.column = None;
    conflict.fields.push(extra);
    assert!(!render(conflict).contains("func (m User) AuthIdentifier()"));
    let mut relation = user.clone();
    let notes = relation
        .relations
        .iter_mut()
        .find(|r| r.field == "notes")
        .unwrap();
    notes.field = "auth_password".to_owned();
    assert!(!render(relation).contains("func (m User) AuthPassword()"));
    let mut nullable = user;
    nullable
        .fields
        .iter_mut()
        .find(|f| f.name == "id")
        .unwrap()
        .nullable = true;
    assert!(!render(nullable).contains("func (m User) AuthIdentifier()"));
}

/// diff-app's Go outputs with its schema read without `users.remember_token`.
fn outputs_without_remember_token() -> BTreeMap<String, String> {
    let mut opts = options("diff-app");
    let SchemaSource::File(path) = &opts.schema else {
        panic!("diff-app's schema isn't a file");
    };
    let mut schema: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let users = schema["tables"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|t| t["name"] == "users")
        .unwrap();
    let columns = users["columns"].as_array_mut().unwrap();
    let before = columns.len();
    columns.retain(|c| c["name"] != "remember_token");
    assert_eq!(columns.len() + 1, before);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("schema.json");
    std::fs::write(&path, schema.to_string()).unwrap();
    opts.schema = SchemaSource::File(path);
    let (facts, db) = cognate_gen::load(&opts).expect("load");
    let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
    let target = cognate_go_gen::LaravelGo::new(Some("../../../../../go".to_owned()));
    let generated = cognate_go_gen::render(analysis, &target);
    let mut out: BTreeMap<String, String> = generated
        .files
        .iter()
        .map(|f| (f.path.clone(), f.contents.clone()))
        .collect();
    out.insert(
        "cognate/report.json".to_owned(),
        serde_json::to_string_pretty(&generated.report).unwrap() + "\n",
    );
    out
}

/// Every route gap of a report, as its text.
fn route_gap_texts(report: &serde_json::Value) -> Vec<String> {
    report["routes"]["route_gaps"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|g| format!("{} {}", g["route"], g["gap"].as_str().unwrap_or("")))
        .collect()
}

/// A user model that leaves out `remember_token` leaves the app with no session guard: each
/// route that runs `auth` answers 501 naming why; diff-app as it is keeps it, on Go.
#[test]
fn a_user_model_without_its_remember_token_leaves_the_app_without_a_session_guard_on_go() {
    let mut bad = Vec::new();
    let out = outputs_without_remember_token();
    assert!(!out["models/user.go"].contains("func (m User) AuthIdentifier()"));
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let words = unit_words(&report, "model:App\\Models\\User").unwrap_or_default();
    for w in [
        "doesn't derive `Authenticatable`",
        "`users.remember_token` is left out",
    ] {
        if !words.contains(w) {
            bad.push(format!("User: no {w:?}: {words}"));
        }
    }
    let gaps = route_gap_texts(&report);
    if !gaps.iter().any(|g| {
        g.contains("middleware `auth` is a stub that answers 501") && g.contains(NO_GUARD_WHY)
    }) {
        bad.push(format!(
            "no `auth` route answering 501 for {NO_GUARD_WHY:?}:\n{}",
            gaps.join("\n")
        ));
    }
    let whole = outputs("diff-app");
    let report: serde_json::Value = serde_json::from_str(&whole["cognate/report.json"]).unwrap();
    if route_gap_texts(&report)
        .iter()
        .any(|g| g.contains("no session guard"))
    {
        bad.push("diff-app has a route without a session guard".to_owned());
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn an_invalid_user_key_closes_only_the_routes_that_need_the_guard() {
    use cognate_gen::target::Target;

    let opts = options("diff-app");
    let (facts, db) = cognate_gen::load(&opts).unwrap();
    let mut app = cognate_gen::analyze(&opts, facts, db).unwrap().app;
    let model = app.models.iter_mut().find(|m| m.authenticatable).unwrap();
    let key = model.fields.iter_mut().find(|f| f.name == "id").unwrap();
    key.nullable = true;
    let guest = app
        .routes
        .api
        .iter_mut()
        .find(|r| r.php_uri == "api/notes" && r.methods.iter().any(|method| method == "GET"))
        .unwrap();
    guest
        .middleware
        .push(cognate_gen::ir::MiddlewareRef::RedirectIfAuthenticated);
    let target = cognate_go_gen::LaravelGo::new(None);
    let files: BTreeMap<_, _> = target
        .render(&app)
        .into_iter()
        .map(|file| (file.path, file.contents))
        .collect();
    assert!(!files["bootstrap/app.go"].contains("auth.Session["));
    assert!(!files["bootstrap/app.go"].contains("auth.WithUser("));
    let api = &files["routes/api.go"];
    assert!(!api.contains("php.Authenticate"));
    assert!(!api.contains("php.RedirectIfAuthenticated"));
    for pattern in ["route.Get(\"/notes\",", "route.Post(\"/notes\","] {
        let line = api.lines().find(|l| l.contains(pattern)).unwrap();
        assert!(line.contains("php.FailClosed"), "{line}");
    }
    let public = api
        .lines()
        .find(|l| l.contains("route.Get(\"/notes/{note}\","))
        .unwrap();
    assert!(!public.contains("php.FailClosed"), "{public}");
    let notes = target.take_notes();
    for id in ["route:GET|HEAD api/notes", "route:POST api/notes"] {
        assert!(
            notes.gaps[id]
                .iter()
                .any(|gap| gap.evidence.contains("user key"))
        );
    }
}

/// The text of `func <name>(` up to the next function.
fn go_func<'a>(file: &'a str, name: &str) -> &'a str {
    let at = file
        .find(&format!("func {name}("))
        .unwrap_or_else(|| panic!("no func {name}"));
    let rest = &file[at..];
    let end = rest[1..].find("\nfunc ").map_or(rest.len(), |e| e + 1);
    &rest[..end]
}

/// keyed-app: a route model binding queries the column PHP's binding queries (a literal
/// `getRouteKeyName()` in the model, a trait or a parent class) and answers PHP's 404 when no
/// row has it, never a lookup by `id` where PHP's isn't; the bindings the generator can't follow
/// are gaps (the Rust target's test names them). `Post` uses `SoftDeletes`, so PHP keeps it and
/// every route binding it answers 501 naming the global scope.
#[test]
fn route_model_binding_queries_the_column_php_does() {
    let out = outputs("keyed-app");
    let h = &out["handlers/keyed_controller.go"];
    for (name, model, column, key) in [
        ("KeyedControllerBadge", "Badge", "code", "badge_key"),
        ("KeyedControllerRibbon", "Ribbon", "tag", "ribbon_key"),
        ("KeyedControllerCrest", "Crest", "handle", "crest_key"),
    ] {
        let f = go_func(h, name);
        assert!(
            f.contains(&format!(
                "model.Query[models.{model}]().Where(\"{column}\", \"=\", {key})"
            )),
            "{f}"
        );
        assert!(
            f.contains(&format!(
                "php.ModelNotFound(\"App\\\\Models\\\\{model}\", {key})"
            )),
            "{f}"
        );
        assert!(!f.contains("php.Bind["), "{f}");
    }
    // `{post:slug}` and `{post}` on `Post`, which uses `SoftDeletes`: a deleted row is a 404.
    for (name, column) in [
        ("KeyedControllerPost", "slug"),
        ("KeyedControllerById", "id"),
    ] {
        let f = go_func(h, name);
        assert!(
            f.contains(&format!(
                "model.Query[models.Post]().Where(\"{column}\", \"=\", "
            )) && f.contains(").WhereNull(\"deleted_at\")"),
            "{f}"
        );
    }
    let f = go_func(h, "KeyedControllerById");
    assert!(f.contains("php.IntKey(r, post_key, 64, \"eq\")"), "{f}");
    assert!(!h.contains("php.Bind["), "{h}");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let gaps = |method: &str| -> Vec<String> {
        report["units"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|u| {
                u["id"] == format!("handler:App\\Http\\Controllers\\KeyedController@{method}")
            })
            .flat_map(|u| u["gaps"].as_array().cloned().unwrap_or_default())
            .filter_map(|g| g["construct"].as_str().map(str::to_owned))
            .collect()
    };
    for (method, construct) in [
        (
            "banner",
            "getRouteKeyName() that doesn't return a literal column",
        ),
        ("seal", "route model binding a model resolves itself"),
        ("stamp", "route parameter a router binder resolves"),
        ("token", "route parameter a router binder resolves"),
        ("authorPost", "scoped route model binding"),
        ("archived", "route model binding with soft-deleted models"),
        (
            "raw",
            "route model binding on a route without `SubstituteBindings`",
        ),
    ] {
        let found = gaps(method);
        assert!(found.iter().any(|c| c == construct), "{method}: {found:?}");
    }
}

/// keyed-app with a scope-free `Post`, written under `dir`: the copy's `Post` doesn't use
/// `SoftDeletes`, and its php-facts drop the `datetime` cast `SoftDeletes` gives `deleted_at` (model:show lists it so).
fn keyed_with_scope_free_post(dir: &Path) -> Options {
    let mut opts = options("keyed-app");
    let app = dir.join("app");
    copy_tree(&opts.app_dir, &app);
    let model = app.join("app/Models/Post.php");
    let source = std::fs::read_to_string(&model).unwrap();
    let free = source
        .replace("use Illuminate\\Database\\Eloquent\\SoftDeletes;\n", "")
        .replace("    use SoftDeletes;\n\n", "");
    assert!(!free.contains("SoftDeletes"), "{free}");
    std::fs::write(&model, free).unwrap();
    let mut facts: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&opts.php_facts).unwrap()).unwrap();
    let mut dropped = 0;
    for m in facts["laravel"]["models"].as_array_mut().unwrap() {
        if m["class"] != "App\\Models\\Post" {
            continue;
        }
        for a in m["raw"]["attributes"].as_array_mut().into_iter().flatten() {
            if a["name"] == "deleted_at" && a["cast"] == "datetime" {
                a["cast"] = serde_json::Value::Null;
                dropped += 1;
            }
        }
    }
    assert_eq!(
        dropped, 1,
        "Post's `deleted_at` cast in keyed-app's php-facts"
    );
    let facts_path = dir.join("php-facts.json");
    std::fs::write(&facts_path, serde_json::to_string_pretty(&facts).unwrap()).unwrap();
    opts.app_dir = app;
    opts.php_facts = facts_path;
    opts
}

/// The binding reasons keyed-app's routes of a scope-free `Post` give
/// (`keyed_with_scope_free_post`): (handler method, gap construct). The child scoped to its
/// parent (both routes of `authorPost`) and the route without `SubstituteBindings` (`raw`).
const SCOPE_FREE_BINDINGS: &[(&str, &str)] = &[
    ("authorPost", "scoped route model binding"),
    (
        "raw",
        "route model binding on a route without `SubstituteBindings`",
    ),
];

/// The rows of `SCOPE_FREE_BINDINGS` that `report` breaks: a handler unit without its gap, or with
/// a gap naming a global scope.
fn scope_free_binding_rows(report: &serde_json::Value) -> Vec<String> {
    let mut bad = Vec::new();
    for &(method, construct) in SCOPE_FREE_BINDINGS {
        let id = format!("handler:App\\Http\\Controllers\\KeyedController@{method}");
        let units: Vec<&serde_json::Value> = report["units"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|u| u["id"] == id.as_str())
            .collect();
        if units.is_empty() {
            bad.push(format!("{method}: no unit"));
        }
        for u in units {
            let gaps = u["gaps"].as_array().cloned().unwrap_or_default();
            if !gaps.iter().any(|g| g["construct"] == construct) {
                bad.push(format!("{method}: no gap {construct:?}: {}", u["gaps"]));
            }
            if u["gaps"].to_string().contains("global scope") {
                bad.push(format!(
                    "{method}: a gap names a global scope: {}",
                    u["gaps"]
                ));
            }
        }
    }
    bad
}

/// keyed-app with a scope-free `Post` (`keyed_with_scope_free_post`), on Go: `Post` is generated,
/// and its routes give the binding reasons of `SCOPE_FREE_BINDINGS`, none naming a global scope.
#[test]
fn a_scope_free_model_keeps_its_binding_gap_reasons_on_go() {
    let dir = tempfile::tempdir().unwrap();
    let out = outputs_of(&keyed_with_scope_free_post(dir.path()), false);
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let none: &[&str] = &[];
    let mut bad = model_rows(
        "keyed-app with a scope-free Post",
        &out,
        &[("Post", "generated", none)],
    );
    bad.extend(scope_free_binding_rows(&report));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// bridge-app with a package trait the shared table checks, written under `dir`. bridge-app's
/// `Order` uses `Acme\Attachments\HasAttachments`, which has no row in the table, so PHP keeps it
/// (`a_model_with_a_global_scope_stays_in_php_naming_it`) and `OrderController@label`'s package
/// call isn't reached. The copy's `Order` uses stancl/virtualcolumn's `VirtualColumn` instead
/// (scope-free at v1.5.0), with the minimal composer.lock the stancl fixtures carry and a
/// composer.json that requires the package. The call `->attachLabel()` stays: the generator takes
/// a method the class doesn't declare as its one package trait's without reading the package
/// (`body_adapters.rs`), so the name is the fixture's own. If the generator ever checks the method
/// against the package, this copy is what changes.
fn bridge_with_a_checked_trait(dir: &Path) -> Options {
    let mut opts = options("bridge-app");
    let app = dir.join("app");
    copy_tree(&opts.app_dir, &app);
    let model = app.join("app/Models/Order.php");
    let source = std::fs::read_to_string(&model).unwrap();
    let swapped = source
        .replace(
            "use Acme\\Attachments\\HasAttachments;",
            "use Stancl\\VirtualColumn\\VirtualColumn;",
        )
        .replace(
            "    use HasAttachments;",
            "    use VirtualColumn;\n\n    public static function getCustomColumns(): array\n    {\n        return ['id', 'reference', 'created_at', 'updated_at'];\n    }",
        );
    assert!(!swapped.contains("HasAttachments"), "{swapped}");
    assert!(swapped.contains("    use VirtualColumn;"), "{swapped}");
    std::fs::write(&model, swapped).unwrap();
    // PHP may show `reference` out of the `data` column: the handler reads the key alone.
    let controller = app.join("app/Http/Controllers/OrderController.php");
    let source = std::fs::read_to_string(&controller).unwrap();
    let keyed = source.replace(
        "['labelled' => $order->reference]",
        "['labelled' => $order->id]",
    );
    assert_ne!(keyed, source);
    std::fs::write(&controller, keyed).unwrap();
    let composer = app.join("composer.json");
    let json = std::fs::read_to_string(&composer).unwrap();
    let required = json.replace(
        "\"acme/attachments\": \"^1.0\"",
        "\"stancl/virtualcolumn\": \"^1.5\"",
    );
    assert_ne!(
        required, json,
        "bridge-app's composer.json requires acme/attachments"
    );
    std::fs::write(&composer, required).unwrap();
    std::fs::copy(
        cognate_dir().join("crates/cognate-gen/tests/fixtures/tenant-app/app/composer.lock"),
        app.join("composer.lock"),
    )
    .unwrap();
    opts.app_dir = app;
    opts
}

const BRIDGE_CONFIG: &str = "cognate/php/cognate-bridge.php";
const ADAPTER_MANIFEST: &str = "cognate/bridge-adapters.json";

fn written_files(dir: &Path) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    read_tree(dir, dir, &mut files);
    files
}

/// Prove the shared analysis found the call before Go decides whether it can render it.
fn write_go_package_call(opts: &Options, dir: &Path, id: &str, call: &str) {
    let (facts, db) = cognate_gen::load(opts).unwrap();
    let analysis = cognate_gen::analyze(opts, facts, db).unwrap();
    let unit = analysis.report.units.iter().find(|u| u.id == id).unwrap();
    let found = unit
        .bridged
        .iter()
        .any(|b| b.strategy == cognate_gen::report::Bridge::AdapterCall && b.how.contains(call));
    assert!(found, "{id}: expected {call} in the shared analysis");
    let app = cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None));
    cognate_gen::write(&app, &opts.app_dir, dir).unwrap();
}

fn unwired_unit(out: &BTreeMap<String, String>, id: &str) -> serde_json::Value {
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    assert_eq!(report["bridge"]["wired"]["adapter_call"], 0);
    let units = report["units"].as_array().unwrap();
    let unit = units.iter().find(|u| u["id"] == id).unwrap();
    assert_eq!(unit["status"], "partial", "{unit}");
    for entry in unit["bridged"].as_array().into_iter().flatten() {
        assert_ne!(entry["strategy"], "adapter_call");
    }
    assert!(!out.contains_key(ADAPTER_MANIFEST));
    if let Some(config) = out.get(BRIDGE_CONFIG) {
        assert!(!config.contains("Cognate/Adapters/services.php"));
    }
    unit.clone()
}

#[test]
fn an_unrendered_handler_call_needs_no_php_adapter_on_go() {
    let dir = tempfile::tempdir().unwrap();
    let opts = bridge_with_a_checked_trait(dir.path());
    let id = "handler:App\\Http\\Controllers\\OrderController@label";
    let go = dir.path().join("go");
    write_go_package_call(&opts, &go, id, "->attachLabel()");
    let out = written_files(&go);
    let label = "bridge-app with a checked package trait";
    let bad = model_rows(label, &out, &[("Order", "generated", &[])]);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    let unit = unwired_unit(&out, id);
    let gaps = unit["gaps"].as_array().unwrap();
    assert!(gaps.iter().any(|g| g["evidence"] == "PackageCall"));
    assert!(!unit["gaps"].to_string().contains("global scope"));
}

#[test]
fn stale_bridge_files_block_regeneration_before_any_write() {
    let opts = options("campus-app");
    let mut rust = cognate_gen::generate(&opts).unwrap();
    let (facts, db) = cognate_gen::load(&opts).unwrap();
    let analysis = cognate_gen::analyze(&opts, facts, db).unwrap();
    let go = cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None));
    let out = tempfile::tempdir().unwrap();
    let dir = out.path();
    cognate_gen::write(&rust, &opts.app_dir, dir).unwrap();
    let before = written_files(dir);
    assert!(before.contains_key(ADAPTER_MANIFEST));
    assert!(before.contains_key(BRIDGE_CONFIG));
    cognate_gen::write(&rust, &opts.app_dir, dir).unwrap();
    assert!(before == written_files(dir));

    let refused = |app: &cognate_gen::Generated, files: &[&str]| {
        let error = cognate_gen::write(app, &opts.app_dir, dir).unwrap_err();
        let message = error.to_string();
        for path in files {
            assert!(message.contains(path), "{message}");
        }
        assert!(message.contains("--out"), "{message}");
        assert!(before == written_files(dir), "the previous output changed");
    };
    refused(&go, &[ADAPTER_MANIFEST]);
    // The same target can also stop emitting a file after a package change.
    rust.files.retain(|file| file.path != BRIDGE_CONFIG);
    refused(&rust, &[BRIDGE_CONFIG]);
    rust.files.retain(|file| file.path != ADAPTER_MANIFEST);
    refused(&rust, &[ADAPTER_MANIFEST, BRIDGE_CONFIG]);
}

#[test]
fn only_the_target_that_runs_the_campus_command_installs_its_adapter() {
    let opts = options("campus-app");
    let id = "command:campus:open";
    let golden = cognate_dir().join("crates/cognate-gen/tests/golden/campus-app");
    let manifest = std::fs::read_to_string(golden.join(ADAPTER_MANIFEST)).unwrap();
    for [first, second] in [["go", "rust"], ["rust", "go"]] {
        let dir = tempfile::tempdir().unwrap();
        let generate = |target: &str| {
            let path = dir.path().join(target);
            if target == "go" {
                write_go_package_call(&opts, &path, id, "->firstOrCreate()->getKey()");
            } else {
                let rust = cognate_gen::generate(&opts).unwrap();
                assert_eq!(rust.report.bridge.wired["adapter_call"], 1);
                cognate_gen::write(&rust, &opts.app_dir, &path).unwrap();
            }
            written_files(&path)
        };
        let before = generate(first);
        let other = generate(second);
        let after = written_files(&dir.path().join(first));
        assert!(before == after, "{second} changed the {first} output");
        let (go, rust) = if first == "go" {
            (before, other)
        } else {
            (other, before)
        };

        let unit = unwired_unit(&go, id);
        assert!(unit["file"].is_null());
        let gaps = unit["gaps"].as_array().unwrap();
        let reason = gaps.iter().any(|g| {
            g["evidence"]
                .as_str()
                .is_some_and(|s| s.contains("console commands"))
        });
        assert!(reason, "{unit}");
        assert_eq!(rust[ADAPTER_MANIFEST], manifest);
        let require = "require app_path('Cognate/Adapters/services.php')";
        assert!(rust[BRIDGE_CONFIG].contains(require));
    }
}

/// What a Go golden app answers 501 as a whole, read from its source: a function whose body is
/// `return php.NotTranslated()` (a handler, a closure, the stand-in of an unrendered handler or
/// dispatcher), the routes registered to one, the handlers documented as one, and the app's
/// functions the target doesn't write.
fn go_whole(app: &Path, report: &serde_json::Value) -> report_counts::Whole {
    let mut files = BTreeMap::new();
    read_tree(app, app, &mut files);
    let mut whole = report_counts::Whole::default();
    // Go function -> whether its body is a bare 501; PHP label -> its Go function; route label ->
    // the Go function it is registered to.
    let mut bare: BTreeMap<String, bool> = BTreeMap::new();
    let mut doc: BTreeMap<String, String> = BTreeMap::new();
    let mut registered: BTreeMap<String, String> = BTreeMap::new();
    for (path, text) in &files {
        if !path.ends_with(".go") || !(path.starts_with("handlers/") || path.starts_with("routes/"))
        {
            continue;
        }
        let lines: Vec<&str> = text.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            if let Some(name) = line
                .strip_prefix("func ")
                .and_then(|r| r.split_once('('))
                .map(|(n, _)| n)
                .filter(|n| !n.is_empty())
            {
                let stub = lines.get(i + 1) == Some(&"\treturn php.NotTranslated()")
                    && lines.get(i + 2) == Some(&"}");
                bare.insert(name.to_owned(), stub);
            }
            if let Some((name, rest)) = line
                .strip_prefix("// ")
                .and_then(|r| r.split_once(" is PHP's `"))
                && let Some((php, _)) = rest.split_once('`')
            {
                doc.insert(php.to_owned(), name.to_owned());
            }
            if path.starts_with("routes/")
                && let Some(comment) = line.trim_start().strip_prefix("// ")
                && let Some(next) = lines.get(i + 1)
                && let Some((_, after)) = next.split_once("handlers.")
            {
                let name: String = after
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                // `// GET|HEAD a/{b}, a/{c} (dispatcher)`: the routes a line registers; one
                // without methods takes the first one's.
                let labels = comment.split_once(" (").map_or(comment, |(l, _)| l);
                fn methods_of(label: &str) -> Option<&str> {
                    label
                        .split_once(' ')
                        .map(|(m, _)| m)
                        .filter(|m| m.chars().all(|c| c.is_ascii_uppercase() || c == '|'))
                }
                let Some(methods) = methods_of(labels) else {
                    continue;
                };
                for label in labels.split(", ") {
                    let label = match methods_of(label) {
                        Some(_) => label.to_owned(),
                        None => format!("{methods} {label}"),
                    };
                    registered.insert(label, name.clone());
                }
            }
        }
    }
    let is_bare = |name: Option<&String>| name.and_then(|n| bare.get(n)) == Some(&true);
    for (label, name) in &registered {
        if is_bare(Some(name)) {
            whole.routes.insert(format!("route:{label}"));
        }
    }
    for u in report["units"].as_array().unwrap() {
        let id = u["id"].as_str().unwrap();
        match u["kind"].as_str().unwrap() {
            "handler" | "function" => {
                let php = id.split_once(':').map_or("", |(_, p)| p);
                let name = doc.get(php);
                if name.is_none() || is_bare(name) {
                    whole.units.insert(id.to_owned());
                }
            }
            "route" if is_bare(u["details"]["php"].as_str().and_then(|p| doc.get(p))) => {
                whole.routes.insert(id.to_owned());
            }
            _ => {}
        }
    }
    whole
}

#[test]
fn go_report_distinguishes_runtime_checks_from_whole_stubs() {
    use cognate_gen::report::{Kind, Status};

    let stub = "The handler returns 501 before running any checks in the body.";
    let omitted = "This function is omitted. Calls to it cannot be translated.";
    // `tx-app` twice, both with a computed connection of its jobs: once more with a statement in
    // `Checkout::place` that Go doesn't render.
    for (fixture, unrendered) in [
        ("coll-app", false),
        ("errors-app", false),
        ("tenant-app", false),
        ("tx-app", false),
        ("tx-app", true),
    ] {
        let mut options = options(fixture);
        let dir = tempfile::tempdir().unwrap();
        if fixture == "tx-app" {
            let app = dir.path().join("app");
            copy_dir(&options.app_dir, &app);
            computed_jobs_connection(&app);
            options.app_dir = app;
        }
        if unrendered {
            let checkout = options.app_dir.join("app/Services/Checkout.php");
            let text = std::fs::read_to_string(&checkout).unwrap();
            let from = "        return DB::transaction(";
            assert_eq!(text.matches(from).count(), 1, "{text}");
            let edited = text.replace(from, &format!("        $none = null;\n{from}"));
            std::fs::write(&checkout, edited).unwrap();
        }
        let (facts, db) = cognate_gen::load(&options).unwrap();
        let analysis = cognate_gen::analyze(&options, facts, db).unwrap();
        let before: BTreeMap<_, _> = analysis
            .report
            .units
            .iter()
            .map(|u| (u.id.clone(), u.reasons.clone()))
            .collect();
        let target = cognate_go_gen::LaravelGo::new(Some("../../../../../go".to_owned()));
        let generated = cognate_go_gen::render(analysis, &target);
        let units = &generated.report.units;
        let out: BTreeMap<_, _> = generated
            .files
            .into_iter()
            .map(|f| (f.path, f.contents))
            .collect();
        let check = |controller: &str, method: &str, guard: Option<&str>| {
            let php = format!(r"App\Http\Controllers\{controller}@{method}");
            let id = format!("handler:{php}");
            let source = handler_fn(&out, controller, method).unwrap();
            let body = source.split_once(" {\n").unwrap().1;
            let handler = units.iter().find(|u| u.id == id).unwrap();
            let mut reasons = before[&id].clone();
            assert_eq!(reasons.len(), 1, "{php}");
            if let Some(guard) = guard {
                assert!(body.contains(guard), "{php}");
                assert!(!body.contains("return php.NotTranslated()"), "{php}");
            } else {
                assert_eq!(body, "\treturn php.NotTranslated()\n}", "{php}");
                reasons.insert(0, stub.into());
            }
            assert_eq!(handler.status, Status::Partial, "{php}");
            assert_eq!(handler.reasons, reasons, "{php}");
            let methods = u8::from(guard.is_some());
            assert_eq!(handler.details["methods_translated"], methods, "{php}");
            let route = units
                .iter()
                .find(|u| {
                    u.kind == Kind::Route
                        && u.details.get("php").and_then(|v| v.as_str()) == Some(php.as_str())
                })
                .unwrap();
            assert_eq!(route.status, Status::Partial, "{php}");
            assert_eq!(route.details["body"], "stub", "{php}");
            let summary = format!("See `{id}` for the scope of the 501 response.");
            assert_eq!(route.reasons, [summary], "{php}");
        };
        if fixture == "coll-app" {
            check("ShelfController", "store", Some("php.OptDateFromText("));
        }
        if fixture == "errors-app" {
            check(
                "ChronletController",
                "saveJstampText",
                Some("php.OptDateFromText("),
            );
            check(
                "ChronletController",
                "updateJstampText",
                Some("php.OptDateFromText("),
            );
            check("HeirletController", "createAt", Some("php.DateFromText("));
            // A guard prefix the target can't render: the handler doesn't reach it.
            let id = r"handler:App\Http\Controllers\HeirletController@freshNote";
            let source = handler_fn(&out, "HeirletController", "freshNote").unwrap();
            assert!(source.ends_with("{\n\treturn php.NotTranslated()\n}"));
            assert!(before[id][0].starts_with("guard prefix:"));
            let handler = units.iter().find(|u| u.id == id).unwrap();
            let cut = handler.details["cut"].as_str().unwrap();
            let boundary = format!("The analysis stopped at {cut}. No part of this body runs.");
            assert_eq!(handler.reasons, [stub, boundary.as_str()]);
            let time = "TimeletController";
            check(time, "since", Some(r#"php.UncastTimeText("2026-01-02")"#));
            check(time, "sinceGiven", Some("php.UncastTimeText(at)"));
            check(
                time,
                "storeLiteral",
                Some(r#"php.UncastTimeText("2026-01-02 03:04:05")"#),
            );
            check(time, "storeText", Some("php.OptUncastTimeText("));
        }
        if fixture == "tenant-app" {
            check("ShoalController", "store", Some("php.OptUncastTimeText("));
        }
        if fixture == "tx-app" && !unrendered {
            // Its job is refused before the first write, on a queue that pushes before the commit.
            check("OrderController", "store", Some("php.QueueReady("));
        }
        if unrendered {
            check("OrderController", "store", None);
            let id = r"function:App\Services\Checkout::place";
            let function = units.iter().find(|u| u.id == id).unwrap();
            let functions = &out["handlers/app_code.go"];
            assert!(functions.contains("func AppCheckoutReopen("));
            assert!(!functions.contains("func AppCheckoutPlace("));
            assert_eq!(function.status, Status::Partial);
            assert_eq!(function.details["methods_translated"], 0);
            let mut reasons = before[id].clone();
            assert_eq!(reasons.len(), 1);
            reasons.insert(0, omitted.into());
            assert_eq!(function.reasons, reasons);
        }
    }
}

/// Every Go golden report counts what its Go code runs (`crates/cognate-gen/tests/common/
/// report_counts.rs`, the Laravel Rust target's golden tests run the same check): the complete
/// routes are the route units generated, a unit the Go code answers 501 for as a whole is a stub
/// with nothing translated, the summary and the diff coverage count the units, and the coverage
/// totals are the units' own counts.
#[test]
fn every_golden_report_counts_what_its_go_code_runs() {
    let mut bad = Vec::new();
    let (mut routes, mut units) = (0, 0);
    for fixture in FIXTURES {
        let app = root().join("tests/golden").join(fixture);
        let report: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(app.join("cognate/report.json")).unwrap(),
        )
        .unwrap();
        let whole = go_whole(&app, &report);
        routes += whole.routes.len();
        units += whole.units.len();
        bad.extend(report_counts::check(fixture, &report, &whole));
    }
    assert!(
        routes > 0 && units > 0,
        "no route or unit answers 501 as a whole: the source isn't read"
    );
    assert!(
        bad.is_empty(),
        "{} problems:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

/// A services class's unit counts what the Go code runs: its members' own counts
/// (`ir::ServiceModule::member_counts`), less the translated counts of each method the Go code
/// writes as a stub or leaves out (its `a services method` gap).
#[test]
fn every_service_unit_counts_the_go_methods_it_runs() {
    use std::collections::BTreeSet;
    // Each unit's members: (member, (methods, translated, expressions, translated)).
    type Members = BTreeMap<String, Vec<(String, (usize, usize, usize, usize))>>;
    let mut stubbed_units = 0usize;
    let mut bad = Vec::new();
    let mut ladder = None;
    for fixture in FIXTURES {
        let options = options(fixture);
        let (facts, db) = cognate_gen::load(&options).expect("load");
        let analysis = cognate_gen::analyze(&options, facts, db).expect("analyze");
        let mut members = Members::new();
        for m in &analysis.app.services {
            for ((class, member), n) in &m.member_counts {
                members
                    .entry(format!("service:{class}"))
                    .or_default()
                    .push((member.clone(), *n));
            }
        }
        let generated = cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None));
        for u in &generated.report.units {
            if u.kind != cognate_gen::report::Kind::Service {
                continue;
            }
            let stubbed: BTreeSet<String> = u
                .gaps
                .iter()
                .filter_map(|g| {
                    let (_, rest) = g.construct.split_once("a services method (`")?;
                    rest.strip_suffix("`)").map(str::to_owned)
                })
                .collect();
            let mut want = [0usize; 4];
            let mut off = (0usize, 0usize);
            for (member, n) in members.get(&u.id).into_iter().flatten() {
                want[0] += n.0;
                want[2] += n.2;
                if stubbed.contains(member) {
                    off = (off.0 + n.1, off.1 + n.3);
                } else {
                    want[1] += n.1;
                    want[3] += n.3;
                }
            }
            let got = [
                "methods",
                "methods_translated",
                "expressions",
                "expressions_translated",
            ]
            .map(|k| {
                u.details
                    .get(k)
                    .and_then(serde_json::Value::as_u64)
                    .map_or(usize::MAX, |n| n as usize)
            });
            if got != want {
                bad.push(format!(
                    "{fixture}: {} counts {got:?}; its members less the Go stubs {stubbed:?}: {want:?}",
                    u.id
                ));
            }
            if !stubbed.is_empty() {
                stubbed_units += 1;
            }
            if u.id == "service:App\\Services\\Odds\\Ladder" {
                ladder = Some((got, off, stubbed.clone()));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    assert!(
        stubbed_units > 0,
        "no services unit has a method the Go code stubs"
    );
    // services-app's `Ladder::summary()`: translated by the analysis, a stub in the Go code; its
    // method and its expressions come off the unit's translated counts.
    let (got, off, stubbed) = ladder.expect("services-app's Ladder unit");
    assert_eq!(stubbed, BTreeSet::from(["summary".to_owned()]));
    assert_eq!(off.0, 1, "summary() is translated in full by the analysis");
    assert!(off.1 > 0, "summary() has translated expressions");
    assert!(got[1] < got[0] && got[3] < got[2], "Ladder counts {got:?}");
}

/// No route the Go target generates reaches a policy ability (`common/policy_reach.rs`).
#[test]
fn no_generated_go_route_reaches_a_policy_ability() {
    let mut bad = Vec::new();
    for fixture in FIXTURES {
        let options = options(fixture);
        let (facts, _) = cognate_gen::load(&options).expect("load");
        let (facts_a, db) = cognate_gen::load(&options).expect("load");
        let analysis = cognate_gen::analyze(&options, facts_a, db).expect("analyze");
        bad.extend(policy_reach::check_ir(fixture, &facts, &analysis.app));
        let names = policy_reach::policy_names(&analysis.app);
        let generated = cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None));
        let files: BTreeMap<String, String> = generated
            .files
            .iter()
            .map(|f| (f.path.clone(), f.contents.clone()))
            .collect();
        bad.extend(policy_reach::check_code(fixture, &files, &names));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// yard-app: a model's JSON and its JSON columns are PHP's, or the handler answers 501 naming why
/// (`common/model_json.rs`).
#[test]
fn a_model_s_json_is_php_s_or_a_named_501_on_go() {
    let out = outputs("yard-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let bad = model_json::check("go", &report);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// cellar-app: a validated array given to a model and a model's delete() do what PHP does, or the
/// handler answers 501 naming why (`common/model_rows.rs`).
#[test]
fn a_model_s_whole_writes_and_deletes_are_php_s_or_a_named_501_on_go() {
    let out = outputs("cellar-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let bad = model_rows::check("go", &report);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// What is wrong with writes-app's routes of one group of cases (`common/model_writes.rs`), on
/// both Laravel versions.
fn model_writes(group: &str) -> Vec<String> {
    let fixtures = cognate_dir().join("crates/cognate-gen/tests/fixtures");
    let mut bad = Vec::new();
    for (major, version) in [(12, "12.77.0"), (13, "13.48.0")] {
        let dir = tempfile::tempdir().unwrap();
        let mut options = options("writes-app");
        options.php_facts = model_writes::facts(&fixtures, dir.path(), |f| {
            model_writes::laravel(f, version);
        });
        let outputs = outputs_of(&options, false);
        let report = serde_json::from_str(&outputs["cognate/report.json"]).unwrap();
        bad.extend(model_writes::check(&fixtures, group, "go", major, &report));
    }
    bad
}

/// A write stamps the timestamps the model has in PHP and no other: `$timestamps = false` and a
/// null `CREATED_AT` or `UPDATED_AT` stamp none, on the class or its parent.
#[test]
fn a_write_stamps_what_the_model_stamps() {
    let bad = model_writes("stamps");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A write of a model with `$touches` isn't translated: PHP stamps its parents after it.
#[test]
fn a_write_that_touches_parents_is_a_gap() {
    let bad = model_writes("touches");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// `create()`, `update()` and the like keep the keys the model fills and drop the others, as PHP
/// does, in an array the code builds too.
#[test]
fn a_write_fills_what_the_model_fills() {
    let bad = model_writes("fills");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A key is only dropped when nothing in the app can make PHP throw on it or fill it.
#[test]
fn a_key_is_dropped_only_where_php_drops_it() {
    let fixtures = cognate_dir().join("crates/cognate-gen/tests/fixtures");
    let bad = model_writes::check_drops(&fixtures, "go", |facts, app| {
        let mut options = options("writes-app");
        options.php_facts = facts.to_owned();
        options.app_dir = app.to_owned();
        let outputs = outputs_of(&options, false);
        serde_json::from_str(&outputs["cognate/report.json"]).unwrap()
    });
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A listener PHP runs on a write's events keeps the write in PHP, whatever is known of its
/// stamps and keys.
#[test]
fn a_write_whose_event_has_a_listener_is_a_gap() {
    let fixtures = cognate_dir().join("crates/cognate-gen/tests/fixtures");
    let bad = model_writes::check_listeners(&fixtures, "go", |facts| {
        let mut options = options("writes-app");
        options.php_facts = facts.to_owned();
        let outputs = outputs_of(&options, false);
        serde_json::from_str(&outputs["cognate/report.json"]).unwrap()
    });
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// What is wrong with handles-app's routes of one group of cases (`common/objects.rs`).
fn objects(group: &str) -> Vec<String> {
    let outputs = outputs("handles-app");
    let report = serde_json::from_str(&outputs["cognate/report.json"]).unwrap();
    let fixtures = cognate_dir().join("crates/cognate-gen/tests/fixtures");
    objects::check(&fixtures, group, "go", &report)
}

/// An object under a second name (kept by another, returned, put into an array), one of the two
/// changed: PHP shows the change under both.
#[test]
fn an_object_that_changes_is_not_copied() {
    let bad = objects("copies");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// An object changed through another object's property, or given to two places at once.
#[test]
fn an_object_changed_inside_another_is_that_object() {
    let bad = objects("nested");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// An object where its parent class or an interface is declared or asked for.
#[test]
fn an_object_is_one_of_its_parents_objects() {
    let bad = objects("parents");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// `===` and `==` of two objects, and the functions that compare with them.
#[test]
fn two_equal_objects_are_not_one_object() {
    let bad = objects("identity");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// `row` (cognate-gen's `common/stub_reach.rs`) on the Go target, generated from its own copy of
/// herbarium-app: the files and the report.
fn stub_reach_outputs(
    row: &stub_reach::Row,
    reaches: stub_reach::Reaches,
) -> (BTreeMap<String, String>, serde_json::Value) {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    let mut opts = options("herbarium-app");
    copy_tree(&opts.app_dir, &app);
    opts.php_facts = stub_reach::write(&app, &opts.php_facts, row, reaches);
    opts.app_dir = app;
    let out = outputs_of(&opts, false);
    let report = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    (out, report)
}

/// What is wrong with the routes of `rows`: each is complete exactly when what it reaches is
/// translated.
fn stub_reach_rows(rows: &[stub_reach::Row]) -> Vec<String> {
    use stub_reach::Reaches;
    let mut bad = Vec::new();
    for row in rows {
        for (reaches, complete) in [(Reaches::Translated, true), (Reaches::NotTranslated, false)] {
            let (_, report) = stub_reach_outputs(row, reaches);
            bad.extend(stub_reach::check(row, reaches, complete, &report));
        }
    }
    bad
}

/// A service's call of a method that isn't translated, whatever the receiver of the call.
#[test]
fn a_go_route_is_not_complete_when_a_service_call_reaches_an_untranslated_method() {
    let bad = stub_reach_rows(stub_reach::RECEIVERS);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// An enum's method that isn't translated.
#[test]
fn a_go_route_is_not_complete_when_an_enum_method_reaches_an_untranslated_method() {
    let bad = stub_reach_rows(stub_reach::ENUMS);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A handler's own expression over the services' objects (an island).
#[test]
fn a_go_route_is_not_complete_when_a_handler_expression_reaches_an_untranslated_method() {
    let bad = stub_reach_rows(stub_reach::ISLANDS);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A constructor the container runs, translated itself, that calls a method that isn't.
#[test]
fn a_go_route_is_not_complete_when_a_constructor_reaches_an_untranslated_method() {
    let bad = stub_reach_rows(stub_reach::CONSTRUCTORS);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A call on an interface one of whose classes doesn't translate the method.
#[test]
fn a_go_route_is_not_complete_when_an_interface_reaches_an_untranslated_method() {
    let bad = stub_reach_rows(stub_reach::INTERFACES);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Guards: the calls the analysis followed before it read the receivers' types.
#[test]
fn the_calls_followed_by_name_still_count_against_a_go_route() {
    let bad = stub_reach_rows(stub_reach::GUARDS);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A method the analysis translates and the Go target doesn't render answers 501 when it runs,
/// so a route that can reach one isn't complete on Go. Its code is written as before: the handler
/// runs up to that call.
#[test]
fn a_go_route_that_reaches_a_method_go_does_not_render_is_not_complete() {
    let mut bad = Vec::new();
    for row in [
        stub_reach::RECEIVERS,
        stub_reach::ENUMS,
        stub_reach::ISLANDS,
        stub_reach::CONSTRUCTORS,
        stub_reach::INTERFACES,
        stub_reach::GUARDS,
    ]
    .iter()
    .copied()
    .flatten()
    {
        let reaches = stub_reach::Reaches::GoStub;
        let (out, report) = stub_reach_outputs(row, reaches);
        bad.extend(stub_reach::check(row, reaches, false, &report));
        let show = go_func(&out["handlers/taxon_controller.go"], "TaxonControllerShow");
        if show.contains("NotTranslated") || !show.contains("php.JSONResponse(") {
            bad.push(format!("{}: the handler isn't rendered: {show}", row.what));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

type RangeRow = (String, String, String, Vec<String>, Vec<String>);

/// cognate-gen's rows of behaviour PHP changed between minor versions, on tenant-app's
/// `FathomletController` (tests/fixtures/php-range-paths.json, its generate.rs reads them too).
fn php_range_paths() -> Vec<RangeRow> {
    serde_json::from_str(include_str!(
        "../../cognate-gen/tests/fixtures/php-range-paths.json"
    ))
    .unwrap()
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// The marker of a row whose facts were taken with a given PHP: `<range>; facts taken with PHP
/// <version>`.
const FACTS_PHP: &str = "; facts taken with PHP ";

/// tenant-app on the Go target, generated from a copy whose composer.json declares `require.php`
/// = `range` (`""`: the fixture as committed, which declares none; with [`FACTS_PHP`], the copy's
/// facts' `generator.php` is that version), with the copy's path taken out of every file.
fn app_with_php_range(name: &str, range: &str) -> BTreeMap<String, String> {
    let (range, facts_php) = match range.split_once(FACTS_PHP) {
        Some((range, php)) => (range, Some(php)),
        None => (range, None),
    };
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    copy_tree(&options(name).app_dir, &app);
    {
        let path = app.join("composer.json");
        let mut composer: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        composer["require"] = if range.is_empty() {
            serde_json::json!({})
        } else {
            serde_json::json!({ "php": range })
        };
        std::fs::write(&path, serde_json::to_string_pretty(&composer).unwrap()).unwrap();
    }
    let mut opts = options(name);
    if let Some(php) = facts_php {
        let mut facts: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&opts.php_facts).unwrap()).unwrap();
        facts["generator"]["php"] = serde_json::json!(php);
        let path = dir.path().join("php-facts.json");
        std::fs::write(&path, serde_json::to_string_pretty(&facts).unwrap()).unwrap();
        opts.php_facts = path;
    }
    opts.app_dir = app;
    let (facts, db) = cognate_gen::load(&opts).expect("load");
    let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
    let target = cognate_go_gen::LaravelGo::new(Some("../../../../../go".to_owned()));
    let generated = cognate_go_gen::render(analysis, &target);
    let here = dir.path().to_string_lossy().into_owned();
    let mut out: BTreeMap<String, String> = generated
        .files
        .iter()
        .map(|f| (f.path.clone(), f.contents.replace(&here, "<copy>")))
        .collect();
    out.insert(
        "cognate/report.json".to_owned(),
        (serde_json::to_string_pretty(&generated.report).unwrap() + "\n").replace(&here, "<copy>"),
    );
    out
}

fn tenant_with_php_range(range: &str) -> BTreeMap<String, String> {
    app_with_php_range("tenant-app", range)
}

/// The runtime answers for the versions the app's PHP range admits (`php/versions.go`), and for all of 8.3 to
/// 8.6 where the range is missing or admits one that isn't measured; its 501 names the range.
#[test]
fn the_runtime_answers_for_the_versions_of_the_apps_php_range() {
    for (range, versions, why) in [
        ("~8.3.0", "83", "`~8.3.0`"),
        ("^8.4", "84, 85, 86", "`^8.4`"),
        ("^8.3", "83, 84, 85, 86", "`^8.3`"),
        ("^8.2", "83, 84, 85, 86", "`^8.2`"),
        ("", "83, 84, 85, 86", "declares no PHP range"),
    ] {
        let out = app_with_php_range("services-app", range);
        let rules = &out["php/versions.go"];
        assert!(
            rules.contains(&format!("Versions = []int{{{versions}}}")),
            "{range}: {versions}"
        );
        assert!(rules.contains(why), "{range}: {why}");
    }
}

/// An app whose code calls `round()` follows its PHP range (`php_range::ROUNDING`): one rule where
/// every version it admits has it; both rules on a range that admits both, where the report names
/// each call that can stop a request (`details.run_time_guards`) and the unit's status stays; a gap
/// where the range admits a version that isn't measured, or there is no range.
#[test]
fn round_follows_the_apps_declared_php_range() {
    let unit = |out: &BTreeMap<String, String>| -> serde_json::Value {
        let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
        report["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == "service:App\\Services\\Mosaic\\Tray")
            .unwrap()
            .clone()
    };
    let settled = app_with_php_range("services-app", "^8.4");
    for (range, rule) in [
        ("~8.3.0", "appRounding = roundsPHP83\n"),
        ("^8.4", "appRounding = roundsPHP84\n"),
        ("^8.3", "appRounding = roundsBoth\n"),
    ] {
        let out = app_with_php_range("services-app", range);
        assert!(out["phprt/round.go"].contains(rule), "{range}: {rule}");
        let (got, want) = (unit(&out), unit(&settled));
        assert_eq!(got["status"], want["status"], "{range}");
        assert_eq!(got["gaps"], want["gaps"], "{range}");
        let guards = got["details"]["run_time_guards"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if range == "^8.3" {
            assert_eq!(guards.len(), 3, "{guards:?}");
            for g in &guards {
                let text = g.as_str().unwrap();
                for word in [
                    "round() at app/Services/Mosaic/Tray.php:",
                    "`^8.3`",
                    "`~8.3.0` or `^8.4`",
                ] {
                    assert!(text.contains(word), "{word}: {text}");
                }
            }
            assert!(
                out["phprt/round.go"]
                    .contains("the app's PHP range `^8.3` (composer.json require.php) admits both")
            );
        } else {
            assert!(guards.is_empty(), "{range}: {guards:?}");
        }
    }
    for (range, word) in [
        ("^8.2", "PHP 8.2 too, where this isn't measured"),
        ("", "the app declares no PHP range"),
    ] {
        let got = unit(&app_with_php_range("services-app", range));
        let gaps = got["gaps"].to_string();
        assert_eq!(got["status"], "partial", "{range}");
        assert!(
            gaps.contains("round()") && gaps.contains(word),
            "{range}: {gaps}"
        );
    }
    // `number_format()` of a float has a guard, of an int none. A method this target writes as a
    // stub has none either: both classes' calls are in one.
    let out = app_with_php_range("services-app", "^8.3");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let guards = |class: &str| -> Vec<String> {
        let id = format!("service:App\\Services\\{class}");
        let units = report["units"].as_array().unwrap();
        let unit = units.iter().find(|u| u["id"] == id.as_str()).unwrap();
        let calls = unit["details"]["run_time_guards"].as_array();
        let at = |g: &serde_json::Value| g.as_str().unwrap().split(": ").next().unwrap().to_owned();
        calls.into_iter().flatten().map(at).collect()
    };
    assert_eq!(guards("Mosaic\\Tray").len(), 3);
    assert!(guards("Text\\Cleaner").is_empty());
    assert!(guards("Odds\\Ladder").is_empty());
}

/// `php/cognate.go` without the list of the handlers it refuses before any middleware runs.
fn without_early_refusals(src: &str) -> String {
    let from = "\t// No application middleware may write for a handler that cannot run.\n";
    let Some((head, rest)) = src.split_once(from) else {
        return src.to_owned();
    };
    let (_, tail) = rest.split_once("\n\t}\n").unwrap();
    format!("{head}{tail}")
}

/// cognate-gen's `php_version_keyed_sites_follow_the_apps_declared_php_range` on the Go target:
/// a PostgreSQL float column without a cast (text on PHP 8.3, a float from 8.4) and
/// `mb_strtolower()` (final sigma from 8.3) are generated only when every released PHP minor the
/// app's declared range admits behaves the same and the target does what they do; otherwise a
/// 501 names the difference and the range. Facts taken with a PHP minor newer than every listed
/// one make every such use a 501 and the report warns, naming both versions. Nothing else moves
/// under any range.
#[test]
fn php_version_keyed_sites_follow_the_apps_declared_php_range() {
    let rows = php_range_paths();
    assert!(rows.len() > 100, "{} rows", rows.len());
    let keyed: std::collections::BTreeSet<&str> = rows
        .iter()
        .filter(|r| r.2 != "exact")
        .map(|r| r.1.as_str())
        .collect();
    let file = "handlers/fathomlet_controller.go";
    let mut bad: Vec<String> = Vec::new();
    let mut outs: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for (range, method, want, words, absent) in &rows {
        let out = outs
            .entry(range.clone())
            .or_insert_with(|| tenant_with_php_range(range));
        let src = &out[file];
        let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
        let id = format!("handler:App\\Http\\Controllers\\FathomletController@{method}");
        let u = report["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == id.as_str())
            .unwrap_or_else(|| panic!("{id}"));
        let from = format!(
            "func FathomletController{}{}(",
            method[..1].to_uppercase(),
            &method[1..]
        );
        let at = src.find(&from).unwrap_or_else(|| panic!("{from}"));
        let body = &src[at..at + src[at..].find("\n}\n").unwrap()];
        let status = u["status"].as_str().unwrap_or("");
        let stub = body.contains("php.NotTranslated()");
        let gaps: Vec<&serde_json::Value> = u["gaps"].as_array().into_iter().flatten().collect();
        let text = gaps
            .iter()
            .map(|g| {
                format!(
                    "{} | {}",
                    g["construct"].as_str().unwrap_or(""),
                    g["evidence"].as_str().unwrap_or("")
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let missing: Vec<&String> = words
            .iter()
            .filter(|w| !text.contains(w.as_str()))
            .collect();
        let named: Vec<&String> = absent
            .iter()
            .filter(|w| text.contains(w.as_str()))
            .collect();
        let row = format!("`{range}` FathomletController@{method}");
        match want.as_str() {
            "exact" if status != "generated" || stub || !gaps.is_empty() => {
                bad.push(format!("{row}: {status}, want translated: {text}"))
            }
            "501" if status != "partial" || !stub || !missing.is_empty() || !named.is_empty() => {
                bad.push(format!(
                    "{row}: {status}, want a 501 naming {missing:?} and not {named:?}: {text}"
                ))
            }
            _ => {}
        }
    }
    // Nothing else moves.
    let base = &outs[""];
    let base_report: serde_json::Value =
        serde_json::from_str(&base["cognate/report.json"]).unwrap();
    let others = |report: &serde_json::Value| -> BTreeMap<String, String> {
        report["units"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|u| {
                let text = u.to_string();
                !keyed
                    .iter()
                    .any(|m| text.contains(&format!("FathomletController@{m}\"")))
            })
            .map(|u| (u["id"].as_str().unwrap_or("").to_owned(), u.to_string()))
            .collect()
    };
    let base_units = others(&base_report);
    for (range, out) in &outs {
        let paths: Vec<&String> = out.keys().chain(base.keys()).collect();
        for path in paths {
            // The rounding rule is the range's own (`round_follows_the_apps_declared_php_range`).
            if path == file
                || path == "cognate/report.json"
                || path == "phprt/round.go"
                || path == "php/versions.go"
            {
                continue;
            }
            // The handlers refused before middleware are those the range leaves a 501, checked above.
            let same = if path == "php/cognate.go" {
                out.get(path).map(|s| without_early_refusals(s))
                    == base.get(path).map(|s| without_early_refusals(s))
            } else {
                out.get(path) == base.get(path)
            };
            if !same {
                bad.push(format!(
                    "`{range}`: {path} differs from the fixture as committed"
                ));
            }
        }
        let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
        let units = others(&report);
        for (id, unit) in &units {
            if base_units.get(id) != Some(unit) {
                bad.push(format!(
                    "`{range}`: unit {id} differs from the fixture as committed"
                ));
            }
        }
        if units.len() != base_units.len() {
            bad.push(format!(
                "`{range}`: {} other units, {} as committed",
                units.len(),
                base_units.len()
            ));
        }
        let warned = newer_php_warnings(&report);
        match range.split_once(FACTS_PHP) {
            Some((_, php)) if !warned.iter().any(|w| names_both_versions(w, php)) => {
                bad.push(format!(
                    "`{range}`: no warning naming PHP {php} and the newest listed minor: {warned:?}"
                ))
            }
            None if !warned.is_empty() => bad.push(format!("`{range}`: warned {warned:?}")),
            _ => {}
        }
    }
    assert!(
        bad.is_empty(),
        "{} problems over {} rows:\n{}",
        bad.len(),
        rows.len(),
        bad.join("\n")
    );
}

/// php/tests/fixtures/mb-case.json as the runtimes' `mb_strtolower()` tests carry it: its
/// generated texts' seed and count, the FNV-1a 64 of every text (its rows, then its generated
/// rows, each followed by a zero byte), and the FNV-1a 64 of PHP's answer to each, as 16
/// hexadecimal digits.
fn mb_case_digests(path: PathBuf) -> (String, String, String, Vec<String>) {
    let t: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let fnv = |bytes: &[u8], mut h: u64| {
        for b in bytes {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h
    };
    let offset = 0xcbf2_9ce4_8422_2325;
    let generated = t["generated"]["rows"].as_array().unwrap();
    let rows: Vec<&serde_json::Value> = t["rows"]
        .as_array()
        .unwrap()
        .iter()
        .chain(generated)
        .collect();
    let mut texts = offset;
    let mut lower = Vec::new();
    for row in &rows {
        texts = fnv(row[0].as_str().unwrap().as_bytes(), texts);
        texts = fnv(&[0], texts);
        lower.push(format!(
            "{:016x}",
            fnv(row[1].as_str().unwrap().as_bytes(), offset)
        ));
    }
    (
        t["generated"]["seed"].to_string(),
        {
            let count = t["generated"]["count"].as_u64().unwrap();
            assert_eq!(count as usize, generated.len(), "mb-case.json's count");
            count.to_string()
        },
        format!("{texts:016x}"),
        lower,
    )
}

/// The Go runtime's `TestMbStrToLowerLikePHP` (templates/laravel-go/php/php_test.go) rebuilds
/// php/tests/fixtures/mb-case.json's texts (php/tests/fixtures/mb-case-texts.php, which PHP
/// lowered) and checks `MbStrToLower`'s answer to each against PHP's by its FNV-1a 64: its seed,
/// count and digests are the ones computed from mb-case.json itself.
#[test]
fn the_go_runtimes_mb_case_digests_are_phps() {
    let template = include_str!("../templates/laravel-go/php/php_test.go");
    let (seed, count, texts, lower) =
        mb_case_digests(cognate_dir().join("php/tests/fixtures/mb-case.json"));
    let value = |start: &str| -> String {
        let at = template
            .find(start)
            .unwrap_or_else(|| panic!("no `{start}`"))
            + start.len();
        let rest = &template[at..];
        rest[..rest.find('\n').unwrap()]
            .trim_matches('"')
            .to_owned()
    };
    let fix = "copy php/tests/fixtures/mb-case.json's digests into php_test.go";
    assert_eq!(value("\tmbCaseSeed  = "), seed, "{fix}");
    assert_eq!(value("\tmbCaseCount = "), count, "{fix}");
    assert_eq!(value("const mbCaseTextsDigest = "), texts, "{fix}");
    let start = "var mbCaseLowerDigests = []string{";
    let list = &template[template.find(start).expect(start) + start.len()..];
    let got: Vec<&str> = list[..list.find("\n}").unwrap()]
        .split('"')
        .skip(1)
        .step_by(2)
        .collect();
    assert_eq!(got, lower, "{fix}");
}

/// The report's warnings about facts taken with a PHP minor the generator doesn't list.
fn newer_php_warnings(report: &serde_json::Value) -> Vec<String> {
    report["warnings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|w| w.as_str())
        .filter(|w| w.contains("newer than every PHP minor the generator lists"))
        .map(str::to_owned)
        .collect()
}

/// Whether `warning` names the facts' PHP `php` and, in parentheses, the newest listed minor
/// (`... PHP 8.7.0, newer than every PHP minor the generator lists (8.6, last checked ...`).
fn names_both_versions(warning: &str, php: &str) -> bool {
    let head = format!("PHP {php}, newer than every PHP minor the generator lists (");
    let Some((_, rest)) = warning.split_once(&head) else {
        return false;
    };
    let Some((newest, _)) = rest.split_once(", last checked ") else {
        return false;
    };
    newest.split_once('.').is_some_and(|(a, b)| {
        [a, b]
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()))
    })
}

/// The Go runtime's `mb_strtolower()` (templates/laravel-go/php/strings.go) against Unicode's
/// own data, vendored with its version and sources as cognate-gen's
/// tests/fixtures/unicode-special-casing.txt. Its `lowerFull` table holds every code point whose
/// unconditional full lowercase mapping (SpecialCasing.txt) isn't its simple one (UnicodeData.txt),
/// with that mapping, and nothing else; the one condition without a language whose mapping isn't
/// the simple one is Final_Sigma on U+03A3, which `MbStrToLower` lowers to U+03C2 there; and its
/// `caseIgnorableMid` list is the characters whose Word_Break is MidLetter, MidNumLet or
/// Single_Quote, the part of Case_Ignorable a general category doesn't give. mbstring applies no
/// language's mapping (the `lt`, `tr` and `az` lines), so those are left out.
#[test]
fn the_go_runtimes_full_lowercase_is_unicodes() {
    let data = include_str!("../../cognate-gen/tests/fixtures/unicode-special-casing.txt");
    let source = include_str!("../templates/laravel-go/php/strings.go");
    let code = |s: &str| u32::from_str_radix(s.trim(), 16).unwrap();
    let mut simple: BTreeMap<u32, u32> = BTreeMap::new();
    let mut unconditional: Vec<(u32, Vec<u32>)> = Vec::new();
    let mut conditional: Vec<(u32, Vec<u32>, String)> = Vec::new();
    let mut mid: Vec<u32> = Vec::new();
    for line in data.lines() {
        if let Some(rest) = line.strip_prefix("simple: ") {
            let (c, lower) = rest.split_once(';').unwrap();
            let lower = lower.trim();
            let lower = if lower.is_empty() {
                code(c)
            } else {
                code(lower)
            };
            simple.insert(code(c), lower);
        } else if let Some(rest) = line.strip_prefix("special: ") {
            let fields: Vec<&str> = rest
                .split('#')
                .next()
                .unwrap()
                .split(';')
                .map(str::trim)
                .collect();
            let lower: Vec<u32> = fields[1].split_whitespace().map(code).collect();
            let conditions = fields.get(4).copied().unwrap_or("");
            if conditions.is_empty() {
                unconditional.push((code(fields[0]), lower));
            } else if conditions
                .split_whitespace()
                .all(|c| c.starts_with(|ch: char| ch.is_ascii_uppercase()))
            {
                conditional.push((code(fields[0]), lower, conditions.to_owned()));
            }
        } else if let Some(rest) = line.strip_prefix("wordbreak: ") {
            mid.push(code(rest.split(';').next().unwrap()));
        }
    }
    assert!(unconditional.len() > 100, "{} lines", unconditional.len());
    let differs = |c: u32, lower: &[u32]| lower != [simple[&c]];
    let want: BTreeMap<u32, Vec<u32>> = unconditional
        .into_iter()
        .filter(|(c, lower)| differs(*c, lower.as_slice()))
        .collect();
    let want_conditional: Vec<(u32, Vec<u32>, String)> = conditional
        .into_iter()
        .filter(|(c, lower, _)| differs(*c, lower.as_slice()))
        .collect();
    assert_eq!(
        want_conditional,
        vec![(0x03A3, vec![0x03C2], "Final_Sigma".to_owned())],
        "a condition without a language besides Final_Sigma: the Go runtime must apply it"
    );
    mid.sort_unstable();
    assert_eq!(mid.len(), 17, "{mid:X?}");

    let block = |start: &str| -> &str {
        let at = source
            .find(start)
            .unwrap_or_else(|| panic!("strings.go has no `{start}`"));
        let rest = &source[at + start.len()..];
        &rest[..rest.find("\n}\n").unwrap()]
    };
    let hex = |s: &str| u32::from_str_radix(s, 16).unwrap();
    let mut got: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for line in block("var lowerFull = map[rune]string{").lines() {
        let line = line.trim().trim_end_matches(',');
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        let (c, lower) = line.split_once(':').unwrap();
        let lower: Vec<u32> = lower
            .trim()
            .trim_matches('"')
            .split("\\u")
            .filter(|s| !s.is_empty())
            .map(hex)
            .collect();
        got.insert(hex(c.trim().trim_start_matches("0x")), lower);
    }
    assert_eq!(
        got, want,
        "lowerFull isn't Unicode's full lowercase differences"
    );

    // upperFull: every code point whose unconditional full uppercase mapping is more than one
    // code point. No other line of SpecialCasing.txt has an uppercase mapping of its own, but
    // U+0130's, which is itself.
    let want_upper: BTreeMap<u32, Vec<u32>> = data
        .lines()
        .filter_map(|line| line.strip_prefix("special: "))
        .map(|rest| rest.split('#').next().unwrap().split(';').map(str::trim))
        .map(Iterator::collect::<Vec<&str>>)
        .filter(|fields| fields.get(4).is_none_or(|c| c.is_empty()))
        .map(|fields| {
            let upper: Vec<u32> = fields[3].split_whitespace().map(code).collect();
            (code(fields[0]), upper)
        })
        .filter(|(c, upper)| upper != &[*c])
        .collect();
    assert!(want_upper.values().all(|upper| upper.len() > 1));
    let got_upper: BTreeMap<u32, Vec<u32>> = block("var upperFull = map[rune]string{")
        .lines()
        .filter_map(|line| line.trim().trim_end_matches(',').split_once(':'))
        .map(|(c, upper)| {
            let upper = upper.trim().trim_matches('"').split("\\u");
            (
                hex(c.trim().trim_start_matches("0x")),
                upper.filter(|s| !s.is_empty()).map(hex).collect(),
            )
        })
        .collect();
    assert_eq!(
        got_upper, want_upper,
        "upperFull isn't Unicode's full uppercase differences"
    );
    let mut got_mid: Vec<u32> = block("var caseIgnorableMid = []rune{")
        .split(|ch: char| ch == ',' || ch.is_whitespace())
        .filter_map(|s| s.strip_prefix("0x"))
        .map(hex)
        .collect();
    got_mid.sort_unstable();
    assert_eq!(
        got_mid, mid,
        "caseIgnorableMid isn't Word_Break's mid characters"
    );
    let lower = block("func mbStrToLowerChunk(");
    assert!(
        lower.contains("0x03A3") && lower.contains("0x03C2"),
        "mbStrToLowerChunk doesn't apply Final_Sigma to U+03A3"
    );
}

/// The Go runtime's text case table (php/case_test.go's textCaseTable) is the shared one PHP
/// wrote (php/tests/fixtures/text-case.json's `answers`).
#[test]
fn the_go_runtimes_text_case_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-go/php/case_test.go");
    let copy = template
        .split_once("const textCaseTable = `")
        .and_then(|(_, rest)| rest.split_once('`'))
        .expect("textCaseTable")
        .0;
    let copy: serde_json::Value = serde_json::from_str(copy).unwrap();
    let path = cognate_dir().join("php/tests/fixtures/text-case.json");
    let table: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert!(table["answers"]["13"]["names"].as_array().unwrap().len() > 20);
    assert_eq!(
        copy, table["answers"],
        "copy php/tests/fixtures/text-case.json's answers into case_test.go"
    );
}

/// The Go runtime's float table (php/php_test.go's floatAnswers: the float, json_encode's number,
/// the precision-14 text) is the shared one PHP wrote (php/tests/fixtures/float-answers.json's
/// `values`).
#[test]
fn the_go_runtimes_float_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-go/php/php_test.go");
    let from = "\texact, json, text string\n}{\n";
    let start = template.find(from).expect("floatAnswers") + from.len();
    let rows: Vec<&str> = template[start..start + template[start..].find("\n}").unwrap()]
        .lines()
        .collect();
    let path = cognate_dir().join("php/tests/fixtures/float-answers.json");
    let table: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let shared: Vec<String> = table["values"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            let json = r["cells"]["json"]["body"].as_str().map_or("", |b| {
                b.strip_prefix("{\"v\":")
                    .and_then(|b| b.strip_suffix('}'))
                    .unwrap()
            });
            format!(
                "\t{{{}, {}, {}}},",
                go_literal(r["exact"].as_str().unwrap()),
                go_literal(json),
                go_literal(r["cells"]["plain"]["body"].as_str().unwrap())
            )
        })
        .collect();
    assert_eq!(shared.len(), 47);
    assert_eq!(
        rows, shared,
        "copy php/tests/fixtures/float-answers.json into php_test.go"
    );
    let path = cognate_dir().join("php/tests/fixtures/float-writes.json");
    let writes: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    for driver in ["pgsql", "sqlite"] {
        let cases: Vec<_> = writes["values"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["driver"] == driver)
            .collect();
        assert_eq!(cases.len(), shared.len());
        for (i, case) in cases.iter().enumerate() {
            let answer = &table["values"][i];
            assert_eq!(case["exact"], answer["exact"], "{driver} row {i}");
            assert_eq!(
                case["bound"], answer["cells"]["plain"]["body"],
                "{driver} row {i}"
            );
        }
    }
}

/// One float writer per context, as PHP has: (fixture, controller, method, what the handler's
/// generated function has, what it hasn't). Text: a float a handler returns, casts to a string or
/// interpolates is `php.FloatString` (PHP's `(string)` at precision 14, reached through `php.Str` or
/// `phprt.ToStr`; a `|` in a token: any one of its parts), and a scalar a handler returns
/// (a float, an int, a bool, null, json_encode()'s string) is answered as text/html with PHP's
/// text of it, as `Router::toResponse` does. DB parameter: a float written or filtered on is
/// bound as PHP's text of it (`php.FloatParam`), which the database parses by the column's type,
/// as it does Laravel's binding.
type FloatWriterPath = (
    &'static str,
    &'static str,
    &'static str,
    &'static [&'static str],
    &'static [&'static str],
);

const FLOAT_WRITER_PATHS: &[FloatWriterPath] = &[
    (
        "tenant-app",
        "FathomletController",
        "castReturn",
        &["php.HTMLResponse(", "php.Str(|phprt.ToStr("],
        &["php.JSONResponse("],
    ),
    (
        "tenant-app",
        "FathomletController",
        "castText",
        &["php.HTMLResponse(", "php.Str(|phprt.ToStr("],
        &["php.JSONResponse("],
    ),
    (
        "tenant-app",
        "FathomletController",
        "castWords",
        &["php.HTMLResponse(", "php.Str(|phprt.ToStr("],
        &["php.JSONResponse("],
    ),
    (
        "tenant-app",
        "FathomletController",
        "castEncoded",
        &["php.HTMLResponse("],
        &["php.JSONResponse("],
    ),
    (
        "tenant-app",
        "FathomletController",
        "intReturn",
        &["php.HTMLResponse("],
        &["php.JSONResponse("],
    ),
    (
        "tenant-app",
        "FathomletController",
        "trueReturn",
        &["php.HTMLResponse("],
        &["php.JSONResponse("],
    ),
    (
        "tenant-app",
        "FathomletController",
        "falseReturn",
        &["php.HTMLResponse("],
        &["php.JSONResponse("],
    ),
    (
        "tenant-app",
        "FathomletController",
        "nullReturn",
        &["php.HTMLResponse("],
        &["php.JSONResponse("],
    ),
    (
        "tenant-app",
        "FathomletController",
        "store",
        &["php.FloatParam("],
        &["php.Ptr(float64(1.5))"],
    ),
    (
        "tenant-app",
        "FathomletController",
        "since",
        &["php.FloatParam("],
        &["\"=\", float64(1.5)"],
    ),
    (
        "tenant-app",
        "GaugeController",
        "storePitch",
        &["php.FloatParam("],
        &["php.Ptr(float64(1.5))"],
    ),
    (
        "errors-app",
        "ChronletController",
        "qrateCount",
        &["php.FloatParam("],
        &["\"=\", float64(1.5)"],
    ),
];

/// The 501s of a float PHP writes or reads in a way the target doesn't model exactly, named by
/// what PHP does.
const FLOAT_REAL_GAP: &str = "PHP reads real through PostgreSQL's float4 text";
const FLOAT_JSON_GAP: &str = "PHP's json_encode throws on NAN/INF: the PHP answer is a 500";

/// tenant-app's routes with a 501 of a float: a write and a filter on a PostgreSQL `real`
/// column. `Plumb`'s `float` cast on a `numeric(8,2)` column stays exact here (the column's text
/// parsed as PHP's `(float)` does).
const FLOAT_GAP_PATHS: &[(&str, &str, &str, &[&str])] = &[
    (
        "FathomletController",
        "storeReal",
        "501",
        &[FLOAT_REAL_GAP, "`fathomlets.freal`"],
    ),
    (
        "FathomletController",
        "realCount",
        "501",
        &[FLOAT_REAL_GAP, "`fathomlets.freal`"],
    ),
    ("PlumbController", "show", "exact", &[]),
    ("PlumbController", "depth", "exact", &[]),
    ("FathomletController", "readCast", "exact", &[]),
    (
        "FathomletController",
        "readDouble",
        "501",
        &["declares no PHP range"],
    ),
    ("FathomletController", "castView", "exact", &[]),
    ("FathomletController", "castModelView", "exact", &[]),
];

#[test]
fn only_sqlite_models_mark_their_float_casts_for_read_checks() {
    let sqlite = outputs("errors-app");
    let pg = outputs("tenant-app");
    let tag = r#"cognate:"sqlite_float""#;
    assert!(sqlite["models/chronlet.go"].contains(&format!("`db:\"qrate\" {tag}`")));
    assert!(!pg["models/fathomlet.go"].contains("sqlite_float"));
    assert!(!pg["models/plumb.go"].contains(tag));
}

/// Every app's JSON writer answers 501 for a NAN or INF, where PHP's json_encode throws (the
/// finite floats it writes are already json_encode's: the runtime's float table), and its php
/// package has the DB parameter writer.
#[test]
fn every_go_json_answer_refuses_nan_and_inf_like_php() {
    let mut bad = Vec::new();
    for fixture in FIXTURES {
        let out = outputs(fixture);
        if !out
            .get("php/json.go")
            .is_some_and(|t| t.contains(FLOAT_JSON_GAP))
        {
            bad.push(format!("{fixture}/php/json.go: no {FLOAT_JSON_GAP:?}"));
        }
        if !out
            .iter()
            .any(|(p, t)| p.starts_with("php/") && t.contains("func FloatParam("))
        {
            bad.push(format!("{fixture}: no php.FloatParam"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn scalar_returns_use_php_text_and_encode_only_once_on_go() {
    let out = outputs("tenant-app");
    let handler = |method| handler_fn(&out, "FathomletController", method).unwrap();
    assert!(handler("castReturn").contains("php.HTMLResponse(php.Str(php.OptJSON(row.Fcast))"));
    let encoded = handler("castEncoded");
    assert_eq!(encoded.matches("phprt.JsonEncode(").count(), 1);
    assert!(encoded.contains("php.HTMLResponse(php.JSONText(phprt.ToJSON("));
    assert!(!encoded.contains("php.JSONResponse("));
    assert!(handler("trueReturn").contains("php.HTMLResponse(php.JSONText(true), 200)"));
    assert!(handler("falseReturn").contains("php.HTMLResponse(php.JSONText(false), 200)"));
    assert!(handler("readCast").contains("php.JSONResponse(php.Object{"));
}

/// The text and DB-parameter writers on every route of `FLOAT_WRITER_PATHS`, the 501s of
/// `FLOAT_GAP_PATHS`, and translate-app's health page, whose milliseconds are PHP's text of
/// `round()` (`php.Str`).
#[test]
fn every_float_reaches_text_and_the_database_through_phps_writer_on_go() {
    let mut bad = Vec::new();
    let mut by_fixture: BTreeMap<&str, BTreeMap<String, String>> = BTreeMap::new();
    for &(fixture, controller, method, has, hasnt) in FLOAT_WRITER_PATHS {
        let out = by_fixture
            .entry(fixture)
            .or_insert_with(|| outputs(fixture));
        let Some(body) = handler_fn(out, controller, method) else {
            bad.push(format!("{fixture} {controller}@{method}: no handler"));
            continue;
        };
        for w in has {
            if !w.split('|').any(|one| body.contains(one)) {
                bad.push(format!("{fixture} {controller}@{method}: no {w:?}"));
            }
        }
        for w in hasnt {
            if body.contains(w) {
                bad.push(format!("{fixture} {controller}@{method}: {w:?}"));
            }
        }
    }
    let tenant = by_fixture
        .entry("tenant-app")
        .or_insert_with(|| outputs("tenant-app"));
    let report: serde_json::Value = serde_json::from_str(&tenant["cognate/report.json"]).unwrap();
    bad.extend(cast_path_rows(&report, FLOAT_GAP_PATHS));
    let health = &outputs("translate-app")["handlers/health.go"];
    if health.contains("FormatFloat(math.Round(") || !health.contains("php.Str(math.Round(") {
        bad.push("translate-app health.go: the milliseconds aren't `php.Str`".to_owned());
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// tenant-app's handlers rewritten to use the query builder on `fathomlets.freal`, a PostgreSQL
/// `real` column: (method, the line replaced, the builder use put in its place). A literal table
/// and column, and a table and a row that aren't literals.
const BUILDER_REAL_USES: &[(&str, &str, &str)] = &[
    (
        "realCount",
        "return ['count' => Fathomlet::query()->where('freal', 1.5)->count()];",
        "return ['count' => DB::table('fathomlets')->where('freal', 1.5)->count()];",
    ),
    (
        "storeReal",
        "Fathomlet::create(['fname' => 'made', 'freal' => 1.5]);",
        "$t = 'fathomlets';\n        $row = ['fname' => 'made', 'freal' => 1.5];\n        DB::table($t)->insert($row);",
    ),
];

/// A builder use on a PG real column must not translate without the real-column rule. The
/// query builder (`DB::table()`) isn't translated, so each use answers 501 by non-translation;
/// a translation of it has to give real/float4 columns the real-column rule (the gaps a model's
/// real column gets) first, or this test fails. tenant-app with `realCount` and `storeReal`
/// rewritten to `BUILDER_REAL_USES`: each answers 501, for any reason, with a gap on the
/// builder's line.
#[test]
fn a_builder_use_on_a_postgres_real_column_stays_501_until_it_has_the_real_column_rule_on_go() {
    let mut opts = options("tenant-app");
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    copy_tree(&opts.app_dir, &app);
    let file = app.join("app/Http/Controllers/FathomletController.php");
    let mut php = std::fs::read_to_string(&file).unwrap();
    let import = "use App\\Models\\Fathomlet;\n";
    assert_eq!(php.matches(import).count(), 1, "{import}");
    php = php.replacen(
        import,
        &format!("{import}use Illuminate\\Support\\Facades\\DB;\n"),
        1,
    );
    for (method, from, to) in BUILDER_REAL_USES {
        assert_eq!(php.matches(from).count(), 1, "{method}: {from}");
        php = php.replacen(from, to, 1);
    }
    std::fs::write(&file, &php).unwrap();
    opts.app_dir = app;
    let (facts, db) = cognate_gen::load(&opts).expect("load");
    let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
    let target = cognate_go_gen::LaravelGo::new(Some("../../../../../go".to_owned()));
    let generated = cognate_go_gen::render(analysis, &target);
    let report = serde_json::to_value(&generated.report).unwrap();
    let out: BTreeMap<String, String> = generated
        .files
        .iter()
        .map(|f| (f.path.clone(), f.contents.clone()))
        .collect();
    let mut bad = Vec::new();
    for (method, _, to) in BUILDER_REAL_USES {
        let builder = to
            .lines()
            .find(|l| l.contains("DB::table("))
            .unwrap()
            .trim();
        let line = php.lines().position(|l| l.trim() == builder).unwrap() + 1;
        let at = format!("FathomletController.php:{line}");
        let id = format!("handler:App\\Http\\Controllers\\FathomletController@{method}");
        let Some(unit) = report["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == id.as_str())
        else {
            bad.push(format!("{method}: no unit"));
            continue;
        };
        let gaps: Vec<&serde_json::Value> = unit["gaps"].as_array().into_iter().flatten().collect();
        let stub = handler_fn(&out, "FathomletController", method)
            .is_some_and(|b| b.contains("php.NotTranslated()"));
        let on_line = gaps
            .iter()
            .any(|g| g["location"].as_str().is_some_and(|l| l.ends_with(&at)));
        if unit["status"] != "partial" || !stub || !on_line {
            bad.push(format!(
                "{method}: {} (501 stub: {stub}), want a 501 with a gap at {at}: {}",
                unit["status"],
                serde_json::to_string(&gaps).unwrap()
            ));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A model's reads and writes are translated only when every listener PHP runs on its events is
/// known and translated (`common/model_events.rs`).
#[test]
fn a_model_is_translated_only_with_every_listener_of_its_events() {
    let mut wrong = Vec::new();
    for row in model_events::rows() {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = options("coll-app");
        let fixture = opts.php_facts.parent().unwrap().to_owned();
        (opts.app_dir, opts.php_facts) = model_events::write(&row, &fixture, dir.path());
        let report = outputs_of(&opts, false)["cognate/report.json"].clone();
        wrong.extend(model_events::wrong(&row, &report));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// An app file the parser can't read in full is never translated from what is left of it: its
/// routes answer 501 and the report names the file and the line, and where the file reaches the
/// rest of the app, so does everything else.
#[test]
fn nothing_is_translated_from_a_file_that_does_not_parse() {
    for case in unparsed_files::CASES {
        let mut opts = options("translate-app");
        let dir = tempfile::tempdir().unwrap();
        opts.app_dir = case.write(&opts.app_dir, dir.path());
        // On the generators' own stack, as the command runs: one case nests past the parser's limit.
        let generated = cognate_gen::own_stack::run(|| {
            let (facts, db) = cognate_gen::load(&opts).expect("load");
            let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
            cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None))
        })
        .unwrap();
        case.check(
            &generated,
            "handlers/post_controller.go",
            "return php.NotTranslated()",
            "php.JSONResponse(",
        );
    }
}

/// A broken file that isn't the running app's code (a test, a package) changes nothing.
#[test]
fn a_broken_file_outside_the_running_app_changes_nothing() {
    let mut opts = options("translate-app");
    let expected = outputs_of(&opts, false);
    let dir = tempfile::tempdir().unwrap();
    opts.app_dir = unparsed_files::copy(&opts.app_dir, dir.path(), unparsed_files::write_unrelated);
    let difference = unparsed_files::first_difference(&expected, &outputs_of(&opts, false));
    assert!(difference.is_none(), "{difference:?}");
}

/// Sanctum's tokens and `Hash::` are the generated app's own with the defaults only.
#[test]
fn an_api_token_is_issued_read_and_ended() {
    let opts = options("diff-app");
    let SchemaSource::File(schema) = &opts.schema else {
        panic!("the fixture's schema is a file");
    };
    let generate = |app: &std::path::Path, facts: &std::path::Path, schema: &std::path::Path| {
        let mut opts = options("diff-app");
        (opts.app_dir, opts.php_facts) = (app.to_owned(), facts.to_owned());
        opts.schema = SchemaSource::File(schema.to_owned());
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None))
    };
    api_tokens::check(&generate, &opts.app_dir, &opts.php_facts, schema);
}

/// A model with local scopes stays in PHP when a global scope reaches it too.
#[test]
fn a_global_scope_keeps_a_models_local_scopes_in_php_on_go() {
    let opts = options("routes-app");
    let generate = |app: &std::path::Path, facts: &std::path::Path| {
        let mut opts = options("routes-app");
        (opts.app_dir, opts.php_facts) = (app.to_owned(), facts.to_owned());
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None))
    };
    scope_guard::check(
        &generate,
        &opts.app_dir,
        &opts.php_facts,
        "models/parcel.go",
    );
}

/// An API resource shows an enum column as its case's value.
#[test]
fn an_api_resource_shows_an_enums_value() {
    let opts = options("routes-app");
    let generate = |app: &std::path::Path, facts: &std::path::Path| {
        let mut opts = options("routes-app");
        (opts.app_dir, opts.php_facts) = (app.to_owned(), facts.to_owned());
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None))
    };
    enum_json::check(&generate, &opts.app_dir, &opts.php_facts);
}

/// The framework's and Sanctum's own routes leave the app without a bridge where the generated app
/// answers them, and go to PHP where it can't prove the answer.
#[test]
fn the_routes_laravel_registers_need_no_php_app() {
    let opts = options("tx-app");
    let generate = |app: &std::path::Path, facts: &std::path::Path| {
        let mut opts = options("tx-app");
        (opts.app_dir, opts.php_facts) = (app.to_owned(), facts.to_owned());
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None))
    };
    framework_routes::check(
        &generate,
        &opts.app_dir,
        &opts.php_facts,
        "bridgeapp/bridge.go",
    );
}

/// The logged-in user, `Auth::attempt()`, `login()` and `logout()` are the framework's own where the
/// app keeps the session, and named in the report where they can't be.
#[test]
fn a_handler_reads_the_user_and_logs_in_and_out() {
    let opts = options("diff-app");
    let generate = |app: &std::path::Path, facts: &std::path::Path| {
        let mut opts = options("diff-app");
        (opts.app_dir, opts.php_facts) = (app.to_owned(), facts.to_owned());
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None))
    };
    login::check(&generate, &opts.app_dir, &opts.php_facts);
    login::check_uploads(&generate, &opts.app_dir, &opts.php_facts);
    login::check_writes(&generate, &opts.app_dir, &opts.php_facts);
}

/// PHP prints the token its session has after the action; the bridge has the one before it.
#[test]
fn a_page_with_the_token_the_request_changed_answers_501() {
    let opts = options("diff-app");
    let generate = |app: &std::path::Path, facts: &std::path::Path| {
        let mut opts = options("diff-app");
        (opts.app_dir, opts.php_facts) = (app.to_owned(), facts.to_owned());
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None))
    };
    page_token::check(&generate, &opts.app_dir, &opts.php_facts);
}

/// A form request is the `authorize()` and `validate()` its class says, and named in the report where
/// the class does more.
#[test]
fn a_form_request_validates_before_its_handler() {
    let opts = options("diff-app");
    let generate = |app: &std::path::Path, facts: &std::path::Path| {
        let mut opts = options("diff-app");
        (opts.app_dir, opts.php_facts) = (app.to_owned(), facts.to_owned());
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None))
    };
    form_requests::check(&generate, &opts.app_dir, &opts.php_facts);
}

#[test]
fn a_model_s_json_has_its_relations_in_load_order() {
    let opts = options("routes-app");
    let generate = |app: &std::path::Path, facts: &std::path::Path| {
        let mut opts = options("routes-app");
        (opts.app_dir, opts.php_facts) = (app.to_owned(), facts.to_owned());
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None))
    };
    load_order::check(&generate, &opts.app_dir, &opts.php_facts);
}

#[test]
fn a_load_with_a_condition_answers_as_php_or_not_at_all() {
    let opts = options("routes-app");
    let generate = |app: &std::path::Path, facts: &std::path::Path| {
        let mut opts = options("routes-app");
        (opts.app_dir, opts.php_facts) = (app.to_owned(), facts.to_owned());
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None))
    };
    load_shapes::check(&generate, &opts.app_dir, &opts.php_facts);
}

/// Generates tx-app from the facts as they are and as each case changes them, and checks the two.
fn check_middleware(
    cases: &[route_middleware::Case],
    also: fn(&route_middleware::Case, &cognate_gen::Generated),
) {
    let generate = |opts: &Options| {
        let (facts, db) = cognate_gen::load(opts).expect("load");
        let analysis = cognate_gen::analyze(opts, facts, db).expect("analyze");
        cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None))
    };
    let target = route_middleware::Target {
        routes: "routes/api.go",
        line: "route.Get(\"/orders/queue\"",
        refuses: |r| r.contains("php.FailClosed"),
        applies: |role| format!("handlers.MiddlewareEnsureRole(\"{role}\")"),
    };
    for case in cases {
        let mut opts = options("tx-app");
        let dir = tempfile::tempdir().unwrap();
        let (app, plain, changed) = case.write(&opts.app_dir, &opts.php_facts, dir.path());
        (opts.app_dir, opts.php_facts) = (app, plain);
        let plain = generate(&opts);
        opts.php_facts = changed;
        let got = generate(&opts);
        case.check(&got, &plain, &target);
        also(case, &got);
    }
}

/// A middleware the route doesn't name (its group's, a global one, an alias's class here) is
/// applied as PHP does or the route answers 501 and the report names it, never left out.
#[test]
fn a_middleware_the_route_does_not_name_is_applied_or_refused() {
    check_middleware(route_middleware::CASES, route_middleware::skipped_is_named);
}

#[test]
fn authenticate_session_stops_web_routes_in_both_session_modes() {
    route_middleware::authenticate_session(
        options,
        |opts| {
            let (facts, db) = cognate_gen::load(opts).unwrap();
            let analysis = cognate_gen::analyze(opts, facts, db).unwrap();
            cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None))
        },
        "routes/web.go",
        "php.FailClosed",
    );
}

/// What PHP runs before the `web` group's own middleware starts the generated `web` stack.
#[test]
fn a_middleware_before_the_web_group_starts_it() {
    let opts = options("tx-app");
    let generate = |app: &std::path::Path, facts: &std::path::Path| {
        let mut opts = options("tx-app");
        (opts.app_dir, opts.php_facts) = (app.to_owned(), facts.to_owned());
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None))
    };
    route_middleware::WebFirst {
        generate: &generate,
        routes: "routes/web.go",
        group: "bootstrap/app.go",
        line: "route.Get(\"/api/orders/queue\"",
        prepended: "m.Web.Prepend(handlers.MiddlewareEnsureRole(\"manager\"))",
    }
    .check(&opts.app_dir, &opts.php_facts);
}

/// A route's missing model is a 404 before the middleware PHP runs after `SubstituteBindings`.
#[test]
fn a_missing_model_answers_before_the_middleware_after_the_bindings() {
    let opts = options("tx-app");
    let generate = |app: &std::path::Path, facts: &std::path::Path| {
        let mut opts = options("tx-app");
        (opts.app_dir, opts.php_facts) = (app.to_owned(), facts.to_owned());
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None))
    };
    route_middleware::BindsFirst {
        generate: &generate,
        routes: "routes/api.go",
        line: "route.Get(\"/orders/{order}/parent\"",
        bind: "handlers.MiddlewareBindOrder",
        role: "handlers.MiddlewareEnsureRole(\"manager\")",
        file: "handlers/middleware.go",
        lookup: [
            "r.PathValue(\"order\")",
            "php.QueryFirstOrMissing(r, model.Query[models.Order]().Where(\"id\", \"=\", ",
        ],
    }
    .check(&opts.app_dir, &opts.php_facts);
}

/// A package's global middleware whose source was read is left out and reported, and Filament's
/// has its check on the `web` routes; with another source every route answers 501.
#[test]
fn a_read_package_middleware_is_left_out_and_another_version_refused() {
    let target = package_middleware::Target {
        files: &["php/inertia.go", "php/inertia_test.go"],
        web_files: &[
            "php/filament_notifications.go",
            "php/filament_notifications_test.go",
        ],
        registers: "bootstrap/app.go",
        lines: [
            "m.Global.Append(php.InertiaGetOnRedirect)",
            "m.Web.Prepend(php.FilamentNotifications)",
        ],
    };
    for (fixture, web) in [("tx-app", false), ("bridge-app", true)] {
        let opts = options(fixture);
        package_middleware::check(
            &opts.app_dir,
            &opts.php_facts,
            web,
            &target,
            &|app, facts| {
                let mut opts = options(fixture);
                (opts.app_dir, opts.php_facts) = (app, facts);
                let (facts, db) = cognate_gen::load(&opts).expect("load");
                let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
                cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None))
            },
        );
    }
}

/// What `defer()` queues runs in PHP after the answer, and Inertia's `EnsureDeferredCallbacksRun`
/// decides whether: no handler that queues it is translated.
#[test]
fn a_handler_that_defers_is_not_translated() {
    let opts = options("tx-app");
    package_middleware::check_defers(&opts.app_dir, &opts.php_facts, &|app, facts| {
        let mut opts = options("tx-app");
        (opts.app_dir, opts.php_facts) = (app, facts);
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None))
    });
}

#[test]
fn installed_package_versions_guard_model_queries() {
    let opts = options("tenant-app");
    package_middleware::check_versions(&opts.app_dir, &opts.php_facts, &|app, facts| {
        let mut opts = options("tenant-app");
        (opts.app_dir, opts.php_facts) = (app, facts);
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None))
    });
}

/// A job PHP would run after the answer, or send to the first connection that takes it, isn't
/// sent another way: its handler is a stub.
#[test]
fn a_job_on_a_deferred_queue_is_not_translated() {
    let app = options("tx-app").app_dir;
    queue_drivers::check(&app, &|app| {
        let mut opts = options("tx-app");
        opts.app_dir = app;
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None))
    });
}

/// A job sent in a transaction is part of it, or isn't, by the connection its table is on.
#[test]
fn a_job_in_a_transaction_needs_the_connection_of_its_table() {
    let app = options("tx-app").app_dir;
    queue_drivers::check_inside(&app, &|app| {
        let mut opts = options("tx-app");
        opts.app_dir = app;
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None))
    });
}

/// A route that runs PHP's rate limiter, on its own or through a group or the global middleware,
/// answers 501 and the report says why. The other routes stay as they are.
#[test]
fn a_throttled_route_answers_501() {
    check_middleware(throttled_routes::CASES, throttled_routes::one_reason);
}

/// A handler that counts attempts with the `RateLimiter` facade isn't translated.
#[test]
fn a_handler_that_counts_attempts_is_not_translated() {
    let generate = |opts: &Options| {
        let (facts, db) = cognate_gen::load(opts).expect("load");
        let analysis = cognate_gen::analyze(opts, facts, db).expect("analyze");
        cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None))
    };
    let mut opts = options("tx-app");
    let dir = tempfile::tempdir().unwrap();
    opts.app_dir = throttled_routes::write_attempts(&opts.app_dir, dir.path());
    throttled_routes::check_attempts(&generate(&opts));
}

/// granary-app on PHP 8.5 and up, whose `try` block takes an integer from the request: PHP throws an
/// `ErrorException` there for a float no int holds, and the catch answers with its message.
fn a_cast_in_a_try_block(dir: &Path) -> Options {
    let mut opts = options("granary-app");
    let app = dir.join("app");
    copy_tree(&opts.app_dir, &app);
    for (file, changes) in [
        (
            "composer.json",
            vec![("\"php\": \"^8.3\"", "\"php\": \"^8.5\"")],
        ),
        (
            "app/Http/Controllers/TryController.php",
            vec![
                (
                    "$packet = Packet::query()->where('id', $request->query('id'))->first();",
                    "$n = $request->integer('n');",
                ),
                ("catch (QueryException $e)", "catch (Throwable $e)"),
                (
                    "['caught' => 'query'], 400",
                    "['caught' => $e->getMessage()], 400",
                ),
                ("['found' => $packet !== null]", "['n' => $n]"),
            ],
        ),
    ] {
        let mut text = std::fs::read_to_string(app.join(file)).unwrap();
        for (from, to) in changes {
            assert_eq!(text.matches(from).count(), 1, "{file}: {from}");
            text = text.replace(from, to);
        }
        std::fs::write(app.join(file), text).unwrap();
    }
    opts.app_dir = app;
    opts
}

/// What an expression in a `try` block throws reaches its catches, though Go's is a panic.
#[test]
fn a_try_block_catches_what_an_expression_in_it_throws() {
    let dir = tempfile::tempdir().unwrap();
    let out = outputs_of(&a_cast_in_a_try_block(dir.path()), false);
    let handlers = &out["handlers/try_controller.go"];
    let (_, database) = handlers.split_once("func TryControllerDatabase(").unwrap();
    let (block, catch) = database.split_once("}(); ").unwrap();
    assert!(
        block.contains("func() (cognate_raised error) {\n\t\tdefer php.Raised(&cognate_raised)\n"),
        "{block}"
    );
    assert!(block.contains("php.InputInteger("), "{block}");
    assert!(catch.contains(".InstanceOf(\"Throwable\")"), "{catch}");
}

/// PHP's CORS headers come from the app's own middleware (php/cors.go) with the app's settings, in
/// the place of Laravel Go's.
#[test]
fn every_app_answers_cors_itself() {
    for fixture in FIXTURES {
        let app = &outputs(fixture)["bootstrap/app.go"];
        assert!(
            app.contains("\tm.Global.Remove(middleware.HandleCORS{})\n"),
            "{fixture}"
        );
        assert!(
            app.contains("\tm.Global.Prepend(php.CORS{Paths: "),
            "{fixture}"
        );
    }
    assert!(outputs("routes-app")["bootstrap/app.go"].contains(
        "php.CORS{Paths: []string{\"harbour/*\"}, Origins: []string{\"https://quay.example\", \"https://*.pier.example\"}, Methods: []string{\"GET\", \"POST\"}, Exposed: []string{\"X-Tide\"}, MaxAge: \"600\", Credentials: true}"
    ));
}

/// A view that calls model methods gets each as a closure the render runs when it reaches the
/// call, a view of a computed name only its own; a method whose value the view's data can't show
/// as PHP prints it keeps the handler closed.
#[test]
fn a_view_calls_the_methods_of_its_model() {
    let out = outputs("routes-app");
    let code = &out["handlers/sail_controller.go"];
    let handler = |name: &str| {
        let start = format!("\nfunc SailController{name}(");
        let body = code
            .split(&start)
            .nth(1)
            .unwrap_or_else(|| panic!("{name}"));
        body[..body.find("\n}\n").unwrap_or(body.len())].to_owned()
    };
    for (name, calls) in [
        ("Card", 6),
        ("Sides", 2),
        ("Crew", 2),
        ("Dates", 2),
        ("Branch", 3),
        ("Flag", 1),
        ("Bow", 1),
        ("Dock", 4),
    ] {
        let body = handler(name);
        assert_eq!(body.matches(".Add(").count(), calls, "{name}: {body}");
        assert!(body.contains("php.ViewWithCalls(r, "), "{name}: {body}");
    }
    let dock = handler("Dock");
    assert!(dock.contains("case \"dock::bare\":"), "{dock}");
    assert!(
        dock.contains(
            "\"resources/dock/parts/rail.blade.php\", \"resources/dock/tall.blade.php\")"
        ),
        "{dock}"
    );
    let tall = &out["resources/views-ns/dock/tall.tmpl"];
    assert!(tall.contains("(viewCall "), "{tall}");
    assert!(
        out["resources/resources.go"].contains("//go:embed views views-ns"),
        "{}",
        out["resources/resources.go"]
    );
    for name in ["Moment", "Drawn", "First", "Whole"] {
        let body = handler(name);
        assert!(
            body.contains("return php.NotTranslated()"),
            "{name}: {body}"
        );
    }
}

/// A file whose handlers only pass on an app method's response uses nothing of the app's php/, and
/// Go builds no file with an import it doesn't use.
#[test]
fn a_file_of_passed_on_responses_imports_no_php() {
    let out = outputs("routes-app");
    let code = &out["handlers/lantern_controller.go"];
    assert!(
        code.contains("AppLanternControllerRender(r, colour, \"lit\")"),
        "{code}"
    );
    assert!(!code.contains("\"app/php\""), "{code}");
}

/// A generated page that only reads finds the user of PHP's session; what writes stays PHP's.
#[test]
fn a_page_reads_the_user_of_phps_session() {
    session_user::Target {
        generate: |opts| {
            let (facts, db) = cognate_gen::load(opts).unwrap();
            let analysis = cognate_gen::analyze(opts, facts, db).unwrap();
            cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo::new(None))
        },
        routes: "routes/web.go",
        page: "route.Get(\"/notes/create\",",
        auth: "php.Authenticate",
        verified: "bridgeapp.Verified",
        app: "bootstrap/app.go",
        finds: "bridgeapp.SessionUser{",
        checks: "ChecksPassword: true",
    }
    .check(&|| options("diff-app"));
}

/// A route that isn't translated, or may stop at some request, is PHP's from the start; the page
/// at the same path stays the app's.
#[test]
fn what_may_answer_501_is_left_to_php() {
    let mut opts = options("lodge-app");
    opts.untranslated = cognate_gen::Untranslated::Php;
    let (facts, db) = cognate_gen::load(&opts).unwrap();
    let target = cognate_go_gen::LaravelGo::new(None);
    let generated = cognate_go_gen::generate(&opts, facts, db, &target).unwrap();
    let left = generated.report.routes.php.clone().expect("routes.php");
    for id in ["route:POST login", "route:POST logout"] {
        let unit = generated.report.units.iter().find(|u| u.id == id);
        let unit = unit.unwrap_or_else(|| panic!("{id}"));
        assert_eq!(unit.status, cognate_gen::report::Status::Forwarded, "{id}");
        assert!(unit.reasons[0].starts_with("PHP answers it: "), "{unit:?}");
    }
    assert!(left.routes >= 2, "{left:?}");
    assert!(left.may_answer_501.is_empty(), "{left:?}");
    for id in ["POST board", "POST board/full"] {
        assert!(left.looked_at.iter().any(|l| l == id), "{left:?}");
    }
    let file = |path: &str| {
        let file = generated.files.iter().find(|f| f.path == path);
        file.unwrap_or_else(|| panic!("{path}")).contents.as_str()
    };
    let php = file("cognate/php/cognate-bridge.php");
    for id in ["POST login", "POST logout", "GET|HEAD login", "POST board"] {
        assert!(php.contains(&format!("            '{id}',\n")), "{php}");
    }
    let routes = file("bridgeapp/phproutes.go");
    let row = |id: &str| {
        let name = format!("ID: \"{id}\"");
        let row = routes.lines().find(|l| l.contains(&name));
        row.unwrap_or_else(|| panic!("{id}: {routes}"))
    };
    assert!(row("POST login").ends_with("PHP: true},"), "{routes}");
    assert!(!row("GET|HEAD login").contains("PHP: true"), "{routes}");
    assert!(row("POST board").ends_with("LookedAt: true},"), "{routes}");
    assert!(routes.contains(":= inputs.Judge"), "{routes}");
    // A disk's upload takes any body, and PHP has no permission for one.
    assert!(!row("PUT storage/{path}").contains("LookedAt"), "{routes}");
}

#[test]
fn a_value_only_php_can_judge_is_looked_for_before_the_route_runs() {
    /// The routes, each with a check the look has for it.
    type Checks = &'static [(&'static str, &'static str)];
    const CHECKS: [(&str, Checks, &[&str]); 2] = [
        (
            "routes-app",
            &[
                (
                    "GET|HEAD api/pages/books",
                    "php.InputInteger(php.InputOpt(r, \"per_page\"), 15)",
                ),
                (
                    "POST api/hampers/crew",
                    "ids(php.InputRaw(valid, \"skills\", true))",
                ),
                (
                    "POST api/hampers/seal",
                    "password(php.InputRaw(valid, \"word\", true))",
                ),
                (
                    "POST api/parcels",
                    "aCase(php.InputRaw(valid, \"state\", true), ",
                ),
            ],
            // Its text is trimmed: the look doesn't have the value the column gets.
            &["POST api/hampers/pack"],
        ),
        (
            "keyed-app",
            &[(
                "GET|HEAD api/posts-by-id/{post}",
                "key(r, leftRoutes().Parameter(r.Request, id, \"post\"), 64, \"eq\")",
            )],
            &[],
        ),
    ];
    for (fixture, checks, left_out) in CHECKS {
        let mut opts = options(fixture);
        opts.untranslated = cognate_gen::Untranslated::Php;
        let facts = std::fs::read_to_string(&opts.php_facts).unwrap();
        let mut facts: serde_json::Value = serde_json::from_str(&facts).unwrap();
        // Two of its routes share a router order, which no app's do.
        for (i, r) in facts["laravel"]["routes"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .enumerate()
        {
            r["order"] = serde_json::json!(i);
        }
        let dir = tempfile::tempdir().unwrap();
        opts.php_facts = dir.path().join("php-facts.json");
        std::fs::write(&opts.php_facts, facts.to_string()).unwrap();
        let (facts, db) = cognate_gen::load(&opts).unwrap();
        let target = cognate_go_gen::LaravelGo::new(None);
        let generated = cognate_go_gen::generate(&opts, facts, db, &target).unwrap();
        let left = generated.report.routes.php.clone().expect("routes.php");
        let file = generated
            .files
            .iter()
            .find(|f| f.path == "bridgeapp/phproutes.go");
        let routes = &file.unwrap().contents;
        // An error PHP raises at one field, as for a key that wasn't sent, doesn't end the look at
        // the others.
        for line in routes.lines().filter(|l| l.contains("](valid, ")) {
            let start = line.trim_start();
            assert!(start.starts_with("if err := php.Asked(func() { "), "{line}");
        }
        for (id, check) in checks {
            assert!(left.looked_at.iter().any(|l| l == id), "{id}: {left:?}");
            let arm = routes.split(&format!("\tcase \"{id}\":\n")).nth(1);
            let arm = arm
                .unwrap_or_else(|| panic!("{id}"))
                .split("\n\tcase ")
                .next();
            assert!(arm.unwrap().contains(check), "{id}: {arm:?}");
        }
        for id in left_out {
            assert!(
                left.translated.iter().any(|r| r.route == *id),
                "{id}: {left:?}"
            );
        }
    }
}

/// An input that refuses every request before its rules run has no rules in the code: the look at
/// its route's requests has none to run.
#[test]
fn an_input_without_rules_has_none_to_judge() {
    let mut opts = options("yard-app");
    opts.untranslated = cognate_gen::Untranslated::Php;
    let (facts, db) = cognate_gen::load(&opts).unwrap();
    let target = cognate_go_gen::LaravelGo::new(None);
    let generated = cognate_go_gen::generate(&opts, facts, db, &target).unwrap();
    let inputs = "inputs/yard_controller_inputs.go";
    let file = generated.files.iter().find(|f| f.path == inputs).unwrap();
    let mut judges = 0;
    for line in file.contents.lines() {
        let line = line.trim();
        if let Some((rules, _)) = line
            .strip_prefix("return ")
            .and_then(|l| l.split_once(".Judge("))
        {
            assert!(
                file.contents.contains(&format!("\nvar {rules} = ")),
                "{rules}"
            );
        }
        judges += usize::from(line.starts_with("func Judge"));
    }
    assert!(judges > 0, "{}", file.contents);
}

/// The setting that names a query's connection is the same for every request: with PHP behind the
/// app it is checked once, when the app starts, and leaves no route to PHP.
#[test]
fn a_connections_setting_is_checked_at_the_start() {
    let mut opts = options("run-app");
    let target = cognate_go_gen::LaravelGo::new(None);
    let generate = |opts: &cognate_gen::Options| {
        let (facts, db) = cognate_gen::load(opts).unwrap();
        cognate_go_gen::generate(opts, facts, db, &target).unwrap()
    };
    let stubs = generate(&opts);
    opts.untranslated = cognate_gen::Untranslated::Php;
    let generated = generate(&opts);
    let checked = |g: &cognate_gen::Generated| {
        let app = g.files.iter().find(|f| f.path == "bootstrap/app.go");
        app.unwrap().contents.contains(
            "php.StartConnection(env, \"tenancy.database.central_connection\", \"DB_CONNECTION\", ",
        )
    };
    assert!(checked(&generated));
    assert!(!checked(&stubs));
    let left = generated.report.routes.php.clone().expect("routes.php");
    for route in &left.translated {
        for why in &route.why {
            assert!(!why.contains("the connection `config("), "{route:?}");
        }
    }
}

/// The jobs of the routes the app answers are looked at when it starts, so the queue leaves none of
/// them to PHP. Without PHP each request looks itself.
#[test]
fn a_queue_is_checked_at_the_start() {
    let mut opts = options("tx-app");
    let target = cognate_go_gen::LaravelGo::new(None);
    let generate = |opts: &cognate_gen::Options| {
        let (facts, db) = cognate_gen::load(opts).unwrap();
        cognate_go_gen::generate(opts, facts, db, &target).unwrap()
    };
    let stubs = generate(&opts);
    opts.untranslated = cognate_gen::Untranslated::Php;
    let generated = generate(&opts);
    let checked = |g: &cognate_gen::Generated| {
        let app = g.files.iter().find(|f| f.path == "bootstrap/app.go");
        app.unwrap()
            .contents
            .contains("php.StartQueue(app, php.QueueSite{")
    };
    assert!(checked(&generated));
    assert!(!checked(&stubs));
    let left = generated.report.routes.php.clone().expect("routes.php");
    for route in &left.translated {
        for why in &route.why {
            assert!(!why.contains("queue readiness"), "{route:?}");
        }
    }
}

/// A route whose code depends on the PHP version is PHP's when the app may run several. With the
/// version told it is the app's, once PHP says that it runs that one.
#[test]
fn a_told_php_version_gives_its_routes_back() {
    let mut opts = options("events-app");
    opts.untranslated = cognate_gen::Untranslated::Php;
    // Its rates as integers: a float may be too large for the JSON on any version.
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    copy_tree(&opts.app_dir, &app);
    let file = app.join("app/Http/Controllers/PaymentController.php");
    let source = std::fs::read_to_string(&file).unwrap();
    let old = "(float $m): float => round(";
    assert_eq!(source.matches(old).count(), 1);
    let source = source.replace(old, "(float $m): int => (int) round(");
    std::fs::write(&file, source).unwrap();
    opts.app_dir = app;
    let target = cognate_go_gen::LaravelGo::new(None);
    let generate = |opts: &cognate_gen::Options| {
        let (facts, db) = cognate_gen::load(opts)?;
        cognate_go_gen::generate(opts, facts, db, &target)
    };
    let any = generate(&opts).unwrap();
    let left = any.report.routes.php.clone().expect("routes.php");
    let rates = |routes: &[cognate_gen::report::RouteWhy]| {
        routes.iter().any(|r| r.route.ends_with(" api/rates"))
    };
    assert!(rates(&left.translated), "{left:?}");
    assert!(left.of_version.is_empty() && left.version.is_none());
    // The command and the reason say what gives them back.
    let hint = "PHP's only because its version isn't told";
    let said = cognate_gen::summary(&any.report);
    assert!(said.contains(hint) && said.contains("`--php=`"), "{said}");
    let of = left
        .translated
        .iter()
        .find(|r| r.route.ends_with(" api/rates"));
    let why = of.unwrap().why.join("; ");
    assert!(
        why.contains("`--php=` and the version the app runs (8.3 to 8.6)"),
        "{why}"
    );
    opts.php = Some((8, 4));
    let told = generate(&opts).unwrap();
    let left = told.report.routes.php.clone().expect("routes.php");
    assert!(!cognate_gen::summary(&told.report).contains(hint));
    assert!(!rates(&left.translated), "{left:?}");
    assert!(rates(&left.of_version), "{left:?}");
    assert!(left.looked_at.iter().any(|r| r.ends_with(" api/rates")));
    let file = |g: &cognate_gen::Generated| {
        let file = g.files.iter().find(|f| f.path == "bridgeapp/phproutes.go");
        file.unwrap().contents.clone()
    };
    assert!(!file(&any).contains("ofVersion"));
    for part in [
        "bridge.PHPVersion{Minor: \"8.4\"}",
        "if unproven(r, id) || php.Stops(",
        "if refused(r) {",
    ] {
        assert!(file(&told).contains(part), "{part}");
    }
    // The app's own range has to admit it.
    opts.php = Some((8, 2));
    let refused = generate(&opts).err().unwrap().to_string();
    assert!(refused.contains("--php=8.2"), "{refused}");
}

/// What PHP's float past 64 bits comes to is raised where it is an error of PHP's: PostgreSQL
/// refuses it, or an `int` parameter does.
#[test]
fn a_sum_past_64_bits_is_phps_error() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("flow-app");
    opts.untranslated = cognate_gen::Untranslated::Php;
    let app = dir.path().join("app");
    copy_tree(&opts.app_dir, &app);
    let file = app.join("app/Services/PermitDesk.php");
    let source = std::fs::read_to_string(&file).unwrap();
    let old = "        $permit->increment('uses');\n";
    assert_eq!(source.matches(old).count(), 1);
    opts.app_dir = app;
    let target = cognate_go_gen::LaravelGo::new(None);
    let generated = |new: &str| {
        let spend = "    private function spend(Permit $permit, int $by): void\n    {\n        $permit->update(['state' => 'spent']);\n    }\n}\n";
        let at = source.trim_end().strip_suffix('}').unwrap();
        std::fs::write(&file, format!("{}{spend}", at.replace(old, new))).unwrap();
        let out = {
            let (facts, db) = cognate_gen::load(&opts).unwrap();
            cognate_go_gen::generate(&opts, facts, db, &target).unwrap()
        };
        let files = out.files.into_iter().map(|f| f.contents);
        files
            .filter(|f| f.contains("fn ") || f.contains("func "))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let row_first = generated(old);
    let (update, sum) = ("php.Adding(\"uses\"", "php.ColumnAdd(");
    for part in [update, sum] {
        assert!(row_first.contains(part), "{part}: {row_first}");
    }
    assert!(row_first.find(update).unwrap() < row_first.find(sum).unwrap());
    let saved = generated(
        "        $permit->uses += 1;\n        $permit->state = 'held';\n        $permit->save();\n",
    );
    assert!(saved.contains("php.SavedSum("), "{saved}");
    let passed = generated(
        "        $left = $owner->id - $permit->id;\n        if ($left !== 0) {\n            $this->spend($permit, $left);\n        }\n",
    );
    for part in [
        "php.IntPassed(",
        "PermitDesk::spend(): Argument #2 ($by) must be of type int, float given",
    ] {
        assert!(passed.contains(part), "{part}: {passed}");
    }
    let given = generated("        $this->spend($permit, -$owner->id);\n");
    assert!(given.contains("IntPassed("), "{given}");
    let last = generated(
        "        $permit->uses += 1;\n        $permit->save();\n        $permit->uses += 1;\n",
    );
    assert!(last.contains("php.ColumnAdd("), "{last}");
}

/// The files of an app that may leave routes to PHP, generated from facts `change` changed.
fn with_php_behind(
    mut opts: Options,
    change: impl Fn(&mut Vec<serde_json::Value>),
) -> BTreeMap<String, String> {
    opts.untranslated = cognate_gen::Untranslated::Php;
    let facts = std::fs::read_to_string(&opts.php_facts).unwrap();
    let mut facts: serde_json::Value = serde_json::from_str(&facts).unwrap();
    if let Some(routes) = facts["laravel"]["routes"].as_array_mut() {
        change(routes);
    }
    let dir = tempfile::tempdir().unwrap();
    opts.php_facts = dir.path().join("php-facts.json");
    std::fs::write(&opts.php_facts, facts.to_string()).unwrap();
    let (facts, db) = cognate_gen::load(&opts).unwrap();
    let target = cognate_go_gen::LaravelGo::new(None);
    let generated = cognate_go_gen::generate(&opts, facts, db, &target).unwrap();
    let files = generated.files.into_iter();
    files.map(|f| (f.path, f.contents)).collect()
}

/// Takes the router's order out of the facts: no route is left to PHP then.
fn without_order(routes: &mut Vec<serde_json::Value>) {
    for route in routes {
        route.as_object_mut().unwrap().remove("order");
    }
}

/// What the app calls in its package `php` and that isn't there.
fn missing_in_php(files: &BTreeMap<String, String>) -> Vec<String> {
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut declared = std::collections::BTreeSet::new();
    let package = files
        .iter()
        .filter(|(p, _)| p.strip_prefix("php/").is_some_and(|p| !p.contains('/')));
    for (_, text) in package.filter(|(p, _)| p.ends_with(".go") && !p.ends_with("_test.go")) {
        for line in text.lines() {
            let line = line.strip_prefix('\t').unwrap_or(line);
            let line = ["func ", "type ", "var ", "const "]
                .iter()
                .find_map(|word| line.strip_prefix(word))
                .unwrap_or(line);
            // `A, B bool` declares both.
            for part in line.split(", ") {
                let name = part.split(|c| !is_word(c)).next().unwrap();
                declared.insert(name);
                if name.len() < part.len() {
                    break;
                }
            }
        }
    }
    let mut missing = std::collections::BTreeSet::new();
    let calls = files
        .iter()
        .filter(|(p, _)| p.ends_with(".go") && !p.starts_with("php/"));
    for (path, text) in calls {
        let code = text.lines().map(|l| l.split("// ").next().unwrap());
        for line in code {
            for (at, _) in line.match_indices("php.") {
                let name = line[at + 4..].split(|c| !is_word(c)).next().unwrap();
                let exported = name.starts_with(|c: char| c.is_ascii_uppercase());
                if exported && !line[..at].ends_with(is_word) && !declared.contains(name) {
                    missing.insert(format!("{path}: php.{name}"));
                }
            }
        }
    }
    missing.into_iter().collect()
}

/// An app that may leave routes to PHP and has none to leave holds what its code calls all the same:
/// the facts have no router order, or every route is the app's, with its own session.
#[test]
fn an_app_with_no_route_left_to_php_has_what_it_calls() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("flow-app");
    let app = dir.path().join("app");
    copy_tree(&opts.app_dir, &app);
    std::fs::write(
        app.join("app/Http/Controllers/OwedController.php"),
        "<?php\n\nnamespace App\\Http\\Controllers;\n\nuse App\\Models\\Holder;\nuse App\\Models\\Permit;\nuse Illuminate\\Http\\JsonResponse;\n\nclass OwedController\n{\n    public function store(): JsonResponse\n    {\n        $n = Holder::query()->count();\n        $owed = $this->same(-$n);\n        $permit = Permit::query()->firstOrFail();\n        $permit->uses += 1;\n        $permit->save();\n\n        return response()->json(['owed' => $owed]);\n    }\n\n    private function same(int $n): int\n    {\n        return $n;\n    }\n}\n",
    )
    .unwrap();
    opts.app_dir = app;
    let route = |order: Option<usize>| {
        serde_json::json!({
            "domain": null, "method": "POST", "uri": "owed", "name": null,
            "action": "App\\Http\\Controllers\\OwedController@store",
            "middleware": ["web"],
            "middleware_expanded": [
                "Illuminate\\Cookie\\Middleware\\EncryptCookies",
                "Illuminate\\Cookie\\Middleware\\AddQueuedCookiesToResponse",
                "Illuminate\\Session\\Middleware\\StartSession",
                "Illuminate\\View\\Middleware\\ShareErrorsFromSession",
                "Illuminate\\Foundation\\Http\\Middleware\\PreventRequestForgery",
                "Illuminate\\Routing\\Middleware\\SubstituteBindings",
            ],
            "wheres": {}, "defaults": [],
            "path": "app/Http/Controllers/OwedController.php:11", "order": order,
        })
    };
    for order in [None, Some(0)] {
        let files = with_php_behind(opts.clone(), |routes| *routes = vec![route(order)]);
        assert!(!files.contains_key("bridgeapp/phproutes.go"), "{order:?}");
        let code = &files["handlers/owed_controller.go"];
        for call in ["php.SavedSum(", "php.IntPassed("] {
            assert!(code.contains(call), "{order:?}, {call}: {code}");
        }
        assert_eq!(missing_in_php(&files), Vec::<String>::new(), "{order:?}");
    }
    let mut missing = Vec::new();
    for fixture in FIXTURES {
        let files = with_php_behind(options(fixture), without_order);
        let of_app = missing_in_php(&files).into_iter();
        missing.extend(of_app.map(|m| format!("{fixture}: {m}")));
    }
    assert_eq!(missing, Vec::<String>::new());
}

/// What the php-facts say PHP's routes read of a forwarded request is built into the app, and into
/// the PHP app's configuration.
#[test]
fn what_php_reads_of_a_request_is_built_in() {
    let mut opts = options("lodge-app");
    opts.untranslated = cognate_gen::Untranslated::Php;
    let (mut facts, db) = cognate_gen::load(&opts).unwrap();
    facts.forward_guard = Some(serde_json::json!({
        "headers": ["x-region"],
        "uploads": ["POST login"],
    }));
    let target = cognate_go_gen::LaravelGo::new(None);
    let generated = cognate_go_gen::generate(&opts, facts, db, &target).unwrap();
    let file = |path: &str| {
        let file = generated.files.iter().find(|f| f.path == path);
        file.unwrap_or_else(|| panic!("{path}")).contents.as_str()
    };
    let policy: serde_json::Value =
        serde_json::from_str(file("cognate/forward-guard.json")).unwrap();
    assert_eq!(policy["uploads"], serde_json::json!(["POST login"]));
    let routes = policy["routes"].as_array().unwrap();
    assert!(routes.iter().any(|r| r["id"] == "POST login"), "{policy}");
    let php = file("cognate/php/cognate-bridge.php");
    for line in [
        "        'policy' => env('COGNATE_BRIDGE_FORWARD_POLICY') ?: [\n",
        "            'uploads' => [\n                'POST login',\n            ],\n",
        "'id' => 'POST login'",
        "        'uploads' => env('COGNATE_BRIDGE_FORWARD_UPLOADS', ''),\n",
    ] {
        assert!(php.contains(line), "{line}: {php}");
    }
    let bridge = file("bridgeapp/bridge.go");
    for line in [
        "const policy = \"",
        "bridge.ConfigFrom(env).ForwardingRoutes(left...).ForwardingPolicy(policy)",
    ] {
        assert!(bridge.contains(line), "{line}: {bridge}");
    }
}
