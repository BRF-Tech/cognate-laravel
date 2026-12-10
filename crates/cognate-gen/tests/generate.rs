//! The golden tests: the generator on each fixture app must write exactly the files under
//! `tests/golden/<fixture>`, and the same bytes twice in a row. The `generate` workflow then
//! runs `cargo check` on the golden crates against laravel-rust 0.1.4.
//! `COGNATE_BLESS=1 cargo test -p cognate-gen --test generate` rewrites them.
//!
//! - `diff-app`: the differential-test fixture (`php/tests/fixtures/diff-app`), so the
//!   generated app can be run as a `cargo cognate diff` candidate against its recording.
//! - `translate-app`: a few sources that exercise the body translator, a user's `hashed` and
//!   `encrypted` casts written and read (`UserController`), and the client's address compared with
//!   null (`/ip`).
//! - `tenant-app`: an API-key middleware that starts a stancl/tenancy tenant (`tenant_context`)
//!   on PostgreSQL and finds its key by a `$hidden` column (`AccessKeyController` queries it
//!   too), and a handler whose query runs in the tenant's schema; a central model with
//!   the casts whose write Eloquent transforms for security on `text` and `jsonb` columns
//!   (`SafeController`), two of them declared only in the model's source.
//! - `services-app`: service classes (an interface, value objects, an enum, MT19937 and HMAC
//!   streams, a signed ticket, a weighted ladder, a tile tray); `tests/services.rs` runs the
//!   translation against PHP.
//! - `errors-app`: Laravel's HTML error pages: `abort()` with and without a message, a missing
//!   model, the app's own `errors/404` and `errors/4xx` views, a `tr` locale a middleware sets,
//!   and the skeleton's `shouldRenderJsonWhen` callback; a model with a column per cast whose
//!   write Eloquent transforms for security, read and written one way per method
//!   (`LockerController`, php/tests/fixtures/secure-casts.json PHP's answers); a model with a
//!   date column per cast, each changed by `save()`, `update()` and `updateOrCreate()`
//!   (`ChronletController`, php/tests/fixtures/date-changes.json PHP's answers).
//! - `bridge-app`: a package call in a handler (`adapter_call`), a middleware with parameters, a
//!   middleware that changes the response `$next` returns, a second session guard, and an
//!   Eloquent call on that model the package's trait doesn't declare (`makeHiddenIf()`).
//! - `tx-app`: `DB::transaction()` around a block (returned, assigned, dropped), jobs dispatched
//!   inside and outside it (`sync`, after commit, a queue), an event, a model write, queries on a
//!   nullable column's value (`where()` with null on a NOT NULL column, `findOrFail(null)`), a model
//!   read again (`fresh()`, `refresh()`); its crate's own tests run PHP's dispatch rules on
//!   laravel-rust (`src/queueing.rs`).
//! - `run-app`: a stancl/tenancy tenant's `run()` callback in a handler (its queries in the
//!   tenant's schema, its value back to the handler), and an observer a provider registers in a
//!   loop over model classes, whose method takes Eloquent's `Model`.
//! - `events-app`: a `try`/`catch` around a service that throws PHP's and the app's exceptions,
//!   an exception a helper builds from computed values, an app event whose listener php-facts
//!   recorded twice (event discovery and `Event::listen()`), a loop over a value object's
//!   array, and models whose JSON PHP builds beyond their columns' values (`GlazeController`:
//!   accessors and mutators on columns, `$appends`, the model's own `serializeDate()` and
//!   `toArray()`, a `booted()` hook and calls that change what the JSON shows).
//! - `coll-app` (v0.9): collections of models (`filter`, `map`, `keyBy`, `take`, `values`, `get`,
//!   `first`), a to-many relation read as a property, a grouped `where` with `orWhereNull`, a
//!   nested eager load, a date text written to a timestamp column, a `for` loop that creates
//!   models, nested array writes, a ternary that narrows a model that may be null, and an
//!   observer whose service reads a second session guard's user through the bridge and an
//!   attribute by name (an unrolled loop).
//! - `worker-app`: console commands with services injected into the constructor and `handle()`
//!   (one plain, one that uses Eloquent), their output (lines in each style, a table, a progress
//!   bar), the `File` facade and a command that runs another; a queued job that signs a JSON
//!   document, posts it with Laravel's `Http` client and records the answer through a relation,
//!   with `$tries` and `backoff()`. Its crate's own tests run the console's PHP output rules and
//!   the client in and out of a replay.
//! - `fleet-app` (v0.10): an abstract class whose template method calls its subclasses' hook,
//!   interface-typed returns out of a container singleton the service provider fills, a class
//!   picked by a config key and built by the container, a class the code names through an
//!   interface method (a dispatch), a null check that narrows, an app exception whose
//!   constructor passes literals to its parent's, a value object that holds a keyed collection
//!   of models, a decrement of a model that may be missing and of a nullable column with an
//!   `updated` observer that reads `getChanges()`, `$request->integer()` and `mb_substr()`.
//! - `sync-app` (v0.10): Eloquent's `updateOrCreate()`, `firstOrCreate()` and `firstOrNew()` on
//!   models, queries and relations, two observers on one model and one on another (their events
//!   on each path), `Model::count()`, a nullsafe call of a model method, and row locks
//!   (`lock('.. skip locked')`, `sharedLock()`, `lockForUpdate()`).
//! - `desk-app` (v0.11): writes to the PHP app's session through the bridge (`session_write`):
//!   `put`, `forget` and `regenerate()` on keys the code proves (a literal, a class constant,
//!   `sha1()` of a class name folded), a key computed at run time (the review list), and
//!   `tenancy()->end()` outside a tenant.
//! - `catalog-app` (v0.11): console commands over a lending library's catalog: a container
//!   singleton the modules' providers fill, taken object by object in a `foreach`; a query's
//!   `delete()` and `update([...])`; a `hashed` column written from text; a `foreach` over rows
//!   written in the code; `each()` over a column's values and over a query's `cursor()`; a value
//!   `Cache::rememberForever()` keeps (with `groupBy()`, `sortBy()`); a collection's `random()`.
//! - `campus-app` (v0.11, PostgreSQL): a command that creates a stancl/tenancy tenant through the
//!   bridge (a package model's write, `adapter_call`), runs a block in it and assigns it rows.
//! - `cache-app` (v0.12): `Cache::rememberForever()`, `remember()` with a time to live and
//!   `forget()` on the PHP app's own `database` store (`src/php_cache.rs`: Laravel's table, key
//!   prefix and `serialize()`), and a cached value that isn't plain (a date), which stays a gap.
//! - `marina-app` (v0.12): commands whose writes run a logbook observer that records
//!   `getChanges()` after every update (`update([..])`, `save()`, `updateOrCreate()` on a query and
//!   through a relation, a found `firstOrNew()` model's `save()`) and `getAttributes()` after every
//!   create, and a `creating` observer (`#[ObservedBy]`) that runs before a find-or-create's insert.
//! - `garden-app` (v0.12): a command that lays garden beds out back from today: Carbon's month
//!   and day arithmetic and differences on a point in time, a `for` with `continue`, a `while`
//!   with `break`, a `continue` in a loop over models, and numbers PHP computes (islands); a
//!   command that sows beds from a seeded tin: a `switch` with `continue 2`, `++$i` in a
//!   condition, `break` and `continue` in an island's loop, `array_rand()` of a property's literal
//!   default, and `new Model([..])` saved.
//! - `apiary-app` (app-fn-tenant, PostgreSQL): the differential-test fixture of a stancl/tenancy tenant one
//!   of the app's methods starts (`php/tests/fixtures/apiary-app`): its callers go on in it (a
//!   write after the call, to a table the central schema has too and to one only the tenant
//!   has; two methods deep), and the calls the targets can't follow with the tenant are gaps (in
//!   a transaction's and a central() callback, a `try`, an `if` that goes on).
//! - `herbarium-app` (PostgreSQL): the differential-test fixture of what the app's own
//!   methods return to a handler (`php/tests/fixtures/herbarium-app`): a nullable value
//!   object from a services class's static finder that the handlers narrow (`if (.. === null)
//!   abort(..)`, `abort_if()`), hold, read with `?->`, pass to another method and test as a
//!   condition; and a response returned after the method starts a stancl/tenancy tenant,
//!   which a middleware reads after `$next` and a caller writes in after the call.
//! - `kiln-app` (php-bound-values, PostgreSQL): the differential-test fixture of `whereIn()` and
//!   `whereNotIn()` on a text column (`php/tests/fixtures/kiln-app`), each value of the list bound
//!   as PHP binds it: a null as `NULL` (a `not in` list that holds one matches no row), a bool as
//!   1 or 0, a whole float as its string, a list in the list an error; read with `count()` and
//!   written with `update()`.
//! - `observatory-app` (php-session-csrf, PostgreSQL): the differential-test fixture of PHP's session on the
//!   web pages the Rust app answers (`php/tests/fixtures/observatory-app`): the session cookie
//!   and XSRF-TOKEN on every response of the `web` group, none on the `api` group's, PHP's CSRF
//!   check with the app's configuration (an excluded path, same-site requests, a route without
//!   the middleware), a session write and a `regenerate()` through the bridge, a form with `@csrf`.
//! - `granary-app` (PostgreSQL): the differential-test fixture of try/catch in a handler
//!   (`php/tests/fixtures/granary-app`): the exact class, a parent class and the exception's
//!   message, catches tried in order, one catch for two classes, an exception no catch takes, the
//!   caught exception thrown again, another thrown from the catch, `abort()` caught as an
//!   HttpException, the database's error and any Throwable.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cognate_gen::report::GapClass;
use cognate_gen::{Options, SchemaSource};

const FIXTURES: &[&str] = &[
    "diff-app",
    "translate-app",
    "services-app",
    "tenant-app",
    "flow-app",
    "errors-app",
    "bridge-app",
    "tx-app",
    "run-app",
    "events-app",
    "coll-app",
    "worker-app",
    "fleet-app",
    "sync-app",
    "desk-app",
    "catalog-app",
    "campus-app",
    "cache-app",
    "marina-app",
    "garden-app",
    "apiary-app",
    "herbarium-app",
    "kiln-app",
    "observatory-app",
    "granary-app",
    "routes-app",
];

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn options(fixture: &str) -> Options {
    let fixtures = root().join("tests/fixtures").join(fixture);
    let (app_dir, package) = match fixture {
        "diff-app" => (
            root().join("../../php/tests/fixtures/diff-app"),
            "diff-fixture-rust",
        ),
        "services-app" => (fixtures.join("app"), "services-fixture-rust"),
        "tenant-app" => (fixtures.join("app"), "tenant-fixture-rust"),
        "flow-app" => (fixtures.join("app"), "flow-fixture-rust"),
        "errors-app" => (fixtures.join("app"), "errors-fixture-rust"),
        "bridge-app" => (fixtures.join("app"), "bridge-fixture-rust"),
        "tx-app" => (fixtures.join("app"), "tx-fixture-rust"),
        "run-app" => (fixtures.join("app"), "run-fixture-rust"),
        "events-app" => (fixtures.join("app"), "events-fixture-rust"),
        "coll-app" => (fixtures.join("app"), "coll-fixture-rust"),
        "worker-app" => (fixtures.join("app"), "worker-fixture-rust"),
        "fleet-app" => (fixtures.join("app"), "fleet-fixture-rust"),
        "sync-app" => (fixtures.join("app"), "sync-fixture-rust"),
        "desk-app" => (fixtures.join("app"), "desk-fixture-rust"),
        "catalog-app" => (fixtures.join("app"), "catalog-fixture-rust"),
        "campus-app" => (fixtures.join("app"), "campus-fixture-rust"),
        "cache-app" => (fixtures.join("app"), "cache-fixture-rust"),
        "marina-app" => (fixtures.join("app"), "marina-fixture-rust"),
        "garden-app" => (fixtures.join("app"), "garden-fixture-rust"),
        "apiary-app" => (
            root().join("../../php/tests/fixtures/apiary-app"),
            "apiary-fixture-rust",
        ),
        "herbarium-app" => (
            root().join("../../php/tests/fixtures/herbarium-app"),
            "herbarium-fixture-rust",
        ),
        "kiln-app" => (
            root().join("../../php/tests/fixtures/kiln-app"),
            "kiln-fixture-rust",
        ),
        "observatory-app" => (
            root().join("../../php/tests/fixtures/observatory-app"),
            "observatory-fixture-rust",
        ),
        "granary-app" => (
            root().join("../../php/tests/fixtures/granary-app"),
            "granary-fixture-rust",
        ),
        "routes-app" => (fixtures.join("app"), "routes-fixture-rust"),
        _ => (fixtures.join("app"), "translate-fixture-rust"),
    };
    Options {
        app_dir,
        php_facts: fixtures.join("php-facts.json"),
        audit: None,
        schema: SchemaSource::File(fixtures.join("schema.json")),
        package: Some(package.to_owned()),
        // The golden crates take the bridge from this repository.
        cognate: cognate_gen::ir::CognateDep::Path("../../../../cognate".to_owned()),
        // A fixture may answer its needs_decision questions (synthetic decisions).
        decisions: Some(fixtures.join("decisions.json")).filter(|p| p.is_file()),
        // A fixture may carry a differential test's results (synthetic `cognate.diff/1`).
        diff: Some(fixtures.join("diff.json")).filter(|p| p.is_file()),
    }
}

/// Every generated file, plus the report, by path.
fn outputs(fixture: &str) -> BTreeMap<String, String> {
    let generated = cognate_gen::generate(&options(fixture)).expect("generate");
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
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            read_tree(&path, base, out);
        } else {
            let rel = path
                .strip_prefix(base)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            if rel == "Cargo.lock" {
                continue;
            }
            let text = std::fs::read_to_string(&path)
                .unwrap()
                .replace("\r\n", "\n");
            out.insert(rel, text);
        }
    }
}

/// Every statement list of an analysis: handlers, the app's functions, translated
/// middleware, jobs (and their `failed()`), commands and policies.
fn bodies(app: &cognate_gen::ir::App) -> Vec<(String, &[cognate_gen::body::S])> {
    let mut out: Vec<(String, &[cognate_gen::body::S])> = Vec::new();
    for m in &app.handlers {
        for h in &m.handlers {
            if let cognate_gen::body::Body::Translated(t) = &h.body {
                out.push((format!("handler {}", h.php), &t.stmts));
            }
        }
    }
    for f in &app.app_fns {
        if let Ok(stmts) = &f.body {
            out.push((format!("function {}", f.key), stmts));
        }
    }
    for m in &app.middleware {
        if let Some(stmts) = &m.body {
            out.push((format!("middleware {}", m.php_class), stmts));
        }
    }
    for j in &app.jobs {
        if let Some(stmts) = &j.body {
            out.push((format!("job {}", j.php_class), stmts));
        }
        if let Some((_, stmts)) = &j.failed {
            out.push((format!("job {} failed()", j.php_class), stmts));
        }
    }
    for c in &app.commands {
        if let Some(stmts) = &c.body {
            out.push((format!("command {}", c.php_class), stmts));
        }
    }
    for p in &app.policies {
        for m in &p.methods {
            if let Some(stmts) = &m.body {
                out.push((format!("policy {}::{}", p.php_class, m.name), stmts));
            }
        }
    }
    out
}

/// app-fn-tenant: the typed walk (`body::walk`) goes through every statement of every fixture's analysis
/// and finds apiary-app's calls of methods that start a tenant. On the 641 statements of all the
/// fixtures it agreed with the `Debug`-text count it replaced, except in two tenant-app
/// statements whose `AppS::Dispatch` carries the tenant (its own `tenant: true`, not a call).
#[test]
fn the_tenant_call_walk_goes_through_every_fixture() {
    let mut statements = 0usize;
    let mut calls = 0usize;
    let mut apiary = 0usize;
    for fixture in FIXTURES {
        let options = options(fixture);
        let (facts, db) = cognate_gen::load(&options).expect("load");
        let analysis = cognate_gen::analyze(&options, facts, db).expect("analyze");
        for (_, stmts) in bodies(&analysis.app) {
            for s in stmts {
                statements += 1;
                let walked = cognate_gen::body::walk::tenant_calls(std::slice::from_ref(s));
                calls += walked;
                if *fixture == "apiary-app" {
                    apiary += walked;
                }
            }
        }
    }
    eprintln!("tenant call walk: {statements} statements, {calls} tenant calls");
    assert!(statements > 0);
    assert!(
        apiary > 0,
        "apiary-app's methods that start a tenant aren't called"
    );
}

#[test]
fn output_matches_the_golden_files() {
    for fixture in FIXTURES {
        let golden = root().join("tests/golden").join(fixture);
        let out = outputs(fixture);
        if std::env::var_os("COGNATE_BLESS").is_some() {
            let _ = std::fs::remove_dir_all(golden.join("src"));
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
            "{fixture}: the set of generated files changed; rerun with COGNATE_BLESS=1 and read the diff"
        );
        for (path, contents) in &out {
            assert_eq!(
                contents, &expected[path],
                "{fixture}/{path} differs from the golden file; rerun with COGNATE_BLESS=1 and read the diff"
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

/// A second target renders the same analysis (`analyze`, then `render`): the decisions, the report
/// and the review list don't depend on the target, and the report names the target that rendered.
/// `generate` adds the Laravel Rust target's own route-order notes (the routes it answers 501 for
/// PHP's order) after rendering: the default target is compared as it renders, before those.
#[test]
fn another_target_renders_the_same_analysis() {
    struct RouteList;
    impl cognate_gen::target::Target for RouteList {
        fn id(&self) -> &'static str {
            "route-list"
        }
        fn laravel_rust(&self) -> &'static str {
            "none"
        }
        fn render(&self, app: &cognate_gen::ir::App) -> Vec<cognate_gen::target::OutFile> {
            let uris: Vec<&str> = app
                .routes
                .web
                .iter()
                .chain(&app.routes.api)
                .chain(&app.routes.plain)
                .map(|r| r.uri.as_str())
                .collect();
            vec![cognate_gen::target::OutFile {
                path: "routes.txt".to_owned(),
                contents: uris.join("\n"),
            }]
        }
    }
    for fixture in FIXTURES {
        let options = options(fixture);
        let (facts, db) = cognate_gen::load(&options).expect("load");
        let ours = cognate_gen::render(
            cognate_gen::analyze(&options, facts, db).expect("analyze"),
            &RouteList,
        );
        let (facts, db) = cognate_gen::load(&options).expect("load");
        let theirs = cognate_gen::render(
            cognate_gen::analyze(&options, facts, db).expect("analyze"),
            &cognate_gen::target::default_target(),
        );
        assert_eq!(ours.report.target.id, "route-list", "{fixture}");
        let mut report = serde_json::to_value(&ours.report).unwrap();
        let mut expected = serde_json::to_value(&theirs.report).unwrap();
        report["target"] = serde_json::Value::Null;
        expected["target"] = serde_json::Value::Null;
        // The target names the differences of its own responses: the one part of the report
        // that is the target's.
        report["known_differences"] = serde_json::Value::Null;
        expected["known_differences"] = serde_json::Value::Null;
        assert_eq!(
            report, expected,
            "{fixture}: the report depends on the target"
        );
        let review = |g: &cognate_gen::Generated| file_of(g, "cognate/review.json");
        assert_eq!(review(&ours), review(&theirs), "{fixture}");
        assert_eq!(
            ours.files.first().map(|f| f.path.as_str()),
            Some("routes.txt"),
            "{fixture}"
        );
    }
}

#[test]
fn anyone_is_never_generated_without_an_explicit_answer() {
    // The generator never derives `anyone` and never defaults to it: an input lets anyone
    // submit it only when the fixture's own decisions file answers `anyone` for that input
    // (`input:<Name>`, one handler's input), bound to the handler's file as it is now. The
    // inputs that let anyone submit them are exactly those, each with the report's warning; a
    // fixture without a decisions file has none.
    for fixture in FIXTURES {
        let opts = options(fixture);
        let expected = answered_anyone(&opts);
        let generated = cognate_gen::generate(&opts).expect("generate");
        let report = serde_json::to_string_pretty(&generated.report).unwrap();
        let mut found: BTreeMap<String, String> = BTreeMap::new();
        let files = generated
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.contents.as_str()))
            .chain([("cognate/report.json", report.as_str())]);
        for (path, contents) in files {
            for (input, from) in anyone_inputs(fixture, path, contents) {
                let unit = generated
                    .report
                    .units
                    .iter()
                    .find(|u| u.id == format!("input:{input}"))
                    .unwrap_or_else(|| panic!("{fixture}/{path}: no unit for {input}"));
                let source = unit.source.clone().unwrap_or_default();
                // The decision binds this input's own file: the handler the input belongs to.
                if let Some(file) = expected.get(&input) {
                    assert!(
                        source.starts_with(&format!("{file}:")),
                        "{fixture}: {input} comes from {source}, its decision binds {file}"
                    );
                }
                let again = found.insert(input.clone(), format!("{from} ({path})"));
                assert!(again.is_none(), "{fixture}: {input} twice");
            }
        }
        assert_eq!(
            found.keys().collect::<Vec<_>>(),
            expected.keys().collect::<Vec<_>>(),
            "{fixture}: the inputs that let anyone submit them ({found:?}) aren't the ones its decisions file answers `anyone`"
        );
        let warned: Vec<&String> = generated
            .report
            .warnings
            .iter()
            .filter(|w| w.contains("lets anyone submit"))
            .collect();
        assert_eq!(warned.len(), expected.len(), "{fixture}: {warned:?}");
        for input in expected.keys() {
            assert!(
                warned
                    .iter()
                    .any(|w| w.contains(&format!("`input:{input}`"))),
                "{fixture}: no warning for {input}: {warned:?}"
            );
        }
        if *fixture == "routes-app" {
            // The inputs a fixture lets anyone submit: the rafts and skiffs routes', for the
            // route-methods table's rows.
            assert_eq!(
                found.keys().collect::<Vec<_>>(),
                ["RaftShowInput", "SkiffAttachInput", "SkiffStoreInput"],
                "{found:?}"
            );
            for (input, action) in [
                (
                    "RaftShowInput",
                    r"`App\Http\Controllers\RaftController@show`",
                ),
                (
                    "SkiffAttachInput",
                    r"`App\Http\Controllers\SkiffController@attach`",
                ),
                (
                    "SkiffStoreInput",
                    r"`App\Http\Controllers\SkiffController@store`",
                ),
            ] {
                assert!(found[input].contains(action), "{found:?}");
            }
        }
    }
}

/// The inputs a fixture's decisions file answers `anyone` for, with the file each answer is
/// bound to, where every file it binds is unchanged.
fn answered_anyone(opts: &Options) -> BTreeMap<String, String> {
    let Some(path) = &opts.decisions else {
        return BTreeMap::new();
    };
    let file: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let current = |b: &serde_json::Value| {
        cognate_gen::decisions::file_sha256(&opts.app_dir, b["file"].as_str().unwrap()).as_deref()
            == b["sha256"].as_str()
    };
    let mut out = BTreeMap::new();
    for d in file["decisions"].as_array().unwrap() {
        let Some(input) = d["unit"].as_str().and_then(|u| u.strip_prefix("input:")) else {
            continue;
        };
        let binds = &d["binds"];
        if d["answer"] == "anyone"
            && current(&binds["input"])
            && binds["middleware"]
                .as_array()
                .into_iter()
                .flatten()
                .all(current)
        {
            out.insert(
                input.to_owned(),
                binds["input"]["file"].as_str().unwrap().to_owned(),
            );
        }
    }
    out
}

/// Each `validate(anyone` in a generated file, with the input it marks and the doc line that
/// names the handler; one anywhere but on an input fails.
fn anyone_inputs(fixture: &str, path: &str, contents: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for (at, _) in contents.match_indices("validate(anyone") {
        let rest = &contents[at..];
        let end = rest
            .find("pub struct ")
            .unwrap_or_else(|| panic!("{fixture}/{path}: `validate(anyone` outside an input"));
        assert!(
            rest[..end]
                .lines()
                .skip(1)
                .filter(|l| !l.trim().is_empty())
                .all(|l| l.trim_start().starts_with("#[")),
            "{fixture}/{path}: `validate(anyone` outside an input"
        );
        let name: String = rest[end + "pub struct ".len()..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        let doc = &contents[..at];
        let from = doc
            .rfind("/// From ")
            .map(|s| doc[s..].lines().next().unwrap_or_default().to_owned())
            .unwrap_or_default();
        found.push((name, from));
    }
    found
}

#[test]
fn an_anyone_answer_goes_stale_when_its_handler_changes() {
    // routes-app's decisions file lets anyone submit the rafts input, bound to the handler's
    // file: once that file changes, the answer no longer applies, the input refuses every
    // request again and the report asks again, saying why. The skiffs inputs' answers, bound to
    // another file, still apply.
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    copy_tree(&root().join("tests/fixtures/routes-app/app"), &app);
    let handler = app.join("app/Http/Controllers/RaftController.php");
    let mut text = std::fs::read_to_string(&handler).unwrap();
    text.push_str("// changed after the decision\n");
    std::fs::write(&handler, text).unwrap();
    let mut opts = options("routes-app");
    opts.app_dir = app;
    assert_eq!(
        answered_anyone(&opts).keys().collect::<Vec<_>>(),
        ["SkiffAttachInput", "SkiffStoreInput"]
    );
    let generated = cognate_gen::generate(&opts).expect("generate");
    let report = serde_json::to_value(&generated.report).unwrap();
    let item = report["needs_decision"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["unit"] == "input:RaftShowInput")
        .unwrap_or_else(|| panic!("{}", report["needs_decision"]));
    assert!(
        item["stale"]
            .as_str()
            .unwrap()
            .contains("RaftController.php` changed since the decision"),
        "{item}"
    );
    let decided: Vec<&str> = report["decided"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["unit"].as_str().unwrap())
        .collect();
    assert_eq!(
        decided,
        ["input:SkiffAttachInput", "input:SkiffStoreInput"],
        "{}",
        report["decided"]
    );
    let warned: Vec<&String> = generated
        .report
        .warnings
        .iter()
        .filter(|w| w.contains("lets anyone submit"))
        .collect();
    assert_eq!(warned.len(), 2, "{warned:?}");
    assert!(
        !warned.iter().any(|w| w.contains("RaftShowInput")),
        "{warned:?}"
    );
    let inputs = file_of(&generated, "src/http/inputs/raft_controller_inputs.rs").unwrap();
    assert!(inputs.contains("cognate: needs_decision"), "{inputs}");
    assert!(!inputs.contains("validate(anyone"), "{inputs}");
}

#[test]
fn every_route_is_accounted_for() {
    for fixture in FIXTURES {
        let generated = cognate_gen::generate(&options(fixture)).unwrap();
        let r = &generated.report.routes;
        let units = generated
            .report
            .units
            .iter()
            .filter(|u| u.id.starts_with("route:"))
            .count();
        assert_eq!(
            units, r.total,
            "{fixture}: one route unit per route:list entry"
        );
        let unregistered = generated
            .report
            .units
            .iter()
            .filter(|u| u.id.starts_with("route:") && u.file.is_none())
            .count();
        assert_eq!(r.registered + unregistered, r.total, "{fixture}");
    }
}

#[test]
fn literal_and_query_handlers_are_translated() {
    let out = outputs("diff-app");
    let closures = &out["src/http/handlers/closures.rs"];
    assert!(
        closures.contains("\"app\": (\"diff-fixture\".to_owned())"),
        "{closures}"
    );
    let notes = &out["src/http/handlers/note_controller.rs"];
    assert!(
        notes.contains("Note::query().order_by(Note::id).get().await?"),
        "{notes}"
    );
    assert!(
        notes.contains("match Note::find(note_key).await? {"),
        "{notes}"
    );
    // A body that can't be translated in full is a 501 stub, never half a translation.
    assert!(
        notes.contains(
            "pub async fn store() -> laravel::Result<Response> {\n    laravel::abort!(501);"
        ),
        "{notes}"
    );
}

#[test]
fn the_translator_fixture_is_translated_in_full() {
    let generated = cognate_gen::generate(&options("translate-app")).unwrap();
    let c = &generated.report.coverage;
    // Every body is translated, except the command that holds dynamic PHP on purpose (below).
    let dynamic = generated
        .report
        .units
        .iter()
        .filter(|u| u.gaps.iter().any(|g| g.class == GapClass::Dynamic))
        .count();
    assert_eq!(dynamic, 1, "{:#?}", generated.report.units);
    // A service only a Livewire component uses runs in PHP: its untranslated method is counted
    // as forwarded (`a_service_only_forwarded_code_uses_runs_in_php`).
    assert_eq!(
        c.methods_translated + dynamic + c.methods_forwarded,
        c.methods_total,
        "{:#?}",
        generated.report.units
    );
    assert_eq!(
        generated.report.routes.complete,
        generated.report.routes.total
    );
}

#[test]
fn dynamic_php_is_reported_where_translation_had_already_stopped() {
    let generated = cognate_gen::generate(&options("translate-app")).unwrap();
    let unit = generated
        .report
        .units
        .iter()
        .find(|u| u.id == "command:definitions:load")
        .expect("the command's unit");
    let found: Vec<(GapClass, &str, Option<&str>)> = unit
        .gaps
        .iter()
        .map(|g| (g.class, g.construct.as_str(), g.location.as_deref()))
        .collect();
    // The injected `Filesystem` and `base_path()` are translated (v0.9); translation stops at
    // line 21 (`require $path`), and the dynamic construct after it is still reported, each with
    // its line.
    assert_eq!(
        found,
        vec![
            (
                GapClass::Dynamic,
                "require (computed path)",
                Some("app/Console/Commands/LoadDefinition.php:21")
            ),
            (
                GapClass::Dynamic,
                "call_user_func()",
                Some("app/Console/Commands/LoadDefinition.php:22")
            ),
        ]
    );
}

/// The worker fixture: its commands and its job are translated in full, with what PHP's console,
/// file system, HTTP client and queue options become.
#[test]
fn the_worker_fixture_is_translated_in_full() {
    use cognate_gen::report::{Kind, Status};
    let generated = cognate_gen::generate(&options("worker-app")).unwrap();
    for u in &generated.report.units {
        if matches!(u.kind, Kind::Command | Kind::Job) {
            assert_eq!(u.status, Status::Generated, "{}: {:#?}", u.id, u.gaps);
        }
    }
    let job = file_of(&generated, "src/jobs/notify_partner_of_paid_invoice.rs").expect("the job");
    for part in [
        "tries = 3, backoff = [45.seconds(), 600.seconds()]",
        "async fn handle(self, attempt: &Attempt)",
        "crate::php_hash::hash_hmac_sha256(",
        "crate::http_client::Pending::new(\"POST\"",
        ".successful()",
        "laravel::time::SignedDuration::from_secs(",
    ] {
        assert!(job.contains(part), "{part}\n{job}");
    }
    let archive = file_of(&generated, "src/console/archive_reports.rs").expect("a command");
    for part in [
        "crate::console_php::directories(",
        "crate::console_php::all_files(",
        "crate::console_php::glob(",
        "continue;",
        "crate::console::summarize_orders::run(",
        "&mut crate::console_php::Out::Silent",
    ] {
        assert!(archive.contains(part), "{part}\n{archive}");
    }
    let summarize = file_of(&generated, "src/console/summarize_orders.rs").expect("a command");
    for part in [
        "crate::app_code::order_stats_count_open()",
        "crate::services::services::ReportFormatter::new()",
        "out.table(",
        "crate::console_php::ProgressBar::new(out",
    ] {
        assert!(summarize.contains(part), "{part}\n{summarize}");
    }
    assert!(file_of(&generated, "src/http_client.rs").is_some());
    assert!(file_of(&generated, "src/console_php.rs").is_some());
}

/// The fleet fixture: everything its route reaches is translated, with the v0.10 rules.
#[test]
fn the_fleet_fixture_is_translated_in_full() {
    use cognate_gen::report::Status;
    let generated = cognate_gen::generate(&options("fleet-app")).unwrap();
    // The services the route reaches; the value object that holds models, the class with
    // Eloquent queries and the exceptions are translated by the handler rules instead.
    for id in [
        "handler:App\\Http\\Controllers\\ShipmentController@quote",
        "service:App\\Shipping\\BasePricer",
        "service:App\\Shipping\\Pricers\\FlatPricer",
        "service:App\\Shipping\\Pricers\\ExpressPricer",
        "service:App\\Shipping\\Rounders\\CeilRounder",
        "service:App\\Shipping\\Rounders\\ExactRounder",
        "service:App\\Shipping\\TariffBook",
        "service:App\\Shipping\\Tariffs\\StandardTariff",
        "service:App\\Shipping\\Tariffs\\RushTariff",
        "function:App\\Shipping\\ShippingDesk::quote",
        // A nullable JSON column's element with a default, a field checked against null in the
        // branch's condition, `fresh()->loadMissing()` as an argument.
        "job:App\\Jobs\\SortParcel",
        "job:App\\Jobs\\RecountDepot",
    ] {
        let u = generated
            .report
            .units
            .iter()
            .find(|u| u.id == id)
            .unwrap_or_else(|| panic!("no unit {id}"));
        assert_eq!(u.status, Status::Generated, "{}: {:#?}", u.id, u.gaps);
    }
    let all: String = generated
        .files
        .iter()
        .map(|f| f.contents.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    for part in [
        "pub struct Manifest {",
        "Box<dyn crate::services::shipping_contracts::Pricer>",
        "crate::php::must_some::<()>(None, \"decrement\")",
        "update_values(laravel::db::Values::new()",
        "cognate_changes",
        "crate::php::input_integer(",
        "crate::php::mb_substr(",
        "impl Pricer for FlatPricer",
        "-> php_rt::Result<Option<Box<dyn Tariff>>>",
        "Target class [{}] does not exist.",
        "checked against null above",
        // A flag set again in a branch keeps its run-time value (not folded to the literal).
        "oversize = false;",
        "depot_ref: (parcel.depot_id.clone()).expect(\"checked against null above\")",
        "\"overweight_grams\", false)?, serde_json::json!(0_i64))",
        "loaded.load(Parcel::depot).await?;",
        "for d in Depot::query()",
    ] {
        assert!(all.contains(part), "missing: {part}");
    }
    // `->get()->filter(fn)->each(fn => Job::dispatch(..))`: a loop over the query's models. The
    // function stays partial with the (a) gap of a push a caller's transaction would hold.
    let recount = generated
        .report
        .units
        .iter()
        .find(|u| u.id == "function:App\\Jobs\\SortParcel::recount")
        .expect("no unit recount");
    assert!(
        recount
            .gaps
            .iter()
            .all(|g| g.construct == "job pushed to a queue inside a transaction"),
        "{:#?}",
        recount.gaps
    );
}

/// The sync fixture: the find-or-create family on observed models, `Model::count()`, a nullsafe
/// model method and row locks are translated in full.
#[test]
fn the_sync_fixture_is_translated_in_full() {
    use cognate_gen::report::{Kind, Status};
    let generated = cognate_gen::generate(&options("sync-app")).unwrap();
    for u in &generated.report.units {
        if matches!(u.kind, Kind::Command | Kind::Job | Kind::Route) {
            assert_eq!(u.status, Status::Generated, "{}: {:#?}", u.id, u.gaps);
        }
    }
    let sync = file_of(&generated, "src/console/sync_greenhouse.rs").expect("a command");
    for part in [
        "Bed::first_or_create(Bed::code.eq(",
        "laravel::model::FoundOrCreated::Created(cognate_row) => (cognate_row, true)",
        "crate::app_code::seedling_observer_updated(",
        "crate::app_code::growth_ledger_saved(",
        "let (mut roof, mut cognate_exists_roof) = match",
        "__connection: Default::default()",
        "if cognate_exists_roof {",
        "crate::php::json_identical(&roof.settings, &cognate_was_roof_settings)",
        "Some(cognate_of) => crate::app_code::bed_tallest_seedling(",
        "i64::try_from(Bed::query().count().await?).unwrap_or(i64::MAX)",
    ] {
        assert!(sync.contains(part), "{part}\n{sync}");
    }
    let claim = file_of(&generated, "src/console/claim_tray.rs").expect("a command");
    assert!(
        claim.contains(".lock_for_update().skip_locked().first().await?"),
        "{claim}"
    );
    let summary =
        file_of(&generated, "src/http/handlers/bed_controller.rs").expect("the summary handler");
    assert!(
        summary.contains(".shared_lock().exists().await?"),
        "{summary}"
    );
    let weather = file_of(&generated, "src/console/pull_weather.rs").expect("a command");
    for part in [
        ".as_form().data(serde_json::json!(",
        ".query(serde_json::json!(",
        ".retry(3_i64, None, 20_i64, None, true)",
        ".retry(2_i64, None, 0_i64, None, false)",
        "crate::http_client::pool(vec![(crate::http_client::Key::Name(\"ahead\"), ",
        ".response(&crate::http_client::Key::Index(0), \"status\")?.status()",
    ] {
        assert!(weather.contains(part), "{part}\n{weather}");
    }
    let functions = file_of(&generated, "src/app_code.rs").expect("the app's functions");
    for part in [
        ".retry(3_i64, Some(vec![15_i64, 5_i64]), 0_i64, None, true)",
        "Some(crate::http_client::When::new(|cognate_e: &crate::errors::Exception|",
        ".timeout((1_i64) as f64)",
    ] {
        assert!(functions.contains(part), "{part}\n{functions}");
    }
    let job = file_of(&generated, "src/jobs/poll_station.rs").expect("the job");
    for part in [
        "tries = 4, max_errors = 2, timeout = 25.seconds(), backoff = [2.seconds(), 5.seconds()]",
        "async fn failed(self, cognate_error: &laravel::Error) -> laravel::Result<()> {",
    ] {
        assert!(job.contains(part), "{part}\n{job}");
    }
}

#[test]
fn the_console_fixtures_are_translated_in_full() {
    use cognate_gen::report::{Kind, Status};
    let generated = cognate_gen::generate(&options("catalog-app")).unwrap();
    for u in &generated.report.units {
        if matches!(u.kind, Kind::Command | Kind::Function) {
            assert_eq!(u.status, Status::Generated, "{}: {:#?}", u.id, u.gaps);
        }
    }
    let sync = file_of(&generated, "src/console/sync_formats.rs").expect("a command");
    for part in [
        "crate::services::formats_contracts::dyn_lending_format",
        "for cognate_entry",
        "crate::app_code::branch_format_assign_all(",
    ] {
        assert!(sync.contains(part), "{part}\n{sync}");
    }
    let room = file_of(&generated, "src/console/open_reading_room.rs").expect("a command");
    for part in [
        "crate::php::hashed_cast(&",
        ".update_values(laravel::db::Values::new()",
        "crate::php::json_union(",
    ] {
        assert!(room.contains(part), "{part}\n{room}");
    }
    let register = file_of(&generated, "src/console/fill_register.rs").expect("a command");
    for part in [
        "crate::php::random_pick(&",
        ".delete().await?).unwrap_or(i64::MAX)",
    ] {
        assert!(register.contains(part), "{part}\n{register}");
    }
    let functions = file_of(&generated, "src/app_code.rs").expect("the app's functions");
    for part in [
        "crate::php::group_by(",
        "crate::php::sort_by_int(",
        ".pluck(Format::key_column).await?",
    ] {
        assert!(functions.contains(part), "{part}\n{functions}");
    }
    let cov = &generated.report.coverage;
    assert!(
        cov.expressions_translated <= cov.expressions_total,
        "catalog-app: {} of {}",
        cov.expressions_translated,
        cov.expressions_total
    );
    let generated = cognate_gen::generate(&options("campus-app")).unwrap();
    let cov = &generated.report.coverage;
    assert!(
        cov.expressions_translated <= cov.expressions_total,
        "campus-app: {} of {}",
        cov.expressions_translated,
        cov.expressions_total
    );
    for u in &generated.report.units {
        if matches!(u.kind, Kind::Command | Kind::Function) {
            assert_eq!(u.status, Status::Generated, "{}: {:#?}", u.id, u.gaps);
        }
    }
    let open = file_of(&generated, "src/console/open_campus.rs").expect("a command");
    for part in [
        "crate::bridge::call(\"stancl_tenancy\", \"campusFirstOrCreate\"",
        "crate::bridge::run_in::<(), _>(",
        "crate::bridge::central::<(), _>(",
    ] {
        assert!(open.contains(part), "{part}\n{open}");
    }
    let unit = generated
        .report
        .units
        .iter()
        .find(|u| u.id == "command:campus:open")
        .expect("the command's unit");
    assert!(
        unit.bridged
            .iter()
            .any(|b| b.strategy == cognate_gen::report::Bridge::AdapterCall
                && b.how.contains("Why PHP")),
        "{:#?}",
        unit.bridged
    );
    let manifest = file_of(&generated, "cognate/bridge-adapters.json").expect("the manifest");
    assert!(
        manifest.contains("\"class\": \"App\\\\Models\\\\Campus\""),
        "{manifest}"
    );
}

#[test]
fn the_php_apps_database_cache_store_is_shared() {
    use cognate_gen::report::Status;
    let generated = cognate_gen::generate(&options("cache-app")).unwrap();
    let cov = &generated.report.coverage;
    assert!(
        cov.expressions_translated <= cov.expressions_total,
        "cache-app: {} of {}",
        cov.expressions_translated,
        cov.expressions_total
    );
    let status = |id: &str| {
        generated
            .report
            .units
            .iter()
            .find(|u| u.id == id)
            .unwrap_or_else(|| panic!("no unit {id}"))
    };
    for id in [
        "command:ferry:timetable",
        "command:ferry:fares",
        "command:ferry:refresh",
    ] {
        let u = status(id);
        assert_eq!(u.status, Status::Generated, "{id}: {:#?}", u.gaps);
    }
    // A date in the value: `serialize()` would write a Carbon object.
    let since = status("command:ferry:since");
    assert_ne!(since.status, Status::Generated);
    assert!(
        since
            .gaps
            .iter()
            .any(|g| g.evidence.contains("created_at") && g.evidence.contains("Carbon")),
        "{:#?}",
        since.gaps
    );
    let report = serde_json::to_value(&generated.report).unwrap();
    assert!(
        report["review"]
            .as_array()
            .is_none_or(|items| items.iter().all(|i| i["kind"] != "cache")),
        "{}",
        report["review"]
    );
    let functions = file_of(&generated, "src/app_code.rs").expect("the app's functions");
    for part in [
        "crate::php_cache::remember::<serde_json::Value, _>(&cognate_cache_key, crate::php_cache::Ttl::Forever, true, async || -> laravel::Result<serde_json::Value> {",
        "crate::php_cache::remember::<i64, _>(&cognate_cache_key, crate::php_cache::Ttl::Seconds(cognate_cache_ttl), false,",
        "crate::php_cache::forget(&cognate_cache_key).await?;",
        "return Ok(cognate_cached);",
        ").kind).ok().and_then(|cognate_v| cognate_v.as_str().map(str::to_owned))",
    ] {
        assert!(functions.contains(part), "{part}\n{functions}");
    }
    let cache = file_of(&generated, "src/php_cache.rs").expect("the cache store");
    for part in [
        "\"array\" => Ok(Store::Array),",
        "\"database\" => Ok(Store::Database {",
        "setting(Some(\"CACHE_STORE\"), Some(\"database\"))",
        "setting(Some(\"DB_CACHE_TABLE\"), Some(\"cache\"))",
        "slug(&setting_text(\"APP_NAME\", \"laravel\"), '-')?",
        "\"file\" => Err(fail(",
        "pub fn php_serialize(",
    ] {
        assert!(cache.contains(part), "{part}\n{cache}");
    }
    let app = file_of(&generated, "src/app.rs").expect("src/app.rs");
    assert!(
        app.contains("middleware.append(crate::php_cache::scope);"),
        "{app}"
    );
    let lib = file_of(&generated, "src/lib.rs").expect("src/lib.rs");
    assert!(lib.contains("pub mod php_cache;"), "{lib}");
    // catalog-app's default store is `file`: rule (A) and its decision stay.
    let catalog = cognate_gen::generate(&options("catalog-app")).unwrap();
    assert!(file_of(&catalog, "src/php_cache.rs").is_none());
}

#[test]
fn an_updated_observer_reads_what_each_update_changed() {
    use cognate_gen::report::{Kind, Status};
    let generated = cognate_gen::generate(&options("marina-app")).unwrap();
    for u in &generated.report.units {
        if matches!(u.kind, Kind::Command | Kind::Function) {
            assert_eq!(u.status, Status::Generated, "{}: {:#?}", u.id, u.gaps);
        }
    }
    // A flag per compared value and one for `updated_at`, then the changes before the observer.
    let open = file_of(&generated, "src/console/open_harbour.rs").expect("a command");
    for part in [
        "let cognate_d0 = ",
        "let cognate_du = ",
        "let cognate_changes = ",
        "if cognate_d0 || cognate_d1",
        // `creating` on the new model, before the insert (v0.12, `body_hooks.rs`).
        "None => { let cognate_draft = Warden { ",
        "crate::app_code::warden_observer_creating(cognate_draft.clone()).await?",
    ] {
        assert!(open.contains(part), "{part}\n{open}");
    }
    // `ValidationException::withMessages()` in the observer: laravel-rust's `InvalidInput`.
    let functions = file_of(&generated, "src/app_code.rs").expect("the app's functions");
    assert!(
        functions.contains(
            "laravel::Error::new(422_u16, laravel::validation::InvalidInput::new().with("
        ),
        "{functions}"
    );
    let sync = file_of(&generated, "src/console/sync_beacons.rs").expect("a command");
    for part in ["let cognate_d0 = ", "let cognate_changes = "] {
        assert!(sync.contains(part), "{part}\n{sync}");
    }
    let cov = &generated.report.coverage;
    assert!(
        cov.expressions_translated <= cov.expressions_total,
        "marina-app: {} of {}",
        cov.expressions_translated,
        cov.expressions_total
    );
}

#[test]
fn no_unit_counts_more_expressions_than_it_has() {
    // Lesson #176: a statement two rules translate, a callback, an unrolled loop's copies were
    // credited twice; the report's per-unit numbers must stay at or below their totals.
    for fixture in FIXTURES {
        let generated = cognate_gen::generate(&options(fixture)).unwrap();
        for u in &generated.report.units {
            let get = |k: &str| u.details.get(k).and_then(serde_json::Value::as_u64);
            if let (Some(t), Some(n)) = (get("expressions_translated"), get("expressions")) {
                assert!(t <= n, "{fixture}: {}: {t} of {n}", u.id);
            }
            if let (Some(t), Some(n)) = (get("methods_translated"), get("methods")) {
                assert!(t <= n, "{fixture}: {}: {t} of {n} methods", u.id);
            }
        }
        let cov = &generated.report.coverage;
        assert!(
            cov.expressions_translated <= cov.expressions_total,
            "{fixture}: {} of {}",
            cov.expressions_translated,
            cov.expressions_total
        );
    }
}

#[test]
fn the_garden_fixture_is_translated_in_full() {
    use cognate_gen::report::{Kind, Status};
    let generated = cognate_gen::generate(&options("garden-app")).unwrap();
    for u in &generated.report.units {
        // `garden:log` keeps its run-time gaps (a date-cast text off PostgreSQL), checked below.
        if matches!(u.kind, Kind::Command | Kind::Function) && u.id != "command:garden:log" {
            assert_eq!(u.status, Status::Generated, "{}: {:#?}", u.id, u.gaps);
        }
    }
    let plan = file_of(&generated, "src/console/plan_beds.rs").expect("a command");
    for part in [
        "crate::clock::sub_months(",
        "crate::clock::add_days(",
        "crate::clock::diff_in_months(",
        "crate::clock::diff_in_days(",
        "crate::clock::lt(",
        "crate::clock::php_format(",
        "continue;",
        "break;",
        "php_rt::expect_float(",
    ] {
        assert!(plan.contains(part), "{part}\n{plan}");
    }
    let sow = file_of(&generated, "src/app_code.rs").expect("the app's functions");
    for part in ["php_rt::array_rand(&", "php_rt::mt_rand_range("] {
        assert!(sow.contains(part), "{part}\n{sow}");
    }
    let tally = file_of(&generated, "src/console/sow_rows.rs").expect("a command");
    assert!(tally.contains("crate::php::no_row()"), "{tally}");
    // Text into a `date`-cast attribute: the day on PostgreSQL, a run-time error elsewhere; a
    // model method on a model that may be null: PHP's `Error` when it is (v0.12).
    let log = file_of(&generated, "src/console/log_harvest.rs").expect("a command");
    for part in ["crate::php::date_cast_from_text(", "crate::php::must_some("] {
        assert!(log.contains(part), "{part}\n{log}");
    }
    let unit = generated
        .report
        .units
        .iter()
        .find(|u| u.id == "command:garden:log")
        .expect("the command's unit");
    assert!(
        unit.gaps
            .iter()
            .any(|g| g.construct.contains("other than PostgreSQL")),
        "{:#?}",
        unit
    );
    let cov = &generated.report.coverage;
    assert!(
        cov.expressions_translated <= cov.expressions_total,
        "garden-app: {} of {}",
        cov.expressions_translated,
        cov.expressions_total
    );
}

#[test]
fn a_cache_over_the_database_waits_for_a_recompute_decision() {
    // catalog-app's decisions file answers `recompute`; without it the outline is a gap with a
    // review entry that proposes the answer.
    let mut opts = options("catalog-app");
    opts.decisions = None;
    let generated = cognate_gen::generate(&opts).expect("generate");
    let report = serde_json::to_value(&generated.report).unwrap();
    let item = report["review"]
        .as_array()
        .and_then(|items| items.iter().find(|i| i["kind"] == "cache"))
        .unwrap_or_else(|| panic!("no cache review entry: {}", report["review"]));
    assert_eq!(item["unit"], "cache:app/Models/Edition.php:36");
    assert_eq!(item["proposed"]["answer"], "recompute");
    assert!(
        item["why"].as_str().is_some_and(
            |w| w.contains("the default store `file` (driver `file`) isn't `database`")
        ),
        "{}",
        item["why"]
    );
    let outline = generated
        .report
        .units
        .iter()
        .find(|u| {
            u.gaps
                .iter()
                .any(|g| g.construct.contains("over values read at run time"))
        })
        .expect("the outline's unit");
    assert_ne!(outline.status, cognate_gen::report::Status::Generated);
    // Approved by a human: the review file's `decisions` is a decisions file.
    let review: serde_json::Value =
        serde_json::from_str(&file_of(&generated, "cognate/review.json").unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("decisions.json");
    std::fs::write(&path, review["decisions"].to_string()).unwrap();
    opts.decisions = Some(path);
    let decided = cognate_gen::generate(&opts).expect("generate");
    let report = serde_json::to_value(&decided.report).unwrap();
    assert!(
        report["decided"].as_array().is_some_and(|d| d
            .iter()
            .any(|d| d["unit"] == "cache:app/Models/Edition.php:36")),
        "{}",
        report["decided"]
    );
}

#[test]
fn served_disks_are_generated_on_their_php_uris() {
    let generated = cognate_gen::generate(&options("translate-app")).unwrap();
    for label in [
        "GET|HEAD storage/{path}",
        "PUT storage/{path}",
        "GET|HEAD exports/{path}",
        "PUT exports/{path}",
    ] {
        let unit = generated
            .report
            .units
            .iter()
            .find(|u| u.id == format!("route:{label}"))
            .unwrap_or_else(|| panic!("{label}"));
        assert_eq!(
            unit.status,
            cognate_gen::report::Status::Generated,
            "{label}"
        );
        assert!(unit.gaps.is_empty(), "{label}: {:?}", unit.gaps);
    }
    let out = outputs("translate-app");
    let plain = &out["src/routes/plain.rs"];
    assert!(
        plain.contains("route.get(\"/storage/{*path}\", handlers::storage::serve_local)\n        .middleware(crate::route_check::route_check);"),
        "{plain}"
    );
    assert!(
        plain.contains("handlers::storage::receive_exports"),
        "{plain}"
    );
    let storage = &out["src/http/handlers/storage.rs"];
    assert!(
        storage.contains("root: \"storage/app/private\""),
        "{storage}"
    );
    assert!(storage.contains("public: true"), "{storage}");
}

fn file_of(generated: &cognate_gen::Generated, path: &str) -> Option<String> {
    generated
        .files
        .iter()
        .find(|f| f.path == path)
        .map(|f| f.contents.clone())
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

#[test]
fn an_input_behind_an_authenticating_middleware_is_derived() {
    // flow-app without its decisions file: the client middleware refuses with 401 and records
    // the client on the request, so the generator proves the input's authorization itself.
    let mut opts = options("flow-app");
    opts.decisions = None;
    let generated = cognate_gen::generate(&opts).expect("generate");
    let report = serde_json::to_value(&generated.report).unwrap();
    let derived = report["derived"].as_array().expect("derived");
    assert_eq!(derived.len(), 1, "{derived:?}");
    assert_eq!(derived[0]["unit"], "input:AdmitStoreInput");
    assert_eq!(derived[0]["answer"], "middleware");
    assert_eq!(
        derived[0]["middleware"],
        serde_json::json!([r"App\Http\Middleware\ResolveClient"])
    );
    let evidence = &derived[0]["evidence"][0];
    assert_eq!(evidence["file"], "app/Http/Middleware/ResolveClient.php");
    assert_eq!(evidence["sha256"].as_str().unwrap().len(), 64);
    assert!(
        evidence["guards"][0]
            .as_str()
            .unwrap()
            .starts_with("app/Http/Middleware/ResolveClient.php:"),
        "{evidence}"
    );
    assert!(!evidence["records"].as_array().unwrap().is_empty());
    assert_eq!(report["needs_decision"], serde_json::json!([]));
    assert!(report.get("review").is_none());
    assert!(file_of(&generated, "cognate/review.json").is_none());
    let inputs = file_of(&generated, "src/http/inputs/admit_controller_inputs.rs").unwrap();
    assert!(
        inputs.contains("authorization derived from the route's middleware"),
        "{inputs}"
    );
    assert!(
        inputs.contains(r#"passed(request, &["App\\Http\\Middleware\\ResolveClient"])"#),
        "{inputs}"
    );
    assert!(!inputs.contains("validate(anyone"), "{inputs}");
}

#[test]
fn an_input_the_generator_cant_prove_goes_to_the_review_list() {
    // The same app, with a middleware that checks the key but doesn't record the caller: no
    // proof, so the input keeps refusing, and the review list says what was found, proposes a
    // decision and tells the code owner what to change.
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    copy_tree(&root().join("tests/fixtures/flow-app/app"), &app);
    let mw = app.join("app/Http/Middleware/ResolveClient.php");
    let text = std::fs::read_to_string(&mw).unwrap();
    let changed = text.replace(
        "        $request->attributes->set('client', $client);\n",
        "",
    );
    assert_ne!(text, changed);
    std::fs::write(&mw, changed).unwrap();
    let mut opts = options("flow-app");
    opts.app_dir = app;
    opts.decisions = None;
    let generated = cognate_gen::generate(&opts).expect("generate");
    let report = serde_json::to_value(&generated.report).unwrap();
    assert!(report.get("derived").is_none());
    assert_eq!(report["needs_decision"][0]["unit"], "input:AdmitStoreInput");
    let item = &report["review"][0];
    assert_eq!(item["unit"], "input:AdmitStoreInput");
    assert_eq!(item["kind"], "authorization");
    assert!(
        item["found"][0]
            .as_str()
            .unwrap()
            .contains("records who the request is for"),
        "{item}"
    );
    assert!(
        item["owner_fix"][0]
            .as_str()
            .unwrap()
            .contains("record the caller"),
        "{item}"
    );
    assert_eq!(item["proposed"]["answer"], "middleware");
    assert_eq!(item["proposed"]["by"], "generator proposal (to review)");
    let inputs = file_of(&generated, "src/http/inputs/admit_controller_inputs.rs").unwrap();
    assert!(inputs.contains("cognate: needs_decision"), "{inputs}");
    assert!(!inputs.contains("passed(request"), "{inputs}");
    // Approved by a human: the review file's `decisions` is a decisions file.
    let review: serde_json::Value =
        serde_json::from_str(&file_of(&generated, "cognate/review.json").unwrap()).unwrap();
    assert_eq!(review["format"], "cognate.review/1");
    let path = dir.path().join("decisions.json");
    std::fs::write(&path, review["decisions"].to_string()).unwrap();
    opts.decisions = Some(path);
    let decided = cognate_gen::generate(&opts).expect("generate");
    let report = serde_json::to_value(&decided.report).unwrap();
    assert_eq!(report["decided"][0]["unit"], "input:AdmitStoreInput");
    assert!(report.get("review").is_none());
}

#[test]
fn inputs_take_their_authorization_from_middleware() {
    let out = outputs("diff-app");
    let inputs = &out["src/http/inputs/note_controller_inputs.rs"];
    assert!(
        inputs.contains("#[validate(authenticated)]\npub struct NoteStoreInput"),
        "{inputs}"
    );
    assert!(inputs.contains("pub body: Option<String>,"), "{inputs}");
}

#[test]
fn a_guard_prefix_stops_before_the_first_write() {
    let out = outputs("tenant-app");
    let notes = &out["src/http/handlers/note_controller.rs"];
    let archive = &notes[notes.find("pub async fn archive").expect("archive")..];
    // The guard is translated and answers like PHP (`abort_if(.., 404)`); the first write
    // (`$note->delete()`) and everything after it isn't: the handler answers 501 from there, and
    // nothing before the cut writes.
    assert!(archive.contains("Exception::http(404"), "{archive}");
    assert!(
        archive.contains("return Err(laravel::abort(501));"),
        "{archive}"
    );
    assert!(!archive.contains("delete"), "{archive}");
    assert!(!archive.contains("no_content"), "{archive}");
    let generated = cognate_gen::generate(&options("tenant-app")).unwrap();
    let unit = generated
        .report
        .units
        .iter()
        .find(|u| u.id == "handler:App\\Http\\Controllers\\NoteController@archive")
        .expect("unit");
    assert_eq!(
        unit.status,
        cognate_gen::report::Status::Partial,
        "{unit:#?}"
    );
    assert!(
        unit.reasons
            .iter()
            .any(|r| r.contains("NoteController.php:21 (its first write)")),
        "{unit:#?}"
    );
    // A guard prefix is never a complete route: the differential test judges only its error
    // paths, and the success path answers 501. The other four note routes are complete, so is
    // the access-key query by its `$hidden` digest (`AccessKeyController@byDigest`), each route
    // of the security-cast controller (`SafeController`) whose body is translated in full, the
    // six of the JSON columns whose cast model:show doesn't report, the two JSONs of a model
    // whose left-out column PHP's JSON leaves out too (`TideController@driftShow` and
    // `@driftBySerial`), and the read and the write of a column model:show didn't report whose
    // type the migrated database gives and whose cast the model's own literal `casts()` gives
    // (`ReefController`).
    let safe = generated
        .report
        .units
        .iter()
        .filter(|u| {
            u.id.starts_with("handler:App\\Http\\Controllers\\SafeController@")
                && u.status == cognate_gen::report::Status::Generated
        })
        .count();
    assert_eq!(generated.report.routes.complete, 4 + 1 + safe + 6 + 2 + 2);
}

/// v0.11: a middleware that reads the tenant after `$next` (the handler started it, stancl keeps
/// it for the rest of the request) runs the rest in it; the handler reads `getTenantKey()` and
/// redirects away (Symfony's page).
#[test]
fn a_middleware_reads_the_tenant_the_handler_started() {
    let out = outputs("tenant-app");
    let mw = &out["src/http/middleware/stamp_note_titles.rs"];
    assert!(
        mw.contains(
            "let (mut response, cognate_kept) = crate::bridge::keep_tenant(next.run(request)).await;"
        ),
        "{mw}"
    );
    assert!(
        mw.contains("crate::bridge::resume_tenant(cognate_kept, async move {"),
        "{mw}"
    );
    assert!(mw.contains("crate::php::coll_collapse("), "{mw}");
    assert!(mw.contains("crate::php::coll_unique("), "{mw}");
    assert!(mw.contains("crate::php::implode("), "{mw}");
    let bridge = &out["src/bridge.rs"];
    assert!(
        bridge.contains("pub async fn keep_tenant<T, F>"),
        "{bridge}"
    );
    let notes = &out["src/http/handlers/note_controller.rs"];
    let board = &notes[notes.find("pub async fn board").expect("board")..];
    assert!(board.contains("crate::php::redirect_response("), "{board}");
    assert!(!board.contains("Redirect::to("), "{board}");
    let generated = cognate_gen::generate(&options("tenant-app")).unwrap();
    for id in [
        "middleware:App\\Http\\Middleware\\StampNoteTitles",
        "handler:App\\Http\\Controllers\\NoteController@board",
    ] {
        let unit = generated
            .report
            .units
            .iter()
            .find(|u| u.id == id)
            .expect(id);
        assert_eq!(
            unit.status,
            cognate_gen::report::Status::Generated,
            "{unit:#?}"
        );
    }
}

/// A `$hidden` column leaves the model's JSON only (`toArray()`): PHP's `where()` and `orderBy()`
/// on one are plain SQL. tenant-app's `AccessKey::digest` is hidden; the access-key middleware
/// finds its key by it (where and orderBy), translated as a handler's query is
/// (`AccessKeyController@byDigest`). A query that returns the column's values stays a gap:
/// `pluck()` and `get()` of the column, whose JSON PHP leaves it out of.
#[test]
fn a_query_filters_and_orders_by_a_hidden_column() {
    let out = outputs("tenant-app");
    let mw = &out["src/http/middleware/tenant_from_access_key.rs"];
    assert!(
        mw.contains(
            "AccessKey::query().filter(AccessKey::digest.eq(digest.clone())).order_by(AccessKey::digest).first().await?"
        ),
        "{mw}"
    );
    let generated = cognate_gen::generate(&options("tenant-app")).unwrap();
    let unit = |id: &str| {
        generated
            .report
            .units
            .iter()
            .find(|u| u.id == id)
            .unwrap_or_else(|| panic!("{id}"))
            .clone()
    };
    for id in [
        "middleware:App\\Http\\Middleware\\TenantFromAccessKey",
        "handler:App\\Http\\Controllers\\AccessKeyController@byDigest",
    ] {
        let u = unit(id);
        assert_eq!(u.status, cognate_gen::report::Status::Generated, "{u:#?}");
    }
    for (method, construct) in [
        ("digests", "pluck() of a hidden model column"),
        ("listing", "get() of a hidden model column"),
    ] {
        let u = unit(&format!(
            "handler:App\\Http\\Controllers\\AccessKeyController@{method}"
        ));
        assert!(
            u.gaps
                .iter()
                .any(|g| g.construct == construct && g.evidence == "`AccessKey::digest`"),
            "{u:#?}"
        );
    }
    // The fixture's one query on a column the model doesn't map is on the column `Driftlog`
    // leaves out (`a_left_out_hidden_column_stays_out_of_json_after_a_hidden_column_query`).
    let unmapped: std::collections::BTreeSet<&str> = generated
        .report
        .units
        .iter()
        .flat_map(|u| u.gaps.iter())
        .filter(|g| g.construct == "query on a column the model doesn't map")
        .map(|g| g.evidence.as_str())
        .collect();
    assert_eq!(
        unmapped,
        std::collections::BTreeSet::from(["`Driftlog::sealed_at`"])
    );
}

/// A query by a `$hidden` column on a model that leaves out another `$hidden` column
/// (tenant-app's `TideController`): the left-out column stays out of the model's JSON, as PHP's
/// JSON leaves it out. Both hidden flags are php-facts' (`model:show`'s attributes).
/// - `Driftlog` filters and orders by its hidden `serial` (`driftBySerial`): translated in full;
///   its JSON has neither `serial` (skipped) nor `sealed_at` (left out, no field).
/// - The same query on `Kelpbed` (`kelpBySerial`), whose own `reveal()` calls
///   `makeVisible('sealed_at')`, answers 501 naming the column and `makeVisible`.
/// - A query ordered by the left-out `sealed_at` (`driftBySeal`) stays a gap naming it: a hidden
///   column a query may use is a field of the model, and a left-out column isn't one.
#[test]
fn a_left_out_hidden_column_stays_out_of_json_after_a_hidden_column_query() {
    let out = outputs("tenant-app");
    let model = &out["src/models/driftlog.rs"];
    assert!(
        model.contains("    #[serde(skip)]\n    pub serial: String,"),
        "{model}"
    );
    assert!(!model.contains("sealed_at"), "{model}");
    let tide = &out["src/http/handlers/tide_controller.rs"];
    assert!(
        tide.contains("Driftlog::query().filter(Driftlog::serial.eq("),
        "{tide}"
    );
    assert!(tide.contains(".order_by(Driftlog::serial)"), "{tide}");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let units = report["units"].as_array().unwrap();
    let unit = |method: &str| {
        let id = format!("handler:App\\Http\\Controllers\\TideController@{method}");
        units
            .iter()
            .find(|u| u["id"] == id.as_str())
            .unwrap_or_else(|| panic!("{id}"))
            .clone()
    };
    let gaps = |u: &serde_json::Value| -> Vec<(String, String)> {
        u["gaps"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|g| {
                (
                    g["construct"].as_str().unwrap_or("").to_owned(),
                    g["evidence"].as_str().unwrap_or("").to_owned(),
                )
            })
            .collect()
    };
    let drift = unit("driftBySerial");
    assert_eq!(drift["status"], "generated", "{drift:#}");
    assert!(gaps(&drift).is_empty(), "{drift:#}");
    let kelp = gaps(&unit("kelpBySerial"));
    assert!(
        kelp.iter().any(|(c, e)| {
            c == "JSON of a model with a column the model leaves out"
                && e.contains("`kelpbeds.sealed_at`")
                && e.contains("makeVisible")
        }),
        "{kelp:?}"
    );
    let seal = gaps(&unit("driftBySeal"));
    assert!(
        seal.iter().any(|(c, e)| {
            c == "query on a column the model doesn't map" && e == "`Driftlog::sealed_at`"
        }),
        "{seal:?}"
    );
}

/// v0.11: collections of values, a `map()` callback with statements, `get($columns)` read through
/// a model method, `getAttributes()` after `firstOrNew()` + `save()` and `firstOrCreate()`, an
/// eager load read where it was loaded, and a view name computed at run time over the app's own
/// view namespace.
#[test]
fn the_v0_11_collection_and_view_rules() {
    let out = outputs("coll-app");
    let genres = &out["src/http/handlers/genre_controller.rs"];
    assert!(
        genres.contains("crate::php::block::<serde_json::Value, _>(async {"),
        "{genres}"
    );
    assert!(genres.contains("crate::php::coll_collapse("), "{genres}");
    assert!(
        genres.contains("crate::php::strict_text(cognate_item)?"),
        "{genres}"
    );
    assert!(genres.contains(".to_lowercase()"), "{genres}");
    assert!(genres.contains("match cognate_view.as_str()"), "{genres}");
    assert!(
        genres.contains("\"catalog::cover\" | \"catalog::spine\""),
        "{genres}"
    );
    assert!(genres.contains("No hint path defined for"), "{genres}");
    let app = &out["src/app.rs"];
    assert!(
        app.contains("views.namespace(\"catalog\", \"resources/views-ns/catalog\");"),
        "{app}"
    );
    assert!(out.contains_key("resources/views-ns/catalog/cover.html"));
    assert!(out.contains_key("resources/views-ns/catalog/spine.html"));
    assert!(genres.contains("crate::php::php_json_encode"), "{genres}");
    let shelves = &out["src/http/handlers/shelf_controller.rs"];
    assert!(
        shelves.contains(".with(Shelf::books.with(Book::shelf))"),
        "{shelves}"
    );
    let generated = cognate_gen::generate(&options("coll-app")).unwrap();
    for id in [
        "handler:App\\Http\\Controllers\\GenreController@featured",
        "handler:App\\Http\\Controllers\\GenreController@copies",
        "handler:App\\Http\\Controllers\\GenreController@stock",
        "handler:App\\Http\\Controllers\\GenreController@page",
    ] {
        let unit = generated
            .report
            .units
            .iter()
            .find(|u| u.id == id)
            .expect(id);
        assert_eq!(
            unit.status,
            cognate_gen::report::Status::Generated,
            "{unit:#?}"
        );
    }
    let cov = &generated.report.coverage;
    assert!(
        cov.expressions_translated <= cov.expressions_total,
        "{} of {}",
        cov.expressions_translated,
        cov.expressions_total
    );
}

/// v0.12 (views): a view name a private method's parameter carries, whose calls pass only
/// literals (exactly those views); `@php` assignments; `Js::from()` in an echo; a model method
/// the view calls, computed by the handler and raised only where the template reaches it; a
/// method that writes stays a gap.
#[test]
fn the_v0_12_view_rules() {
    let out = outputs("coll-app");
    let code = &out["src/app_code.rs"];
    let face = code
        .split("pub async fn card_controller_face(")
        .nth(1)
        .expect("card_controller_face");
    let face = &face[..face.find("\n}\n").unwrap_or(face.len())];
    assert!(face.contains("/* view names: cards.front, cards.back; `$side` of the private method CardController::face()"), "{face}");
    assert!(face.contains("\"cards.front\" => {"), "{face}");
    assert!(face.contains("\"cards.back\" =>"), "{face}");
    // Only the two views: no other view of the app is a candidate.
    assert!(!face.contains("\"cards.stamped\""), "{face}");
    assert!(!face.contains("catalog::"), "{face}");
    assert!(
        face.contains("crate::views::render(&cognate_view, cognate_data, vec![crate::views::call("),
        "{face}"
    );
    assert!(
        face.contains("async { Ok::<serde_json::Value, laravel::Error>("),
        "{face}"
    );
    assert!(
        face.contains("&[\"resources/views/cards/front.blade.php\"]"),
        "{face}"
    );
    let front = &out["resources/views/cards/front.html"];
    assert!(front.contains("{% set tone = "), "{front}");
    assert!(front.contains("{{ (card)|php_js|safe }}"), "{front}");
    assert!(front.contains("{{ (shelf.name)|php_js|safe }}"), "{front}");
    assert_eq!(front.matches("cognate_call(").count(), 3, "{front}");
    // PHP prints the file's last newline, MiniJinja would drop it.
    assert!(front.ends_with("</html>{{ \"\\n\" }}"), "{front}");
    // Laravel's `@vite`, not laravel-rust's `vite()`; no Livewire in the fixture's vendor/.
    assert!(
        front.contains("{{ php_vite([\"resources/js/card.js\"]) }}</body>"),
        "{front}"
    );
    let back = &out["resources/views/cards/back.html"];
    assert!(
        back.starts_with("{% set edge = \"dotted\" %}{% set scale = "),
        "{back}"
    );
    assert!(back.contains("|php_js|safe }}"), "{back}");
    let views = &out["src/views.rs"];
    assert!(views.contains("pub fn render(name: &str"), "{views}");
    assert!(views.contains("crate::php::js_from("), "{views}");
    let generated = cognate_gen::generate(&options("coll-app")).unwrap();
    let unit = |id: &str| {
        generated
            .report
            .units
            .iter()
            .find(|u| u.id == id)
            .unwrap_or_else(|| panic!("{id}"))
            .clone()
    };
    for id in [
        "handler:App\\Http\\Controllers\\CardController@front",
        "handler:App\\Http\\Controllers\\CardController@back",
    ] {
        let u = unit(id);
        assert_eq!(u.status, cognate_gen::report::Status::Generated, "{u:#?}");
    }
    let stamped = unit("handler:App\\Http\\Controllers\\CardController@stamped");
    assert_ne!(stamped.status, cognate_gen::report::Status::Generated);
    assert!(
        stamped
            .gaps
            .iter()
            .any(|g| g.construct == "model method call in a view to a method that may write"),
        "{stamped:#?}"
    );
    let cov = &generated.report.coverage;
    assert!(
        cov.expressions_translated <= cov.expressions_total,
        "{} of {}",
        cov.expressions_translated,
        cov.expressions_total
    );
}

/// stancl's `QueueTenancyBootstrapper` (the fixture's `config/tenancy.php`): a job carries the
/// tenant it was dispatched in and runs in it, centrally when it was dispatched outside one.
#[test]
fn a_job_runs_in_the_tenant_it_was_queued_in() {
    let out = outputs("tenant-app");
    let job = &out["src/jobs/mark_note_seen.rs"];
    assert!(job.contains("pub tenant_id: Option<String>,"), "{job}");
    assert!(
        job.contains("crate::bridge::run_in(&cognate_tenant, self.cognate_handle()).await"),
        "{job}"
    );
    assert!(
        job.contains("None => self.cognate_handle().await,"),
        "{job}"
    );
    // Both dispatch sites take the tenant the request runs in: the access key's on one route,
    // none on the central one.
    let notes = &out["src/http/handlers/note_controller.rs"];
    assert_eq!(
        notes
            .matches("tenant_id: crate::bridge::current_tenant()")
            .count(),
        2,
        "{notes}"
    );
    let bridge = &out["src/bridge.rs"];
    assert!(
        bridge.contains("pub fn current_tenant() -> Option<String>"),
        "{bridge}"
    );
    // Without the bootstrapper a job keeps its shape (the fleet fixture's).
    let fleet = outputs("fleet-app");
    assert!(!fleet["src/jobs/sort_parcel.rs"].contains("tenant_id"));
}

#[test]
fn the_render_callback_and_a_service_calling_middleware_are_translated() {
    let out = outputs("tenant-app");
    let errors = &out["src/errors.rs"];
    assert!(
        errors.contains("fn render_0(e: &Exception, request: &Request)"),
        "{errors}"
    );
    assert!(
        errors.contains("e.is(\"App\\\\Exceptions\\\\NoteException\")"),
        "{errors}"
    );
    assert!(errors.contains("e.prop_str(\"reason\")"), "{errors}");
    let app = &out["src/app.rs"];
    assert!(
        app.contains("errors.respond(crate::errors::respond);"),
        "{app}"
    );
    let mw = &out["src/http/middleware/tenant_from_signed_token.rs"];
    assert!(mw.contains("input_text(&mut request, \"token\")"), "{mw}");
    assert!(mw.contains("SignedTokens::new()"), "{mw}");
    assert!(mw.contains("crate::bridge::tenant("), "{mw}");
}

/// Every fixture app answers an error a JSON request ends with by the body PHP's handler sends
/// (`prepareJsonResponse`: `src/errors.rs`'s `error_json`, through the error handler `src/app.rs`
/// registers), whether or not it has error pages; only an app whose `withExceptions` changes how
/// errors render in a way that isn't translated keeps Laravel Rust's own JSON.
#[test]
fn every_app_answers_an_error_with_phps_json() {
    let mut checked = 0;
    for fixture in FIXTURES {
        let generated = cognate_gen::generate(&options(fixture)).unwrap();
        let unit = generated
            .report
            .units
            .iter()
            .find(|u| u.id == "error_pages")
            .expect("the error pages' unit");
        if unit
            .reasons
            .iter()
            .any(|r| r.contains("changes how errors render"))
        {
            continue;
        }
        let app = file_of(&generated, "src/app.rs").unwrap();
        let errors = file_of(&generated, "src/errors.rs").unwrap();
        assert!(
            app.contains("errors.respond(crate::errors::respond);"),
            "{fixture}: {app}"
        );
        assert!(
            errors.contains("    if let Some(json) = error_json(&e, &response, request) {\n"),
            "{fixture}"
        );
        checked += 1;
    }
    assert!(checked > 0);
}

#[test]
fn laravels_error_pages_are_converted() {
    let generated = cognate_gen::generate(&options("errors-app")).unwrap();
    let unit = generated
        .report
        .units
        .iter()
        .find(|u| u.id == "error_pages")
        .expect("the error pages' unit");
    let converted = unit.details["converted"].as_array().expect("converted");
    let converted: Vec<&str> = converted.iter().filter_map(|v| v.as_str()).collect();
    assert_eq!(
        converted,
        [
            "401", "402", "403", "404", "419", "429", "4xx", "500", "503"
        ],
        "{unit:#?}"
    );
    // The app's override wins over Laravel's view.
    assert_eq!(
        unit.details["views"]["404"],
        "resources/views/errors/404.blade.php"
    );
    assert_eq!(
        unit.details["views"]["403"],
        "templates/laravel/errors/403.blade.php"
    );
    // Without `errors::5xx`, a 501 or a 502 gets Symfony's page in PHP: a gap, with the rule's
    // file and line.
    assert!(
        unit.gaps
            .iter()
            .any(|g| g.construct.starts_with("Symfony's error page")
                && g.location
                    .as_deref()
                    .is_some_and(|l| l.ends_with("Handler.php:1055"))),
        "{unit:#?}"
    );

    let out = outputs("errors-app");
    let errors = &out["src/errors.rs"];
    // Blade prints the child's text outside its sections before the layout, and keeps the
    // layout's last newline.
    assert!(
        errors.contains("(\"404\", Some((\"\\n\\n\", \"\\n\"))),"),
        "{errors}"
    );
    assert!(
        errors.contains("request_is(request, &[\"api/*\"]) || expects_json(request)"),
        "{errors}"
    );
    assert!(
        errors.contains("\"cognate::locale\": crate::lang::locale(request).as_str(),"),
        "{errors}"
    );
    assert!(errors.contains("page(&e, response, request)"), "{errors}");
    let app = &out["src/app.rs"];
    assert!(
        app.contains("views.namespace(\"errors\", \"resources/errors\");"),
        "{app}"
    );
    assert!(
        app.contains("errors.respond(crate::errors::respond);"),
        "{app}"
    );
    let page = &out["resources/errors/404.html"];
    assert!(
        page.starts_with("{% extends \"errors::minimal.html\" %}\n\n"),
        "{page}"
    );
    assert!(
        page.contains("{{ (php_trans(\"The page you asked for is not here.\"))|php }}"),
        "{page}"
    );
    let any = &out["resources/errors/4xx.html"];
    assert!(any.contains("(exception.status)|php"), "{any}");
    assert!(out.contains_key("resources/errors/minimal.html"));
}

/// Laravel's error pages for an app without `vendor/` are the copy of the major php-facts
/// records: Laravel 13.45's views for 13, the same with Laravel 12.76's `minimal.blade.php` for 12
/// (Laravel 12's pages differ from 13's in its classes: php/tests/fixtures/router-errors.json's
/// page hashes per major). With another major, or none, the pages that extend `minimal` can't be
/// known: they answer 501, and the report says why.
#[test]
fn the_error_pages_are_the_recorded_laravel_majors() {
    let fixture = "kiln-app";
    let base: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(options(fixture).php_facts).unwrap())
            .unwrap();
    let generate = |version: Option<&str>| {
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
        cognate_gen::generate(&opts).expect("generate")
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
        let generated = generate(Some(version));
        let minimal = file_of(&generated, "resources/errors/minimal.html").expect(version);
        assert!(minimal.contains(body), "{version}: {minimal}");
        assert!(!minimal.contains(not), "{version}: {minimal}");
        let errors = file_of(&generated, "src/errors.rs").unwrap();
        assert!(
            errors.contains("    (\"404\", Some((\"\\n\\n\", \"\\n\"))),"),
            "{version}: {errors}"
        );
        assert!(!errors.contains("REFUSED_VIEWS"), "{version}");
    }
    for version in [None, Some("11.48.0")] {
        let generated = generate(version);
        assert!(
            file_of(&generated, "resources/errors/minimal.html").is_none(),
            "{version:?}"
        );
        let errors = file_of(&generated, "src/errors.rs").unwrap();
        assert!(
            errors.contains("const REFUSED_VIEWS: &[&str] = &[\"401\", \"402\", \"403\", \"404\", \"419\", \"429\", \"500\", \"503\"];"),
            "{version:?}: {errors}"
        );
        assert!(errors.contains("    (\"404\", None),"), "{version:?}");
        assert!(
            errors.contains("    if REFUSED_VIEWS.contains(name) {"),
            "{version:?}"
        );
        let unit = generated
            .report
            .units
            .iter()
            .find(|u| u.id == "error_pages")
            .expect("the error pages' unit");
        assert!(
            unit.gaps.iter().any(|g| g
                .construct
                .starts_with("Laravel's error view of a Laravel major")),
            "{unit:#?}"
        );
        let why = match version {
            None => "php-facts records no Laravel version",
            Some(_) => "php-facts records Laravel 11.48.0",
        };
        assert!(format!("{unit:?}").contains(why), "{unit:#?}");
    }
}

/// `--diff`: the diff-app fixture's `cognate.diff/1` (synthetic) gives the coverage classes. A
/// route verified only by smoke requests is counted apart from one a test verified; a route
/// whose only PASS refused what the test recorded counts on its error path; a FAIL wins; a route
/// whose only request is a setup gap (a missing Vite manifest in the recording copy) isn't
/// judged, and the gap is counted apart.
#[test]
fn diff_coverage_counts_routes_by_what_the_diff_measured() {
    let generated = cognate_gen::generate(&options("diff-app")).expect("generate");
    let c = generated.report.diff_coverage.expect("diff_coverage");
    let k = &c.complete;
    assert_eq!(
        (
            k.routes,
            k.verified_by_tests,
            k.verified_by_smoke_only,
            k.verified_error_path_only,
            k.fail,
            k.setup_gap,
            k.not_judged,
            k.no_recorded_request
        ),
        (9, 3, 1, 0, 0, 1, 0, 4)
    );
    let n = &c.not_complete;
    assert_eq!(
        (
            n.routes,
            n.verified_error_path_only,
            n.fail,
            n.no_recorded_request
        ),
        (12, 1, 1, 8)
    );
    let r = &c.requests;
    assert_eq!(
        (
            r.replayed,
            r.smoke,
            r.success,
            r.error_path,
            r.reject_only,
            r.fail,
            r.setup_gap,
            r.not_judged,
            r.unmatched
        ),
        (12, 2, 6, 2, 1, 1, 1, 1, 1)
    );
    assert_eq!(c.unmatched_routes, vec!["GET missing".to_owned()]);
    let unit = generated
        .report
        .units
        .iter()
        .find(|u| u.id == "route:GET|HEAD /")
        .expect("GET /");
    assert_eq!(unit.details["diff"]["class"], "verified");
    assert_eq!(unit.details["diff"]["by"], "smoke");
    let form = generated
        .report
        .units
        .iter()
        .find(|u| u.id == "route:GET|HEAD notes/create")
        .expect("GET notes/create");
    assert_eq!(form.details["diff"]["class"], "setup_gap");
    assert_eq!(form.details["diff"]["setup_gap"], 1);
}

/// `Route::redirect()` routes get a handler of their own that answers as PHP's
/// `RedirectController` does (a relative `Location`, Symfony's page), on every method, in the
/// route's group, never laravel-rust's `route.redirect`.
#[test]
fn redirect_routes_answer_like_the_redirect_controller() {
    let out = outputs("diff-app");
    let web = &out["src/routes/web.rs"];
    assert!(
        !web.contains("route.redirect") && !web.contains("permanent_redirect"),
        "{web}"
    );
    assert!(
        web.contains(
            "route.any(\"/old-notes/{note}\", handlers::route_redirects::redirect_old_notes_note);"
        ),
        "{web}"
    );
    let api = &out["src/routes/api.rs"];
    assert!(
        api.contains("handlers::route_redirects::redirect_api_v1_notes_note"),
        "{api}"
    );
    let handlers = &out["src/http/handlers/route_redirects.rs"];
    assert!(
        handlers.contains("pub async fn redirect_old_notes_note(request: laravel::http::Request) -> laravel::Result<Response> {\n    answer(&request, \"/notes/{note}\", 301)\n}"),
        "{handlers}"
    );
    assert!(
        handlers.contains("answer(&request, \"https://docs.example.com/notes?from=app\", 302)"),
        "{handlers}"
    );
    assert!(
        handlers.contains("answer(&request, \"/notes/create\", 307)"),
        "{handlers}"
    );
    assert!(handlers.contains("(routes/web.php:14)"), "{handlers}");
}

/// A service only a Livewire component uses (package code the bridge forwards) runs in PHP:
/// its untranslated method is counted as forwarded, not as a gap. A service the Rust app's own
/// code names stays the Rust app's.
#[test]
fn a_service_only_forwarded_code_uses_runs_in_php() {
    let generated = cognate_gen::generate(&options("translate-app")).expect("generate");
    let unit = |id: &str| {
        generated
            .report
            .units
            .iter()
            .find(|u| u.id == id)
            .unwrap_or_else(|| panic!("{id}"))
    };
    let tally = unit(r"service:App\Services\Reports\Tally");
    assert!(tally.gaps.iter().all(|g| g.class != GapClass::NotYet));
    assert_eq!(tally.details["forwarded_only"]["methods_forwarded"], 1);
    assert!(
        tally
            .bridged
            .iter()
            .any(|b| b.how.contains("app/Livewire/StatsPanel.php"))
    );
    let label = unit(r"service:App\Services\Reports\Label");
    assert!(!label.details.contains_key("forwarded_only"));
    assert_eq!(generated.report.coverage.methods_forwarded, 1);
}

/// A handler that writes the PHP app's session goes through the bridge (`session_write`): its
/// keys are proved from the code (a literal, a class constant, `sha1()` of a class name, folded
/// as PHP computes it), listed for the PHP side's allow list with `file:line`, and the handler is
/// translated in full with the write queued where PHP makes it. A key computed at run time goes
/// to the review list instead, with no proposal.
#[test]
fn session_writes_go_through_the_bridge_with_the_keys_the_code_proves() {
    let generated = cognate_gen::generate(&options("desk-app")).expect("generate");
    let report = &generated.report;
    let unit = |id: &str| {
        report
            .units
            .iter()
            .find(|u| u.id == id)
            .unwrap_or_else(|| panic!("no unit {id}"))
    };
    let status = |id: &str| serde_json::to_value(unit(id).status).unwrap();
    // `sha1('App\Http\Controllers\DeskController')`, as PHP's sha1() gives it.
    let folded = format!(
        "desk_{}",
        cognate_gen::body::session::sha1_hex("App\\Http\\Controllers\\DeskController")
    );
    for (handler, keys) in [
        (
            r"handler:App\Http\Controllers\DeskController@cover",
            vec!["covering_for".to_owned(), "desk.shift".to_owned()],
        ),
        (
            r"handler:App\Http\Controllers\DeskController@handBack",
            vec![
                "covering_for".to_owned(),
                "desk.shift".to_owned(),
                folded.clone(),
            ],
        ),
    ] {
        assert_eq!(status(handler), "generated", "{handler}");
        let bridged: Vec<&String> = unit(handler)
            .bridged
            .iter()
            .filter(|b| serde_json::to_value(b.strategy).unwrap() == "session_write")
            .map(|b| &b.how)
            .collect();
        assert!(
            !bridged.is_empty(),
            "{handler} has no bridged session write"
        );
        for k in &keys {
            assert!(
                bridged.iter().any(|h| h.contains(k.as_str())),
                "{handler}: `{k}` in {bridged:?}"
            );
        }
    }
    assert!(
        report
            .bridge
            .wired
            .get("session_write")
            .copied()
            .unwrap_or(0)
            >= 3
    );
    // The allow list the PHP side needs, every proved key with where it is written.
    let php = file_of(&generated, "cognate/php/cognate-bridge.php").expect("cognate-bridge.php");
    for k in ["covering_for", "desk.shift", folded.as_str()] {
        assert!(
            php.contains(&format!(
                "'{k}', // app/Http/Controllers/DeskController.php:"
            )),
            "{k} in {php}"
        );
    }
    assert!(!php.contains("pinned_"));
    // The handlers queue their writes and send them with the response.
    let code = file_of(&generated, "src/http/handlers/desk_controller.rs").expect("handlers");
    assert!(code.contains("crate::bridge::SessionWrites::new(&request)"));
    assert!(code.contains(r#""op": "regenerate", "destroy": false"#));
    assert!(code.contains("crate::bridge::end_tenant("));
    // `tenancy()->end()` outside any tenant: nothing on its routes starts one, so no runtime gap.
    assert!(
        unit(r"handler:App\Http\Controllers\DeskController@handBack")
            .gaps
            .is_empty()
    );

    // A key computed at run time: a gap, and a review entry with no proposal.
    assert_eq!(
        status(r"handler:App\Http\Controllers\DeskController@pin"),
        "partial"
    );
    let review = report
        .review
        .iter()
        .find(|r| r.kind == "session_write")
        .expect("a session_write review entry");
    assert!(review.proposed.is_null());
    assert!(
        review.unit.ends_with("DeskController.php:44"),
        "{}",
        review.unit
    );
    assert!(review.found.iter().any(|f| f.contains("session([...])")));
    assert!(report.needs_decision.iter().any(|d| d.unit == review.unit));
}

/// The bridge fixture's handler that forgets a session key (behind a second session guard) is
/// translated in full through the bridge, and asks that guard about the user through it.
#[test]
fn a_session_forget_behind_a_second_guard_is_translated() {
    let generated = cognate_gen::generate(&options("bridge-app")).expect("generate");
    let unit = generated
        .report
        .units
        .iter()
        .find(|u| u.id == r"handler:App\Http\Controllers\OrderController@leave")
        .expect("leave");
    assert_eq!(serde_json::to_value(unit.status).unwrap(), "generated");
    assert!(
        generated
            .report
            .review
            .iter()
            .all(|r| r.kind != "session_write")
    );
    let php = file_of(&generated, "cognate/php/cognate-bridge.php").unwrap();
    assert!(php.contains("'acting_for', // app/Http/Controllers/OrderController.php:34"));
}

/// php-session-csrf: the observatory's CSRF configuration, read from its code (bootstrap/app.php's
/// `preventRequestForgery(except: ['hooks/*'], allowSameSite: true)` and the route that leaves the
/// middleware out), drives the generated check.
#[test]
fn the_csrf_configuration_is_read_from_the_apps_code() {
    let options = options("observatory-app");
    let (facts, db) = cognate_gen::load(&options).expect("load");
    let analysis = cognate_gen::analyze(&options, facts, db).expect("analyze");
    let csrf = &analysis.app.csrf;
    assert_eq!(
        csrf.class.as_deref(),
        Some(r"Illuminate\Foundation\Http\Middleware\PreventRequestForgery")
    );
    assert_eq!(csrf.except, vec!["hooks/*".to_owned()]);
    assert!(csrf.allow_same_site && !csrf.origin_only && csrf.add_http_cookie);
    assert!(csrf.unread.is_empty(), "{:?}", csrf.unread);
    assert!(
        csrf.evidence.iter().any(|e| e.starts_with("bootstrap/app.php:")
            && e.contains("preventRequestForgery(except: ['hooks/*'], originOnly: false, allowSameSite: true)")),
        "{:?}",
        csrf.evidence
    );
    // php-facts record each route's excluded middleware: exactly the three that leave it out.
    let excluded: Vec<(&str, &[String])> = csrf
        .excluded_routes
        .iter()
        .map(|x| (x.uri.as_str(), x.methods.as_slice()))
        .collect();
    let post = vec!["POST".to_owned()];
    assert_eq!(
        excluded,
        vec![
            ("/feeds/telescope", post.as_slice()),
            ("/mirror", post.as_slice()),
            ("/relays/north", post.as_slice()),
        ],
        "{:?}",
        csrf.excluded_routes
    );
    let generated = cognate_gen::render(analysis, &cognate_gen::target::default_target());
    let module = file_of(&generated, "src/php_session.rs").expect("src/php_session.rs");
    assert!(module.contains("    except: &[\"hooks/*\"],"), "{module}");
    assert!(module.contains("    allow_same_site: true,"), "{module}");
    assert!(module.contains("    unread: None,"), "{module}");
    assert!(
        module.contains("(&[\"POST\"], None, \"/feeds/telescope\"),"),
        "{module}"
    );
    assert!(
        module.contains("(\"/charts\", None, \"charts\"),"),
        "the previous route's PHP name: {module}"
    );
    let app = file_of(&generated, "src/app.rs").unwrap();
    assert!(app.contains("web.remove::<laravel::http::middleware::PreventRequestForgery>();"));
    assert!(app.contains("web.append(crate::php_session::php_session);"));
    assert!(generated.report.review.iter().all(|r| r.kind != "csrf"));
}

/// php-session-csrf: the same app with other CSRF configurations in bootstrap/app.php: each literal one is
/// read as PHP applies it, and one the code computes is a review entry, never a default.
#[test]
fn other_csrf_configurations_are_read_or_reviewed() {
    let line =
        "        $middleware->preventRequestForgery(except: ['hooks/*'], allowSameSite: true);\n";
    let fqn = r"\Illuminate\Foundation\Http\Middleware\PreventRequestForgery";
    let cases: Vec<(&str, String)> = vec![
        (
            "originOnly",
            "        $middleware->preventRequestForgery(except: ['hooks/*'], originOnly: true);\n".to_owned(),
        ),
        (
            "validateCsrfTokens after",
            format!("{line}        $middleware->validateCsrfTokens(except: ['late/*']);\n"),
        ),
        (
            "computed",
            "        $middleware->preventRequestForgery(except: config('observatory.open_paths'));\n".to_owned(),
        ),
        (
            "removed",
            format!("{line}        $middleware->web(remove: [{fqn}::class]);\n"),
        ),
        (
            "conditional",
            format!("        if (true) {{\n    {line}        }}\n"),
        ),
    ];
    for (name, replacement) in cases {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("app");
        copy_tree(
            &root().join("../../php/tests/fixtures/observatory-app"),
            &app,
        );
        let file = app.join("bootstrap/app.php");
        let text = std::fs::read_to_string(&file)
            .unwrap()
            .replace("\r\n", "\n");
        let changed = text.replace(line, &replacement);
        assert_ne!(text, changed, "{name}");
        std::fs::write(&file, changed).unwrap();
        let mut opts = options("observatory-app");
        opts.app_dir = app;
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        let csrf = analysis.app.csrf.clone();
        let generated = cognate_gen::render(analysis, &cognate_gen::target::default_target());
        let review = generated.report.review.iter().find(|r| r.kind == "csrf");
        match name {
            "originOnly" => {
                assert!(
                    csrf.origin_only && !csrf.allow_same_site,
                    "{name}: {csrf:?}"
                );
                assert!(
                    csrf.unread.is_empty() && review.is_none(),
                    "{name}: {csrf:?}"
                );
            }
            "validateCsrfTokens after" => {
                // validateCsrfTokens() is preventRequestForgery($except): it sets both flags again.
                assert_eq!(csrf.except, vec!["hooks/*".to_owned(), "late/*".to_owned()]);
                assert!(!csrf.allow_same_site, "{name}: {csrf:?}");
                assert!(
                    csrf.unread.is_empty() && review.is_none(),
                    "{name}: {csrf:?}"
                );
            }
            "removed" => {
                assert_eq!(csrf.class, None, "{name}: {csrf:?}");
                assert!(csrf.excluded_routes.is_empty(), "{name}: {csrf:?}");
                let module = file_of(&generated, "src/php_session.rs").unwrap();
                assert!(module.contains("    class: None,"), "{module}");
            }
            _ => {
                assert!(!csrf.unread.is_empty(), "{name}: {csrf:?}");
                let review = review.unwrap_or_else(|| panic!("{name}: no review entry"));
                assert_eq!(review.unit, "csrf:web");
                assert!(
                    review
                        .found
                        .iter()
                        .any(|f| f.starts_with("bootstrap/app.php:")),
                    "{name}: {review:?}"
                );
                let module = file_of(&generated, "src/php_session.rs").unwrap();
                assert!(
                    module.contains("    unread: Some(\"bootstrap/app.php:"),
                    "{module}"
                );
                assert!(
                    file_of(&generated, "cognate/review.json")
                        .unwrap()
                        .contains("\"kind\": \"csrf\""),
                    "{name}"
                );
            }
        }
    }
}

/// php-session-csrf: the report names the app's own session cookie as a known difference exactly when the
/// generated cognate-diff.toml tells the differential test to leave it out, and the name is the
/// one the generated `.env.example` gives laravel-rust's session.
#[test]
fn the_report_names_the_apps_own_session_cookie_exactly_when_the_diff_ignores_it() {
    let mut with = 0;
    for fixture in FIXTURES {
        let generated = cognate_gen::generate(&options(fixture)).expect("generate");
        let toml = file_of(&generated, "cognate/cognate-diff.toml").unwrap();
        let env = file_of(&generated, ".env.example").unwrap();
        let cookie = env
            .lines()
            .find_map(|l| l.strip_prefix("SESSION_COOKIE="))
            .expect("SESSION_COOKIE in .env.example");
        let ignored = toml.contains(&format!("paths = [\"cookie/{cookie}\"]"));
        let named: Vec<&cognate_gen::report::KnownDifference> = generated
            .report
            .known_differences
            .iter()
            .filter(|d| d.path == format!("cookie/{cookie}"))
            .collect();
        assert_eq!(ignored, named.len() == 1, "{fixture}: {toml}");
        assert!(named.iter().all(|d| d.diff == "ignored"), "{fixture}");
        // The cookie crate's case and order (laravel-rust's EncryptCookies): named, not ignored,
        // exactly when the app sends PHP's cookies.
        let spelled: Vec<&cognate_gen::report::KnownDifference> = generated
            .report
            .known_differences
            .iter()
            .filter(|d| {
                d.path == "cookie/*"
                    && d.diff == "normalised: cookie-attr-case, cookie-attr-order"
                    && d.why.contains("src/cookie/mod.rs:115-151")
                    && d.why.contains("src/lib.rs:1198-1236")
            })
            .collect();
        assert_eq!(ignored, spelled.len() == 1, "{fixture}");
        assert_eq!(
            generated.report.known_differences.len(),
            named.len() + spelled.len(),
            "{fixture}: the app's own session cookie and the cookie crate's spelling are the only known differences"
        );
        assert!(
            !toml.contains("cookie/*"),
            "{fixture}: the spelling is compared under named rules, never ignored"
        );
        assert_eq!(
            ignored,
            file_of(&generated, "src/php_session.rs").is_some(),
            "{fixture}"
        );
        let summary = cognate_gen::summary(&generated.report);
        assert_eq!(
            ignored,
            summary.contains(&format!("known difference: an extra Set-Cookie {cookie}")),
            "{fixture}: {summary}"
        );
        assert_eq!(
            ignored,
            summary.contains("compared after the named rules cookie-attr-case, cookie-attr-order"),
            "{fixture}: {summary}"
        );
        if ignored {
            with += 1;
        }
    }
    assert!(
        with >= 2,
        "observatory-app and desk-app send PHP's session cookie"
    );
}

/// php-session-csrf, fail closed (B''): a `web` route the Rust app answers may show PHP's flash unless the
/// generator proves it doesn't; unknown is a reader. The observatory's log page (`GET /`) as
/// committed is proven flash-free; each change below makes it a reader, except a composer of a
/// package's own views.
#[test]
fn flash_readers_fail_closed() {
    let input = "<label>Target <input name=\"target\"></label>";
    let body_start = "<body>";
    // (case, files written over the copy, expected: None = not a reader, Some(part of a reason))
    type Case<'a> = (&'a str, Vec<(&'a str, String)>, Option<&'a str>);
    let cases: Vec<Case<'_>> = vec![
        ("proven flash-free", Vec::new(), None),
        (
            "old()",
            vec![(
                "resources/views/sky.blade.php",
                "<input name=\"target\" value=\"{{ old('target') }}\">".to_owned(),
            )],
            Some("old("),
        ),
        (
            "layout-level session('status')",
            vec![
                (
                    "resources/views/layouts/base.blade.php",
                    "<p>{{ session('status') }}</p>\n@yield('page')\n".to_owned(),
                ),
                (
                    "resources/views/sky.blade.php",
                    "@extends('layouts.base')\n@section('page')\n<label>Target <input name=\"target\"></label>\n@endsection\n".to_owned(),
                ),
            ],
            Some(""),
        ),
        (
            "an unresolved partial",
            vec![(
                "resources/views/sky.blade.php",
                "<body>\n    @include('partials.missing')".to_owned(),
            )],
            Some(""),
        ),
        (
            "a dynamic session key",
            vec![(
                "resources/views/sky.blade.php",
                "<body>\n    <p>{{ session($key) }}</p>".to_owned(),
            )],
            Some(""),
        ),
        (
            "a view composer of the app",
            vec![(
                "app/Providers/ComposerServiceProvider.php",
                "<?php\n\nnamespace App\\Providers;\n\nuse Illuminate\\Support\\Facades\\View;\nuse Illuminate\\Support\\ServiceProvider;\n\nclass ComposerServiceProvider extends ServiceProvider\n{\n    public function boot(): void\n    {\n        View::composer('*', fn ($view) => $view->with('status', session('status')));\n    }\n}\n".to_owned(),
            )],
            Some("view composer"),
        ),
        (
            "a composer of a package's own views",
            vec![(
                "app/Providers/ComposerServiceProvider.php",
                "<?php\n\nnamespace App\\Providers;\n\nuse Illuminate\\Support\\Facades\\View;\nuse Illuminate\\Support\\ServiceProvider;\n\nclass ComposerServiceProvider extends ServiceProvider\n{\n    public function boot(): void\n    {\n        View::composer('pkg::page', fn ($view) => $view->with('x', 1));\n    }\n}\n".to_owned(),
            )],
            None,
        ),
    ];
    for (name, files, expected) in cases {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("app");
        copy_tree(
            &root().join("../../php/tests/fixtures/observatory-app"),
            &app,
        );
        for (rel, content) in &files {
            let file = app.join(rel);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            if *rel == "resources/views/sky.blade.php" && !content.starts_with("@extends") {
                // A change inside the committed page: the input line, or the start of the body.
                let text = std::fs::read_to_string(&file)
                    .unwrap()
                    .replace("\r\n", "\n");
                let changed = if content.starts_with("<body>") {
                    text.replacen(body_start, content, 1)
                } else {
                    text.replacen(input, &format!("<label>Target {content}</label>"), 1)
                };
                assert_ne!(text, changed, "{name}");
                std::fs::write(&file, changed).unwrap();
            } else {
                std::fs::write(&file, content).unwrap();
            }
        }
        let mut opts = options("observatory-app");
        opts.app_dir = app;
        let (facts, db) = cognate_gen::load(&opts).expect("load");
        let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
        let readers = analysis.app.flash_readers.clone();
        let page = readers
            .iter()
            .find(|r| r.uri == "/" && r.methods.iter().any(|m| m == "GET"));
        match expected {
            None => assert!(page.is_none(), "{name}: GET / is a reader: {readers:#?}"),
            Some(part) => {
                let page =
                    page.unwrap_or_else(|| panic!("{name}: GET / isn't a reader: {readers:#?}"));
                assert!(
                    page.why.iter().any(|w| w.contains(part)),
                    "{name}: {:#?}",
                    page.why
                );
            }
        }
        // The JSON routes that render no view stay non-readers in every case.
        assert!(
            !readers.iter().any(|r| r.uri == "/charts"),
            "{name}: /charts is a reader: {readers:#?}"
        );
        // The generated table holds exactly the readers.
        let generated = cognate_gen::render(analysis, &cognate_gen::target::default_target());
        let module = file_of(&generated, "src/php_session.rs").expect("php_session.rs");
        let table = module
            .split("const FLASH_READERS")
            .nth(1)
            .and_then(|t| t.split_once("= &[").map(|(_, entries)| entries))
            .expect("FLASH_READERS");
        assert_eq!(
            table.matches("(&[").count(),
            readers.len(),
            "{name}: {table}"
        );
        assert_eq!(
            table.contains("\"/\", None)"),
            expected.is_some(),
            "{name}: {table}"
        );
    }
}

/// php-session-csrf, fail closed: the readers of the observatory as committed, each with why. Its log page is
/// proven flash-free (`GET /`: a translated handler, a converted view without `old()`).
#[test]
fn the_observatory_s_flash_readers_are_the_unproven_routes() {
    let generated = cognate_gen::generate(&options("observatory-app")).expect("generate");
    let module = file_of(&generated, "src/php_session.rs").expect("php_session.rs");
    let table = module
        .split("const FLASH_READERS")
        .nth(1)
        .expect("FLASH_READERS");
    assert!(!table.contains("\"/\", None)"), "{table}");
    assert!(!table.contains("\"/charts\""), "{table}");
    // The flash route redirects with `->with()`, untranslated: unknown is a reader.
    assert!(table.contains("\"/notes/{text}\""), "{table}");
}

/// php-session-csrf: with older php-facts (no `excluded_middleware` on any route), the observatory's
/// `->withoutMiddleware(PreventRequestForgery::class)` can't be tied to its route: a review entry,
/// and the check runs on every web route (no route skips it, nothing answers 501). With the
/// facts php-facts writes now, only the listed route skips it, and there is no review entry.
#[test]
fn excluded_middleware_from_old_facts_is_reviewed_and_checked() {
    let generated = cognate_gen::generate(&options("observatory-app")).expect("generate");
    assert!(generated.report.review.iter().all(|r| r.kind != "csrf"));
    let module = file_of(&generated, "src/php_session.rs").unwrap();
    assert!(
        module.contains("(&[\"POST\"], None, \"/feeds/telescope\"),"),
        "{module}"
    );
    // The listed routes skip the check, an unlisted one (with the same method) doesn't.
    assert!(
        module.contains("(&[\"POST\"], None, \"/relays/north\"),"),
        "{module}"
    );
    assert!(
        module.contains("(&[\"POST\"], None, \"/mirror\"),"),
        "{module}"
    );
    assert!(!module.contains("\"/observations\"),"), "{module}");
    assert!(!module.contains("\"/hooks/{source}\"),"), "{module}");

    let dir = tempfile::tempdir().unwrap();
    let mut facts: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root().join("tests/fixtures/observatory-app/php-facts.json"))
            .unwrap(),
    )
    .unwrap();
    for route in facts["laravel"]["routes"].as_array_mut().unwrap() {
        route.as_object_mut().unwrap().remove("excluded_middleware");
    }
    let path = dir.path().join("php-facts.json");
    std::fs::write(&path, facts.to_string()).unwrap();
    let mut opts = options("observatory-app");
    opts.php_facts = path;
    let (facts, db) = cognate_gen::load(&opts).expect("load");
    let analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
    let csrf = analysis.app.csrf.clone();
    assert!(csrf.unread.is_empty(), "{csrf:?}");
    assert!(csrf.excluded_routes.is_empty(), "{csrf:?}");
    // Each site with the routes the route file lets the generator name: a chain, a group's chain,
    // and a URI the code computes (the site only).
    assert_eq!(
        csrf.checked_anyway,
        vec![
            "routes/web.php:19: `withoutMiddleware()` may leave the CSRF middleware out of POST feeds/telescope; older php-facts don't record excluded middleware, so the generated app checks the token there: it answers 419 where PHP may pass".to_owned(),
            "routes/web.php:22: `withoutMiddleware()` may leave the CSRF middleware out of POST relays/north; older php-facts don't record excluded middleware, so the generated app checks the token there: it answers 419 where PHP may pass".to_owned(),
            "routes/web.php:27: `withoutMiddleware()` may leave the CSRF middleware out of routes the generator can't name from older php-facts (the site only); the generated app checks the token on them: they answer 419 where PHP may pass".to_owned(),
        ],
        "{csrf:?}"
    );
    assert_eq!(
        csrf.checked_routes,
        vec![
            (
                "POST feeds/telescope".to_owned(),
                "routes/web.php:19".to_owned()
            ),
            (
                "POST relays/north".to_owned(),
                "routes/web.php:22".to_owned()
            ),
        ]
    );
    let generated = cognate_gen::render(analysis, &cognate_gen::target::default_target());
    let review = generated
        .report
        .review
        .iter()
        .find(|r| r.kind == "csrf")
        .expect("a csrf review entry");
    assert!(
        review.why.contains("checks the token on every `web` route"),
        "{review:?}"
    );
    assert!(review.why.contains("Nothing answers 501"), "{review:?}");
    assert!(
        review
            .found
            .iter()
            .any(|f| f.contains("routes/web.php:19") && f.contains("POST feeds/telescope")),
        "{review:?}"
    );
    let module = file_of(&generated, "src/php_session.rs").unwrap();
    assert!(module.contains("    excluded: &[],"), "{module}");
    assert!(module.contains("    unread: None,"), "{module}");
    assert!(
        module.contains("/// - checked anyway: routes/web.php:"),
        "{module}"
    );

    // (A) A replay that passed the route proves nothing about its CSRF check: diff coverage says so.
    let diff = serde_json::json!({
        "schema": "cognate.diff/1",
        "targets": [{"name": "primary"}, {"name": "candidate"}],
        "settings": {},
        "summary": {"requests": 2, "replayed": 2},
        "requests": [
            {"route": "POST feeds/telescope", "method": "POST", "outcome": "pass", "recorded_status": 200,
             "targets": {"primary": {"status": 200}, "candidate": {"status": 200}}},
            {"route": "POST hooks/{source}", "method": "POST", "outcome": "pass", "recorded_status": 200,
             "targets": {"primary": {"status": 200}, "candidate": {"status": 200}}}
        ]
    });
    let path = dir.path().join("diff.json");
    std::fs::write(&path, diff.to_string()).unwrap();
    opts.diff = Some(path);
    let generated = cognate_gen::generate(&opts).expect("generate");
    let unit = |id: &str| {
        generated
            .report
            .units
            .iter()
            .find(|u| u.id == id)
            .unwrap_or_else(|| panic!("{id}"))
            .details["diff"]
            .clone()
    };
    let feed = unit("route:POST feeds/telescope");
    assert_eq!(feed["class"], "verified", "{feed}");
    let note = feed["csrf"].as_str().expect("csrf on the checked route");
    assert!(note.starts_with("CSRF not judged: the replay runs with the check off; answers 419 where PHP may pass (review csrf:web, routes/web.php:19)"), "{note}");
    assert!(unit("route:POST hooks/{source}").get("csrf").is_none());
    assert_eq!(
        generated
            .report
            .diff_coverage
            .as_ref()
            .unwrap()
            .csrf_not_judged,
        2
    );
}

/// The rows of the shared CSRF table (php/tests/fixtures/csrf-rules.json) as the runtimes' tests
/// carry them: (configuration, method, Sec-Fetch-Site or "", token, Laravel 12 or "-",
/// Laravel 13).
fn shared_csrf_rules() -> Vec<[String; 6]> {
    let path = root().join("../../php/tests/fixtures/csrf-rules.json");
    let rules: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let text = |v: &serde_json::Value, none: &str| v.as_str().unwrap_or(none).to_owned();
    rules["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            [
                text(&c["config"], ""),
                text(&c["method"], ""),
                text(&c["sec_fetch_site"], ""),
                text(&c["token"], ""),
                text(&c["laravel12"], "-"),
                text(&c["laravel13"], "-"),
            ]
        })
        .collect()
}

/// The quoted values of each row of a table in a template (`("a", "b"),` or `{"a", "b"},`),
/// between two lines.
fn template_rows(template: &str, from: &str, to: &str) -> Vec<Vec<String>> {
    let start = template.find(from).unwrap_or_else(|| panic!("no {from}"));
    let rest = &template[start + from.len()..];
    let end = rest.find(to).unwrap_or_else(|| panic!("no {to}"));
    rest[..end]
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.split('"').skip(1).step_by(2).map(str::to_owned).collect())
        .collect()
}

/// The Rust runtime's CSRF table (src/php_session.rs's test) is the shared one PHP wrote.
#[test]
fn the_rust_runtimes_csrf_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-rust-0.1/php_session.rs");
    let rows = template_rows(
        template,
        "const CSRF_RULES: &[(&str, &str, &str, &str, &str, &str)] = &[\n",
        "    ];",
    );
    let shared: Vec<Vec<String>> = shared_csrf_rules().into_iter().map(Vec::from).collect();
    assert_eq!(
        rows, shared,
        "copy php/tests/fixtures/csrf-rules.json into php_session.rs"
    );
}

/// The CSRF check follows the installed Laravel major php-facts records (`generator.laravel`):
/// Laravel 13 takes PreventRequestForgery's origin step, Laravel 12 checks the token only
/// (VerifyCsrfToken), and so does an app whose major isn't recorded, or is one the generator
/// has no rules for (it fails closed). An `originOnly` configuration can't be checked without
/// the origin step: unread there, a review entry, and the `web` group answers 501.
#[test]
fn the_csrf_check_follows_the_recorded_laravel_major() {
    let base: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root().join("tests/fixtures/observatory-app/php-facts.json"))
            .unwrap(),
    )
    .unwrap();
    let generate = |version: Option<&str>, origin_only: bool| -> (String, bool) {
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
        let mut opts = options("observatory-app");
        opts.php_facts = path;
        if origin_only {
            let app = dir.path().join("app");
            copy_app(&opts.app_dir, &app);
            let boot = app.join("bootstrap/app.php");
            let text = std::fs::read_to_string(&boot).unwrap();
            assert!(text.contains("allowSameSite: true"), "{text}");
            std::fs::write(
                &boot,
                text.replace("allowSameSite: true", "originOnly: true"),
            )
            .unwrap();
            opts.app_dir = app;
        }
        let generated = cognate_gen::generate(&opts).expect("generate");
        let module = file_of(&generated, "src/php_session.rs").unwrap();
        let reviewed = generated.report.review.iter().any(|r| r.kind == "csrf");
        (module, reviewed)
    };

    let (module, reviewed) = generate(Some("13.45.0"), false);
    assert!(module.contains("    origin_check: true,"), "{module}");
    assert!(
        module.contains("/// php-facts records Laravel 13.45.0: PreventRequestForgery's rules")
    );
    assert!(!reviewed);

    for version in ["12.75.0", "v12.75.0"] {
        let (module, reviewed) = generate(Some(version), false);
        assert!(
            module.contains("    origin_check: false,"),
            "{version}: {module}"
        );
        assert!(module.contains(&format!(
            "/// php-facts records Laravel {version}: VerifyCsrfToken's rules"
        )));
        assert!(!reviewed, "{version}");
    }

    let (module, _) = generate(Some("14.0.0"), false);
    assert!(module.contains("    origin_check: false,"), "{module}");
    assert!(module.contains("a major the generator has no CSRF rules for"));

    let (module, reviewed) = generate(None, false);
    assert!(module.contains("    origin_check: false,"), "{module}");
    assert!(module.contains("/// php-facts records no Laravel version (`generator.laravel`): the token only (it fails closed)."));
    assert!(!reviewed);

    // originOnly: checked on Laravel 13, unread (501, a review entry) without it.
    let (module, reviewed) = generate(Some("13.45.0"), true);
    assert!(
        module.contains("    origin_only: true,") && module.contains("    unread: None,"),
        "{module}"
    );
    assert!(!reviewed);
    for version in [None, Some("12.75.0")] {
        let (module, reviewed) = generate(version, true);
        assert!(
            module.contains(
                "    unread: Some(\"`originOnly`: Laravel 13's PreventRequestForgery option"
            ),
            "{version:?}: {module}"
        );
        assert!(reviewed, "{version:?}");
    }
}

/// php/tests/fixtures/model-not-found.json's cases, which PHP wrote: (call, model class, the
/// key's PHP type, the key, message).
fn shared_model_not_found() -> Vec<Vec<String>> {
    let path = root().join("../../php/tests/fixtures/model-not-found.json");
    let table: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    table["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            ["call", "class", "key_kind", "key", "message"]
                .iter()
                .map(|k| c[*k].as_str().unwrap().to_owned())
                .collect()
        })
        .collect()
}

/// The Rust runtime's ModelNotFoundException table (src/errors.rs's test) is the shared one PHP
/// wrote.
#[test]
fn the_rust_runtimes_model_not_found_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-rust-0.1/errors.rs");
    let rows = template_rows(
        template,
        "const MODEL_NOT_FOUND_CASES: &[(&str, &str, &str, &str, &str)] = &[\n",
        "    ];",
    );
    assert!(!rows.is_empty());
    assert_eq!(
        rows,
        shared_model_not_found(),
        "copy php/tests/fixtures/model-not-found.json into errors.rs"
    );
}

/// A text as a string literal both the Rust and the Go tables write it in: `"`, `\` and a newline
/// escaped; the table's texts are ASCII (PHP escaped everything past it).
fn table_literal(s: &str) -> String {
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

/// php/tests/fixtures/error-json.json's cases, which PHP wrote, as (case, the handler's render,
/// status, `Content-Type`, `Cache-Control`, body) in table literals.
fn shared_error_json() -> Vec<(String, String, u64, String, String, String)> {
    let path = root().join("../../php/tests/fixtures/error-json.json");
    let table: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    table["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                table_literal(c["name"].as_str().unwrap()),
                table_literal(c["render"].as_str().unwrap()),
                c["status"].as_u64().unwrap(),
                table_literal(c["content_type"].as_str().unwrap_or("")),
                table_literal(c["cache_control"].as_str().unwrap_or("")),
                table_literal(c["body"].as_str().unwrap()),
            )
        })
        .collect()
}

/// The Rust runtime's error JSON table (src/errors.rs's `error_json_tests`) is the shared one PHP
/// wrote.
#[test]
fn the_rust_runtimes_error_json_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-rust-0.1/errors.rs");
    let from = "const ERROR_JSON_CASES: &[(&str, &str, u16, &str, &str, &str)] = &[\n";
    let start = template.find(from).expect("ERROR_JSON_CASES") + from.len();
    let rows: Vec<&str> = template[start..start + template[start..].find("    ];").unwrap()]
        .lines()
        .collect();
    let shared: Vec<String> = shared_error_json()
        .into_iter()
        .map(
            |(name, render, status, content_type, cache_control, body)| {
                format!(
                    "        ({name}, {render}, {status}, {content_type}, {cache_control}, {body}),"
                )
            },
        )
        .collect();
    assert!(!shared.is_empty());
    assert_eq!(
        rows, shared,
        "copy php/tests/fixtures/error-json.json into errors.rs"
    );
}

/// php/tests/fixtures/cache-control.json's cases as both runtimes' tables write them: (case,
/// the headers the app set, protocol, HTTPS, User-Agent, status, Cache-Control, Pragma, Expires).
fn shared_cache_control() -> Vec<serde_json::Value> {
    let path = root().join("../../php/tests/fixtures/cache-control.json");
    let table: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    table["cases"].as_array().unwrap().clone()
}

/// The Rust runtime's Cache-Control table (src/php.rs's `cache_control_tests`) is the shared one
/// PHP wrote.
#[test]
fn the_rust_runtimes_cache_control_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-rust-0.1/php.rs");
    let from = "    pub(crate) const CACHE_CONTROL_CASES: &[(&str, &[(&str, &str)], &str, bool, &str, bool, u16, &str, &str, &str)] = &[\n";
    let start = template.find(from).expect("CACHE_CONTROL_CASES") + from.len();
    let rows: Vec<&str> = template[start..start + template[start..].find("    ];").unwrap()]
        .lines()
        .collect();
    let text = |v: &serde_json::Value| table_literal(v.as_str().unwrap_or(""));
    let shared: Vec<String> = shared_cache_control()
        .iter()
        .map(|c| {
            let sets: Vec<String> = c["sets"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| format!("({}, {})", table_literal(k), text(v)))
                .collect();
            format!(
                "        ({}, &[{}], {}, {}, {}, {}, {}, {}, {}, {}),",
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
        "copy php/tests/fixtures/cache-control.json into php.rs"
    );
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
/// and `token` and `stash`, whose casts only the model's source declares). PHP's answers at run
/// time are php/tests/fixtures/secure-casts.json's. Per column: its cast, and per controller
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
        &[("read", "exact"), ("create", "exact")],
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
/// Each security cast per path on the Rust target (`SECURE_COLUMNS`, `SECURE_SERIALIZING`): the
/// unit is translated in full or is a 501 whose report names the cast; and in every handler of
/// the fixtures' controllers no line writes a secure column but through its cast's write
/// (`crate::php::encrypt`, `crate::php::hashed_cast`) and none reads an `encrypted` one but
/// through `crate::php::decrypt`; a column whose cast isn't modelled is named nowhere. The models
/// keep them out of JSON. A failure lists every check that failed.
#[test]
fn the_security_casts_never_write_plain_or_read_raw() {
    let mut checked = 0;
    let mut bad: Vec<String> = Vec::new();
    for fixture in ["errors-app", "tenant-app"] {
        let out = outputs(fixture);
        let controller = secure_controller(fixture);
        let file = format!(
            "src/http/handlers/{}.rs",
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
            let snake = cognate_gen::names::snake(method);
            let from = format!("pub async fn {snake}(");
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
            let stub = b.contains("abort!(501)") || b.contains("abort(501)");
            if *want == "exact" {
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
        // The security property, over every handler of the controller.
        let handlers: Vec<String> = src
            .match_indices("\npub async fn ")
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
                "hashed" => ("crate::php::hashed_cast", ""),
                _ => ("crate::php::encrypt", "crate::php::decrypt"),
            };
            for h in &handlers {
                let name = h["pub async fn ".len()..].split('(').next().unwrap_or("");
                for line in h.lines() {
                    if line.trim_start().starts_with("//") {
                        continue;
                    }
                    let mut named = Vec::new();
                    for token in [format!(".{column}"), format!("::{column}")] {
                        named.extend(secure_positions(line, &token));
                    }
                    let writes: Vec<usize> = secure_positions(line, &format!("{column}: "))
                        .into_iter()
                        .filter(|&at| {
                            at == 0
                                || !line[..at].chars().last().is_some_and(|c| {
                                    c.is_ascii_alphanumeric() || c == '_' || c == '"'
                                })
                        })
                        .collect();
                    let assigns: Vec<usize> = secure_positions(line, &format!(".{column} = "));
                    if named.is_empty() && writes.is_empty() {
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
                    for &at in &writes {
                        let value = secure_value(line, at + column.len() + 2);
                        if !secure_traced(h, value, write, 6) {
                            bad.push(format!(
                                "{fixture} {name}: `{column}` written without {write}: {}",
                                line.trim()
                            ));
                        }
                    }
                    for &at in &assigns {
                        let value = secure_value(line, at + column.len() + 4);
                        if !secure_traced(h, value, write, 6) {
                            bad.push(format!(
                                "{fixture} {name}: `{column}` set without {write}: {}",
                                line.trim()
                            ));
                        }
                    }
                    if kind == "encrypted" && !line.contains(read) && !line.contains(write) {
                        let reads = named.len() - assigns.len();
                        let copied = writes
                            .iter()
                            .filter(|&&at| {
                                secure_value(line, at + column.len() + 2)
                                    .contains(&format!(".{column}"))
                            })
                            .count();
                        if reads > copied {
                            bad.push(format!(
                                "{fixture} {name}: `{column}` read without {read}: {}",
                                line.trim()
                            ));
                        }
                    }
                }
            }
        }
        // The models: a secure column stays out of JSON (`hashed` too: a `PasswordHash`).
        let models: &[&str] = if fixture == "tenant-app" {
            &["safe"]
        } else {
            &["locker", "card"]
        };
        for file in models {
            let m = &out[&format!("src/models/{file}.rs")];
            let lines: Vec<&str> = m.lines().collect();
            let mut seen = 0;
            for (i, line) in lines.iter().enumerate() {
                let Some(name) = line
                    .trim()
                    .strip_prefix("pub ")
                    .and_then(|l| l.split(':').next())
                else {
                    continue;
                };
                let first = (0..i)
                    .rev()
                    .take_while(|&j| lines[j].trim().starts_with("#["))
                    .last()
                    .unwrap_or(i);
                let attrs = lines[first..i].join("\n");
                let skipped = attrs.contains("#[serde(skip)]");
                let secure = SECURE_COLUMNS
                    .iter()
                    .any(|&(f, c, _, _)| f == fixture && c == name);
                if secure || (*file == "card" && matches!(name, "pin" | "code")) {
                    seen += 1;
                    checked += 1;
                    if !skipped {
                        bad.push(format!(
                            "{fixture} model {file}.{name}: serialized, its value isn't PHP's"
                        ));
                    }
                }
            }
            assert!(seen > 0, "{fixture} {file}: {m}");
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

/// The Rust runtime's secure-casts tables (src/php.rs's `secure_casts_tests`) are the shared ones
/// PHP wrote (php/tests/fixtures/secure-casts.json).
#[test]
fn the_rust_runtimes_secure_casts_tables_are_the_shared_ones() {
    let template = include_str!("../templates/laravel-rust-0.1/php.rs");
    let (key, encrypted, hashed) = secure_casts_rows(
        root().join("../../php/tests/fixtures/secure-casts.json"),
        false,
    );
    assert!(
        template.contains(&format!(
            "    pub(crate) const SECURE_CASTS_KEY: &str = {key};\n"
        )),
        "copy php/tests/fixtures/secure-casts.json's app key into php.rs"
    );
    for (from, shared) in [
        (
            "    pub(crate) const ENCRYPTED_CASES: &[(&str, &str, &str, &str)] = &[\n",
            encrypted,
        ),
        (
            "    pub(crate) const HASHED_CASES: &[(&str, &str, &str, bool, &str)] = &[\n",
            hashed,
        ),
    ] {
        let start = template.find(from).expect(from) + from.len();
        let rows: Vec<&str> = template[start..start + template[start..].find("    ];").unwrap()]
            .lines()
            .collect();
        assert_eq!(
            rows, shared,
            "copy php/tests/fixtures/secure-casts.json into php.rs"
        );
    }
}

/// Every app gives its responses PHP's cache headers in the route claim (`src/route_check.rs`),
/// and its error steps leave them to it; every app answers the table's responses in-process
/// (`the_cache_headers_are_phps` in `src/boot.rs`).
#[test]
fn every_app_sends_phps_cache_headers() {
    for fixture in FIXTURES {
        let out = outputs(fixture);
        assert!(
            out["src/route_check.rs"]
                .contains("    cache_headers(&facts, checked, &mut response);\n"),
            "{fixture}"
        );
        assert!(
            out["src/boot.rs"].contains("async fn the_cache_headers_are_phps("),
            "{fixture}"
        );
        assert!(
            !out["src/errors.rs"].contains("\"no-cache, private\")"),
            "{fixture}: an error step sets its own Cache-Control"
        );
    }
}

/// The Rust runtime's router errors table (src/route_check.rs's `router_errors_tests`) is the
/// shared one PHP wrote (php/tests/fixtures/router-errors.json).
#[test]
fn the_rust_runtimes_router_errors_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-rust-0.1/route_check.rs");
    let from = "const ROUTER_ERRORS_CASES: &[(&str, &str, &str, &str, u16, &str, &str, &str, &str, &str, &str, &str)] = &[\n";
    let start = template.find(from).expect("ROUTER_ERRORS_CASES") + from.len();
    let rows: Vec<&str> = template[start..start + template[start..].find("    ];").unwrap()]
        .lines()
        .collect();
    let path = root().join("../../php/tests/fixtures/router-errors.json");
    let table: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let text = |v: &serde_json::Value| table_literal(v.as_str().unwrap_or(""));
    let shared: Vec<String> = table["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            format!(
                "        ({}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}),",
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
        "copy php/tests/fixtures/router-errors.json into route_check.rs"
    );
}

/// The routes-app fixture's routes are php/tests/fixtures/route-methods.json's, as PHP registered
/// them (methods, URI, name, `where()` constraints, in its order), outside the middleware groups:
/// the table's requests, which its generated apps answer in their boot tests, are about these
/// routes. The fixture's routes after them, outside `route-methods/`, are its own.
#[test]
fn the_routes_app_fixture_has_the_route_methods_tables_routes() {
    let path = root().join("../../php/tests/fixtures/route-methods.json");
    let table: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let facts: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(options("routes-app").php_facts).unwrap())
            .unwrap();
    let all = facts["laravel"]["routes"].as_array().unwrap();
    let shared = table["routes"].as_array().unwrap();
    let routes = &all[..shared.len()];
    assert!(
        all[shared.len()..]
            .iter()
            .all(|r| !r["uri"].as_str().unwrap().starts_with("route-methods/"))
    );
    for (i, (r, t)) in routes.iter().zip(shared).enumerate() {
        let methods: Vec<&str> = t["methods"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m.as_str().unwrap())
            .collect();
        assert_eq!(r["method"].as_str().unwrap(), methods.join("|"), "{i}");
        assert_eq!(r["uri"], t["uri"], "{i}");
        assert_eq!(r["name"], t["name"], "{i}");
        assert_eq!(r["wheres"], t["wheres"], "{i}");
        assert_eq!(r["order"].as_u64(), Some(i as u64), "{i}");
        assert_eq!(r["middleware"], serde_json::json!([]), "{i}");
    }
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

/// The Rust boot test's copy of php/tests/fixtures/route-methods.json
/// (templates/laravel-rust-0.1/boot_route_methods.rs's `ROUTE_METHODS_CASES`) is the table PHP
/// wrote (a character past printable ASCII escaped; a body that isn't UTF-8 text in base64, with
/// its encoding), and only an app with the table's routes (the routes-app fixture) gets that test.
#[test]
fn the_rust_boot_tests_route_methods_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-rust-0.1/boot_route_methods.rs");
    let from = "const ROUTE_METHODS_CASES: &[RouteMethodsCase] = &[\n";
    let start = template.find(from).expect("ROUTE_METHODS_CASES") + from.len();
    let rows: Vec<&str> = template[start..start + template[start..].find("];").unwrap()]
        .lines()
        .collect();
    let path = root().join("../../php/tests/fixtures/route-methods.json");
    let table: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    // A table of another format may mean something else by its fields: refused.
    assert_eq!(table["format"], "cognate.route-methods/2");
    let text = |v: &serde_json::Value| secure_literal(v.as_str().unwrap_or(""), false);
    let shared: Vec<String> = table["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            format!(
                "    ({}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}),",
                text(&c["method"]),
                text(&c["path"]),
                text(&c["request"]["content_type"]),
                text(&c["request"]["body"]),
                secure_literal(
                    route_methods_encoding(&c["request"]["body_encoding"]),
                    false
                ),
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
        "copy php/tests/fixtures/route-methods.json into boot_route_methods.rs"
    );
    for fixture in FIXTURES {
        let boot = &outputs(fixture)["src/boot.rs"];
        assert_eq!(
            boot.contains("async fn the_routes_answer_as_php("),
            *fixture == "routes-app",
            "{fixture}"
        );
    }
}

/// A request no route takes gets PHP's router's answer: the dispatchers' last `404` and their
/// `405` (an `OPTIONS` request's `200`) are the route check's (`src/route_check.rs`), whose
/// global half gives Laravel Rust's own router answers the same, and the error handler names the
/// request's method and path in the message (`Exception::of_request`). The error handler gives a
/// router miss PHP's cache headers (`miss_cache_headers`: prepared only on the page branch), and
/// an error page its computed `Cache-Control` as its own (`page_headers`); the route claim returns
/// its own router misses as errors, for the error handler. Every app has the in-process test of
/// php/tests/fixtures/router-errors.json's requests in `src/boot.rs`.
#[test]
fn a_request_no_route_takes_gets_phps_router_answer() {
    let kiln = outputs("kiln-app");
    let dispatch = &kiln["src/http/handlers/dispatch.rs"];
    assert!(
        dispatch.contains("    Err(crate::route_check::not_found())\n}"),
        "{dispatch}"
    );
    assert!(!dispatch.contains("laravel::abort(405)"), "{dispatch}");
    assert!(
        kiln["src/errors.rs"].contains("let e = Exception::of_request(error, request);"),
        "kiln"
    );
    for fixture in FIXTURES {
        let out = outputs(fixture);
        assert!(
            out["src/boot.rs"].contains("async fn the_router_answers_as_php("),
            "{fixture}"
        );
        assert!(
            out["src/route_check.rs"]
                .contains("response = router_answer(&facts, &path, response)?;"),
            "{fixture}"
        );
        let errors = &out["src/errors.rs"];
        assert!(
            errors.contains(
                "        return crate::route_check::miss_cache_headers(error, request, false, json);\n"
            ),
            "{fixture}"
        );
        assert!(
            errors.contains(
                "    let page = page_headers(&e, request, page(&e, response, request));\n    crate::route_check::miss_cache_headers(error, request, true, page)\n}"
            ) || errors.contains(
                "    let page = page_headers(&e, request, response);\n    crate::route_check::miss_cache_headers(error, request, true, page)\n}"
            ),
            "{fixture}"
        );
    }
}

/// `findOrFail($id)` of a route's text on an integer key, translated: the key is bound once as
/// the app gave it and its ids computed before the query takes it as an integer, and no row is
/// PHP's `ModelNotFoundException` with those ids (`"09"` stays `"09"`), not Laravel Rust's
/// `first_or_fail`.
#[test]
fn find_or_fail_prints_the_key_as_the_app_gave_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("granary-app");
    let app = dir.path().join("app");
    copy_app(&opts.app_dir, &app);
    let controller = app.join("app/Http/Controllers/TryController.php");
    let text = std::fs::read_to_string(&controller).unwrap();
    let exact = "    public function exact(int $id): JsonResponse";
    assert!(text.contains(exact), "{text}");
    std::fs::write(
        &controller,
        text.replace(exact, "    public function exact(string $id): JsonResponse"),
    )
    .unwrap();
    opts.app_dir = app;
    let generated = cognate_gen::generate(&opts).expect("generate");
    let handlers = file_of(&generated, "src/http/handlers/try_controller.rs").unwrap();
    assert!(
        handlers.contains("let packet = { let cognate_find_key = id.clone(); let cognate_find_ids = crate::php::model_ids(&cognate_find_key); match Packet::query().filter(Packet::id.eq(crate::php::text_int_key(cognate_find_key.clone())?)).first().await? { Some(cognate_found) => cognate_found, None => return Err(crate::errors::Exception::model_not_found(\"App\\\\Models\\\\Packet\", cognate_find_ids)) } };"),
        "{handlers}"
    );
    assert!(!handlers.contains("first_or_fail"), "{handlers}");
}

/// A handler that reads a request header (`$request->header()`) or the bearer token
/// (`$request->bearerToken()`) takes the request. Without it the generated crate didn't build:
/// the body reads `request`, which the handler's signature didn't have.
#[test]
fn a_handler_that_reads_a_header_or_the_bearer_token_takes_the_request() {
    let generated = cognate_gen::generate(&options("tx-app")).expect("generate");
    let handlers = file_of(&generated, "src/http/handlers/order_controller.rs").unwrap();
    for f in ["lookup", "token"] {
        let at = handlers
            .find(&format!("pub async fn {f}("))
            .unwrap_or_else(|| panic!("{f}: {handlers}"));
        let signature = &handlers[at..at + handlers[at..].find('{').unwrap()];
        assert!(
            signature.contains("request: laravel::http::Request"),
            "{signature}"
        );
    }
    assert!(
        handlers.contains("crate::http::middleware::header(&request, \"x-order-number\")"),
        "{handlers}"
    );
    assert!(
        handlers.contains("crate::http::middleware::bearer_token(&request)"),
        "{handlers}"
    );
}

/// The routes the generated app answers with 501 because it can't keep PHP's order for them
/// (their report units carry the route-order gap), and the routes the connector's table keeps on
/// PHP for that reason (`rust-route-order`): one rule decides both (route_order.rs).
fn order_501_and_order_pinned(
    generated: &cognate_gen::Generated,
    php_facts: &Path,
) -> (
    std::collections::BTreeSet<String>,
    std::collections::BTreeSet<String>,
) {
    let report = serde_json::to_value(&generated.report).unwrap();
    let not_here = report["units"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|u| {
            u["gaps"].as_array().is_some_and(|gaps| {
                gaps.iter().any(|g| {
                    g["construct"].as_str()
                        == Some("a route PHP orders differently from Laravel Rust's router")
                })
            })
        })
        .filter_map(|u| u["id"].as_str()?.strip_prefix("route:").map(str::to_owned))
        .collect();
    let routes = cognate_gen::facts::load_routes(php_facts).unwrap();
    // php-facts from before the router stage have no order: no table, and no order to keep.
    let mut ordered: Vec<&cognate_gen::facts::PhpRoute> =
        routes.iter().filter(|r| r.order.is_some()).collect();
    if ordered.len() != routes.len() {
        ordered.clear();
    }
    ordered.sort_by_key(|r| r.order);
    // A route the generated app doesn't register at all is PHP's anyway.
    let kept: std::collections::BTreeSet<String> = report["units"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|u| u["status"].as_str() == Some("kept-in-PHP"))
        .filter_map(|u| u["id"].as_str()?.strip_prefix("route:").map(str::to_owned))
        .collect();
    let pinned = cognate_gen::connector::order_pinned(&ordered, "rust")
        .into_keys()
        .filter(|id| !kept.contains(id))
        .collect();
    (not_here, pinned)
}

/// The routes the generated app answers with 501 for PHP's order are exactly the routes the
/// connector keeps on PHP for it, in every fixture app.
#[test]
fn the_generator_and_the_connector_agree_on_the_route_pairs_php_orders_differently() {
    for fixture in FIXTURES {
        let opts = options(fixture);
        let generated = cognate_gen::generate(&opts).expect("generate");
        let (not_here, pinned) = order_501_and_order_pinned(&generated, &opts.php_facts);
        assert_eq!(not_here, pinned, "{fixture}");
    }
}

/// PHP's order across Laravel Rust patterns, generated end to end on a copy of a fixture app with
/// three route pairs added (the try/catch fixture's actions on new URIs, after its own routes):
/// - `labels/{id}` before `labels/new`: PHP never reaches the literal route, so the literal's
///   pattern gets a dispatcher whose first candidate is the parameter route;
/// - `shelves/{id}/top` before `shelves/archive/{id}`: the paths both match (`shelves/archive/top`)
///   get a pattern of their own, whose dispatcher tries the first route (its parameter given the
///   text `archive`), then the second;
/// - `racks/{id}` (behind `auth`) before `racks/fresh`: different middleware, which a dispatcher
///   can't express, so both answer 501, and the connector keeps both on PHP.
#[test]
fn routes_php_orders_differently_from_matchit_are_dispatched_in_php_s_order() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("granary-app");
    let mut facts: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&opts.php_facts).unwrap()).unwrap();
    let routes = facts["laravel"]["routes"].as_array_mut().unwrap();
    let next = routes.len();
    let added = [
        ("api/labels/{id}", "order", &["api"][..]),
        ("api/labels/new", "database", &["api"][..]),
        ("api/shelves/{id}/top", "exact", &["api"][..]),
        ("api/shelves/archive/{id}", "parent", &["api"][..]),
        ("api/racks/{id}", "multi", &["api", "auth"][..]),
        ("api/racks/fresh", "database", &["api"][..]),
    ];
    for (k, (uri, action, middleware)) in added.iter().enumerate() {
        routes.push(serde_json::json!({
            "domain": null,
            "method": "GET|HEAD",
            "uri": uri,
            "name": null,
            "action": format!("App\\Http\\Controllers\\TryController@{action}"),
            "middleware": middleware,
            "path": null,
            "wheres": {},
            "order": next + k,
        }));
    }
    let path = dir.path().join("php-facts.json");
    std::fs::write(&path, facts.to_string()).unwrap();
    opts.php_facts = path;
    let generated = cognate_gen::generate(&opts).expect("generate");

    let api = file_of(&generated, "src/routes/api.rs").unwrap();
    let dispatch = file_of(&generated, "src/http/handlers/dispatch.rs").unwrap();
    // labels: the literal's pattern is a dispatcher; its first candidate, the parameter route,
    // matches whatever the pattern matches.
    assert!(
        api.contains("route.get(\"/labels/new\", handlers::dispatch::dispatch_labels_new);"),
        "{api}"
    );
    assert!(
        api.contains("route.get(\"/labels/{id}\", handlers::try_controller::order);"),
        "{api}"
    );
    assert!(
        dispatch.contains("/// The PHP route `dispatch_labels_new` answers a request with (`GET|HEAD api/labels/{id}`, then `GET|HEAD api/labels/new`), or none."),
        "{dispatch}"
    );
    // shelves: the intersection, a pattern of its own; both routes keep theirs.
    assert!(
        api.contains(
            "route.get(\"/shelves/archive/top\", handlers::dispatch::dispatch_shelves_archive_top);"
        ),
        "{api}"
    );
    assert!(
        api.contains("route.get(\"/shelves/{id}/top\", handlers::try_controller::exact);"),
        "{api}"
    );
    assert!(
        api.contains("route.get(\"/shelves/archive/{id}\", handlers::try_controller::parent);"),
        "{api}"
    );
    assert!(
        dispatch.contains(
            "(`GET|HEAD api/shelves/{id}/top`, then `GET|HEAD api/shelves/archive/{id}`)"
        ),
        "{dispatch}"
    );
    assert!(dispatch.contains("\"archive\""), "{dispatch}");
    // racks: both 501, both kept on PHP by the connector.
    assert_eq!(
        dispatch.matches("// cognate: not translated here: PHP tries `GET|HEAD api/racks/{id}` before `GET|HEAD api/racks/fresh`").count(),
        2,
        "{dispatch}"
    );
    let (not_here, pinned) = order_501_and_order_pinned(&generated, &opts.php_facts);
    let both: std::collections::BTreeSet<String> =
        ["GET|HEAD api/racks/{id}", "GET|HEAD api/racks/fresh"]
            .map(str::to_owned)
            .into();
    let racks: Vec<String> = generated
        .report
        .units
        .iter()
        .filter(|u| u.id.contains("racks"))
        .map(|u| {
            format!(
                "{} {:?} {:?}",
                u.id,
                u.status,
                u.gaps
                    .iter()
                    .map(|g| g.construct.clone())
                    .collect::<Vec<_>>()
            )
        })
        .collect();
    assert_eq!(not_here, both, "{racks:?}");
    assert_eq!(pinned, both);
}

/// JSON columns (an `array` cast) and `?->` on a model that may be null (coll-app's
/// ShelfController `card`, `note` and `relabel`, and `Trail::note`): a JSON column read without
/// `?->` on a model that may be null, `?->` on a relation query with `?? collect()`, and an
/// `array` cast written by create() and by an attribute set + save(). The Rust target renders
/// them with no gap; the Go target's own test is golden.rs'
/// `json_columns_and_nullsafe_chains_render`.
#[test]
fn json_columns_and_nullsafe_chains() {
    let generated = cognate_gen::generate(&options("coll-app")).unwrap();
    for id in [
        "handler:App\\Http\\Controllers\\ShelfController@card",
        "handler:App\\Http\\Controllers\\ShelfController@note",
        "handler:App\\Http\\Controllers\\ShelfController@relabel",
        "function:App\\Http\\Controllers\\ShelfController::cardOf",
        "function:App\\Support\\Trail::note<Book>",
    ] {
        let unit = generated
            .report
            .units
            .iter()
            .find(|u| u.id == id)
            .expect(id);
        assert!(unit.gaps.is_empty(), "{unit:#?}");
    }
}

/// JSON columns whose `array` cast model:show doesn't report (tenant-app's Sketch, the cast in the
/// model's own `$casts`, and Mural, the cast from a trait's casts(); both on a tenant table, so
/// php-facts has no attributes for them). The Rust target renders a read of `layers`, the model
/// as JSON and create() as it renders any `jsonb` column, the field holding a
/// `serde_json::Value`, with no gap. The Go target's tests are golden.rs'
/// `a_json_column_cast_only_in_the_model_s_own_source_renders` and
/// `a_json_column_whose_cast_a_trait_declares_answers_501`.
#[test]
fn json_columns_whose_cast_model_show_doesn_t_report() {
    let generated = cognate_gen::generate(&options("tenant-app")).unwrap();
    for model in ["Sketch", "Mural"] {
        for method in ["layers", "show", "store"] {
            let id = format!("handler:App\\Http\\Controllers\\{model}Controller@{method}");
            let unit = generated
                .report
                .units
                .iter()
                .find(|u| u.id == id)
                .expect(&id);
            assert!(unit.gaps.is_empty(), "{unit:#?}");
        }
        let file = format!("src/models/{}.rs", model.to_ascii_lowercase());
        let code = &generated
            .files
            .iter()
            .find(|f| f.path == file)
            .expect(&file)
            .contents;
        assert!(
            code.contains("pub layers: Option<serde_json::Value>,"),
            "{code}"
        );
    }
}

/// A copy of a fixture app's sources (its `vendor/` left out).
fn copy_app(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let name = entry.file_name();
        if name == "vendor" || name == "node_modules" {
            continue;
        }
        let target = to.join(&name);
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// errors-app's `ChronletController`: each date column of `Chronlet` changed by an attribute and
/// `save()`, by `update()` and by `updateOrCreate()` (php/tests/fixtures/date-changes.json,
/// PHP's answers). (method, what the Rust target writes, the word): `exact`, translated in full
/// with the change check the word names; `text`, the same with text parsed at run time (its
/// runtime gap only); `501`, a 501 whose report names the word.
/// The `Chronset` rows are a model model:show reported no attributes for: its own `casts()` is
/// trusted for a column the schema gives a date type (`xstamp`), and nothing else (`ystamp`'s
/// cast comes from a trait, `zstamp`'s column has a type the generator doesn't map,
/// `created_at` has no cast of the model's own).
const DATE_CHANGE_PATHS: &[(&str, &str, &str)] = &[
    ("saveJstamp", "exact", "crate::php::time_changed_opt("),
    ("updateJstamp", "exact", "crate::php::time_changed_opt("),
    ("upsertJstamp", "exact", "crate::php::time_changed_opt("),
    ("saveKstamp", "exact", "crate::php::time_changed("),
    ("updateKstamp", "exact", "crate::php::time_changed("),
    ("upsertKstamp", "exact", "crate::php::time_changed("),
    ("saveCreatedAt", "exact", "crate::php::time_changed_opt("),
    ("updateCreatedAt", "exact", "crate::php::time_changed_opt("),
    ("upsertCreatedAt", "exact", "crate::php::time_changed_opt("),
    ("updateJstampNull", "exact", "crate::php::time_changed_opt("),
    (
        "updateLabelJstamp",
        "exact",
        "crate::php::time_changed_opt(",
    ),
    ("saveJstampText", "text", "crate::php::time_changed_opt("),
    ("updateJstampText", "text", "crate::php::time_changed_opt("),
    ("saveWstamp", "501", "declared in the model's source only"),
    ("updateWstamp", "501", "declared in the model's source only"),
    ("upsertWstamp", "501", "declared in the model's source only"),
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
    ("updateQday", "501", "unsupported type"),
    ("upsertQday", "501", "unsupported type"),
    ("saveQrate", "501", "F64"),
    ("updateQrate", "501", "F64"),
    ("upsertQrate", "501", "F64"),
    ("updateLabelQrate", "501", "F64"),
    ("saveXstamp", "exact", "crate::php::time_changed_opt("),
    ("updateXstamp", "exact", "crate::php::time_changed_opt("),
    ("upsertXstamp", "exact", "crate::php::time_changed_opt("),
    ("saveYstamp", "501", "its own casts declare none"),
    ("updateYstamp", "501", "its own casts declare none"),
    ("upsertYstamp", "501", "its own casts declare none"),
    ("saveChronsetCreatedAt", "501", "its own casts declare none"),
    (
        "updateChronsetCreatedAt",
        "501",
        "its own casts declare none",
    ),
    (
        "upsertChronsetCreatedAt",
        "501",
        "its own casts declare none",
    ),
    ("saveZstamp", "501", "column's type is unknown"),
    ("updateZstamp", "501", "column's type is unknown"),
    ("upsertZstamp", "501", "column's type is unknown"),
];

/// The runtime gap of text written to a date column (`crate::php::date_from_text`).
const DATE_TEXT_GAP: &str = "text written to a date column in a form only strtotime() reads";

/// A date column's change check is generated only for a `datetime` or `immutable_datetime` cast
/// model:show reported, or the model's own when model:show reported no attributes for the model
/// (Eloquent compares `fromDateTime()` of both, whole seconds); any other
/// date column, and any column whose change check isn't generated, answers 501 naming it: an
/// `update()` never writes every value without the check.
#[test]
fn the_change_check_of_a_date_compares_whole_seconds_of_a_reported_date_cast() {
    let out = outputs("errors-app");
    let src = &out["src/http/handlers/chronlet_controller.rs"];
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
        let from = format!("pub async fn {}(", cognate_gen::names::snake(method));
        let at = src.find(&from).unwrap_or_else(|| panic!("{from}"));
        let body = &src[at..at + src[at..].find("\n}\n").unwrap()];
        let status = u["status"].as_str().unwrap_or("");
        let stub = body.contains("abort!(501)") || body.contains("abort(501)");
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
                    || !body.contains("date_from_text(")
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
/// the runtimes' tables write them: (the app's zone, case, the text the row held, how the value
/// is given, the value, the zone of a Carbon given, whether PHP wrote the row). `save()`, the
/// `immutable_datetime` column and `created_at` decide every case the same, which this checks.
fn date_changes_rows(path: PathBuf, go: bool) -> Vec<String> {
    let t: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let lit = |v: &serde_json::Value| secure_literal(v.as_str().unwrap_or(""), go);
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
        rows.push(if go {
            format!("\t{{{items}}},")
        } else {
            format!("        ({items}),")
        });
    }
    rows
}

/// The Rust runtime's date change-check table (src/php.rs's `date_changes_tests`) is the shared
/// one PHP wrote (php/tests/fixtures/date-changes.json).
#[test]
fn the_rust_runtimes_date_changes_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-rust-0.1/php.rs");
    let from = "    pub(crate) const DATE_CHANGES_CASES: &[(&str, &str, &str, &str, &str, &str, bool)] = &[\n";
    let start = template.find(from).expect("DATE_CHANGES_CASES") + from.len();
    let rows: Vec<&str> = template[start..start + template[start..].find("    ];").unwrap()]
        .lines()
        .collect();
    let shared = date_changes_rows(
        root().join("../../php/tests/fixtures/date-changes.json"),
        false,
    );
    assert_eq!(rows.len(), 15);
    assert_eq!(
        rows, shared,
        "copy php/tests/fixtures/date-changes.json into php.rs"
    );
}

/// php/tests/fixtures/time-writes.json as the Rust runtime's table writes it (src/clock.rs's
/// `TIME_WRITES`): (driver, the app's zone, how the value reaches the column, case, the value, the
/// text the column holds, the attribute in `toArray()`). A point in time written is a `now` row:
/// `create()`'s `created_at`, `touch()`'s `updated_at`, `update()` of the `datetime`-cast column,
/// and a Carbon in the app's zone given to `create()`; text given to `create()` for that column is
/// a `text` row; text the column held is a `read` row. A Carbon in another zone (no translated path
/// makes one), the uncast and `timestamp with time zone` columns and the rows PHP threw on are left
/// out; a row equal to one already taken is dropped.
fn time_writes_rows(path: PathBuf) -> Vec<String> {
    let t: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let s = |v: &serde_json::Value| v.as_str().unwrap().to_owned();
    let mut rows: Vec<[String; 7]> = Vec::new();
    let mut add = |row: [String; 7]| {
        if !rows.contains(&row) {
            rows.push(row);
        }
    };
    for c in t["nows"].as_array().unwrap() {
        let column = match c["op"].as_str().unwrap() {
            "create" => "created_at",
            "touch" => "updated_at",
            "update c_cast" => "c_cast",
            _ => continue,
        };
        if !c["thrown"].is_null() {
            continue;
        }
        add([
            s(&c["driver"]),
            s(&c["zone"]),
            "now".to_owned(),
            s(&c["label"]),
            s(&c["at"]),
            s(&c["stored"][column]),
            s(&c["array"][column]),
        ]);
    }
    for c in t["creates"].as_array().unwrap() {
        if !c["thrown"].is_null() || c["column"] != "c_cast" {
            continue;
        }
        let g = &c["given"];
        let kind = match g["kind"].as_str().unwrap() {
            "carbon" if g["zone"] == c["zone"] => "now",
            "carbon" => "zone",
            "text" => "text",
            _ => continue,
        };
        add([
            s(&c["driver"]),
            s(&c["zone"]),
            kind.to_owned(),
            s(&c["label"]),
            s(&g["value"]),
            s(&c["stored"]),
            s(&c["array"]),
        ]);
    }
    for c in t["reads"].as_array().unwrap() {
        if !c["thrown"].is_null() {
            continue;
        }
        assert_eq!(c["stored"]["c_cast"], c["stored"]["created_at"], "{c}");
        assert_eq!(c["array"]["c_cast"], c["array"]["created_at"], "{c}");
        add([
            s(&c["driver"]),
            s(&c["zone"]),
            "read".to_owned(),
            s(&c["label"]),
            s(&c["text"]),
            s(&c["stored"]["c_cast"]),
            s(&c["array"]["c_cast"]),
        ]);
    }
    rows.iter()
        .map(|row| {
            let items: Vec<String> = row.iter().map(|x| table_literal(x)).collect();
            format!("        ({}),", items.join(", "))
        })
        .collect()
}

/// The Rust runtime's time-column table (src/clock.rs's `TIME_WRITES`) is the shared one PHP
/// wrote (php/tests/fixtures/time-writes.json).
#[test]
fn the_rust_runtimes_time_writes_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-rust-0.1/clock.rs");
    let from = "    const TIME_WRITES: &[(&str, &str, &str, &str, &str, &str, &str)] = &[\n";
    let start = template.find(from).expect("TIME_WRITES") + from.len();
    let rows: Vec<&str> = template[start..start + template[start..].find("    ];").unwrap()]
        .lines()
        .collect();
    let shared = time_writes_rows(root().join("../../php/tests/fixtures/time-writes.json"));
    assert_eq!(rows.len(), 60);
    assert_eq!(
        rows, shared,
        "copy php/tests/fixtures/time-writes.json into clock.rs"
    );
}

/// php/tests/fixtures/time-writes.json's text written to a time column without a date cast
/// (`c_plain`), as clock.rs's `UNCAST_TEXT_WRITES` writes it.
fn uncast_text_rows(path: PathBuf) -> Vec<String> {
    let t: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let s = |v: &serde_json::Value| table_literal(v.as_str().unwrap_or(""));
    t["creates"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["column"] == "c_plain" && c["given"]["kind"] == "text")
        .map(|c| {
            let thrown = !c["thrown"].is_null();
            let stored = if thrown {
                table_literal("")
            } else {
                s(&c["stored"])
            };
            format!(
                "        ({}, {}, {}, {}, {thrown}, {stored}),",
                s(&c["driver"]),
                s(&c["zone"]),
                s(&c["label"]),
                s(&c["given"]["value"])
            )
        })
        .collect()
}

/// The Rust runtime's table of text written to a time column without a date cast (src/clock.rs's
/// `UNCAST_TEXT_WRITES`) is the shared one PHP wrote (php/tests/fixtures/time-writes.json).
#[test]
fn the_rust_runtimes_uncast_text_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-rust-0.1/clock.rs");
    let from = "    const UNCAST_TEXT_WRITES: &[(&str, &str, &str, &str, bool, &str)] = &[\n";
    let start = template.find(from).expect("UNCAST_TEXT_WRITES") + from.len();
    let rows: Vec<&str> = template[start..start + template[start..].find("    ];").unwrap()]
        .lines()
        .collect();
    let shared = uncast_text_rows(root().join("../../php/tests/fixtures/time-writes.json"));
    assert_eq!(rows.len(), 32);
    assert_eq!(
        rows, shared,
        "copy php/tests/fixtures/time-writes.json into clock.rs"
    );
}

/// The call's text after `open` up to its closing parenthesis.
fn call_text(text: &str, open: usize) -> &str {
    let mut depth = 1;
    for (i, c) in text[open..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return &text[open..open + i];
                }
            }
            _ => {}
        }
    }
    &text[open..]
}

/// Every `.rs` file under `dir`, recursively.
fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if entry.file_type().unwrap().is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Every Rust golden: a model's `created_at` and `updated_at` are raw identifiers of the app's
/// column time (`pub r#created_at: Option<DbTime>`). laravel-rust's `#[model]` derive stamps a field
/// it recognises by that name from its own clock, as a `Timestamp` (the UTC instant, its own bind
/// bytes); it compares the identifier's text, so the raw form keeps it out
/// (tests/stamp_guard.rs pins that the plain form doesn't build). The generated code then sets the
/// stamps itself on every write of such a model: `create!` both, `update!` and `update_values`
/// `updated_at` (an `update_values` of a computed value right after an `update!` that set it).
#[test]
fn every_write_of_a_stamped_model_sets_its_stamps() {
    let golden = root().join("tests/golden");
    let mut bad: Vec<String> = Vec::new();
    let (mut writes, mut stamped_models) = (0, 0);
    let mut apps: Vec<PathBuf> = std::fs::read_dir(&golden)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("src/models").is_dir())
        .collect();
    apps.sort();
    for app in &apps {
        let mut stamped: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        let mut files = Vec::new();
        rust_files(&app.join("src"), &mut files);
        files.sort();
        for path in files
            .iter()
            .filter(|p| p.starts_with(app.join("src/models")))
        {
            let text = std::fs::read_to_string(path).unwrap();
            let mut rest = text.as_str();
            while let Some(at) = rest.find("pub struct ") {
                let after = &rest[at + "pub struct ".len()..];
                let name = after.split([' ', '{', '<']).next().unwrap().to_owned();
                let body = &after[..after.find("\n}").unwrap_or(after.len())];
                let mut stamps = Vec::new();
                for stamp in ["created_at", "updated_at"] {
                    if body.contains(&format!("    pub {stamp}:")) {
                        bad.push(format!(
                            "{}: `{name}` declares `{stamp}` without `r#`",
                            path.display()
                        ));
                        stamps.push(stamp);
                    } else if let Some(i) = body.find(&format!("    pub r#{stamp}: ")) {
                        let ty = body[i..].lines().next().unwrap();
                        if !ty.ends_with(": Option<DbTime>,") && !ty.ends_with(": DbTime,") {
                            bad.push(format!("{}: `{name}`: {}", path.display(), ty.trim()));
                        }
                        stamps.push(stamp);
                    }
                }
                if !stamps.is_empty() {
                    stamped_models += 1;
                    stamped.insert(name, stamps);
                }
                rest = &after[body.len()..];
            }
        }
        for path in &files {
            let text = std::fs::read_to_string(path).unwrap();
            let lines: Vec<&str> = text.lines().collect();
            for (kind, marker) in [
                ("create", "laravel::model::create!("),
                ("update", "laravel::model::update!("),
                ("values", ".update_values("),
            ] {
                let mut from = 0;
                while let Some(at) = text[from..].find(marker) {
                    let at = from + at;
                    from = at + marker.len();
                    let call = call_text(&text, from);
                    let line = text[..at].matches('\n').count();
                    let model = match kind {
                        "create" => call.trim_start().split([' ', '{']).next().unwrap(),
                        "update" => call.trim_start().split("::").next().unwrap(),
                        _ => {
                            let head = &lines[line][..lines[line].find(marker).unwrap()];
                            let query = head.rfind("::query()").map_or("", |i| &head[..i]);
                            query
                                .rsplit(|c: char| !(c.is_alphanumeric() || c == '_'))
                                .next()
                                .unwrap()
                        }
                    };
                    let Some(stamps) = stamped.get(model) else {
                        continue;
                    };
                    writes += 1;
                    let need: Vec<&str> = if kind == "create" {
                        stamps.clone()
                    } else {
                        stamps
                            .iter()
                            .copied()
                            .filter(|s| *s == "updated_at")
                            .collect()
                    };
                    for stamp in need {
                        let set = match kind {
                            "values" => call.contains(&format!("{model}::{stamp}.name()")),
                            _ => call.contains(&format!("{stamp}:")),
                        };
                        let stamped_before = kind == "values"
                            && line > 0
                            && lines[line - 1]
                                .contains(&format!("laravel::model::update!({model}::"))
                            && lines[line - 1].contains(&format!("{stamp}:"));
                        if !set && !stamped_before {
                            bad.push(format!(
                                "{}:{} {kind} of `{model}` without `{stamp}`",
                                path.display(),
                                line + 1
                            ));
                        }
                    }
                }
            }
        }
    }
    assert!(
        stamped_models > 0 && writes > 0,
        "{stamped_models} {writes}"
    );
    assert!(
        bad.is_empty(),
        "{} problems:\n{}",
        bad.len(),
        bad.join("\n")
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

/// A model's JSON whose table has a column the model leaves out (a type the generator doesn't map,
/// a `timestamp with time zone` column outside a fixed-UTC app, a user-defined type, a column
/// missing from the schema) answers 501 naming the column, the table and why, unless PHP's JSON
/// leaves it out too (`$hidden`, `$visible`) and nothing can change that at run time; a read or a
/// write of such a column answers 501 as before.
#[test]
fn a_model_with_a_left_out_column_is_never_serialized_without_it() {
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
    ("lintel", "501", &["`Lintel`", "makeHidden"]),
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

/// PHP's JSON of a model can hold more than its columns' values: what an accessor or a mutator
/// computes, an appended attribute, the model's own serializer, or a call that hides or shows a
/// column at run time. Each answers 501 naming it (`GLAZE_PATHS`), and the rest is translated.
#[test]
fn a_model_s_json_php_builds_beyond_its_columns_answers_501() {
    let out = outputs("events-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let bad = handler_rows(&report, "GlazeController", GLAZE_PATHS);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The model units name each accessor by what PHP does with it (`ACCESSOR_MODELS`), and the
/// generated models have no field for a column an accessor or a mutator computes.
#[test]
fn a_model_names_its_accessors_by_what_php_does_with_them() {
    let out = outputs("events-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let bad = accessor_models(&report);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    let quillon = &out["src/models/quillon.rs"];
    assert!(
        !quillon.contains("motto") && !quillon.contains("crest"),
        "{quillon}"
    );
    assert!(quillon.contains("gloss"), "{quillon}");
    let finial = &out["src/models/finial.rs"];
    assert!(!finial.contains("gloss"), "{finial}");
}

/// bridge-app's `OrderController@conceal` calls `makeHiddenIf()` on a model whose class has one
/// package trait. The method is Eloquent's, not the package's, so it isn't a bridge call to the
/// package: it answers 501 naming the call.
#[test]
fn an_eloquent_call_on_a_model_with_a_package_trait_isn_t_a_package_call() {
    let out = outputs("bridge-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let unit = report["units"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["id"] == "handler:App\\Http\\Controllers\\OrderController@conceal")
        .expect("conceal");
    let gaps: Vec<&serde_json::Value> = unit["gaps"].as_array().into_iter().flatten().collect();
    assert!(
        gaps.iter().any(|g| g["construct"]
            .as_str()
            .is_some_and(|c| c.contains("makeHiddenIf"))),
        "{gaps:?}"
    );
    assert!(gaps.iter().all(|g| g["bridge"].is_null()), "{gaps:?}");
}

type UncastRow = (String, String, String, String, Vec<String>);

/// Time and `date` columns without a date cast, whose attribute PHP holds as the text given or
/// stored: errors-app's `TimeletController` (SQLite) and `StampsetController` (models model:show
/// reported no attributes for), tenant-app's `ShoalController` (PostgreSQL) and `ReefController`
/// (PostgreSQL, a model model:show reported no attributes for, in an app whose zone comes from the
/// environment). (fixture, controller, method, what the target writes, words): `exact`,
/// translated in full; `text`, translated with text written or compared through the runtime's
/// table-proven op (the first word is the call) and that runtime gap only; `501`, a 501 whose
/// gaps name every word; `left`, the same for a column the model leaves out before its cast is
/// looked at (no gap speaks of a date cast). The rows are tests/fixtures/uncast-time-paths.json,
/// which cognate-go-gen's golden.rs reads too.
fn uncast_time_paths() -> Vec<UncastRow> {
    serde_json::from_str(include_str!("fixtures/uncast-time-paths.json")).unwrap()
}

/// The runtime gap of text written to (or compared with) a time column without a date cast.
const UNCAST_TEXT_GAP: &str =
    "text for a time column without a date cast in a form the time table doesn't prove";

/// A time or `date` column without a date cast holds the text PHP was given: every use of its
/// value (a read, the model's JSON, pluck(), get() of columns) answers 501 naming the column, a
/// handler that never uses it (or only compares it with null) is translated, a `$hidden` one
/// nothing makes visible stays out of the JSON as in PHP, and text is written or compared only
/// through the runtime's table-proven op, on the column types the time table covers, never for a
/// column whose cast status is unknown nor a `date` column. A column model:show didn't report
/// takes the model's own literal `datetime` cast only when no mutator, date format,
/// `mergeCasts()`, computed `casts()` or class outside the app can change it, and its type is the
/// migrated database's: a `timestamp with time zone` column outside a fixed-UTC app is left out
/// before its cast is looked at.
#[test]
fn time_columns_without_a_date_cast_answer_501_where_php_shows_the_text() {
    let rows = uncast_time_paths();
    let mut bad: Vec<String> = Vec::new();
    let mut outs: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for (fixture, controller, method, want, words) in &rows {
        let out = outs
            .entry(fixture.clone())
            .or_insert_with(|| outputs(fixture));
        let file = format!(
            "src/http/handlers/{}_controller.rs",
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
        let from = format!("pub async fn {}(", cognate_gen::names::snake(method));
        let at = src.find(&from).unwrap_or_else(|| panic!("{from}"));
        let body = &src[at..at + src[at..].find("\n}\n").unwrap()];
        let status = u["status"].as_str().unwrap_or("");
        let stub = body.contains("abort!(501)") || body.contains("abort(501)");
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
        let driver = if fixture == "tenant-app" {
            "\"pgsql\""
        } else {
            "\"sqlite\""
        };
        let row = format!("{fixture} {controller}Controller@{method}");
        match want.as_str() {
            "exact" if status != "generated" || stub || !gaps.is_empty() => {
                bad.push(format!("{row}: {status}, want translated: {text}"))
            }
            "text" => {
                let call = format!("crate::php::{}", words[0]);
                if stub
                    || !body.contains(&call)
                    || !body.contains(driver)
                    || constructs.is_empty()
                    || constructs.iter().any(|g| *g != UNCAST_TEXT_GAP)
                {
                    bad.push(format!(
                        "{row}: {status}, want translated with {call} on {driver} and the text's runtime gap only: {text}"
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

/// Every app that carries src/http/php_input.rs carries the template and its tests as they are:
/// the generator adds only the app's Laravel major and the routes that read their input between
/// them. It arms it too: the global `merge_input`, the input check in both groups, and the
/// dependency the body check reads a body's limit with.
#[test]
fn the_php_input_module_is_the_template() {
    let template = include_str!("../templates/laravel-rust-0.1/php_input.rs");
    let tests = include_str!("../templates/laravel-rust-0.1/php_input_tests.rs");
    let mut carried = 0;
    for fixture in FIXTURES {
        let out = outputs(fixture);
        let Some(module) = out.get("src/http/php_input.rs") else {
            assert!(!out["src/app.rs"].contains("php_input"), "{fixture}");
            assert!(!out["src/http/mod.rs"].contains("php_input"), "{fixture}");
            continue;
        };
        carried += 1;
        let start = module
            .find(template)
            .unwrap_or_else(|| panic!("{fixture}: the template"));
        assert!(
            module[..start].lines().all(|l| l.starts_with("// ")),
            "{fixture}: only the header before the template"
        );
        let rest = &module[start + template.len()..];
        assert!(rest.ends_with(tests), "{fixture}: the tests last");
        let lines: Vec<&str> = rest[..rest.len() - tests.len()]
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with("///"))
            .collect();
        assert!(
            lines.len() >= 3 && lines[0].starts_with("pub const LARAVEL_MAJOR: Option<u64> = "),
            "{fixture}: {lines:?}"
        );
        assert_eq!(
            lines[1], "pub static INPUT_ROUTES: &[(&[&str], &str, Option<&str>)] = &[",
            "{fixture}"
        );
        assert_eq!(lines[lines.len() - 1], "];", "{fixture}");
        assert!(
            lines[2..lines.len() - 1]
                .iter()
                .all(|l| l.starts_with("    (&[\"") && l.ends_with("),")),
            "{fixture}: {lines:?}"
        );
        assert!(
            out["src/http/mod.rs"].contains("pub mod php_input;\n"),
            "{fixture}"
        );
        let app = &out["src/app.rs"];
        assert!(
            app.contains("middleware.prepend(crate::http::php_input::merge_input);"),
            "{fixture}"
        );
        assert!(
            app.contains("web.prepend(crate::http::php_input::input_check);")
                && app.contains("api.prepend(crate::http::php_input::input_check);"),
            "{fixture}"
        );
        assert!(
            out["Cargo.toml"].contains("http-body-util = \"=0.1.5\"\n"),
            "{fixture}"
        );
    }
    assert!(carried > 0);
}
