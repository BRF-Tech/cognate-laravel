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
];

/// The fixtures whose app is a whole Laravel app under Cognate's `php/tests/fixtures/<name>`
/// (the differential test's), not `crates/cognate-gen/tests/fixtures/<name>/app`.
const PHP_APPS: &[&str] = &[
    "diff-app",
    "apiary-app",
    "herbarium-app",
    "kiln-app",
    "granary-app",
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
        diff: Some(fixtures.join("diff.json")).filter(|p| p.is_file()),
    }
}

/// Every generated file, plus the report, by path.
fn outputs(fixture: &str) -> BTreeMap<String, String> {
    outputs_with(fixture, false)
}

/// The same, with `--all-gaps` on or off.
fn outputs_with(fixture: &str, all_gaps: bool) -> BTreeMap<String, String> {
    let options = options(fixture);
    let (facts, db) = cognate_gen::load(&options).expect("load");
    let analysis = cognate_gen::analyze(&options, facts, db).expect("analyze");
    let target = cognate_go_gen::LaravelGo02::new(Some("../../../../../go".to_owned()))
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

#[test]
fn the_report_names_the_laravel_go_target() {
    let options = options("diff-app");
    let (facts, db) = cognate_gen::load(&options).expect("load");
    let analysis = cognate_gen::analyze(&options, facts, db).expect("analyze");
    let generated = cognate_go_gen::render(analysis, &cognate_go_gen::LaravelGo02::new(None));
    assert_eq!(generated.report.target.id, "laravel-go-0.2");
    assert_eq!(
        generated.report.target.laravel_rust,
        "go.laravel.com v0.2.0"
    );
    // No unit keeps a Rust file of Cognate's target.
    for u in &generated.report.units {
        if let Some(f) = &u.file {
            assert!(!f.ends_with(".rs"), "{}: {f}", u.id);
        }
    }
}

/// The generated route check's test (php/php_test.go) carries a copy of the shared connector
/// vectors' signing parts (an app can't read Cognate's fixtures): it must equal
/// php/tests/fixtures/connector-vectors.json.
#[test]
fn the_replay_shims_header_lists_are_the_shared_vectors() {
    let template = include_str!("../templates/laravel-go-0.2/php/replay.go");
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

#[test]
fn the_route_checks_copy_of_the_shared_vectors_is_current() {
    let template = include_str!("../templates/laravel-go-0.2/php/php_test.go");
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
    assert_eq!(
        copy,
        serde_json::json!({
            "app_key": signing["app_key"],
            "route_mismatch": signing["directive"]["route_mismatch"],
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

/// The Go runtime's Cache-Control table (php/php_test.go's cacheControlCases) is the shared one
/// PHP wrote (php/tests/fixtures/cache-control.json).
#[test]
fn the_go_runtimes_cache_control_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-go-0.2/php/php_test.go");
    let from = "\texpires   string\n}{\n";
    let start = template.find(from).expect("cacheControlCases") + from.len();
    let rows: Vec<&str> = template[start..start + template[start..].find("\n}").unwrap()]
        .lines()
        .collect();
    let path = cognate_dir().join("php/tests/fixtures/cache-control.json");
    let table: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let text = |v: &serde_json::Value| go_literal(v.as_str().unwrap_or(""));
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

/// The Go runtime's router errors table (php/php_test.go's routerErrorsCases) is the shared one
/// PHP wrote (php/tests/fixtures/router-errors.json).
#[test]
fn the_go_runtimes_router_errors_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-go-0.2/php/php_test.go");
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
    let template = include_str!("../templates/laravel-go-0.2/php/php_test.go");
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
    let template = include_str!("../templates/laravel-go-0.2/php/php_test.go");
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

/// `--all-gaps` (`LaravelGo02::with_all_gaps`) changes the report only:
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
    let template = include_str!("../templates/laravel-go-0.2/php/php_test.go");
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

/// `--all-gaps` goes past a failed statement inside a closure too: tx-app's
/// OrderController@confirm runs a `DB::transaction()` callback whose two statements (the order's
/// write and the job dispatched after it) both have a gap. Without the flag the report names the
/// first; with it, both, the first one first.
#[test]
fn all_gaps_goes_past_a_failed_statement_in_a_closure() {
    let gaps = |all_gaps: bool| -> Vec<String> {
        let out = outputs_with("tx-app", all_gaps);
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
            .map(|g| format!("{} | {}", g["construct"], g["evidence"]))
            .collect()
    };
    let (plain, all) = (gaps(false), gaps(true));
    assert_eq!(plain.len(), 1, "{plain:?}");
    assert_eq!(all.len(), 2, "{all:?}");
    assert_eq!(all[0], plain[0]);
}

/// `--all-gaps` lists a failed function's calls of functions dropped in the same round. tx-app's
/// `Checkout::reopen` calls `bump`. Here a copy of the app makes both fail on their own (a
/// variable that starts as null, which the Go target doesn't render yet), so both are dropped in
/// the first round, when the call itself still rendered. The report must still name the call,
/// after `reopen`'s own gaps.
#[test]
fn all_gaps_lists_calls_of_functions_dropped_in_the_same_round() {
    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap().flatten() {
            let path = entry.path();
            let target = to.join(entry.file_name());
            if path.is_dir() {
                copy(&path, &target);
            } else {
                std::fs::copy(&path, &target).unwrap();
            }
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("tx-app");
    let app = dir.path().join("app");
    copy(&opts.app_dir, &app);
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
        let target = cognate_go_gen::LaravelGo02::new(None).with_all_gaps(all_gaps);
        let generated = cognate_go_gen::render(analysis, &target);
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
    let template = include_str!("../templates/laravel-go-0.2/php/php_test.go");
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
        let target = cognate_go_gen::LaravelGo02::new(Some("../../../../../go".to_owned()));
        let generated = cognate_go_gen::render(analysis, &target);
        generated
            .files
            .iter()
            .find(|f| f.path == "bootstrap/app.go")
            .map(|f| f.contents.clone())
            .expect("bootstrap/app.go")
    };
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
        let target = cognate_go_gen::LaravelGo02::new(Some("../../../../../go".to_owned()));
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
