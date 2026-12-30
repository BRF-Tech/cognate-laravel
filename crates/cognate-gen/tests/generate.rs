//! The golden tests: the generator on each fixture app must write exactly the files under
//! `tests/golden/<fixture>`, and the same bytes twice in a row. The `generate` workflow then
//! runs `cargo check` on the golden crates against the pinned framework.
//! `COGNATE_BLESS=1 cargo test -p cognate-gen --test generate` rewrites them.
//!
//! - `diff-app`: the differential-test fixture (`php/tests/fixtures/diff-app`), so the
//!   generated app can be run as a `cargo cognate diff` candidate against its recording.
//! - `translate-app`: a few sources that exercise the body translator, a user's `hashed` and
//!   `encrypted` casts written and read (`UserController`), and the client's address compared with
//!   null (`/ip`).
//! - `tenant-app`: an API-key middleware that starts a stancl/tenancy tenant (`tenant_context`) on
//!   PostgreSQL and finds its key by a `$hidden` column (`AccessKeyController` queries it too), and
//!   a handler whose query runs in the tenant's schema; a central model with the casts whose write
//!   Eloquent transforms for security on `text` and `jsonb` columns (`SafeController`), two of them
//!   listed by model:show without the cast the model's source declares; models whose casts only
//!   their own source declares (model:show reported no attributes), modelled exactly on their
//!   columns' types (`GaugeController`) or not (`MeterController`), a model whose table the schema
//!   hasn't got (`CairnController`), a `float` cast model:show confirmed on a `numeric(8,2)` column
//!   (`PlumbController`), a key whose own cast isn't exact (`SpindleController`), Eloquent's
//!   `SoftDeletes` with the default and a custom `DELETED_AT` (`ShelfController`,
//!   `CrateController`), security casts only the model's source declares (`CofferController`),
//!   models whose cast set isn't provable (an app trait named `SoftDeletes`: `LedgerController`; an
//!   app parent model: `BinController`; an app trait and an app parent model that declare an
//!   accessor on a column: `QuillController`, `IngotController`), and an enum cast the model's
//!   source names through an aliased import (`PennantController`); models whose visibility a column
//!   model:show didn't list takes from a literal `$hidden` (`VeilController`) or `$visible`
//!   (`MaskController`); models that override their visibility, one per method of Eloquent's
//!   `HidesAttributes` (`ShroudController`, with every way PHP serializes one, `CowlController`,
//!   `HoodController`, `VisorController`, `CloakController`, `BeaconController`, `DrapeController`,
//!   `PrismController`, `VaneController`, `MantleController`), or the keys `toArray()` picks, one
//!   per `getArrayable*()` helper (`SashController`, `TabardController`, `GorgetController`,
//!   `PennonController`), and a listed model that embeds one through a loaded relation
//!   (`RackController`); models whose visibility data can't be read (`WimpleController`,
//!   `SnoodController`); a listed model with a confirmed cast per family the generator doesn't
//!   model exactly on its column's type (`FerruleController`); and float columns without a cast
//!   and `mb_strtolower()`, which PHP changed between minor versions (`FathomletController`,
//!   generated once per PHP range of tests/fixtures/php-range-paths.json); the same controller
//!   writes and filters on a `real` column and turns a float cast into its answer each way a
//!   handler can (returned, `(string)`, interpolated, json_encode()d, echoed by a view), next to
//!   the other scalars a handler returns.
//! - `services-app`: service classes (an interface, value objects, an enum, MT19937 and HMAC
//!   streams, a signed ticket, a weighted ladder, a tile tray); `tests/services.rs` runs the
//!   translation against PHP.
//! - `errors-app`: Laravel's HTML error pages: `abort()` with and without a message, a missing
//!   model, the app's own `errors/404` and `errors/4xx` views, a `tr` locale a middleware sets,
//!   and the skeleton's `shouldRenderJsonWhen` callback; a model with a column per cast whose
//!   write Eloquent transforms for security, read and written one way per method
//!   (`LockerController`, php/tests/fixtures/secure-casts.json PHP's answers); a model with a
//!   date column per cast, each changed by `save()`, `update()` and `updateOrCreate()`
//!   (`ChronletController`, php/tests/fixtures/date-changes.json PHP's answers, and a filter on its
//!   SQLite `float` column), and a read and
//!   the JSON of a date column model:show lists without the cast the model's own source declares
//!   (`ChronletReadController`); a model that takes its casts (`encrypted`, `hashed`, `array`,
//!   `datetime`) from a trait, with a `created` observer that logs `getAttributes()` and an
//!   `updated` one, each cast written through `firstOrNew()`, `firstOrCreate()`, `create()`,
//!   `save()` (a new value, the same value, the plain text the hash came from) and a query's
//!   `update()` (`HeirletController`).
//! - `bridge-app`: a package call in a handler (`adapter_call`) on a model PHP keeps (its package
//!   trait has no row in the shared table of package classes, so the handler answers 501; a
//!   temporary copy whose model uses a checked trait keeps the adapter path tested on both
//!   targets), a middleware with parameters, a middleware that changes the response `$next`
//!   returns, a second session guard, and an Eloquent call on that model the package's trait
//!   doesn't declare (`makeHiddenIf()`).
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
//!   prefix and `serialize()`), and a cached value that isn't plain (a date, and a collection cast
//!   a model takes from a trait), which stays a gap.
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

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use cognate_gen::report::GapClass;
use cognate_gen::{Options, SchemaSource};

#[path = "common/api_tokens.rs"]
mod api_tokens;
#[path = "common/asked_calls.rs"]
mod asked_calls;
#[path = "common/enum_json.rs"]
mod enum_json;
#[path = "common/form_requests.rs"]
mod form_requests;
#[path = "common/framework_routes.rs"]
mod framework_routes;
#[path = "common/load_order.rs"]
mod load_order;
#[path = "common/load_shapes.rs"]
mod load_shapes;
#[path = "common/login.rs"]
mod login;
#[path = "common/model_events.rs"]
mod model_events;
#[path = "common/model_json.rs"]
mod model_json;
#[path = "common/model_rows.rs"]
mod model_rows;
#[path = "common/model_writes.rs"]
mod model_writes;
#[path = "common/objects.rs"]
mod objects;
#[path = "common/output_terms.rs"]
mod output_terms;
#[path = "common/package_middleware.rs"]
mod package_middleware;
#[path = "common/page_token.rs"]
mod page_token;
#[path = "common/policy_reach.rs"]
mod policy_reach;
#[path = "common/queue_drivers.rs"]
mod queue_drivers;
#[path = "common/report_counts.rs"]
mod report_counts;
#[path = "common/route_middleware.rs"]
mod route_middleware;
#[path = "common/silent_settings.rs"]
mod silent_settings;

#[test]
fn translation_groups_stop_before_the_first_writer() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("routes-app");
    route_middleware::translation_keys(&mut opts, dir.path());
    let generated = cognate_gen::generate(&opts).unwrap();
    let file = |name: &str| {
        generated
            .files
            .iter()
            .find(|f| f.path == name)
            .unwrap()
            .contents
            .as_str()
    };
    let guard = file("src/route_check.rs")
        .split_once("let mut response = next.run(request)")
        .unwrap()
        .0;
    route_middleware::check_translation_keys(
        &serde_json::to_value(&generated.report).unwrap(),
        guard,
    );
    assert!(guard.contains("input_value(") && guard.contains("query_cast("));
    assert!(guard.contains("query_text("));
    let body = file("src/http/handlers/loom_controller.rs")
        .split_once("pub async fn asked(")
        .unwrap()
        .1;
    let before = body.split_once("laravel::model::create!").unwrap().0;
    assert!(before.contains("only_stops(") && before.contains("query_cast("));
}
#[path = "common/scope_guard.rs"]
mod scope_guard;
#[path = "common/session_user.rs"]
mod session_user;
#[path = "common/soft_deletes.rs"]
mod soft_deletes;

#[path = "common/request_changes.rs"]
mod request_changes;

#[test]
fn request_changes_and_scoped_writes() {
    let opts = options("errors-app");
    let generate = |app: &std::path::Path, facts: &std::path::Path| {
        let mut opts = options("errors-app");
        (opts.app_dir, opts.php_facts) = (app.to_owned(), facts.to_owned());
        cognate_gen::generate(&opts).unwrap()
    };
    request_changes::check(&generate, &opts.app_dir, &opts.php_facts);
}
#[path = "common/stub_reach.rs"]
mod stub_reach;
#[path = "common/throttled_routes.rs"]
mod throttled_routes;
#[path = "common/unparsed_files.rs"]
mod unparsed_files;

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
    "handles-app",
    "keyed-app",
    "writes-app",
    "yard-app",
    "cellar-app",
    "lodge-app",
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
        "handles-app" => (fixtures.join("app"), "handles-fixture-rust"),
        "keyed-app" => (
            root().join("../../php/tests/fixtures/keyed-app"),
            "keyed-fixture-rust",
        ),
        "writes-app" => (fixtures.join("app"), "writes-fixture-rust"),
        "yard-app" => (fixtures.join("app"), "yard-fixture-rust"),
        "cellar-app" => (fixtures.join("app"), "cellar-fixture-rust"),
        "lodge-app" => (
            root().join("../../php/tests/fixtures/lodge-app"),
            "lodge-fixture-rust",
        ),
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
        // The one app asked for PHP's session; php/tests/session runs it beside PHP.
        php_session: fixture == "lodge-app",
        untranslated: cognate_gen::Untranslated::Stub,
        php: None,
        // A fixture may carry a differential test's results (synthetic `cognate.diff/1`).
        diff: Some(fixtures.join("diff.json")).filter(|p| p.is_file()),
    }
}

/// By default the app takes the `cognate` crate from crates.io, at exactly the generator's version;
/// `--cognate-path` is written as given.
#[test]
fn the_bridge_crate_is_the_generators_own_version_or_the_given_path() {
    use cognate_gen::ir::CognateDep;

    for (fixture, features) in [
        ("bridge-app", r#""laravel""#),
        ("tenant-app", r#""laravel", "postgres""#),
    ] {
        for (cognate, source) in [
            (
                CognateDep::default(),
                concat!("version = \"=", env!("CARGO_PKG_VERSION"), "\""),
            ),
            (
                CognateDep::Path("../cognate".to_owned()),
                r#"path = "../cognate""#,
            ),
        ] {
            let mut opts = options(fixture);
            opts.cognate = cognate;
            let generated = cognate_gen::generate(&opts).expect("generate");
            let manifest = generated
                .files
                .iter()
                .find(|f| f.path == "Cargo.toml")
                .unwrap();
            let lines: Vec<&str> = manifest
                .contents
                .lines()
                .filter(|l| l.starts_with("cognate = "))
                .collect();
            assert_eq!(
                lines,
                [format!("cognate = {{ {source}, features = [{features}] }}")]
            );
        }
    }
}

#[test]
fn forward_the_actual_api_prefix_before_custom_fallbacks() {
    use cognate_gen::target::{Target, default_target};

    let opts = options("bridge-app");
    let (facts, db) = cognate_gen::load(&opts).unwrap();
    let mut app = cognate_gen::analyze(&opts, facts, db).unwrap().app;
    for (configured, expected) in [(None, "/api"), (Some("/v2"), "/v2")] {
        app.routes.api_prefix = configured.map(str::to_owned);
        let files: BTreeMap<_, _> = default_target()
            .render(&app)
            .into_iter()
            .map(|file| (file.path, file.contents))
            .collect();
        let routes = &files["src/app.rs"];
        let miss = routes
            .find("route.fallback(|| async { crate::route_check::not_found() });")
            .unwrap();
        let bridge = routes.find(".routes(crate::bridge::routes)").unwrap();
        assert!(miss < bridge);
        for group in [
            ".web(routes::web::routes)",
            ".api(routes::api::routes)",
            ".routes(routes::plain::routes)",
        ] {
            assert!(bridge < routes.find(group).unwrap());
        }
        assert!(files["src/bridge.rs"].contains(&format!(
            "forward_routes_with_api_prefix(route, &forward(), \"{expected}\")"
        )));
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
    let source = include_str!("fixtures/routes-app/app/app/Http/Controllers/HamperController.php");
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
    output_terms::check("laravel-rust");
}

/// TenantFromAccessKey writes last_used_at before calling the action. An unsupported
/// controller must stop even before that lookup. A runtime gap instead names the writer.
#[test]
fn a_stub_precedes_the_middleware_write() {
    let out = outputs("tenant-app");
    let check = &out["src/route_check.rs"];
    let first = check.split_once("pub async fn route_check(").unwrap().1;
    let (guard, _) = first
        .split_once("let mut response = QUEUE_CHECKED.scope(checked, next.run(request))")
        .unwrap();
    assert!(guard.contains("\"GET|HEAD api/v1/access-keys\""));
    assert!(guard.contains("return Err(crate::php::not_translated"));
    assert!(guard.contains("Some(\"POST api/v1/notes/{id}/seen\") =>"));
    assert!(guard.contains("crate::queueing::ready("));
    assert!(!guard.contains("central/notes/"));
    let handler = &out["src/http/handlers/note_controller.rs"];
    assert_eq!(
        handler
            .matches("if !crate::route_check::queue_checked(")
            .count(),
        1
    );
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
fn rust_target_aliases_preserve_the_constructor_and_report_version() {
    use cognate_gen::target::laravel_rust::LaravelRust;
    use cognate_gen::target::laravel_rust_0_1::LaravelRust01;
    use cognate_gen::target::{Target, default_target};

    let from_old: LaravelRust = LaravelRust01;
    let from_new: LaravelRust01 = LaravelRust;
    let version = default_target().version();
    assert_eq!(from_old.version(), version);
    assert_eq!(from_new.laravel_rust(), version);

    let generated = cognate_gen::generate(&options("diff-app")).unwrap();
    let report = &generated.report;
    assert_eq!(report.target.laravel_rust, version);
    assert_eq!(report.target.version(), version);
    let json = serde_json::to_value(report).unwrap();
    assert_eq!(json["schema"], "cognate.generate/2");
    assert_eq!(
        json["target"],
        serde_json::json!({"id": "laravel-rust", "version": version})
    );
    let summary = cognate_gen::summary(report);
    assert!(summary.starts_with(&format!("target laravel-rust ({version})\n")));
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
        // This external target only implements the original release hook.
        assert_eq!(ours.report.target.version(), "none", "{fixture}");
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
                // A form request's class says who may submit it, and the handler asks it.
                if source.starts_with("app/Http/Requests/") {
                    assert!(!expected.contains_key(&input), "{fixture}: {input}");
                    continue;
                }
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
            // route-methods table's rows, the barges routes', for validate-order.json's, the
            // chests routes', for row-routes.json's, the shelves routes', for api-resources.json's,
            // the hampers routes', for typed-reads.json's, the satchels routes', for
            // written-models.json's, the skeins routes', for skein-values.json's, the logbook
            // routes', for named-connections.json's, and the coupons routes', for
            // coupon-rolls.json's.
            assert_eq!(
                found.keys().collect::<Vec<_>>(),
                [
                    "BandSyncInput",
                    "BargeMoveInput",
                    "BargeRenameInput",
                    "BargeRigInput",
                    "BargeSealInput",
                    "BargeWeighInput",
                    "BookIntakeChangeInput",
                    "BuoyCaughtInput",
                    "BuoyInsideInput",
                    "BuoyMarkInput",
                    "BuoyMoorInput",
                    "BuoySlipInput",
                    "BuoySoundInput",
                    "BuoyStoreInput",
                    "ChestMoveInput",
                    "ChestStoreInput",
                    "ChestUpdateInput",
                    "CouponInsideInput",
                    "CouponIssueInput",
                    "CouponNumberInput",
                    "CouponPunchInput",
                    "CouponResizeInput",
                    "FlashStoreInput",
                    "HamperBookInput",
                    "HamperCrewInput",
                    "HamperPackInput",
                    "HamperRecheckInput",
                    "HamperRecheckInput2",
                    "HamperSealInput",
                    "HamperShipInput",
                    "HamperStoreInput",
                    "HamperWeighInput",
                    "LedgerStoreInput",
                    "LogbookAddInput",
                    "LogbookChangeInput",
                    "LogbookDeepenInput",
                    "LogbookDropInput",
                    "LogbookEraseInput",
                    "LogbookKeepInput",
                    "LogbookLowerInput",
                    "LogbookMakeInput",
                    "LogbookOpenInput",
                    "LogbookRenewInput",
                    "LogbookReopenInput",
                    "LogbookRereadInput",
                    "LogbookShowInput",
                    "LogbookSinkInput",
                    "LogbookWriteInput",
                    "RaftShowInput",
                    "SatchelCarryInput",
                    "SatchelChangeInput",
                    "SatchelOpenInput",
                    "SatchelRetagInput",
                    "SatchelSendInput",
                    "SatchelStoreInput",
                    "SatchelStrapInput",
                    "SatchelSwapInput",
                    "SatchelTagInput",
                    "SatchelWearInput",
                    "ShelfRenameInput",
                    "ShelfStoreInput",
                    "SkeinSiftInput",
                    "SkeinStoreInput",
                    "SkeinTallyInput",
                    "SkeinTieInput",
                    "SkiffAttachInput",
                    "SkiffStoreInput"
                ],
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
        [
            "BandSyncInput",
            "BargeMoveInput",
            "BargeRenameInput",
            "BargeRigInput",
            "BargeSealInput",
            "BargeWeighInput",
            "BookIntakeChangeInput",
            "BuoyCaughtInput",
            "BuoyInsideInput",
            "BuoyMarkInput",
            "BuoyMoorInput",
            "BuoySlipInput",
            "BuoySoundInput",
            "BuoyStoreInput",
            "ChestMoveInput",
            "ChestStoreInput",
            "ChestUpdateInput",
            "CouponInsideInput",
            "CouponIssueInput",
            "CouponNumberInput",
            "CouponPunchInput",
            "CouponResizeInput",
            "FlashStoreInput",
            "HamperBookInput",
            "HamperCrewInput",
            "HamperPackInput",
            "HamperRecheckInput",
            "HamperRecheckInput2",
            "HamperSealInput",
            "HamperShipInput",
            "HamperStoreInput",
            "HamperWeighInput",
            "LedgerStoreInput",
            "LogbookAddInput",
            "LogbookChangeInput",
            "LogbookDeepenInput",
            "LogbookDropInput",
            "LogbookEraseInput",
            "LogbookKeepInput",
            "LogbookLowerInput",
            "LogbookMakeInput",
            "LogbookOpenInput",
            "LogbookRenewInput",
            "LogbookReopenInput",
            "LogbookRereadInput",
            "LogbookShowInput",
            "LogbookSinkInput",
            "LogbookWriteInput",
            "SatchelCarryInput",
            "SatchelChangeInput",
            "SatchelOpenInput",
            "SatchelRetagInput",
            "SatchelSendInput",
            "SatchelStoreInput",
            "SatchelStrapInput",
            "SatchelSwapInput",
            "SatchelTagInput",
            "SatchelWearInput",
            "ShelfRenameInput",
            "ShelfStoreInput",
            "SkeinSiftInput",
            "SkeinStoreInput",
            "SkeinTallyInput",
            "SkeinTieInput",
            "SkiffAttachInput",
            "SkiffStoreInput"
        ]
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
        [
            "input:BandSyncInput",
            "input:BargeMoveInput",
            "input:BargeRenameInput",
            "input:BargeRigInput",
            "input:BargeSealInput",
            "input:BargeWeighInput",
            "input:BookIntakeChangeInput",
            "input:BuoyCaughtInput",
            "input:BuoyInsideInput",
            "input:BuoyMarkInput",
            "input:BuoyMoorInput",
            "input:BuoySlipInput",
            "input:BuoySoundInput",
            "input:BuoyStoreInput",
            "input:ChestMoveInput",
            "input:ChestStoreInput",
            "input:ChestUpdateInput",
            "input:CouponInsideInput",
            "input:CouponIssueInput",
            "input:CouponNumberInput",
            "input:CouponPunchInput",
            "input:CouponResizeInput",
            "input:FlashStoreInput",
            "input:HamperBookInput",
            "input:HamperCrewInput",
            "input:HamperPackInput",
            "input:HamperRecheckInput",
            "input:HamperRecheckInput2",
            "input:HamperSealInput",
            "input:HamperShipInput",
            "input:HamperStoreInput",
            "input:HamperWeighInput",
            "input:LedgerStoreInput",
            "input:LogbookAddInput",
            "input:LogbookChangeInput",
            "input:LogbookDeepenInput",
            "input:LogbookDropInput",
            "input:LogbookEraseInput",
            "input:LogbookKeepInput",
            "input:LogbookLowerInput",
            "input:LogbookMakeInput",
            "input:LogbookOpenInput",
            "input:LogbookRenewInput",
            "input:LogbookReopenInput",
            "input:LogbookRereadInput",
            "input:LogbookShowInput",
            "input:LogbookSinkInput",
            "input:LogbookWriteInput",
            "input:SatchelCarryInput",
            "input:SatchelChangeInput",
            "input:SatchelOpenInput",
            "input:SatchelRetagInput",
            "input:SatchelSendInput",
            "input:SatchelStoreInput",
            "input:SatchelStrapInput",
            "input:SatchelSwapInput",
            "input:SatchelTagInput",
            "input:SatchelWearInput",
            "input:ShelfRenameInput",
            "input:ShelfStoreInput",
            "input:SkeinSiftInput",
            "input:SkeinStoreInput",
            "input:SkeinTallyInput",
            "input:SkeinTieInput",
            "input:SkiffAttachInput",
            "input:SkiffStoreInput"
        ],
        "{}",
        report["decided"]
    );
    let warned: Vec<&String> = generated
        .report
        .warnings
        .iter()
        .filter(|w| w.contains("lets anyone submit"))
        .collect();
    assert_eq!(warned.len(), 66, "{warned:?}");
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
        notes.contains("match Note::query().filter(Note::id.eq(crate::php::int_key(note_key.clone(), 64_i64, \"eq\".to_owned())?)).first().await? {"),
        "{notes}"
    );
    // A body that can't be translated in full is a 501 stub, never half a translation.
    assert!(
        notes.contains(
            "pub async fn store() -> laravel::Result<Response> {\n    Err(crate::php::not_translated(\"App\\\\Http\\\\Controllers\\\\NoteController@store isn't translated (see cognate/report.json)\"))\n}"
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
    // The job, the command and the policy that carry an attribute the generator doesn't read
    // aren't translated either, one method each (`UNREAD_ATTRIBUTE_UNITS`).
    let attributed = generated
        .report
        .units
        .iter()
        .filter(|u| {
            u.gaps
                .iter()
                .any(|g| g.construct == "attribute the generator doesn't read")
        })
        .count();
    assert_eq!(attributed, 3, "{:#?}", generated.report.units);
    // A service only a Livewire component uses runs in PHP: its untranslated method is counted
    // as forwarded (`a_service_only_forwarded_code_uses_runs_in_php`).
    assert_eq!(
        c.methods_translated + dynamic + attributed + c.methods_forwarded,
        c.methods_total,
        "{:#?}",
        generated.report.units
    );
    // Both handlers render posts, whose tinyint column can store non-integer cells.
    assert_eq!(
        generated.report.routes.complete + generated.report.routes.forwarded + 2,
        generated.report.routes.total
    );
    for method in ["index", "show"] {
        let id = format!("handler:App\\Http\\Controllers\\PostController@{method}");
        let unit = generated.report.units.iter().find(|u| u.id == id).unwrap();
        assert_eq!(unit.status, cognate_gen::report::Status::Partial);
        assert_eq!(unit.gaps.len(), 1, "{id}");
        assert_eq!(
            unit.gaps[0].construct,
            "SQLite tinyint(1) value outside INTEGER or NULL storage"
        );
        assert!(unit.gaps[0].evidence.contains("posts.published"));
    }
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
    // function has no other gap than the one of a queue whose database connection isn't read.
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
        "crate::php::json_same(&roof.settings, &cognate_was_roof_settings)",
        "Some(cognate_of) => Box::pin(crate::app_code::bed_tallest_seedling(",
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
        "crate::php_cache::remember::<serde_json::Value, _>(&cognate_cache_key, crate::php_cache::Ttl::Forever, crate::php_cache::Returns { function: \"App\\\\Models\\\\Ferry::timetable\", ty: \"array\", strict: false }, async || -> laravel::Result<serde_json::Value> {",
        "crate::php_cache::remember::<i64, _>(&cognate_cache_key, crate::php_cache::Ttl::Seconds(cognate_cache_ttl), crate::php_cache::Returns { function: \"App\\\\Models\\\\Ferry::fareCount\", ty: \"int\", strict: false },",
        "crate::php_cache::forget(&cognate_cache_key).await?;",
        "return Ok(cognate_cached);",
        "crate::php::json_finite(&(cognate_this.clone()).kind)?.as_str().map(str::to_owned)",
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
        "None => crate::php::create_or_first(async || -> laravel::Result<Warden> { let cognate_draft = Warden { ",
        "Box::pin(crate::app_code::warden_observer_creating(cognate_draft.clone())).await?",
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
    // Overlapping translation rules, callbacks and unrolled loops used to count some
    // expressions twice. Each unit's translated count must stay within its total.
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
    let why = item["why"].as_str().unwrap();
    assert!(why.contains("Until you approve recomputation, translation stops at this call."));
    assert!(why.contains("the generated app reruns the closure on each translated call"));
    assert!(why.contains("invalidates the key whenever the data changes"));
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
        plain.contains("route.get(\"/storage/{*path}\", handlers::storage::serve_local)\n        .middleware(crate::route_check::route_check)\n"),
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
    // Without `vendor/` to read, the newest rules.
    assert!(
        storage.contains("    signature_must_be_text: true,\n    expires_must_be_text: true,\n"),
        "{storage}"
    );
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
    assert!(
        inputs.contains("(\"body\", &[Rule::Text(\"nullable\"), Rule::Text(\"string\")]),"),
        "{inputs}"
    );
}

#[test]
fn a_guard_prefix_stops_before_the_first_write() {
    let out = outputs("diff-app");
    let update = handler_fn(&out, "NoteController", "update").expect("update");
    // The guards are translated and answer like PHP (the binding's 404, `validate()`'s 422); the
    // first write (`$note->update()`) and everything after it isn't, as a later statement has a
    // gap: the handler answers 501 from there, and nothing before the cut writes.
    assert!(update.contains("model_not_found("), "{update}");
    assert!(update.contains("NoteUpdateInput"), "{update}");
    assert!(
        update.contains("return Err(crate::php::not_translated(\"the rest of the body, from app/Http/Controllers/NoteController.php:"),
        "{update}"
    );
    assert!(!update.contains("model::update!"), "{update}");
    assert!(!update.contains("model::create!"), "{update}");
    let generated = cognate_gen::generate(&options("diff-app")).unwrap();
    let unit = generated
        .report
        .units
        .iter()
        .find(|u| u.id == "handler:App\\Http\\Controllers\\NoteController@update")
        .expect("unit");
    assert_eq!(
        unit.status,
        cognate_gen::report::Status::Partial,
        "{unit:#?}"
    );
    assert!(
        unit.reasons
            .iter()
            .any(|r| r.contains("NoteController.php:57 (its first write)")),
        "{unit:#?}"
    );
    // A guard prefix is never a complete route: the differential test judges only its error
    // paths, and the success path answers 501. six of tenant-app's note routes are complete, so is
    // the access-key query by its `$hidden` digest (`AccessKeyController@byDigest`), each route
    // of the security-cast controller (`SafeController`) whose body is translated in full,
    // Sketch's three (a JSON column whose cast model:show doesn't report), the two JSONs of a
    // model whose left-out column PHP's JSON leaves out too (`TideController@driftShow` and
    // `@driftBySerial`), and the routes of models whose casts model:show didn't confirm that are
    // translated: Gauge's 11 (a handler doesn't read or write its `date` and `decimal:2` columns
    // yet), Meter's 2 of `caption`, Coffer's 4 of `cipher` and `pass`, Shelf's 4 (its queries
    // leave out the soft-deleted rows), Ping's form request, Pennant's JSON (an enum cast named through an aliased import),
    // Veil's and Mask's 4 (a literal
    // `$hidden` or `$visible` on a column model:show didn't list) and a read of `code` on each of
    // Shroud, Cowl and Hood (a visibility override), Gambeson's and Jupon's 4 (Laravel 13's
    // `#[Hidden]` and `#[Visible]`) and Coif's read of `label` (its `#[Appends]` makes only the
    // JSON 501), Sword's JSON (the relations keyed on columns their models leave out aren't
    // generated, its own columns are), Bracer's and Vambrace's JSONs (Laravel 13's
    // mass-assignment attributes), Couter's 2 reads of `label` (its left-out timestamps make only
    // its writes 501), Scabbard's 3 writes with literal keys or validated input and Bevor's view that doesn't read
    // its left-out `rating`, the read and the write of a column model:show didn't report whose
    // type the migrated database gives and whose cast the model's own literal `casts()` gives
    // (`ReefController`), and each route of `FathomletController` translated in full (the app's
    // PHP range decides which: `php_version_keyed_sites_follow_the_apps_declared_php_range`).
    // `plumb` and `fathom` count PlumbController's and FathomletController's routes as they are
    // generated.
    let generated = cognate_gen::generate(&options("tenant-app")).unwrap();
    let generated_of = |controller: &str| {
        let prefix = format!("handler:App\\Http\\Controllers\\{controller}@");
        generated
            .report
            .units
            .iter()
            .filter(|u| {
                u.id.starts_with(&prefix) && u.status == cognate_gen::report::Status::Generated
            })
            .count()
    };
    let safe = generated_of("SafeController");
    let plumb = generated_of("PlumbController");
    let fathom = generated_of("FathomletController");
    assert_eq!(
        generated.report.routes.complete - fathom,
        6 + 1
            + safe
            + plumb
            + 3
            + 2
            + 11
            + 2
            + 4
            + 4
            + 1
            + 4
            + 3
            + 4
            + 1
            + 1
            + 2
            + 2
            + 3
            + 1
            + 2
            + 1
            // KeyOwnerController's three actions, in a tenant and outside.
            + 6
    );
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
            "let (mut response, cognate_kept) = crate::bridge::keep_tenant(Box::pin(next.run(request))).await;"
        ),
        "{mw}"
    );
    assert!(
        mw.contains("crate::bridge::resume_tenant(cognate_kept, Box::pin(async move {"),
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
    assert!(genres.contains("crate::php::mb_strtolower("), "{genres}");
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
    assert!(genres.contains("crate::php::PhpJson::text"), "{genres}");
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
    assert!(
        front.contains("{{ (php_held(shelf, \"name\").name)|php_js|safe }}"),
        "{front}"
    );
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

/// A model method a view calls whose value the view's data can't show as PHP prints it is a gap
/// that names it.
#[test]
fn a_model_method_in_a_view_is_translated_only_where_its_value_prints_as_in_php() {
    let generated = cognate_gen::generate(&options("routes-app")).unwrap();
    let gaps = |method: &str| -> Vec<String> {
        let id = format!("handler:App\\Http\\Controllers\\SailController@{method}");
        let unit = generated.report.units.iter().find(|u| u.id == id);
        let unit = unit.unwrap_or_else(|| panic!("{id}"));
        unit.gaps.iter().map(|g| g.construct.clone()).collect()
    };
    for method in [
        "card", "sides", "crew", "dates", "branch", "flag", "bow", "dock", "listed",
    ] {
        assert!(gaps(method).is_empty(), "{method}: {:?}", gaps(method));
    }
    for (method, construct) in [
        (
            "moment",
            "model method call in a view that gives a date the view uses as a value",
        ),
        (
            "drawn",
            "model method call in a view to a method that may write",
        ),
        (
            "first",
            "model method call in a view that gives a model or another object",
        ),
        (
            "whole",
            "a view writes a model as JSON and reads a relation the handler doesn't load",
        ),
    ] {
        assert!(
            gaps(method).iter().any(|g| g == construct),
            "{method}: {:?}",
            gaps(method)
        );
    }
}

/// Where a tenant's jobs are written without a connection of their own: on the tenant's connection,
/// and before Laravel 13.30 on the central one (tenant-jobs.json and tenant-jobs-12.json, which
/// differ in nothing else); without the version, a job in a transaction is a gap.
#[test]
fn the_laravel_version_says_where_a_tenants_jobs_are_written() {
    let source =
        std::fs::read_to_string(root().join("tests/fixtures/tenant-app/php-facts.json")).unwrap();
    for (version, central) in [
        ("13.46.0", false),
        ("13.30.0", false),
        ("13.29.0", true),
        ("v12.78.0", true),
        ("", true),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut facts: serde_json::Value = serde_json::from_str(&source).unwrap();
        facts["generator"]["laravel"] = version.into();
        if version.is_empty() {
            facts["generator"]
                .as_object_mut()
                .unwrap()
                .remove("laravel");
        }
        // No model is translated without the version, so the job reads none: it wouldn't be sent.
        let app = dir.path().join("app");
        copy_tree(&root().join("tests/fixtures/tenant-app/app"), &app);
        let job = app.join("app/Jobs/MarkNoteSeen.php");
        let text = std::fs::read_to_string(&job).unwrap();
        let (class, _) = text
            .split_once("    public function handle(): void\n")
            .unwrap();
        let handle = "    public function handle(): void\n    {\n        if ($this->noteId === 0) {\n            return;\n        }\n    }\n}\n";
        std::fs::write(&job, format!("{class}{handle}")).unwrap();
        let mut opts = options("tenant-app");
        opts.app_dir = app;
        opts.php_facts = dir.path().join("php-facts.json");
        std::fs::write(&opts.php_facts, facts.to_string()).unwrap();
        let generated = cognate_gen::generate(&opts).expect("generate");
        let queueing = file_of(&generated, "src/queueing.rs")
            .unwrap_or_else(|| panic!("{version:?}: no src/queueing.rs"));
        let at = queueing.find("fn jobs_connection()").unwrap();
        let body = &queueing[at..];
        if version.is_empty() {
            assert!(body.contains("None\n}"), "{body}");
        } else {
            assert_eq!(
                body.contains("laravel::config().database.default.clone()"),
                central,
                "{version}: {body}"
            );
        }
    }
    // Before 13.30 the rows are those of a connection that names the central database.
    let read = |name: &str| -> serde_json::Value {
        let path = root().join("tests/fixtures").join(name);
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    };
    let (new, mut old) = (read("tenant-jobs.json"), read("tenant-jobs-12.json"));
    let all = old["before_commit"].as_array_mut().unwrap();
    let named: Vec<_> = all
        .iter()
        .filter(|c| c["queue"] == "database" && c["on"] == "pgsql")
        .cloned()
        .collect();
    let mut unnamed: Vec<_> = all.iter().filter(|c| c["on"].is_null()).cloned().collect();
    assert_eq!((named.len(), unnamed.len()), (9, 9));
    for case in &mut unnamed {
        case["on"] = "pgsql".into();
    }
    assert_eq!(unnamed, named);
    for (i, case) in all.iter_mut().enumerate() {
        if case["on"].is_null() {
            *case = new["before_commit"][i].clone();
        }
    }
    assert_eq!(old, new);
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
        job.contains("match crate::queueing::tenant(self.tenant_id.clone()) {")
            && job.contains("None => crate::queueing::here(self.cognate_handle()).await,"),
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

/// A `redis` section of config/database.php is read only where PHP's own job lands where its plain
/// settings say (redis-names.json, which redis-names.php writes): shared options go over a connection's
/// own settings, and a connection's prefix over the shared one.
#[test]
fn a_redis_section_that_moves_phps_jobs_is_refused() {
    let php: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/redis-names.json")).unwrap();
    let sections = php["sections"].as_array().unwrap();
    let computed = serde_json::json!({
        "php": "'options' => ['prefix' => config('app.name')], 'default' => []", "plain": "", "key": "unknown",
    });
    let mut refused = 0;
    for case in sections.iter().chain([&computed]) {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("app");
        copy_tree(&root().join("tests/fixtures/tx-app/app"), &app);
        let text = format!(
            "<?php\n\nreturn ['default' => 'sqlite', 'connections' => ['sqlite' => ['driver' => 'sqlite']], 'redis' => [{}]];\n",
            case["php"].as_str().unwrap()
        );
        std::fs::write(app.join("config/database.php"), text).unwrap();
        let mut opts = options("tx-app");
        opts.app_dir = app;
        let generated = cognate_gen::generate(&opts).expect("generate");
        let file = file_of(&generated, "src/queue_redis.rs").unwrap();
        let said = file.contains("= Err(\"the `redis.options")
            || file.contains("unread: Some(\"its setting `");
        assert_eq!(said, case["plain"] != case["key"], "{case}: {file}");
        refused += usize::from(said);
    }
    assert_eq!((sections.len(), refused), (8, 5));
}

/// Whether a job carries its tenant is what `config/tenancy.php`'s `bootstrappers` say: with
/// stancl's queue bootstrapper it does, without it it doesn't (the tests of the generated app hold
/// both against PHP's rows), and a list that can't be read leaves the route a 501 that says so.
#[test]
fn the_bootstrappers_say_whether_a_job_carries_its_tenant() {
    const LISTED: &str = "        QueueTenancyBootstrapper::class,\n";
    let config = "config/tenancy.php";
    let own = "<?php\n\nnamespace App\\Tenancy;\n\nclass Jobs extends \\Stancl\\Tenancy\\Bootstrappers\\QueueTenancyBootstrapper\n{\n}\n";
    for (list, carried) in [
        (Some(LISTED), Some(true)),
        (Some(""), Some(false)),
        (Some("        ...$more,\n"), None),
        (
            Some("        env('QUEUES') ? QueueTenancyBootstrapper::class : null,\n"),
            None,
        ),
        (Some("        \\App\\Tenancy\\Jobs::class,\n"), None),
        // The package's own list has it.
        (None, None),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("app");
        copy_tree(&root().join("tests/fixtures/tenant-app/app"), &app);
        std::fs::create_dir_all(app.join("vendor/stancl/tenancy")).unwrap();
        std::fs::create_dir_all(app.join("app/Tenancy")).unwrap();
        std::fs::write(app.join("app/Tenancy/Jobs.php"), own).unwrap();
        let text = std::fs::read_to_string(app.join(config)).unwrap();
        assert!(text.contains(LISTED));
        match list {
            Some(list) => std::fs::write(app.join(config), text.replace(LISTED, list)).unwrap(),
            None => std::fs::remove_file(app.join(config)).unwrap(),
        }
        let mut opts = options("tenant-app");
        opts.app_dir = app;
        let generated = cognate_gen::generate(&opts).expect("generate");
        let unit = generated
            .report
            .units
            .iter()
            .find(|u| u.id == "handler:App\\Http\\Controllers\\NoteController@seen")
            .unwrap();
        let unit = serde_json::to_value(unit).unwrap();
        if let Some(carried) = carried {
            assert_eq!(unit["status"], "generated", "{list:?}: {unit}");
            let job = file_of(&generated, "src/jobs/mark_note_seen.rs").unwrap();
            assert_eq!(job.contains("tenant_id"), carried, "{list:?}: {job}");
            // A `sync` job without its tenant's key stays where it was sent.
            assert!(
                job.contains("crate::queueing::here(self.cognate_handle())"),
                "{job}"
            );
        } else {
            assert_ne!(unit["status"], "generated", "{list:?}: {unit}");
            assert!(unit.to_string().contains(config), "{list:?}: {unit}");
        }
    }
}

/// Without stancl's `QueueTenancyBootstrapper` a job names no tenant, and a `sync` one still runs in
/// the tenant it was sent in (`a_sync_job_runs_in_the_tenant_it_was_sent_in` runs one).
#[test]
fn a_sync_job_without_the_bootstrapper_stays_in_its_tenant() {
    const LISTED: &str = "        QueueTenancyBootstrapper::class,\n";
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    copy_tree(&root().join("tests/fixtures/tenant-app/app"), &app);
    let config = app.join("config/tenancy.php");
    let text = std::fs::read_to_string(&config).unwrap();
    assert!(text.contains(LISTED));
    std::fs::write(&config, text.replace(LISTED, "")).unwrap();
    let mut opts = options("tenant-app");
    opts.app_dir = app;
    let generated = cognate_gen::generate(&opts).expect("generate");
    let job = file_of(&generated, "src/jobs/mark_note_seen.rs").unwrap();
    assert!(!job.contains("tenant_id"), "{job}");
    assert!(
        job.contains("        crate::queueing::here(self.cognate_handle()).await\n"),
        "{job}"
    );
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

/// Symfony's error page is generated for the versions whose page the generator has, by the app's
/// composer.lock; another version, or one nothing names, keeps the gap and Laravel Rust's page.
#[test]
fn symfonys_error_page_goes_by_the_apps_version() {
    let generate = |handler: Option<&str>, foundation: &str, laravel: &str| {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = options("routes-app");
        let app = dir.path().join("app");
        copy_app(&opts.app_dir, &app);
        let lock = app.join("composer.lock");
        match handler {
            Some(handler) => std::fs::write(
                &lock,
                serde_json::json!({ "packages": [
                    { "name": "symfony/error-handler", "version": handler },
                    { "name": "symfony/http-foundation", "version": foundation },
                ] })
                .to_string(),
            )
            .unwrap(),
            None => std::fs::remove_file(&lock).unwrap(),
        }
        let mut facts: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&opts.php_facts).unwrap()).unwrap();
        facts["generator"]["laravel"] = laravel.into();
        let path = dir.path().join("php-facts.json");
        std::fs::write(&path, facts.to_string()).unwrap();
        opts.php_facts = path;
        opts.app_dir = app;
        cognate_gen::generate(&opts).expect("generate")
    };
    for (handler, foundation, laravel, why) in [
        (Some("v7.2.0"), "v7.2.0", "12.76.0", None),
        (Some("v8.1.15"), "v8.1.15", "13.45.0", None),
        (Some("v7.4.28"), "v7.4.27", "13.45.0", None),
        (Some("v8.1.16"), "v8.1.16", "13.45.0", None),
        (Some("v7.4.27"), "v7.4.28", "12.76.0", None),
        // Laravel 12 takes only Symfony 7.
        (None, "", "12.76.0", None),
        (
            None,
            "",
            "13.45.0",
            Some("neither the app's vendor/ nor its composer.lock"),
        ),
        (
            Some("v8.2.0"),
            "v8.1.5",
            "13.45.0",
            Some("`symfony/error-handler` v8.2.0"),
        ),
        (
            Some("v8.1.5"),
            "v8.2.2",
            "13.45.0",
            Some("`symfony/http-foundation` v8.2.2"),
        ),
        (
            Some("v7.1.11"),
            "v7.2.0",
            "12.76.0",
            Some("`symfony/error-handler` v7.1.11"),
        ),
        (
            Some("8.1.x-dev"),
            "v8.1.5",
            "13.45.0",
            Some("`symfony/error-handler` 8.1.x-dev"),
        ),
    ] {
        let case = format!("{handler:?} {foundation} Laravel {laravel}");
        let generated = generate(handler, foundation, laravel);
        let unit = generated
            .report
            .units
            .iter()
            .find(|u| u.id == "error_pages")
            .unwrap();
        let gap = unit
            .gaps
            .iter()
            .find(|g| g.construct.starts_with("Symfony's error page"));
        match (why, gap) {
            (None, None) => {}
            (Some(why), Some(gap)) => assert!(gap.evidence.contains(why), "{case}: {gap:?}"),
            _ => panic!("{case}: {gap:?}"),
        }
        let errors = &generated
            .files
            .iter()
            .find(|f| f.path == "src/errors.rs")
            .unwrap()
            .contents;
        let set = format!("const SYMFONY_PAGE: bool = {};", why.is_none());
        assert!(errors.contains(&set), "{case}: no {set}");
        // Each package's own release decides what it answers.
        let since = |version: &str| ["v7.4.28", "v8.1.16"].contains(&version);
        for (path, name, holds) in [
            (
                "src/errors.rs",
                "ERROR_PAGE_VIEWPORT",
                since(handler.unwrap_or("")),
            ),
            ("src/php.rs", "ATTACHMENT_STAYS_PRIVATE", since(foundation)),
            ("src/php.rs", "NUMERIC_REGIONS", since(foundation)),
        ] {
            let set = format!("const {name}: bool = {holds};");
            let file = generated.files.iter().find(|f| f.path == path).unwrap();
            assert!(file.contents.contains(&set), "{case}: no {set}");
        }
        let queries: Vec<&str> = generated
            .files
            .iter()
            .filter(|f| f.path.ends_with(".rs"))
            .flat_map(|f| f.contents.lines())
            .filter(|l| l.starts_with("const SAME_NAMES_IN_ORDER"))
            .collect();
        let set = format!("const SAME_NAMES_IN_ORDER: bool = {};", since(foundation));
        assert!(!queries.is_empty(), "{case}: no {set}");
        assert!(queries.iter().all(|l| *l == set), "{case}: {queries:?}");
    }
}

/// A view's comparison of a date is PHP's only with a date of the same kind, or null: PHP compares
/// a Carbon object, and the view's data has the date's text.
/// A read of the request the code compares as it is: by one of the reads that take text alone, or
/// the handler isn't translated.
#[test]
fn a_value_the_request_sent_is_read_as_text_only_where_it_is_text() {
    let spell = |read: &str| {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = options("routes-app");
        let app = dir.path().join("app");
        copy_app(&opts.app_dir, &app);
        let file = app.join("app/Http/Controllers/SkeinController.php");
        let source = std::fs::read_to_string(&file).unwrap();
        let old = "['text' => (string) $request->input('word')]";
        assert_eq!(source.matches(old).count(), 1);
        std::fs::write(
            &file,
            source.replace(old, &format!("['same' => {read} === '7']")),
        )
        .unwrap();
        opts.app_dir = app;
        let generated = cognate_gen::generate(&opts).expect("generate");
        let unit = generated
            .report
            .units
            .iter()
            .find(|u| u.id.ends_with("SkeinController@spell"))
            .unwrap();
        let handler = generated
            .files
            .iter()
            .find(|f| f.path.ends_with("handlers/skein_controller.rs"))
            .unwrap();
        (unit.gaps.len(), handler.contents.clone())
    };
    for (read, code) in [
        (
            "$request->input('word')",
            "input_text(&mut request, \"word\")",
        ),
        ("$request->word", "input_text(&mut request, \"word\")"),
        ("$request['word']", "input_text(&mut request, \"word\")"),
        (
            "$request->input('word', 'none')",
            "crate::php::input_text_or(",
        ),
    ] {
        let (gaps, handler) = spell(read);
        assert_eq!(gaps, 0, "{read}");
        let line = handler.lines().find(|l| l.contains("\"same\""));
        assert!(line.is_some_and(|l| l.contains(code)), "{read}: {line:?}");
    }
    for read in [
        "$request->post('word')",
        "$request->get('word')",
        "$request->json('word')",
        "$request->string('word')",
        "$request->collect()['word']",
        "$request->only(['word'])['word']",
        "request('word')",
    ] {
        assert_ne!(spell(read).0, 0, "{read}");
    }
}

#[test]
fn a_view_comparing_a_date_with_another_value_is_a_gap() {
    let gaps = |condition: &str| {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = options("coll-app");
        let app = dir.path().join("app");
        copy_app(&opts.app_dir, &app);
        std::fs::write(
            app.join("resources/views/cards/stamped.blade.php"),
            format!("@if ({condition})\n<p>x</p>\n@endif\n"),
        )
        .unwrap();
        opts.app_dir = app;
        let generated = cognate_gen::generate(&opts).expect("generate");
        let unit = generated
            .report
            .units
            .iter()
            .find(|u| u.id.ends_with("CardController@stamped"))
            .unwrap_or_else(|| panic!("no unit of CardController@stamped"));
        unit.gaps
            .iter()
            .map(|g| format!("{}: {}", g.construct, g.evidence))
            .collect::<Vec<_>>()
    };
    for condition in [
        "$shelf->created_at < $shelf->updated_at",
        "$shelf->opens_at > null",
        "$shelf->name < 'm'",
        "$shelf->id >= 3",
    ] {
        assert_eq!(gaps(condition), Vec::<String>::new(), "{condition}");
    }
    for condition in [
        "$shelf->created_at < '2024-01-01'",
        "$shelf->name >= $shelf->created_at",
        "($shelf->opens_at ?? 'x') > $shelf->name",
        "$shelf['created_at'] <= 5",
    ] {
        let found = gaps(condition);
        assert!(
            found
                .iter()
                .any(|g| g.starts_with("view compares a date with")),
            "{condition}: {found:?}"
        );
    }
}

/// Where the pages use PHP's session, `auth` and `guest` ask it who is logged in, on a page and on a
/// route that writes.
#[test]
fn a_login_in_php_s_session_is_found_on_every_web_route() {
    let fixture = "translate-app";
    let gaps = |package: bool| {
        let mut facts: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(options(fixture).php_facts).unwrap())
                .unwrap();
        let routes = facts["laravel"]["routes"].as_array_mut().unwrap();
        // The page of a package and the redirect, which PHP answers with a session, are what makes
        // this app use PHP's.
        routes.retain(|r| {
            let uri = r["uri"].as_str().unwrap();
            package || !(uri.starts_with("livewire") || uri == "old-posts")
        });
        for (uri, name, class) in [
            ("posts/stats", "auth", "Authenticate"),
            ("len/{word}", "guest", "RedirectIfAuthenticated"),
            ("users/{name}", "auth", "Authenticate"),
            (
                "users/{user}/password/{password}",
                "guest",
                "RedirectIfAuthenticated",
            ),
        ] {
            let route = routes.iter_mut().find(|r| r["uri"] == uri).unwrap();
            route["middleware"]
                .as_array_mut()
                .unwrap()
                .push(name.into());
            route["middleware_expanded"]
                .as_array_mut()
                .unwrap()
                .push(format!("Illuminate\\Auth\\Middleware\\{class}").into());
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("php-facts.json");
        std::fs::write(&path, facts.to_string()).unwrap();
        let mut opts = options(fixture);
        opts.php_facts = path;
        let report = cognate_gen::generate(&opts).expect("generate").report;
        let refused: Vec<String> = report
            .routes
            .route_gaps
            .iter()
            .filter(|g| g.gap.contains("which holds the login"))
            .map(|g| g.route.clone())
            .collect();
        (report.session, refused)
    };
    assert_eq!(gaps(true), (Some("php"), Vec::new()));
    assert_eq!(gaps(false), (Some("own"), Vec::new()));
}

/// No session value leaves PHP. Where the pages use PHP's session, a view's `session('key')` is what a
/// redirect flashed, which PHP shows; a value the app keeps there would be missing, so it is a gap.
#[test]
fn a_view_does_not_read_what_php_s_session_keeps() {
    let gaps = |package: bool, write: &str| {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = options("routes-app");
        let app = dir.path().join("app");
        copy_app(&opts.app_dir, &app);
        let provider = app.join("app/Kept.php");
        std::fs::write(&provider, format!("<?php\n\n{write};\n")).unwrap();
        opts.app_dir = app;
        let read = |path: &Path| -> serde_json::Value {
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
        };
        let mut facts = read(&opts.php_facts);
        if package {
            // The page of a package, with a session, is what makes this app use PHP's.
            let other = read(&options("translate-app").php_facts);
            let theirs = other["laravel"]["routes"].as_array().unwrap().iter();
            let theirs = theirs.filter(|r| r["uri"].as_str().unwrap().starts_with("livewire"));
            facts["laravel"]["routes"]
                .as_array_mut()
                .unwrap()
                .extend(theirs.cloned());
        }
        opts.php_facts = dir.path().join("php-facts.json");
        std::fs::write(&opts.php_facts, facts.to_string()).unwrap();
        let report = cognate_gen::generate(&opts).expect("generate").report;
        assert_eq!(report.session, Some(if package { "php" } else { "own" }));
        let gaps = report.units.iter().flat_map(|u| &u.gaps);
        let mut why: Vec<String> = gaps
            .filter(|g| g.construct == "session() in a view with the PHP app's session")
            .map(|g| g.evidence.clone())
            .collect();
        why.sort();
        why.dedup();
        why
    };
    for write in [
        "session(['success' => 1])",
        "$request->session()->put('success.at', 1)",
        "Session::push('success', 1)",
        "$this->session->put($key, 1)",
        "session()->put([...$all])",
    ] {
        assert_eq!(gaps(false, write), Vec::<String>::new(), "{write}");
        assert_eq!(
            gaps(true, write),
            [
                "`session('success')` may be a value PHP's session keeps, which doesn't leave PHP (written at app/Kept.php:3)"
            ],
            "{write}"
        );
    }
    for write in [
        "session()->flash('success', 1)",
        "session(['other' => 1])",
        "session('success')",
        "$cache->put($key, 1)",
    ] {
        assert_eq!(gaps(true, write), Vec::<String>::new(), "{write}");
    }
}

/// `Js::from()` writes text as the app's Laravel major does; when php-facts records no version, or
/// a range, the generated view answers 501 where the majors differ.
#[test]
fn js_from_follows_the_recorded_laravel_major() {
    let base: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(options("routes-app").php_facts).unwrap())
            .unwrap();
    for (version, major) in [
        (Some("13.45.0"), "Some(13)"),
        (Some("v12.76.0"), "Some(12)"),
        (Some("^12.0|^13.0"), "None"),
        (None, "None"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut facts = base.clone();
        facts["generator"]["laravel"] = version.into();
        let mut opts = options("routes-app");
        opts.php_facts = dir.path().join("php-facts.json");
        std::fs::write(&opts.php_facts, facts.to_string()).unwrap();
        let generated = cognate_gen::generate(&opts).expect("generate");
        let views = file_of(&generated, "src/views.rs").expect("src/views.rs");
        let want = format!("const LARAVEL_MAJOR: Option<u64> = {major};");
        assert!(views.contains(&want), "{version:?}: no {want}");
    }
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

#[test]
fn a_nullable_arrow_in_a_tenant_can_return_a_missing_model() {
    let mut opts = options("run-app");
    let copy = tempfile::tempdir().unwrap();
    copy_tree(&opts.app_dir, copy.path());
    opts.app_dir = copy.path().to_owned();
    let path = opts
        .app_dir
        .join("app/Http/Controllers/BoardController.php");
    let source = std::fs::read_to_string(&path).unwrap();
    for hint in ["?Board", "Board|null", "null|Board"] {
        let insert = format!(
            "$first = $ws->run(fn (): {hint} => Board::query()->first());\n        abort_if($first === null, 404);\n        "
        );
        let at = source.find("$boards =").unwrap();
        let mut edited = source.clone();
        edited.insert_str(at, &insert);
        std::fs::write(&path, edited).unwrap();
        let generated = cognate_gen::generate(&opts).unwrap();
        let handler = file_of(&generated, "src/http/handlers/board_controller.rs").unwrap();
        let first = handler.split("let boards =").next().unwrap();
        assert!(first.contains("run_in::<Option<Board>, _>"), "{handler}");
        assert!(first.contains("let Some(first)"), "{handler}");
        assert!(!first.contains("must_some("), "{handler}");
    }
}

#[test]
fn a_first_provider_check_reports_the_guard_operation() {
    let mut opts = options("bridge-app");
    let copy = tempfile::tempdir().unwrap();
    copy_tree(&opts.app_dir, copy.path());
    opts.app_dir = copy.path().to_owned();
    let path = opts
        .app_dir
        .join("app/Http/Controllers/OrderController.php");
    let content = std::fs::read_to_string(&path).unwrap();
    assert!(content.contains("Auth::guard('staff')->check()"));
    let edited = content.replacen(
        "Auth::guard('staff')->check()",
        "Auth::guard('web')->check()",
        1,
    );
    std::fs::write(path, edited).unwrap();

    let generated = cognate_gen::generate(&opts).unwrap();
    let unit = generated
        .report
        .units
        .iter()
        .find(|u| u.id == r"handler:App\Http\Controllers\OrderController@staff")
        .unwrap();
    let gap = unit
        .gaps
        .iter()
        .find(|g| g.construct == "Auth::guard()->check()")
        .unwrap();
    assert_eq!(
        gap.evidence,
        "`web` uses the first provider's model. The generator cannot translate this guard operation here."
    );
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
        if name == "removed" {
            // php-facts of that app: its `web` group is without it.
            let text = std::fs::read_to_string(&opts.php_facts).unwrap();
            let mut facts: serde_json::Value = serde_json::from_str(&text).unwrap();
            let web = &mut facts["laravel"]["http_middleware"]["groups"]["web"];
            let class = fqn.trim_start_matches('\\');
            web.as_array_mut().unwrap().retain(|m| m != class);
            opts.php_facts = dir.path().join("php-facts.json");
            std::fs::write(&opts.php_facts, facts.to_string()).unwrap();
        }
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

/// An app whose visitors' session is its own checks with the PHP app's CSRF configuration too: the
/// same constant decides, and the check takes nothing else.
#[test]
fn the_native_csrf_check_takes_the_apps_configuration() {
    let opts = options("routes-app");
    let (facts, db) = cognate_gen::load(&opts).expect("load");
    let mut analysis = cognate_gen::analyze(&opts, facts, db).expect("analyze");
    let write = |r: &&cognate_gen::ir::Route| r.methods == ["POST"];
    let route = analysis
        .app
        .routes
        .web
        .iter()
        .find(write)
        .expect("a POST route")
        .clone();
    analysis.app.csrf.except = vec!["hooks/*".to_owned()];
    analysis.app.csrf.allow_same_site = true;
    analysis.app.csrf.add_http_cookie = false;
    analysis.app.csrf.evidence = vec!["bootstrap/app.php:9: preventRequestForgery(..)".to_owned()];
    analysis.app.csrf.excluded_routes = vec![cognate_gen::ir::CsrfExcludedRoute {
        methods: route.methods.clone(),
        domain: route.domain.clone(),
        uri: route.uri.clone(),
        php: format!("{} {}", route.methods.join("|"), route.php_uri),
    }];
    let (facts, db) = cognate_gen::load(&opts).expect("load");
    let mut unread = cognate_gen::analyze(&opts, facts, db).expect("analyze");
    unread.app.csrf.unread = vec!["bootstrap/app.php:9: computed".to_owned()];

    let generated = cognate_gen::render(analysis, &cognate_gen::target::default_target());
    let module = file_of(&generated, "src/http/php_input.rs").expect("src/http/php_input.rs");
    for line in [
        "    except: &[\"hooks/*\"],",
        "    origin_only: false,",
        "    allow_same_site: true,",
        "    add_http_cookie: false,",
        "    unread: None,",
        "/// - bootstrap/app.php:9: preventRequestForgery(..)",
    ] {
        assert!(module.contains(line), "{line}: {module}");
    }
    let excluded = format!("(&[\"POST\"], None, \"{}\"),", route.uri);
    assert!(module.contains(&excluded), "{excluded}: {module}");
    let app = file_of(&generated, "src/app.rs").unwrap();
    assert!(app.contains(
        "web.append(crate::http::php_input::NativeCsrf(&crate::http::php_input::CSRF));"
    ));

    let generated = cognate_gen::render(unread, &cognate_gen::target::default_target());
    let module = file_of(&generated, "src/http/php_input.rs").unwrap();
    assert!(
        module.contains("    unread: Some(\"bootstrap/app.php:9: computed\"),"),
        "{module}"
    );
}

/// PHP's JSON leaves out a relation the model's `$hidden` names, or its `$visible` doesn't, the
/// `pivot` of a many-to-many relation too; the generated model would show it, so the answer is 501.
#[test]
fn a_relation_a_model_hides_is_never_in_its_json() {
    let index = |model: &str, line: &str, page: Option<&str>| {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = options("routes-app");
        let app = dir.path().join("app");
        copy_tree(&opts.app_dir, &app);
        let file = app.join(format!("app/Models/{model}.php"));
        let text = std::fs::read_to_string(&file).unwrap();
        let guarded = "    protected $guarded = [];";
        assert_eq!(text.matches(guarded).count(), 1, "{text}");
        std::fs::write(&file, text.replace(guarded, &format!("{guarded}{line}"))).unwrap();
        if let Some(page) = page {
            let file = app.join("app/Http/Controllers/BandController.php");
            let text = std::fs::read_to_string(&file).unwrap();
            let list = "response()->json(Band::with('skills')->orderBy('id')->get())";
            assert_eq!(text.matches(list).count(), 1, "{text}");
            let one = "view('band', ['band' => Band::with('skills')->findOrFail(1)])";
            std::fs::write(&file, text.replace(list, one)).unwrap();
            std::fs::write(app.join("resources/views/band.blade.php"), page).unwrap();
        }
        opts.app_dir = app;
        let report = serde_json::to_value(&cognate_gen::generate(&opts).unwrap().report).unwrap();
        let id = "handler:App\\Http\\Controllers\\BandController@index";
        let unit = report["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == id)
            .unwrap_or_else(|| panic!("{id}"))
            .clone();
        (
            unit["reasons"].to_string().contains("501 stub"),
            unit["gaps"].to_string(),
        )
    };
    for (model, line, want) in [
        ("Band", "", None),
        ("Band", " protected $hidden = ['name'];", None),
        (
            "Skill",
            " protected $visible = ['id', 'name', 'pivot'];",
            None,
        ),
        (
            "Band",
            " protected $hidden = ['skills'];",
            Some("Band::skills"),
        ),
        (
            "Band",
            " protected $visible = ['id'];",
            Some("Band::skills"),
        ),
        (
            "Skill",
            " protected $hidden = ['pivot'];",
            Some("Band::skills"),
        ),
        (
            "Skill",
            " protected $visible = ['id', 'name'];",
            Some("Band::skills"),
        ),
    ] {
        let (stub, gaps) = index(model, line, None);
        assert_eq!(stub, want.is_some(), "{model}{line}: {gaps}");
        assert!(
            want.is_none_or(|w| gaps.contains(w)),
            "{model}{line}: {gaps}"
        );
    }
    // A page that writes the model as JSON shows its relations too; one that reads a column doesn't.
    let hidden = " protected $hidden = ['skills'];";
    for (line, page, want) in [
        (hidden, "@json($band)", true),
        (hidden, "@js(['band' => $band])", true),
        (hidden, "{{ \\Illuminate\\Support\\Js::from($band) }}", true),
        (hidden, "{{ json_encode($band) }}", true),
        (hidden, "{{ $band->name }} @json($band->name)", false),
        ("", "@json($band)", true),
        ("", "@json($band->name)", false),
    ] {
        let (stub, gaps) = index("Band", line, Some(page));
        assert_eq!(stub, want, "{page}{line}: {gaps}");
        assert_eq!(gaps.contains("JSON"), want, "{page}{line}: {gaps}");
    }
}

/// Laravel 12's `web` group runs `ValidateCsrfToken`, which extends `VerifyCsrfToken`: a route that
/// leaves either out isn't checked, and the app takes the check away under the group's own name.
/// Taking `VerifyCsrfToken` out of the group changes nothing in PHP; the generator says it can't read it.
#[test]
fn the_csrf_check_of_laravel_12_goes_by_its_own_names() {
    let line =
        "        $middleware->preventRequestForgery(except: ['hooks/*'], allowSameSite: true);\n";
    let names = r"Illuminate\Foundation\Http\Middleware\";
    let (new, group, base) = (
        format!("{names}PreventRequestForgery"),
        format!("{names}ValidateCsrfToken"),
        format!("{names}VerifyCsrfToken"),
    );
    let read = |statement: &str, without: Option<&str>, in_group: bool| {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = options("observatory-app");
        let app = dir.path().join("app");
        copy_tree(&opts.app_dir, &app);
        let file = app.join("bootstrap/app.php");
        let text = std::fs::read_to_string(&file)
            .unwrap()
            .replace("\r\n", "\n");
        let changed = text.replace(line, statement);
        assert_ne!(text, changed);
        std::fs::write(&file, changed).unwrap();
        let text = std::fs::read_to_string(&opts.php_facts).unwrap();
        let mut facts: serde_json::Value = serde_json::from_str(&text).unwrap();
        facts["generator"]["laravel"] = "12.78.0".into();
        let web = facts["laravel"]["http_middleware"]["groups"]["web"]
            .as_array_mut()
            .unwrap();
        web.retain(|m| in_group || m != new.as_str());
        for m in web {
            if *m == new.as_str() {
                *m = group.as_str().into();
            }
        }
        opts.app_dir = app;
        opts.php_facts = dir.path().join("php-facts.json");
        std::fs::write(&opts.php_facts, facts.to_string()).unwrap();
        let (mut facts, _) = cognate_gen::load(&opts).expect("load");
        for r in &mut facts.routes {
            r.excluded_middleware = Some(without.map(str::to_owned).into_iter().collect());
        }
        let routes = facts.routes.len();
        let read = cognate_gen::csrf::analyze(&facts);
        assert!(routes > 0 && [0, routes].contains(&read.excluded.len()));
        (read.config, !read.excluded.is_empty())
    };
    let except = "        $middleware->validateCsrfTokens(except: ['hooks/*']);\n";
    for (without, left_out) in [
        (None, false),
        (Some(group.as_str()), true),
        (Some(base.as_str()), true),
        (Some(new.as_str()), false),
    ] {
        let (config, excluded) = read(except, without, true);
        assert_eq!(excluded, left_out, "{without:?}");
        assert_eq!(config.class.as_deref(), Some(group.as_str()));
        assert_eq!(config.except, ["hooks/*"]);
        assert!(!config.origin_check && config.unread.is_empty());
    }
    let remove = |class: &str| format!("        $middleware->web(remove: [\\{class}::class]);\n");
    let (config, _) = read(&remove(&group), None, false);
    assert!(config.class.is_none() && config.unread.is_empty());
    let (config, _) = read(&remove(&base), None, true);
    assert!(config.class.is_some() && !config.unread.is_empty());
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
    // (case, files written over the copy, expected: None = not a reader, Some(part of a reason)).
    // A page all of whose reads are known asks PHP for them (FLASH_KEYS); every other one fails closed.
    let known = [
        ("old()", "_old_input"),
        ("layout-level session('status')", "status"),
        ("$errors", "errors"),
    ];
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
            "$errors",
            vec![(
                "resources/views/sky.blade.php",
                "<body>\n    @error('target')<p>{{ $message }}</p>@enderror".to_owned(),
            )],
            Some("$errors"),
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
                let key = known.iter().find(|(case, _)| *case == name);
                let key = key.map(|(_, key)| vec![(*key).to_owned()]);
                assert_eq!(page.keys, key, "{name}");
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
            .and_then(|t| t.split_once("= &["))
            .and_then(|(_, entries)| entries.split_once("];"))
            .map(|(entries, _)| entries)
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
        let asked = known.iter().find(|(case, _)| *case == name);
        assert_eq!(
            module.contains("\"/\", None, &["),
            asked.is_some(),
            "{name}: FLASH_KEYS"
        );
        if let Some((_, key)) = asked {
            assert!(module.contains(&format!("\"/\", None, &[\"{key}\"]),")));
            let config = file_of(&generated, "cognate/php/cognate-bridge.php").unwrap();
            // The app's own redirect flashes it; the old input and the messages need no entry.
            assert!(config.contains("'flash' => ['status'],"), "{config}");
        }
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
    // The flash route redirects with `->with()`: it writes PHP's session and shows nothing of it.
    let (readers, writers) = table.split_once("const SESSION_WRITERS").unwrap();
    assert!(!readers.contains("\"/notes/{text}\""), "{readers}");
    assert!(writers.contains("\"/notes/{text}\""), "{writers}");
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
            "routes/web.php:19: `withoutMiddleware()` may leave the CSRF middleware out of POST feeds/telescope. The generated app keeps CSRF protection. A request PHP accepts can receive 419 if a required token is missing or invalid.".to_owned(),
            "routes/web.php:22: `withoutMiddleware()` may leave the CSRF middleware out of POST relays/north. The generated app keeps CSRF protection. A request PHP accepts can receive 419 if a required token is missing or invalid.".to_owned(),
            "routes/web.php:27: `withoutMiddleware()` may leave the CSRF middleware out of routes the generator can't name from older php-facts (the site only). The generated app keeps CSRF protection. A request PHP accepts can receive 419 if a required token is missing or invalid.".to_owned(),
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
    for rule in [
        "GET, HEAD, OPTIONS and known exceptions are exempt",
        "In Laravel 13 a valid request origin also suffices",
        "An origin-only check can return 403",
        "When a token is required, a missing or mismatched token can cause a 419",
        "This uncertainty alone does not cause a 501",
    ] {
        assert!(review.why.contains(rule), "{rule}: {review:?}");
    }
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
    assert!(
        note.starts_with("CSRF not judged. Replay skips CSRF checks. A missing required token can cause a 419 (review csrf:web, routes/web.php:19)"),
        "{note}"
    );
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
    let template = include_str!("../templates/laravel-rust/php_session.rs");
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
    let template = include_str!("../templates/laravel-rust/errors.rs");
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
    let template = include_str!("../templates/laravel-rust/errors.rs");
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
    let template = include_str!("../templates/laravel-rust/php.rs");
    let from = "    pub(crate) const CACHE_CONTROL_CASES: &[(&str, &[(&str, &str)], &str, bool, &str, bool, u16, &str, &str, &str)] = &[\n";
    let start = template.find(from).expect("CACHE_CONTROL_CASES") + from.len();
    let rows: Vec<&str> = template[start..start + template[start..].find("    ];").unwrap()]
        .lines()
        .collect();
    let text = |v: &serde_json::Value| table_literal(v.as_str().unwrap_or(""));
    // The one case with another answer since Symfony's releases of `ATTACHMENT_STAYS_PRIVATE`.
    let since: Vec<String> = shared_cache_control()
        .iter()
        .filter(|c| !c["cache_control_since"].is_null())
        .map(|c| {
            format!(
                "    const CACHE_CONTROL_SINCE: (&str, &str) = ({}, {});\n",
                text(&c["name"]),
                text(&c["cache_control_since"])
            )
        })
        .collect();
    assert_eq!(since.len(), 1);
    assert!(template.contains(&since[0]), "{}", since[0]);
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
            let stub = b.contains("crate::php::not_translated(");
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
    let template = include_str!("../templates/laravel-rust/php.rs");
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
    let template = include_str!("../templates/laravel-rust/route_check.rs");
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
/// (templates/laravel-rust/boot_route_methods.rs's `ROUTE_METHODS_CASES`) is the table PHP
/// wrote (a character past printable ASCII escaped; a body that isn't UTF-8 text in base64, with
/// its encoding), and only an app with the table's routes (the routes-app fixture) gets that test.
#[test]
fn the_rust_boot_tests_route_methods_table_is_the_shared_one() {
    let template = include_str!("../templates/laravel-rust/boot_route_methods.rs");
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
        kiln["src/errors.rs"].contains("let mut e = Exception::of_request(error, request);"),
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
/// the app gave it and its ids computed before the query binds it for the database to read (PHP
/// finds row 1 for `"1.0"` on SQLite and none for `"abc"`: text-keys.php), and no row is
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
        handlers.contains("let packet = { let cognate_find_key = id.clone(); let cognate_find_ids = crate::php::model_ids(&cognate_find_key); match Packet::query().filter(Packet::id.eq(crate::php::int_key(cognate_find_key.clone(), 64_i64, \"eq\".to_owned())?)).first().await? { Some(cognate_found) => cognate_found, None => return Err(crate::errors::Exception::model_not_found(\"App\\\\Models\\\\Packet\", cognate_find_ids)) } };"),
        "{handlers}"
    );
    assert!(!handlers.contains("first_or_fail"), "{handlers}");
}

#[test]
fn a_postgres_insert_caught_inside_the_transaction_is_partial_without_a_stub() {
    use cognate_gen::report::{Kind, Status};

    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("tx-app");
    copy_tree(&opts.app_dir, dir.path());
    opts.app_dir = dir.path().to_owned();
    let controller = opts
        .app_dir
        .join("app/Http/Controllers/OrderController.php");
    let insert = "Order::create(['number' => 'taken', 'total' => 2, 'status' => 'new']);";
    let nested = format!("DB::transaction(function () {{ {insert} }});");
    let long = insert.replace("taken", "longer than the column");
    let caught = "return 'caught';";
    let read_after = "return Order::query()->where('number', 'taken')->count();";
    let after = format!("{insert} {caught}");
    let mut php = String::from(
        r"<?php
namespace App\Http\Controllers;
use App\Models\Order;
use Illuminate\Http\JsonResponse;
use Illuminate\Support\Facades\DB;
class OrderController {
",
    );
    let cases = [
        ("duplicate", insert, caught, true),
        ("tooLong", long.as_str(), caught, true),
        ("queryDuplicate", insert, caught, true),
        ("queryTooLong", long.as_str(), caught, true),
        ("nested", nested.as_str(), caught, false),
        ("writeAfter", insert, after.as_str(), false),
        ("readAfter", insert, read_after, false),
    ];
    for (name, write, exit, _) in cases {
        let (ty, success) = if name == "readAfter" {
            ("int", "0")
        } else {
            ("string", "'created'")
        };
        let exception = if name.starts_with("query") {
            r"\Illuminate\Database\QueryException"
        } else {
            r"\Throwable"
        };
        php.push_str(&format!(
            r"public function {name}(): JsonResponse {{
    $out = DB::transaction(function (): {ty} {{
        try {{ {write} }} catch ({exception} $e) {{ {exit} }}
        return {success};
    }});
    return response()->json(['result' => $out]);
}}
"
        ));
    }
    php.push_str(&format!(
        r"public function outside(): JsonResponse {{
    try {{ {insert} }} catch (\Throwable $e) {{ return response()->json(['caught']); }}
    return response()->json(['created']);
}}
}}"
    ));
    std::fs::write(controller, php).unwrap();
    for driver in ["pgsql", "sqlite"] {
        let (mut facts, mut db) = cognate_gen::load(&opts).unwrap();
        db.driver = driver.to_owned();
        if driver == "pgsql" {
            for column in db.tables.iter_mut().flat_map(|t| &mut t.columns) {
                column.ty = match column.ty.as_str() {
                    "integer" => "bigint",
                    "datetime" => "timestamp without time zone",
                    "varchar" if column.name == "number" => "varchar(12)",
                    _ => continue,
                }
                .to_owned();
            }
        }
        let route = facts.routes[0].clone();
        facts.routes.clear();
        let actions = cases
            .map(|(name, _, _, risk)| (name, risk))
            .into_iter()
            .chain([("outside", false)]);
        for (order, (name, _)) in actions.clone().enumerate() {
            let mut r = route.clone();
            r.uri = format!("api/{name}");
            r.action = format!(r"App\Http\Controllers\OrderController@{name}");
            r.order = Some(order);
            facts.routes.push(r);
        }
        let report = cognate_gen::analyze(&opts, facts, db).unwrap().report;
        for (name, risk) in actions {
            let partial = driver == "pgsql" && risk;
            for id in [
                format!("route:POST api/{name}"),
                format!(r"handler:App\Http\Controllers\OrderController@{name}"),
            ] {
                let unit = report.units.iter().find(|u| u.id == id).unwrap();
                let status = if partial {
                    Status::Partial
                } else {
                    Status::Generated
                };
                assert_eq!(unit.status, status, "{driver} {unit:?}");
                let query = name.starts_with("query");
                for (marker, expected) in [
                    ("500", !query),
                    ("501", query),
                    ("PostgreSQL", true),
                    ("QueryException", query),
                ] {
                    assert_eq!(
                        unit.reasons.iter().any(|r| r.contains(marker)),
                        partial && expected,
                        "{driver} {unit:?}"
                    );
                }
                if unit.kind == Kind::Route {
                    assert_eq!(unit.details["body"], "translated");
                    assert_eq!(
                        report.warnings.iter().any(|w| w.contains(&id)),
                        partial,
                        "{driver} {id}"
                    );
                }
            }
        }
        assert_eq!(
            report.routes.complete,
            if driver == "pgsql" { 4 } else { 8 }
        );
    }
}

/// Only a known absence of the PHP option can use the implicit false.
#[test]
fn split_read_settings_require_a_value_for_custom_connections() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("tx-app");
    copy_tree(&opts.app_dir, dir.path());
    opts.app_dir = dir.path().to_owned();
    for (config, required) in [
        (
            "['connections' => ['orders' => ['driver' => 'pgsql']]]",
            false,
        ),
        ("['connections' => ['orders' => ['sticky' => true]]]", true),
        (
            "['connections' => ['orders' => ['sticky' => env('READ_WRITES')]]]",
            true,
        ),
        ("['connections' => ['orders' => [...$options]]]", true),
        ("['connections' => $connections]", true),
        ("connectionSettings()", true),
    ] {
        std::fs::write(
            opts.app_dir.join("config/database.php"),
            format!("<?php return {config};\n"),
        )
        .unwrap();
        let generated = cognate_gen::generate(&opts).unwrap();
        let unit = generated
            .report
            .units
            .iter()
            .find(|u| u.id == "config:database")
            .unwrap();
        assert_eq!(unit.status, cognate_gen::report::Status::Partial);
        assert_eq!(
            unit.reasons.iter().any(|r| r.contains("DB_STICKY")),
            required,
            "{config}"
        );
        let file = file_of(&generated, "src/app.rs").unwrap();
        assert_eq!(
            file.contains(r#"env.require::<bool>("DB_STICKY")"#),
            required,
            "{config}"
        );
    }
}

/// The SQLite file keeps its own journal mode unless PHP's connection names one.
#[test]
fn the_sqlite_journal_mode_is_php_s() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("garden-app");
    copy_tree(&opts.app_dir, dir.path());
    opts.app_dir = dir.path().to_owned();
    std::fs::create_dir_all(opts.app_dir.join("config")).unwrap();
    for (connection, mode) in [
        ("'driver' => 'sqlite'", "None"),
        ("'journal_mode' => null, 'pragmas' => null", "None"),
        ("'journal_mode' => 'WAL'", r#"Some("WAL".to_owned())"#),
        (
            "'journal_mode' => env('JOURNAL')",
            r#"env.get::<String>("JOURNAL")"#,
        ),
        (
            "'journal_mode' => env('JOURNAL', 'wal')",
            r#"env.get::<String>("JOURNAL").or_else(|| Some("wal".to_owned()))"#,
        ),
        (
            "'journal_mode' => journalMode()",
            r#"Some(env.require::<String>("DB_JOURNAL_MODE"))"#,
        ),
        (
            "'pragmas' => ['journal_mode' => 'WAL']",
            r#"Some(env.require::<String>("DB_JOURNAL_MODE"))"#,
        ),
    ] {
        std::fs::write(
            opts.app_dir.join("config/database.php"),
            format!("<?php return ['connections' => ['sqlite' => [{connection}]]];\n"),
        )
        .unwrap();
        let generated = cognate_gen::generate(&opts).unwrap();
        let file = file_of(&generated, "src/app.rs").unwrap();
        assert!(
            file.contains(&format!("let mode: Option<String> = {mode};")),
            "{connection}"
        );
        let unit = generated
            .report
            .units
            .iter()
            .find(|u| u.id == "config:database")
            .unwrap();
        assert_eq!(
            unit.reasons.iter().any(|r| r.contains("DB_JOURNAL_MODE")),
            mode.contains("DB_JOURNAL_MODE"),
            "{connection}"
        );
    }
}

/// The row comes from the writer. A relation already loaded, even a null
/// one, must be queried using the new row's keys and ordinary read routing.
#[test]
fn refresh_reloads_only_loaded_relations_after_the_writer_lookup() {
    let generated = cognate_gen::generate(&options("tx-app")).expect("generate");
    let handlers = file_of(&generated, "src/http/handlers/order_controller.rs").unwrap();
    assert!(handlers.contains("order.fresh().await?"));
    assert!(handlers.contains("crate::models::cognate_refresh_order(&mut order).await?;"));
    assert!(!handlers.contains("order.refresh().await"));
    let models = file_of(&generated, "src/models/mod.rs").unwrap();
    let signature = "async fn cognate_refresh_order(model: &mut Order)";
    assert_eq!(models.matches(signature).count(), 1);
    assert!(!models.contains("fn cognate_refresh_invoice("));
    let (_, helper) = models.split_once(signature).unwrap();
    let (helper, _) = helper.split_once("\n}").unwrap();
    let (lookup, relations) = helper
        .split_once("if model.invoices.is_loaded() {")
        .unwrap();
    assert!(lookup.contains("let mut row = match model.fresh().await?"));
    assert!(lookup.contains(
        r#"None => return Err(crate::errors::Exception::model_not_found("App\\Models\\Order", Vec::new()))"#
    ));
    assert!(relations.contains("row.load(Order::invoices).await?;\n    }\n    *model = row;"));
    assert!(!helper.contains("use_write_connection"));
    assert!(!helper.contains("model.load("));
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
                        == Some("a route PHP orders differently from the generated app's router")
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

/// JSON columns whose `array` cast model:show doesn't report, both on a tenant table, so php-facts
/// has no attributes for them. tenant-app's Sketch declares the cast in its own `$casts` and
/// extends Eloquent's `Model` with no trait, so its cast set is provable: the Rust target renders
/// a read of `layers`, the model as JSON and create() as it renders any `jsonb` column, the field
/// holding a `crate::php::PhpJson`, with no gap. Mural takes the cast from a trait's casts(), so its
/// cast set isn't provable and the same three answer 501
/// (`a_model_whose_cast_set_isn_t_provable_leaves_out_the_columns_model_show_didn_t_list`). The
/// Go target's tests are golden.rs' `a_json_column_cast_only_in_the_model_s_own_source_renders`
/// and `a_json_column_whose_cast_a_trait_declares_answers_501`.
#[test]
fn a_json_cast_model_show_doesn_t_report_renders_only_on_a_provable_cast_set() {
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
            assert_eq!(unit.gaps.is_empty(), model == "Sketch", "{unit:#?}");
        }
    }
    let code = &generated
        .files
        .iter()
        .find(|f| f.path == "src/models/sketch.rs")
        .expect("src/models/sketch.rs")
        .contents;
    assert!(
        code.contains("pub layers: Option<crate::php::PhpJson>,"),
        "{code}"
    );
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
/// The `Chronset` rows are a model model:show reported no attributes for whose cast set isn't
/// provable (`ystamp`'s cast comes from a trait's casts()): the model leaves out every column and
/// each write answers 501 naming that. The `wstamp` rows are a column model:show lists without
/// the `datetime` cast the model's own `casts()` declares: left out too, 501. The `qday` rows are
/// a `date` cast model:show reports on a `datetime` column, which the generator doesn't model
/// exactly: left out, 501 naming the cast.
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
        let stub = body.contains("crate::php::not_translated(");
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
    let template = include_str!("../templates/laravel-rust/php.rs");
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
    let template = include_str!("../templates/laravel-rust/clock.rs");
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
    let template = include_str!("../templates/laravel-rust/clock.rs");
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
    // The models of writes-app that have a timestamp column PHP doesn't stamp.
    const UNSTAMPED: &[(&str, &[&str])] = &[
        ("Plain", &["created_at", "updated_at"]),
        ("Child", &["created_at", "updated_at"]),
        ("Undated", &["updated_at"]),
        ("Uncreated", &["created_at"]),
    ];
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
                if app.ends_with("writes-app")
                    && let Some((_, php)) = UNSTAMPED.iter().find(|(m, _)| *m == name)
                {
                    stamps.retain(|s| !php.contains(s));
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
/// environment). `Stampset`, `Traitset`, `Mergeset` and `Logicset` don't prove their cast set from
/// their source (an app trait, a package trait, `mergeCasts()`, a computed `casts()`), so each
/// leaves its key out and stays in PHP, and their routes answer 501 naming why (`Traitset`'s name
/// the global scope its package trait may add, the first reason PHP keeps it); `Chronlet`'s
/// `timestamp` cast isn't modelled exactly on its `datetime` column, which it leaves out.
/// (fixture, controller, method, what the target writes, words): `exact`, translated in full;
/// `text`, translated with text written or compared through the runtime's table-proven op (the
/// first word is the call) and that runtime gap only; `501`, a 501 whose gaps name every word;
/// `left`, the same for a column the model leaves out before its cast is looked at (no gap speaks
/// of a date cast). The rows are tests/fixtures/uncast-time-paths.json, which cognate-go-gen's
/// golden.rs reads too.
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
        let stub = body.contains("crate::php::not_translated(");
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

/// Every app that carries src/http/php_input.rs carries the template with its file routes and
/// the same tests. The generator adds the application's Laravel major, its input routes and, where the
/// native session checks writes, the two token templates. It also installs the global
/// `merge_input`, the input check in both groups, and the
/// dependency the body check reads a body's limit with.
#[test]
fn the_php_input_module_is_the_template() {
    let template = include_str!("../templates/laravel-rust/php_input.rs");
    let tests = include_str!("../templates/laravel-rust/php_input_tests.rs");
    let mut carried = 0;
    for fixture in FIXTURES {
        let out = outputs(fixture);
        let Some(module) = out.get("src/http/php_input.rs") else {
            assert!(!out["src/app.rs"].contains("php_input"), "{fixture}");
            assert!(!out["src/http/mod.rs"].contains("php_input"), "{fixture}");
            continue;
        };
        carried += 1;
        // Pin the complete upload table, including the empty one in text-only apps.
        let customized = match *fixture {
            "diff-app" => Some("/api/notes/{note}/attachments"),
            "routes-app" => Some("/route-methods/skiffs/docs"),
            _ => None,
        }
        .map(|uri| {
            template.replace(
                "const FILE_ROUTES: &[InputRoute] = &[];",
                &format!(
                    "const FILE_ROUTES: &[InputRoute] = &[\n    (&[\"POST\"], \"{uri}\", None),\n];"
                ),
            )
        });
        let template = customized.as_deref().unwrap_or(template);
        let start = module
            .find(template)
            .unwrap_or_else(|| panic!("{fixture}: the template"));
        assert!(
            module[..start].lines().all(|l| l.starts_with("// ")),
            "{fixture}: only the header before the template"
        );
        let rest = &module[start + template.len()..];
        let rest = rest
            .strip_suffix(tests)
            .unwrap_or_else(|| panic!("{fixture}: the tests last"));
        let manifest = &out["Cargo.toml"];
        let rest = if out["src/app.rs"].contains("web.append(crate::http::php_input::NativeCsrf(") {
            assert_eq!(manifest.matches("laravel_http = ").count(), 1, "{fixture}");
            assert_eq!(manifest.matches("subtle = ").count(), 1, "{fixture}");
            let settings = rest
                .rfind("\n/// The `web` group's CSRF middleware, as the PHP app configures it")
                .unwrap_or_else(|| panic!("{fixture}: the CSRF configuration"));
            let rules = include_str!("../templates/laravel-rust/csrf_rules.rs").replace(
                "// cognate: query_string.rs\n",
                include_str!("../templates/laravel-rust/query_string.rs"),
            );
            rest[..settings]
                .strip_suffix(rules.as_str())
                .and_then(|s| s.strip_suffix("\n"))
                .and_then(|s| {
                    s.strip_suffix(include_str!("../templates/laravel-rust/native_csrf.rs"))
                })
                .and_then(|s| {
                    s.strip_suffix(include_str!("../templates/laravel-rust/csrf_input.rs"))
                })
                .unwrap_or_else(|| panic!("{fixture}: the native CSRF templates"))
        } else {
            assert!(!manifest.contains("subtle = "), "{fixture}");
            rest
        };
        let lines: Vec<&str> = rest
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
            app.contains("middleware.prepend(crate::http::php_input::merge_input);\n")
                && app.contains("middleware.prepend(crate::http::php_input::clear_names);\n"),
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

/// tenant-app's models with casts only their own source declares (model:show reported no
/// attributes for them, as for a tenant's table), and one whose table the schema that was read
/// hasn't got. (controller, method, `exact` or `501`, the words its report gives): `Meter`'s casts
/// aren't modelled exactly on their columns' types, so the model leaves those columns out and its
/// JSON, a read of `reading` (`float` on `numeric(8,2)`) and a write of it answer 501 naming the
/// cast and the column type, while `caption` (`string` on text) is read and written. `Cairn`'s
/// table isn't in the schema: the model is kept in PHP and its JSON answers 501.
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

/// A cast only the model's own source declares is generated only where the generator models it
/// exactly on the column's type (`Gauge`); any other is a gap naming the cast and the column, and
/// the model leaves the column out, so its JSON, a read and a write answer 501 (`Meter`,
/// `UNCONFIRMED_PATHS`). No such column keeps its bare column type: `numeric(8,2)` with `float`
/// was `Option<Decimal>`, which renders PHP's `12.5` as `"12.50"`. A model whose table the schema
/// hasn't got is kept in PHP with its casts (`Cairn`).
#[test]
fn an_unconfirmed_cast_is_generated_only_where_it_is_modelled_exactly() {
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
    let spindle = out.get("src/models/spindle.rs").map_or("", String::as_str);
    if spindle.contains("pub id:") {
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
    if !cipher.contains("crate::php::decrypt") || !store.contains("crate::php::encrypt") {
        bad.push(format!(
            "Coffer: `cipher` isn't read and written through its cast:\n{cipher}\n{store}"
        ));
    }
    let pass = handler_fn(&out, "CofferController", "storePass").unwrap_or_default();
    if !pass.contains("crate::php::hashed_cast") {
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
    let meter = &out["src/models/meter.rs"];
    for &(column, _) in METER_LEFT_OUT {
        if meter.contains(&format!("pub {column}:")) || meter.contains(&format!("pub r#{column}:"))
        {
            bad.push(format!("meter.rs has a `{column}` field:\n{meter}"));
        }
    }
    if !meter.contains("pub caption:") {
        bad.push(format!("meter.rs has no `caption` field:\n{meter}"));
    }
    let gauge = &out["src/models/gauge.rs"];
    for &(column, _) in GAUGE_EXACT {
        if !gauge.contains(&format!("pub {column}:"))
            && !gauge.contains(&format!("pub r#{column}:"))
        {
            bad.push(format!("gauge.rs has no `{column}` field:\n{gauge}"));
        }
    }
    if out.contains_key("src/models/cairn.rs") {
        bad.push("src/models/cairn.rs is generated".to_owned());
    }
    for (path, text) in &out {
        if path != "cognate/report.json"
            && text.contains("Cairn")
            && !path.starts_with("src/routes")
        {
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

/// The rows of `a_cast_from_a_trait_is_read_as_model_show_reports_it`: errors-app's
/// `HeirletController`, whose model takes every cast from a trait (`HasHeirletCasts`): model:show
/// reports each one, the model's own source declares none.
const TRAIT_CAST_PATHS: &[(&str, &str, &str, &[&str])] = &[
    // A value given as PHP's value (`$row['hnote']`) to `firstOrNew()`, then `save()`: the raw
    // attribute the `created` observer logs is what the cast made of it.
    (
        "HeirletController",
        "freshNote",
        "501",
        &["`hnote` (cast `encrypted`)"],
    ),
    (
        "HeirletController",
        "freshPin",
        "501",
        &["`hpin` (cast `hashed`)"],
    ),
    ("HeirletController", "freshList", "exact", &[]),
    // The same values through `firstOrCreate()`, and a date given as PHP's value.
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
    // `save()`'s change check: an `encrypted` column is never compared (PHP compares the
    // decrypted values), a `hashed` one compares the hashes as PHP does.
    ("HeirletController", "saveNote", "501", &["hnote"]),
    ("HeirletController", "saveNoteSame", "501", &["hnote"]),
    ("HeirletController", "savePin", "exact", &[]),
    ("HeirletController", "savePinSame", "exact", &[]),
    ("HeirletController", "savePinSamePlain", "exact", &[]),
    // A query's `update()` binds the value as it is: no cast runs.
    (
        "HeirletController",
        "queryNote",
        "501",
        &["`Heirlet::hnote` (cast `encrypted`)", "binds the raw value"],
    ),
    ("HeirletController", "queryAt", "501", &["`Heirlet::hat`"]),
];

/// A cast the model takes from a trait or a parent class (errors-app `Heirlet`,
/// `HasHeirletCasts`) is the cast every rule reads (`Field::cast`): model:show reports it, the
/// model's own source doesn't declare it (`TRAIT_CAST_PATHS`). The raw attributes the `created`
/// observer logs (`getAttributes()`) never hold a value given to an `encrypted` or `hashed`
/// column as given, where PHP holds the cipher text or the hash: that answers 501; an `array`
/// cast logs `json_encode()`'s text (php.rs's `json_encode()` cases PHP printed, flags 0) and a
/// date the text's wall time (`createAt`: text PHP's `fromDateTime()` reads, which
/// php/tests/fixtures/time-writes.json's `creates` pin, and text in another form answers 501 when
/// the handler runs, the unit's one gap). A query's `update()` of an
/// `encrypted` column answers 501: the query builder binds the plain text. `save()` writes a
/// `hashed` column, bumps `updated_at` and calls the `updated` observer exactly when the hash
/// changed, as `originalIsEquivalent` compares the hashes (php/tests/fixtures/secure-casts.json's
/// `dirty`: the same plain text is a new hash, a hash is kept); an `encrypted` one answers 501. A
/// column with a collection cast from a trait (cache-app `Galley`) is left out, and caching it
/// answers 501.
#[test]
fn a_cast_from_a_trait_is_read_as_model_show_reports_it() {
    let out = outputs("errors-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let mut bad = cast_path_rows(&report, TRAIT_CAST_PATHS);
    let body = |m: &str| handler_fn(&out, "HeirletController", m).unwrap_or_default();
    // `firstOrCreate()`'s model is `cognate_upserted`, the others' `heirlet`.
    let list = ".hlist.as_ref().map(crate::php::PhpJson::text)));";
    for (method, part) in [
        ("freshList", list),
        ("keepList", list),
        ("createList", list),
        (
            "createAt",
            "hat: Some(crate::clock::db_time(crate::php::date_from_text(\"2026-01-02 03:04:05\".to_owned())?))",
        ),
        (
            "createAt",
            "cognate_raw.insert(\"hat\".to_owned(), serde_json::json!(heirlet.hat.map(crate::php::wall_text)));",
        ),
        (
            "createNote",
            "cognate_raw.insert(\"hnote\".to_owned(), serde_json::json!(heirlet.hnote.clone()));",
        ),
    ] {
        if !body(method).contains(part) {
            bad.push(format!("{method}: no {part}\n{}", body(method)));
        }
    }
    let units = report["units"].as_array().unwrap();
    match units
        .iter()
        .find(|u| u["id"] == "handler:App\\Http\\Controllers\\HeirletController@createAt")
    {
        Some(u)
            if u["status"] == "partial"
                && u["gaps"].as_array().is_some_and(|g| {
                    !g.is_empty()
                        && g.iter().all(|g| {
                            g["construct"]
                                == "text written to a date column in a form only strtotime() reads"
                        })
                }) => {}
        other => bad.push(format!("createAt: {other:?}")),
    }
    for (file, text) in &out {
        for column in ["hnote", "hpin"] {
            let given = format!("cognate_raw.insert(\"{column}\".to_owned(), cognate_new_");
            if text.contains(&given) {
                bad.push(format!(
                    "{file}: the given value of `{column}` as its raw attribute"
                ));
            }
        }
    }
    for method in ["savePin", "savePinSame", "savePinSamePlain"] {
        let b = body(method);
        let at = |part: &str| b.find(part);
        match (
            at("if heirlet.hpin != cognate_was_heirlet_hpin {"),
            at("laravel::model::update!(Heirlet::query()"),
            at("updated_at: if crate::php::time_changed_opt(cognate_now, "),
            at("crate::app_code::heirlet_observer_updated("),
        ) {
            (Some(check), Some(write), Some(stamp), Some(observer))
                if check < write && write < stamp && stamp < observer => {}
            _ => bad.push(format!(
                "{method}: the write, `updated_at` and the `updated` observer aren't inside the hash's change check\n{b}"
            )),
        }
    }
    let cache = outputs("cache-app");
    let cached: serde_json::Value = serde_json::from_str(&cache["cognate/report.json"]).unwrap();
    let units = cached["units"].as_array().unwrap();
    match units.iter().find(|u| u["id"] == "command:ferry:galley") {
        Some(u) if u["status"] != "generated" => {}
        other => bad.push(format!("command:ferry:galley: {other:?}")),
    }
    // The model leaves the column out, naming its cast; the command's read of it names the column.
    for (id, words) in [
        (
            "command:ferry:galley",
            ["Galley::$stores", "Cache::rememberForever"],
        ),
        (
            "model:App\\Models\\Galley",
            ["`galleys.stores`", "AsCollection"],
        ),
    ] {
        let named = units
            .iter()
            .filter(|u| u["id"] == id)
            .flat_map(|u| u["gaps"].as_array().into_iter().flatten())
            .any(|g| {
                let text = g.to_string();
                words.iter().all(|w| text.contains(w))
            });
        if !named {
            bad.push(format!("{id}: no gap naming {words:?}"));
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
/// exactly on their columns' types, in every fixture that has one (tenant-app): `Gauge`'s (one
/// per shape) and `Sketch`'s `array` on `jsonb`. `Shelf`'s dates have no pair: the global scope
/// `SoftDeletes` adds keeps the model in PHP, so neither side generates it.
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
    let dir = root().join("tests/fixtures").join(fixture);
    let read = |name: &str| -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(dir.join(name)).unwrap()).unwrap()
    };
    let mut facts = read("php-facts.json");
    let schema = read("schema.json");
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

/// Every generated file, plus the report, from the fixture with `facts` for its php-facts.json.
fn outputs_with_facts(fixture: &str, facts: &serde_json::Value) -> BTreeMap<String, String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("php-facts.json");
    std::fs::write(&path, facts.to_string()).unwrap();
    let mut opts = options(fixture);
    opts.php_facts = path;
    let generated = cognate_gen::generate(&opts).expect("generate");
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
    copy_app(&opts.app_dir, &app);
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
        let unit = unit(&outputs_of(&opts), "LedgerController@anchors");
        if unit["status"] == "generated" || !unit["gaps"].to_string().contains(named) {
            bad.push(format!("SQLite, {what}: {unit}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// `storeLoggedAt` -> `store_logged_at`.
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

/// A handler's generated function, its doc and attribute lines included, from the controller's
/// handler file (`None`: not there).
fn handler_fn(out: &BTreeMap<String, String>, controller: &str, method: &str) -> Option<String> {
    let text = out.get(&format!("src/http/handlers/{}.rs", snake_name(controller)))?;
    let lines: Vec<&str> = text.lines().collect();
    let head = format!("pub async fn {}(", snake_name(method));
    let at = lines.iter().position(|l| l.starts_with(&head))?;
    let mut start = at;
    while start > 0 && (lines[start - 1].starts_with("///") || lines[start - 1].starts_with("#[")) {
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

/// What a column's cast reaches in a generated app: the lines of the model's file that name the
/// column, and each method's handler function and report unit.
fn cast_reach(
    out: &BTreeMap<String, String>,
    class: &str,
    column: &str,
    controller: &str,
    methods: &[&str],
) -> Vec<(String, Option<String>)> {
    let model = out
        .get(&format!("src/models/{}.rs", snake_name(class)))
        .map(|t| {
            t.lines()
                .filter(|l| l.contains(column))
                .collect::<Vec<_>>()
                .join("\n")
        });
    let mut parts = vec![(
        format!("src/models/{}.rs {column} lines", snake_name(class)),
        model,
    )];
    for m in methods {
        parts.push((
            format!("fn {controller}@{m}"),
            handler_fn(out, controller, m),
        ));
        let id = format!("handler:App\\Http\\Controllers\\{controller}@{m}");
        parts.push((format!("unit {controller}@{m}"), unit_text(out, &id)));
    }
    parts
}

/// The column's type in the fixture's schema.
fn column_type(fixture: &str, class: &str, column: &str) -> String {
    let dir = root().join("tests/fixtures").join(fixture);
    let read = |name: &str| -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(dir.join(name)).unwrap()).unwrap()
    };
    let (facts, schema) = (read("php-facts.json"), read("schema.json"));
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

/// A cast only the model's own source declares, modelled exactly on its column's type, is generated
/// as if model:show had confirmed it. Each model of `CONFIRM_PAIRS` is generated from its fixture
/// as it is and with model:show confirming its casts there; per pair, the model's lines naming the
/// column and each handler that reads, writes or shows it (function and report unit) are the same
/// in both, and `Gauge`'s and `Coffer`'s whole model and handler files are too. The
/// table it prints (pair, cast, column type, identical or what differs) goes in the push request.
#[test]
fn an_exact_unconfirmed_cast_generates_what_a_confirmed_one_does() {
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
                "rust | {fixture} {class}.{column} | `{cast}` | `{}` | {}",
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
                format!("src/models/{snake}.rs"),
                format!("src/http/handlers/{snake}_controller.rs"),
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
fn a_column_model_show_lists_without_its_source_cast_is_left_out() {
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
    let chronlet = out.get("src/models/chronlet.rs").map_or("", String::as_str);
    if chronlet.is_empty() || chronlet.contains("pub wstamp:") {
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
    format!("src/models/{}.rs", snake_name(class))
}

/// Whether a generated model has a field for `column`.
fn cast_has_field(model: &str, column: &str) -> bool {
    model.contains(&format!("pub {column}:")) || model.contains(&format!("pub r#{column}:"))
}

/// A model whose cast set isn't provable (`NOT_PROVABLE`): it extends a class other than
/// Eloquent's `Model`, `User` or `Pivot`, uses a trait off the allow-list (by full name), calls
/// mergeCasts() or computes its casts. Every column model:show didn't list is left out with a gap
/// naming why, which says its visibility isn't provable either (`VISIBILITY_NOT_PROVABLE`), and
/// each handler of the model answers 501 (`NOT_PROVABLE_PATHS`).
#[test]
fn a_model_whose_cast_set_isn_t_provable_leaves_out_the_columns_model_show_didn_t_list() {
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
/// it, with no gap, and its JSON is translated.
#[test]
fn a_listed_enum_cast_named_through_an_alias_is_kept() {
    let out = outputs("tenant-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let mut bad: Vec<String> = Vec::new();
    match model_gaps(&report, "Pennant") {
        None => bad.push("Pennant: no unit".to_owned()),
        Some(gaps) if !gaps.is_empty() => bad.push(format!("Pennant: gaps {gaps:?}")),
        Some(_) => {}
    }
    let pennant = out.get("src/models/pennant.rs").map_or("", String::as_str);
    if !pennant.contains("pub tone: MeterMode") {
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
    model.contains(&format!("    #[serde(skip)]\n    pub {column}:"))
}

/// A column model:show didn't list takes its visibility from the model's own literal `$hidden` or
/// `$visible` when the model's source proves them, as model:show reports it: each model of
/// `VISIBILITY_LITERAL` is generated as it is and with model:show listing its columns (the one
/// PHP's JSON leaves out hidden), and its model and handler files are the same in both; the column
/// is a field the JSON leaves out, and the handlers are translated (`VISIBILITY_PATHS`). A column
/// model:show lists keeps model:show's flag: `Kelpbed`'s `serial`, in its `$hidden`, stays a field
/// the JSON leaves out, though the model's own `reveal()` calls `makeVisible()`.
#[test]
fn an_unlisted_column_takes_its_visibility_from_the_model_s_literal_hidden_or_visible() {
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
            format!("src/models/{snake}.rs"),
            format!("src/http/handlers/{snake}_controller.rs"),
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
/// its JSON answers 501 naming it, and a read of a column is translated (`APPENDS_ATTRIBUTE_PATHS`).
#[test]
fn an_appends_attribute_is_read_as_appends_is() {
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
fn a_visibility_override_makes_every_json_of_the_model_answer_501_and_keeps_its_reads() {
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
fn unreadable_visibility_data_leaves_out_the_columns_model_show_didn_t_list() {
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
fn a_confirmed_cast_is_generated_only_where_it_is_modelled_exactly() {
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
/// (`UNREAD_ATTRIBUTE_UNITS`).
#[test]
fn an_attribute_the_generator_doesn_t_read_stops_the_class_that_carries_it() {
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
/// so the handler does, and this one refuses everybody.
#[test]
fn a_form_request_the_handler_never_calls_still_refuses() {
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
/// and the handlers using it answer 501 (`LEFT_OUT_KEY_PATHS`).
#[test]
fn a_relation_keyed_on_a_left_out_column_isn_t_generated() {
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
        if model.contains(&format!("pub {relation}:")) {
            bad.push(format!(
                "{class}: the model has the relation `{relation}`:\n{model}"
            ));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Eloquent's `#[Fillable]`, `#[Guarded]` and `#[Unguarded]` keep a model's cast set and
/// visibility provable (`GUARD_ATTRIBUTE_MODELS`, `GUARD_ATTRIBUTE_PATHS`).
#[test]
fn a_mass_assignment_attribute_keeps_the_cast_set_and_the_visibility_provable() {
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
/// inside a `@foreach` answers 501 naming the column; the one reading only `->label` is exact.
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
/// (the request's input): each answers 501; the same writes with literal keys or validated input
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
/// (`KEPT_PATHS`).
#[test]
fn a_model_with_an_attribute_the_generator_doesn_t_read_or_without_its_key_stays_in_php() {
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

/// The models a global scope reaches, and the ones it doesn't: (fixture, class, want, words).
/// `kept`: PHP keeps the model, its reason naming `words`; `kept-not-scope`: PHP keeps it for
/// another reason (`words`), no global scope (tenant-app's `Ledger` uses an app trait named
/// `SoftDeletes`); `generated`: the model is generated. errors-app has one model per way a scope
/// reaches a model: `SoftDeletes` on the class (`Trashlet`, `Binlet` with its own `DELETED_AT`),
/// through an app parent (`Heaplet`) or an app trait (`Droplet`), `addGlobalScope()` in
/// `booted()` (`Sievelet`), in `boot()` with a scope class (`Sluicelet`) or in an app trait's boot
/// method (`Tracelet`), `#[ScopedBy]` on the class (`Scopelet`) or a trait (`Traitscopelet`),
/// `#[Boot]` (`Bootlet`), a provider's `addGlobalScope()` (`Pondlet`) and a package trait that
/// adds one (`Tenantlet`); `Holdlet` has none, only relations to them. A class whose source isn't
/// found (bridge-app's `Order`, errors-app's `Traitset`) keeps the model too; the stancl tenants
/// of tenant-app, run-app, campus-app, apiary-app and herbarium-app, on the package versions
/// their composer.lock pins and the table has checked, are generated. An app without a
/// composer.lock is `a_package_class_without_a_composer_lock_keeps_the_model`'s.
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
    ("run-app", "Workspace", "generated", &[]),
    ("campus-app", "Campus", "generated", &[]),
    ("apiary-app", "Apiary", "generated", &[]),
    ("herbarium-app", "Herbarium", "generated", &[]),
];

/// Why a package class's scope isn't verified in an app without a composer.lock.
const NO_LOCK: &str = "no composer.lock to verify the package version";

/// errors-app's controllers over the scoped models, and the words their gaps name.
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

/// The handlers every controller of `SCOPED_CONTROLLERS` has: a read, a binding, writes, and
/// reads through `Holdlet`'s relation to the scoped model.
const SCOPED_METHODS: &[&str] = &[
    "index",
    "bind",
    "save",
    "create",
    "relationQuery",
    "relation",
    "relationWith",
];

/// The other fixtures' handlers of a scoped model: (fixture, controller, method, words). Each
/// answers 501 naming the scope.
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

/// The rows of `SCOPED_MODELS` that `out` of one fixture breaks.
fn scoped_model_rows(fixture: &str, out: &BTreeMap<String, String>) -> Vec<String> {
    let rows: Vec<(&str, &str, &[&str])> = SCOPED_MODELS
        .iter()
        .filter(|r| r.0 == fixture)
        .map(|&(_, class, want, words)| (class, want, words))
        .collect();
    model_rows(fixture, out, &rows)
}

/// The rows (class, want, words) that `out` breaks, each labelled `label`: `kept`, `kept-not-scope`
/// and `generated` as in `SCOPED_MODELS`.
fn model_rows(
    label: &str,
    out: &BTreeMap<String, String>,
    rows: &[(&str, &str, &[&str])],
) -> Vec<String> {
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let mut bad = Vec::new();
    for &(class, want, words) in rows {
        let id = format!("model:App\\Models\\{class}");
        let Some(reasons) = unit_words(&report, &id) else {
            bad.push(format!("{label} {class}: no unit"));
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
                "{label} {class}: want {want} {words:?}, status {} (model file {file}): {reasons}",
                unit["status"]
            ));
        }
    }
    bad
}

/// A model PHP soft-deletes is queried with its scope's condition, (`common/soft_deletes.rs`).
#[test]
fn a_query_of_a_soft_deleted_model_leaves_the_deleted_rows_out() {
    soft_deletes::check(
        "::deleted_at.is_null()",
        "::deleted_at.is_not_null()",
        &[
            "src/jobs/rename_trashlet.rs",
            "src/console/count_trashlets.rs",
        ],
    );
}

/// A model with an app or package global scope stays in PHP, and every handler, job and command
/// that uses it answers 501 naming the scope (`SCOPED_MODELS`, `SCOPED_CONTROLLERS`,
/// `SCOPED_PATHS`). `SoftDeletes` is the scope the generated queries carry themselves
/// (`common/soft_deletes.rs`), but for a model whose `deleted_at` they can't read.
#[test]
fn a_model_with_a_global_scope_stays_in_php_naming_it() {
    let mut bad = Vec::new();
    for fixture in [
        "errors-app",
        "tenant-app",
        "keyed-app",
        "bridge-app",
        "run-app",
        "campus-app",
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

/// The string literals of a const table in a source file, from its opening line to its closing
/// `];`, in order, unescaped.
fn table_literals(source: &str, from: &str) -> Vec<String> {
    let start = source.find(from).unwrap_or_else(|| panic!("no {from}"));
    let rest = &source[start + from.len()..];
    let end = rest
        .find("\n];")
        .unwrap_or_else(|| panic!("no end of {from}"));
    rest[..end]
        .split('"')
        .skip(1)
        .step_by(2)
        .map(|s| s.replace("\\\\", "\\"))
        .collect()
}

/// The shared table of package classes (php/tests/fixtures/model-classes.json).
fn shared_model_classes() -> serde_json::Value {
    let path = root().join("../../php/tests/fixtures/model-classes.json");
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// The generator's table of package classes (models.rs) is the shared one PHP checks: each row's
/// class, package, range, role, cast, scope and traits.
#[test]
fn the_generators_model_class_table_is_the_shared_one() {
    let source = include_str!("../src/models.rs");
    let ours = table_literals(source, "const MODEL_CLASSES: &[ClassRow] = &[\n");
    let shared = shared_model_classes();
    let mut theirs: Vec<String> = Vec::new();
    for r in shared["rows"].as_array().unwrap() {
        for k in ["class", "package", "range", "role", "cast", "scope"] {
            theirs.push(r[k].as_str().unwrap().to_owned());
        }
        let traits: Vec<&str> = r["traits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t.as_str().unwrap())
            .collect();
        theirs.push(traits.join(","));
    }
    assert_eq!(
        ours, theirs,
        "copy php/tests/fixtures/model-classes.json into models.rs"
    );
}

/// The Laravel range the generator supports is one constant (models.rs), the one the shared
/// table records, and the table's laravel/framework rows take it.
#[test]
fn the_supported_laravel_range_is_one_constant() {
    let source = include_str!("../src/models.rs");
    let ours = source
        .lines()
        .find(|l| l.starts_with("pub const SUPPORTED_LARAVEL: &str = \""))
        .and_then(|l| l.split('"').nth(1));
    let shared = shared_model_classes();
    assert_eq!(ours, shared["supported_laravel"].as_str());
    for r in shared["rows"].as_array().unwrap() {
        if r["package"] == "laravel/framework" {
            assert_eq!(r["range"], "supported", "{}", r["class"]);
        }
    }
}

/// Every generated file, plus the report, from `opts`.
fn outputs_of(opts: &Options) -> BTreeMap<String, String> {
    let generated = cognate_gen::generate(opts).expect("generate");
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

/// A copy of granary-app with `files` (path, text) written into it: its outputs.
fn granary_with(files: &[(&str, &str)]) -> BTreeMap<String, String> {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("granary-app");
    let app = dir.path().join("app");
    copy_app(&opts.app_dir, &app);
    for &(path, text) in files {
        let path = app.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    opts.app_dir = app;
    outputs_of(&opts)
}

/// A provider that adds a global scope to a class the call doesn't name (`$model::addGlobalScope()`,
/// the class read at run time).
const UNNAMED_SCOPE_PROVIDER: &str = r#"<?php

namespace App\Providers;

use Illuminate\Support\ServiceProvider;

class ScopeServiceProvider extends ServiceProvider
{
    public function boot(): void
    {
        foreach (config('scoped.models', []) as $model) {
            $model::addGlobalScope('lent', fn ($query) => $query->whereNotNull('lent_at'));
        }
    }
}
"#;

/// An `addGlobalScope()` on a class the call doesn't name may scope any model: every model of the
/// app stays in PHP, its reason naming the call and the file. granary-app's two models are
/// generated without it.
#[test]
fn an_add_global_scope_on_a_class_it_does_not_name_keeps_every_model() {
    let out = granary_with(&[(
        "app/Providers/ScopeServiceProvider.php",
        UNNAMED_SCOPE_PROVIDER,
    )]);
    let words: &[&str] = &[
        "global scope",
        "addGlobalScope",
        "app/Providers/ScopeServiceProvider.php",
    ];
    let bad = model_rows(
        "granary-app with `$model::addGlobalScope()`",
        &out,
        &[("Member", "kept", words), ("Packet", "kept", words)],
    );
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A Filament panel provider whose builder calls `->tenant()`.
const TENANT_PANEL: &str = r#"<?php

namespace App\Providers\Filament;

use App\Models\Member;
use Filament\Panel;
use Filament\PanelProvider;

class AdminPanelProvider extends PanelProvider
{
    public function panel(Panel $panel): Panel
    {
        return $panel
            ->default()
            ->id('admin')
            ->path('admin')
            ->tenant(Member::class);
    }
}
"#;

/// A Filament resource of `Packet`.
const PACKET_RESOURCE: &str = r#"<?php

namespace App\Filament\Resources;

use App\Models\Packet;
use Filament\Resources\Resource;

class PacketResource extends Resource
{
    protected static ?string $model = Packet::class;
}
"#;

/// A Filament panel whose builder calls `->tenant()` (a provider under app/Providers/) scopes the
/// queries of its resources to the tenant (`Filament\Resources\Resource\Concerns\BelongsToTenant`):
/// the model a resource names (`$model`) stays in PHP, its reason naming the scope and the
/// provider, and the tenant model stays generated. The same provider with the call only in a
/// comment keeps nothing.
#[test]
fn a_filament_panel_with_a_tenant_keeps_its_resources_models() {
    let generated: &[&str] = &[];
    let words: &[&str] = &[
        "global scope",
        "Filament\\Resources\\Resource\\Concerns\\BelongsToTenant",
        "app/Providers/Filament/AdminPanelProvider.php",
    ];
    let panel = "app/Providers/Filament/AdminPanelProvider.php";
    let resource = "app/Filament/Resources/PacketResource.php";
    let mut bad = model_rows(
        "granary-app with a panel's `->tenant()`",
        &granary_with(&[(panel, TENANT_PANEL), (resource, PACKET_RESOURCE)]),
        &[
            ("Packet", "kept", words),
            ("Member", "generated", generated),
        ],
    );
    let comment = TENANT_PANEL.replace(
        "->path('admin')\n            ->tenant(Member::class);",
        "->path('admin');\n        // ->tenant(Member::class);",
    );
    assert_ne!(comment, TENANT_PANEL);
    bad.extend(model_rows(
        "granary-app with `->tenant()` in a comment",
        &granary_with(&[(panel, comment.as_str()), (resource, PACKET_RESOURCE)]),
        &[
            ("Packet", "generated", generated),
            ("Member", "generated", generated),
        ],
    ));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A package class whose installed version the shared table hasn't checked keeps the model: a copy
/// of apiary-app whose composer.lock pins stancl/tenancy outside the table's range keeps `Apiary`
/// (a stancl tenant) in PHP, its reason naming the package and the version; `Hive`, which no
/// package class reaches, stays generated.
#[test]
fn a_package_version_outside_the_checked_range_keeps_the_model() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("apiary-app");
    let app = dir.path().join("app");
    copy_app(&opts.app_dir, &app);
    let lock_path = app.join("composer.lock");
    let mut lock: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&lock_path).unwrap()).unwrap();
    let tenancy = lock["packages"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|p| p["name"] == "stancl/tenancy")
        .expect("stancl/tenancy in the lock");
    assert_eq!(tenancy["version"], "v3.10.1");
    tenancy["version"] = "v3.11.0".into();
    std::fs::write(&lock_path, serde_json::to_string_pretty(&lock).unwrap()).unwrap();
    opts.app_dir = app;
    let generated: &[&str] = &[];
    let words: &[&str] = &["global scope", "stancl/tenancy", "3.11.0"];
    let bad = model_rows(
        "apiary-app with stancl/tenancy v3.11.0",
        &outputs_of(&opts),
        &[("Apiary", "kept", words), ("Hive", "generated", generated)],
    );
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Sanctum's `HasApiTokens` adds the token relation and methods to a model, no scope and no cast,
/// so the model that uses it is generated as it was without it: at the checked versions only.
#[test]
fn a_model_with_sanctums_tokens_is_generated() {
    let source = root().join("../../php/tests/fixtures/granary-app/app/Models/Member.php");
    let source = std::fs::read_to_string(source).unwrap();
    let at = source.rfind("extends Model").expect("Member extends Model");
    let brace = at + source[at..].find('{').unwrap() + 1;
    let tokens = format!(
        "{}\n    use \\Laravel\\Sanctum\\HasApiTokens;\n{}",
        &source[..brace],
        &source[brace..]
    );
    let lock = |version: &str| {
        serde_json::json!({"packages": [{"name": "laravel/sanctum", "version": version}]})
            .to_string()
    };
    let generated: &[&str] = &[];
    let newer: &[&str] = &["global scope", "laravel/sanctum", "4.6.0"];
    let mut bad = Vec::new();
    for (version, state, words) in [
        ("v4.0.0", "generated", generated),
        ("v4.5.0", "generated", generated),
        ("v4.6.0", "kept", newer),
    ] {
        let out = granary_with(&[
            ("app/Models/Member.php", &tokens),
            ("composer.lock", &lock(version)),
        ]);
        bad.extend(model_rows(
            &format!("granary-app with laravel/sanctum {version}"),
            &out,
            &[("Member", state, words)],
        ));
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

/// A package class is checked against the version the app's composer.lock pins, so an app
/// without one keeps the model: a copy of tenant-app without its composer.lock keeps `Tenant` (a
/// stancl tenant) in PHP and `NoteController@board`, which finds a tenant, answers 501, both
/// naming the missing lock, while `Note`, which no package class reaches, stays generated. The
/// copy's report still counts what its code runs (`common/report_counts.rs`), the routes its
/// stubbed tenancy middleware keep from being complete included.
#[test]
fn a_package_class_without_a_composer_lock_keeps_the_model() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("tenant-app");
    let app = dir.path().join("app");
    copy_app(&opts.app_dir, &app);
    std::fs::remove_file(app.join("composer.lock")).expect("tenant-app's composer.lock");
    opts.app_dir = app;
    let out = outputs_of(&opts);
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
        &rust_whole(&written, &report),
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
fn a_model_that_reads_columns_again_after_a_save_stays_in_php() {
    let mut bad = Vec::new();
    for &(what, note, other, text, kept) in REFRESHES {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = options("tenant-app");
        let app = dir.path().join("app");
        copy_app(&opts.app_dir, &app);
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
            &outputs_of(&opts),
            &[("Note", want, words)],
        ));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Eloquent's classes are checked against the supported Laravel range (`SUPPORTED_LARAVEL`): with
/// php-facts recording no Laravel version (`generator.laravel`), one that doesn't parse or one
/// outside the range, every model stays in PHP, its reason naming why and the range; with the
/// version granary-app records, its models are generated.
#[test]
fn a_laravel_version_outside_the_supported_range_keeps_every_model() {
    let path = root().join("tests/fixtures/granary-app/php-facts.json");
    let base: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let recorded = base["generator"]["laravel"]
        .as_str()
        .expect("generator.laravel");
    let mut bad = Vec::new();
    for (version, word) in [
        (None, "generator.laravel"),
        (Some("next"), "next"),
        (Some("11.48.0"), "11.48.0"),
    ] {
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
        let words: &[&str] = &["global scope", word, ">=12.0 <14"];
        bad.extend(model_rows(
            &format!("granary-app with generator.laravel {version:?}"),
            &outputs_with_facts("granary-app", &facts),
            &[("Member", "kept", words), ("Packet", "kept", words)],
        ));
    }
    let generated: &[&str] = &[];
    bad.extend(model_rows(
        &format!("granary-app with the recorded generator.laravel {recorded}"),
        &outputs_with_facts("granary-app", &base),
        &[
            ("Member", "generated", generated),
            ("Packet", "generated", generated),
        ],
    ));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A write Eloquent stamps a left-out timestamp on, a view reading a left-out column, and a write
/// whose keys aren't literal answer 501 (`STAMP_PATHS`, `VIEW_LEFT_OUT_PATHS`,
/// `DYNAMIC_WRITE_PATHS`).
#[test]
fn a_left_out_column_fails_closed_where_a_write_a_read_or_a_view_needs_it() {
    let out = outputs("tenant-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let mut bad = cast_path_rows(&report, STAMP_PATHS);
    bad.extend(cast_path_rows(&report, VIEW_LEFT_OUT_PATHS));
    bad.extend(cast_path_rows(&report, DYNAMIC_WRITE_PATHS));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// diff-app's outputs with its schema read without `users.remember_token`.
fn outputs_without_remember_token() -> BTreeMap<String, String> {
    let fixtures = root().join("tests/fixtures/diff-app");
    let mut schema: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(fixtures.join("schema.json")).unwrap())
            .unwrap();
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
    let mut opts = options("diff-app");
    opts.schema = SchemaSource::File(path);
    let generated = cognate_gen::generate(&opts).expect("generate");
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

/// A user model that leaves out `remember_token` doesn't derive `Authenticatable` (Laravel
/// Rust's derive requires the field, laravel-rust-http-macros 0.1.5), so the app registers no
/// session guard and each route that runs `auth` answers 501 naming why; diff-app as it is keeps
/// both.
#[test]
fn a_user_model_without_its_remember_token_leaves_the_app_without_a_session_guard() {
    let mut bad = Vec::new();
    let out = outputs_without_remember_token();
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
    let user = out.get("src/models/user.rs").map_or("", String::as_str);
    if user.is_empty() || user.contains("derive(laravel::auth::Authenticatable)") {
        bad.push(format!("user.rs derives Authenticatable:\n{user}"));
    }
    if out
        .get("src/app.rs")
        .is_none_or(|a| a.contains("with_auth"))
    {
        bad.push("src/app.rs registers a session guard".to_owned());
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
    if !whole
        .get("src/models/user.rs")
        .is_some_and(|u| u.contains("derive(laravel::auth::Authenticatable)"))
    {
        bad.push("diff-app's user.rs doesn't derive Authenticatable".to_owned());
    }
    if route_gap_texts(&report)
        .iter()
        .any(|g| g.contains("no session guard"))
    {
        bad.push("diff-app has a route without a session guard".to_owned());
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// keyed-app: a route model binding queries the column PHP's binding queries (a literal
/// `getRouteKeyName()` in the model, a trait or a parent class), never the `id` where PHP's
/// doesn't; the bindings the generator can't follow (the model's own `resolveRouteBinding()`, a
/// `getRouteKeyName()` that isn't a literal, a `Route::bind()` or `Route::model()` binder) are
/// gaps. `Post` uses `SoftDeletes`: its bindings skip the deleted rows as PHP's do, and the ones
/// that aren't translated (a child scoped to its parent, `withTrashed()`, a route without
/// `SubstituteBindings`) answer 501.
#[test]
fn route_model_binding_queries_the_column_php_does() {
    let out = outputs("keyed-app");
    let h = &out["src/http/handlers/keyed_controller.rs"];
    let handler = |method: &str| {
        handler_fn(&out, "KeyedController", method).unwrap_or_else(|| panic!("no handler {method}"))
    };
    // `{post:slug}` and `{post}` on `Post`, which uses `SoftDeletes`.
    for (method, clause) in [
        ("post", "slug.eq(post_key"),
        ("byId", "id.eq(crate::php::int_key(post_key"),
    ] {
        let f = handler(method);
        assert!(
            f.contains(&format!("Post::query().filter(Post::{clause}"))
                && f.contains(".filter(Post::deleted_at.is_null()).first()"),
            "{f}"
        );
    }
    // getRouteKeyName(): in the model, in a trait it uses, in its parent class. No row:
    // findOrFail's `ModelNotFoundException`, the model as PHP names it and the raw value.
    for (name, model, column) in [
        ("badge", "Badge", "code"),
        ("ribbon", "Ribbon", "tag"),
        ("crest", "Crest", "handle"),
    ] {
        let f = handler(name);
        assert!(
            f.contains(&format!("{model}::query().filter({model}::{column}.eq(")),
            "{f}"
        );
        assert!(!f.contains(&format!("{model}::find(")), "{f}");
        assert!(
            f.contains(&format!(
                "Exception::model_not_found(\"App\\\\Models\\\\{model}\", crate::php::model_ids(&{name}_key"
            )),
            "{f}"
        );
    }
    // A binding's 404 is built by the one constructor, never by its own format string.
    assert!(
        !h.contains("Exception::http(404, format!(\"No query results"),
        "{h}"
    );
    // No other handler looks a model up by its key.
    for lookup in [
        "Seal::find(",
        "Banner::find(",
        "Stamp::find(",
        "Author::find(",
        "Post::find(",
    ] {
        assert!(!h.contains(lookup), "{lookup} in {h}");
    }
    let generated = cognate_gen::generate(&options("keyed-app")).unwrap();
    let gaps = |method: &str| -> Vec<String> {
        generated
            .report
            .units
            .iter()
            .filter(|u| u.id == format!("handler:App\\Http\\Controllers\\KeyedController@{method}"))
            .flat_map(|u| u.gaps.iter().map(|g| g.construct.clone()))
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
    ] {
        let found = gaps(method);
        assert!(found.iter().any(|c| c == construct), "{method}: {found:?}");
    }
    // Post's other bindings (the child under its author and under `scopeBindings()`,
    // `withTrashed()`, a route without `SubstituteBindings`) answer 501.
    for method in ["authorPost", "archived", "raw"] {
        let id = format!("handler:App\\Http\\Controllers\\KeyedController@{method}");
        let units: Vec<_> = generated
            .report
            .units
            .iter()
            .filter(|u| u.id == id)
            .collect();
        assert!(!units.is_empty(), "{method}");
        for u in units {
            assert!(
                u.status != cognate_gen::report::Status::Generated && !u.gaps.is_empty(),
                "{u:#?}"
            );
        }
    }
}

/// keyed-app with a scope-free `Post`, written under `dir`: the bindings of its routes the
/// generator can't follow, without `SoftDeletes`. The copy's `Post` doesn't use `SoftDeletes`, and its
/// php-facts drop the `datetime` cast `SoftDeletes` gives `deleted_at` (model:show lists it so).
fn keyed_with_scope_free_post(dir: &Path) -> Options {
    let mut opts = options("keyed-app");
    let app = dir.join("app");
    copy_app(&opts.app_dir, &app);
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

/// keyed-app with a scope-free `Post` (`keyed_with_scope_free_post`): `Post` is generated, and
/// its routes give the binding reasons of `SCOPE_FREE_BINDINGS`, none naming a global scope.
#[test]
fn a_scope_free_model_keeps_its_binding_gap_reasons() {
    let dir = tempfile::tempdir().unwrap();
    let out = outputs_of(&keyed_with_scope_free_post(dir.path()));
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
    copy_app(&opts.app_dir, &app);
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
        root().join("tests/fixtures/tenant-app/app/composer.lock"),
        app.join("composer.lock"),
    )
    .unwrap();
    opts.app_dir = app;
    opts
}

/// What `report`'s `OrderController@label` unit breaks of a package call through the bridge: the
/// unit has `status`, bridges `->attachLabel()` (`adapter_call`), carries the gap evidence `gap`
/// when one is given, and no gap names a global scope.
fn package_call_rows(report: &serde_json::Value, status: &str, gap: Option<&str>) -> Vec<String> {
    let id = "handler:App\\Http\\Controllers\\OrderController@label";
    let units = report["units"].as_array().unwrap();
    let Some(u) = units.iter().find(|u| u["id"] == id) else {
        return vec![format!("{id}: no unit")];
    };
    let (gaps, bridged) = (u["gaps"].to_string(), u["bridged"].to_string());
    let mut bad = Vec::new();
    if u["status"] != status {
        bad.push(format!(
            "{id}: status {}, want {status}: {gaps}",
            u["status"]
        ));
    }
    if !bridged.contains("\"strategy\":\"adapter_call\"") || !bridged.contains("->attachLabel()") {
        bad.push(format!(
            "{id}: no adapter_call for ->attachLabel(): {bridged}"
        ));
    }
    let evidence = gap.map(|e| format!("\"evidence\":\"{e}\""));
    if evidence.is_some_and(|e| !gaps.contains(&e)) {
        bad.push(format!("{id}: no gap evidence {gap:?}: {gaps}"));
    }
    if gaps.contains("global scope") {
        bad.push(format!("{id}: a gap names a global scope: {gaps}"));
    }
    bad
}

/// bridge-app with a checked package trait (`bridge_with_a_checked_trait`): `Order` is generated,
/// and `OrderController@label` calls the package through the bridge (`adapter_call`). The adapter
/// manifest names the call, the handler calls it with `crate::bridge::call`, and the PHP bridge
/// requires the adapters' services. No gap of the handler names a global scope.
#[test]
fn a_handlers_package_call_goes_through_the_bridge() {
    let dir = tempfile::tempdir().unwrap();
    let out = outputs_of(&bridge_with_a_checked_trait(dir.path()));
    let label = "bridge-app with a checked package trait";
    let none: &[&str] = &[];
    let mut bad = model_rows(label, &out, &[("Order", "generated", none)]);
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    bad.extend(package_call_rows(&report, "generated", None));
    for (path, part) in [
        ("cognate/bridge-adapters.json", "\"name\": \"attachLabel\""),
        ("src/bridge.rs", "pub async fn call("),
        (
            "src/http/handlers/order_controller.rs",
            "crate::bridge::call(",
        ),
        (
            "cognate/php/cognate-bridge.php",
            "Cognate/Adapters/services.php",
        ),
    ] {
        if !out.get(path).is_some_and(|t| t.contains(part)) {
            bad.push(format!("{label} {path}: no {part:?}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// `VirtualColumn` keeps every attribute but the columns `getCustomColumns()` names in `data`, and
/// shows a key left there before the column it names since
/// (examples/medialibrary/php/tests/Feature/TenantAttributesTest.php): the model reads its key
/// alone, where a literal list names it. PHP writes the others into `data`, which no generated
/// write does.
#[test]
fn a_virtual_column_model_is_read_by_its_key_alone() {
    let named = "        return ['id', 'reference', 'created_at', 'updated_at'];";
    let read = "return response()->json(['labelled' => $order->id]);";
    let column = "return response()->json(['labelled' => $order->reference]);";
    let mut bad = Vec::new();
    for (list, body, want) in [
        (named, read, true),
        ("        return ['id'];", read, true),
        (named, column, false),
        ("        return config('orders.columns');", read, false),
        // Without its key in the list no row is found by it.
        ("        return ['reference'];", read, false),
        (
            named,
            "$order->reference = 'x'; $order->save(); return response()->noContent();",
            false,
        ),
        (
            named,
            "Order::create(['reference' => 'x']); return response()->noContent();",
            false,
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let opts = bridge_with_a_checked_trait(dir.path());
        for (path, from, to) in [
            ("app/Models/Order.php", named, list),
            (
                "app/Http/Controllers/OrderController.php",
                "$order->attachLabel('urgent', 3);\n\n        return response()->json(['labelled' => $order->id]);",
                body,
            ),
        ] {
            let path = opts.app_dir.join(path);
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(text.contains(from), "{from}");
            std::fs::write(&path, text.replacen(from, to, 1)).unwrap();
        }
        let report = serde_json::to_value(cognate_gen::generate(&opts).unwrap().report).unwrap();
        let id = "handler:App\\Http\\Controllers\\OrderController@label";
        let unit = report["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == id)
            .unwrap();
        if (unit["status"] == "generated") != want {
            bad.push(format!("{list} {body}: {}", unit["gaps"]));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// The text of the call whose `(` is at `open` in `text`, up to its `)`; a parenthesis inside a
/// string literal doesn't count.
fn raised_call(text: &str, open: usize) -> &str {
    let (mut depth, mut quoted, mut escaped) = (0_usize, false, false);
    for (i, c) in text[open..].char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => {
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

/// Where generated code stops because it doesn't do what PHP does, it answers 501 through one
/// helper, `crate::php::not_translated`: an error no PHP `catch` takes, with the reason in the
/// log. No file raises that 501, or an error whose message says so, another way.
#[test]
fn what_isnt_translated_answers_through_one_helper() {
    let mut bad = Vec::new();
    let mut calls = 0;
    for fixture in FIXTURES {
        let generated = cognate_gen::generate(&options(fixture)).unwrap();
        for file in generated.files.iter().filter(|f| f.path.ends_with(".rs")) {
            let path = &file.path;
            let text = &file.contents;
            calls += text.matches("crate::php::not_translated(").count();
            let dense: String = text.split_whitespace().collect();
            for raised in ["abort(501", "abort!(501", "abort_with(501"] {
                if dense.contains(raised) {
                    bad.push(format!("{fixture} {path}: {raised}"));
                }
            }
            if !["src/errors.rs", "src/php_rt.rs"].contains(&path.as_str())
                && text.contains("\"Cognate\\\\NotTranslated\"")
            {
                bad.push(format!("{fixture} {path}: names the class itself"));
            }
            for raise in [
                "Exception::app(",
                "Error::msg(",
                "abort_with(",
                "Err(error(",
                " error(",
            ] {
                for (at, _) in text.match_indices(raise) {
                    let call = raised_call(text, at + raise.len() - 1);
                    if call.contains("isn't translated") || call.contains("fails closed") {
                        bad.push(format!("{fixture} {path}: {raise}{}", &call[1..]));
                    }
                }
            }
        }
    }
    bad.sort();
    bad.dedup();
    assert!(bad.is_empty(), "{} places:\n{}", bad.len(), bad.join("\n"));
    assert!(calls > 0, "no file calls the helper");
}

/// What a Rust golden app answers 501 as a whole, read from its source: a handler whose body is
/// `Err(crate::php::not_translated(..))`, an app function the app doesn't write, a route whose
/// handler is one of those, and a route a generated dispatcher answers 501 for ("not translated
/// here").
fn rust_whole(app: &Path, report: &serde_json::Value) -> report_counts::Whole {
    let mut files = Vec::new();
    rust_files(&app.join("src"), &mut files);
    files.sort();
    let mut whole = report_counts::Whole::default();
    // PHP label -> whether the item's body is a bare 501.
    let mut bare: BTreeMap<String, bool> = BTreeMap::new();
    for path in &files {
        let text = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
        let lines: Vec<&str> = text.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            if let Some(php) = line
                .strip_prefix("/// PHP: `")
                .and_then(|r| r.split('`').next())
                && let Some(j) = (i + 1..lines.len())
                    .find(|&j| !lines[j].starts_with("///") && !lines[j].starts_with("#["))
                && lines[j].contains("fn ")
                && lines[j].ends_with('{')
            {
                let stub = lines
                    .get(j + 1)
                    .is_some_and(|l| l.starts_with("    Err(crate::php::not_translated("))
                    && lines.get(j + 2) == Some(&"}");
                bare.insert(php.to_owned(), stub);
            }
            if let Some(label) = line
                .trim_start()
                .strip_prefix("if chosen == Some(\"")
                .and_then(|r| r.split('"').next())
            {
                let mut j = i + 1;
                while lines
                    .get(j)
                    .is_some_and(|l| l.trim_start().starts_with("&&"))
                {
                    j += 1;
                }
                if lines.get(j).is_some_and(|l| {
                    l.trim_start()
                        .starts_with("// cognate: not translated here")
                }) && lines.get(j + 1).is_some_and(|l| {
                    l.trim_start()
                        .starts_with("return Err(crate::php::not_translated(")
                }) {
                    whole.routes.insert(format!("route:{label}"));
                }
            }
        }
    }
    for u in report["units"].as_array().unwrap() {
        let id = u["id"].as_str().unwrap();
        match u["kind"].as_str().unwrap() {
            "handler" | "function" => {
                let php = id.split_once(':').map_or("", |(_, p)| p);
                if bare.get(php) != Some(&false) {
                    whole.units.insert(id.to_owned());
                }
            }
            "route" if u["details"]["php"].as_str().and_then(|p| bare.get(p)) == Some(&true) => {
                whole.routes.insert(id.to_owned());
            }
            _ => {}
        }
    }
    whole
}

/// Every Rust golden report counts what its code runs (`common/report_counts.rs`, the Go target's
/// golden tests run the same check): the complete routes are the route units generated, a unit
/// the code answers 501 for as a whole is a stub with nothing translated, the summary and the
/// diff coverage count the units, and the coverage totals are the units' own counts.
#[test]
fn every_golden_report_counts_what_its_code_runs() {
    let golden = root().join("tests/golden");
    let mut apps: Vec<PathBuf> = std::fs::read_dir(&golden)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("cognate/report.json").is_file())
        .collect();
    apps.sort();
    let mut bad = Vec::new();
    let (mut routes, mut units) = (0, 0);
    for app in &apps {
        let name = app.file_name().unwrap().to_string_lossy().into_owned();
        let report: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(app.join("cognate/report.json")).unwrap(),
        )
        .unwrap();
        let whole = rust_whole(app, &report);
        routes += whole.routes.len();
        units += whole.units.len();
        bad.extend(report_counts::check(&name, &report, &whole));
    }
    assert!(apps.len() >= 26, "golden apps: {}", apps.len());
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

/// A service unit's counts are its members' own (`ir::ServiceModule::member_counts`), which a
/// target that stubs a member takes its translated counts from.
#[test]
fn every_service_unit_counts_its_members() {
    let mut checked = 0usize;
    let mut bad = Vec::new();
    for fixture in FIXTURES {
        let options = options(fixture);
        let (facts, db) = cognate_gen::load(&options).expect("load");
        let analysis = cognate_gen::analyze(&options, facts, db).expect("analyze");
        let mut sums: BTreeMap<String, [usize; 4]> = BTreeMap::new();
        for m in &analysis.app.services {
            for ((class, _), n) in &m.member_counts {
                let s = sums.entry(format!("service:{class}")).or_default();
                s[0] += n.0;
                s[1] += n.1;
                s[2] += n.2;
                s[3] += n.3;
            }
        }
        for u in &analysis.report.units {
            if u.kind != cognate_gen::report::Kind::Service {
                continue;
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
            let want = sums.remove(&u.id).unwrap_or_default();
            if got != want {
                bad.push(format!(
                    "{fixture}: {} counts {got:?}, its members {want:?}",
                    u.id
                ));
            }
            if want[0] > 0 {
                checked += 1;
            }
        }
        for (id, _) in sums {
            bad.push(format!("{fixture}: members of {id}, which has no unit"));
        }
    }
    assert!(checked > 0, "no service unit has a member");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Finish the shared analysis and render before running the Rust-specific generator.
/// Keeping both calls in one test frame can exhaust the default test thread stack.
fn check_shared_policy_reach(fixture: &str, opts: &Options, bad: &mut Vec<String>) -> Vec<String> {
    let (facts, _) = cognate_gen::load(opts).expect("load");
    let (facts_a, db) = cognate_gen::load(opts).expect("load");
    let analysis = cognate_gen::analyze(opts, facts_a, db).expect("analyze");
    bad.extend(policy_reach::check_ir(fixture, &facts, &analysis.app));
    let names = policy_reach::policy_names(&analysis.app);
    let generated = cognate_gen::render(analysis, &cognate_gen::target::default_target());
    let files = generated
        .files
        .into_iter()
        .map(|f| (f.path, f.contents))
        .collect();
    bad.extend(policy_reach::check_code(fixture, &files, &names));
    names
}

/// No route the Rust target generates reaches a policy ability (`common/policy_reach.rs`).
#[test]
fn no_generated_route_reaches_a_policy_ability() {
    // The check sees each shape a call takes.
    for probe in [
        "    let ok = DraftPolicy::view(&user, &post);",
        "    if !user.can(\"view\", &post) {",
        "    laravel::auth::gate::allows(\"view\", &post)?;",
        "\tif !php.Gate.Allows(r, \"view\", post) {",
        "    authorize(&request, \"view\")?;",
    ] {
        let files = BTreeMap::from([("src/http/handlers/x.rs".to_owned(), probe.to_owned())]);
        assert!(
            !policy_reach::check_code("probe", &files, &["DraftPolicy".to_owned()]).is_empty(),
            "not seen: {probe}"
        );
    }
    // A form request's own `authorize` is a definition, not a call.
    for probe in [
        "    async fn authorize(_request: &Request) -> laravel::Result<bool> {",
        "func (in ShelfInput) Authorize(r *web.Request) bool {",
    ] {
        let files = BTreeMap::from([("src/http/inputs/x.rs".to_owned(), probe.to_owned())]);
        assert!(
            policy_reach::check_code("probe", &files, &[]).is_empty(),
            "seen: {probe}"
        );
    }
    let mut bad = Vec::new();
    for fixture in FIXTURES {
        let options = options(fixture);
        let names = check_shared_policy_reach(fixture, &options, &mut bad);
        // The Rust-specific analysis can change field reads in policy bodies.
        let generated = cognate_gen::generate(&options).expect("generate");
        let files = generated
            .files
            .into_iter()
            .map(|f| (f.path, f.contents))
            .collect();
        bad.extend(policy_reach::check_code(fixture, &files, &names));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// What is wrong with the routes of `rows` (`common/stub_reach.rs`), each row generated from its
/// own copy of herbarium-app: the route is complete exactly when what it reaches is translated.
fn stub_reach_rows(rows: &[stub_reach::Row]) -> Vec<String> {
    use stub_reach::Reaches;
    let mut bad = Vec::new();
    for row in rows {
        for (reaches, complete) in [
            (Reaches::Translated, true),
            (Reaches::NotTranslated, false),
            (Reaches::GoStub, true),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let app = dir.path().join("app");
            let mut opts = options("herbarium-app");
            copy_tree(&opts.app_dir, &app);
            opts.php_facts = stub_reach::write(&app, &opts.php_facts, row, reaches);
            opts.app_dir = app;
            let generated = cognate_gen::generate(&opts).expect("generate");
            let report = serde_json::to_value(&generated.report).unwrap();
            bad.extend(stub_reach::check(row, reaches, complete, &report));
        }
    }
    bad
}

/// A service's call of a method that isn't translated, whatever the receiver of the call.
#[test]
fn a_route_is_not_complete_when_a_service_call_reaches_an_untranslated_method() {
    let bad = stub_reach_rows(stub_reach::RECEIVERS);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// An enum's method that isn't translated.
#[test]
fn a_route_is_not_complete_when_an_enum_method_reaches_an_untranslated_method() {
    let bad = stub_reach_rows(stub_reach::ENUMS);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A handler's own expression over the services' objects (an island).
#[test]
fn a_route_is_not_complete_when_a_handler_expression_reaches_an_untranslated_method() {
    let bad = stub_reach_rows(stub_reach::ISLANDS);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A constructor the container runs, translated itself, that calls a method that isn't.
#[test]
fn a_route_is_not_complete_when_a_constructor_reaches_an_untranslated_method() {
    let bad = stub_reach_rows(stub_reach::CONSTRUCTORS);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A call on an interface one of whose classes doesn't translate the method.
#[test]
fn a_route_is_not_complete_when_an_interface_reaches_an_untranslated_method() {
    let bad = stub_reach_rows(stub_reach::INTERFACES);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Guards: the calls the analysis followed before it read the receivers' types.
#[test]
fn the_calls_followed_by_name_still_count_against_a_route() {
    let bad = stub_reach_rows(stub_reach::GUARDS);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// yard-app: a model's JSON and its JSON columns are PHP's, or the handler answers 501 naming why
/// (`common/model_json.rs`).
#[test]
fn a_model_s_json_is_php_s_or_a_named_501() {
    let out = outputs("yard-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let mut bad = model_json::check("rust", &report);
    let tile = &out["src/models/tile.rs"];
    for column in ["key", "load", "first", "get"] {
        let rename = format!("#[serde(rename = \"{column}\")]");
        if !tile.contains(&rename) {
            bad.push(format!("tile.rs: no {rename}\n{tile}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A whole number given to `forceFill()` is written in the width of its column: PostgreSQL's
/// `integer` is an `i32`.
#[test]
fn force_fill_writes_a_number_as_wide_as_its_column() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    let mut opts = options("yard-app");
    route_middleware::copy(&opts.app_dir, &app);
    let controller = app.join("app/Http/Controllers/YardController.php");
    let text = std::fs::read_to_string(&controller).unwrap();
    let row = "$row = Deck::findOrFail($id);\n        ";
    let was = format!("{row}$row->update(['tags' => ['z' => 'q/r', 'y' => 2.0, 'x' => 'ığ']]);");
    assert_eq!(text.matches(&was).count(), 1);
    let now = format!("{row}$row->forceFill(['hits' => 3, 'freight' => 4])->saveQuietly();");
    let text = text.replace(&was, &now);
    std::fs::write(&controller, text).unwrap();
    opts.app_dir = app;
    let generated = cognate_gen::generate(&opts).expect("generate");
    let handler = generated
        .files
        .iter()
        .find(|f| f.path == "src/http/handlers/yard_controller.rs")
        .map(|f| f.contents.as_str())
        .unwrap();
    assert!(
        handler.contains("cognate_v0 = crate::php::to_i32(3_i64)?;"),
        "{handler}"
    );
    assert!(
        handler.contains("cognate_v1 = Some(crate::php::to_i32(4_i64)?);"),
        "{handler}"
    );
    // Nothing is written, `updated_at` neither, when no value changed.
    let body = handler.split("pub async fn deck_update(").nth(1).unwrap();
    let write = body.split("laravel::model::update!").next().unwrap();
    assert!(write.contains("if cognate_v0 != row.hits"), "{write}");
}

/// cellar-app: a validated array given to a model and a model's delete() do what PHP does, or the
/// handler answers 501 naming why (`common/model_rows.rs`).
#[test]
fn a_model_s_whole_writes_and_deletes_are_php_s_or_a_named_501() {
    let out = outputs("cellar-app");
    let report: serde_json::Value = serde_json::from_str(&out["cognate/report.json"]).unwrap();
    let bad = model_rows::check("rust", &report);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// What is wrong with writes-app's routes of one group of cases (`common/model_writes.rs`), on
/// both Laravel versions.
fn model_writes(group: &str) -> Vec<String> {
    let fixtures = root().join("tests/fixtures");
    let mut bad = Vec::new();
    for (major, version) in [(12, "12.77.0"), (13, "13.48.0")] {
        let dir = tempfile::tempdir().unwrap();
        let mut options = options("writes-app");
        options.php_facts = model_writes::facts(&fixtures, dir.path(), |f| {
            model_writes::laravel(f, version);
        });
        let generated = cognate_gen::generate(&options).expect("generate");
        let report = serde_json::to_value(&generated.report).unwrap();
        bad.extend(model_writes::check(
            &fixtures, group, "rust", major, &report,
        ));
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
    let fixtures = root().join("tests/fixtures");
    let bad = model_writes::check_drops(&fixtures, "rust", |facts, app| {
        let mut options = options("writes-app");
        options.php_facts = facts.to_owned();
        options.app_dir = app.to_owned();
        let generated = cognate_gen::generate(&options).expect("generate");
        serde_json::to_value(&generated.report).unwrap()
    });
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A listener PHP runs on a write's events keeps the write in PHP, whatever is known of its
/// stamps and keys.
#[test]
fn a_write_whose_event_has_a_listener_is_a_gap() {
    let fixtures = root().join("tests/fixtures");
    let bad = model_writes::check_listeners(&fixtures, "rust", |facts| {
        let mut options = options("writes-app");
        options.php_facts = facts.to_owned();
        let generated = cognate_gen::generate(&options).expect("generate");
        serde_json::to_value(&generated.report).unwrap()
    });
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// What is wrong with handles-app's routes of one group of cases (`common/objects.rs`).
fn objects(group: &str) -> Vec<String> {
    let generated = cognate_gen::generate(&options("handles-app")).expect("generate");
    let report = serde_json::to_value(&generated.report).unwrap();
    objects::check(&root().join("tests/fixtures"), group, "rust", &report)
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

type RangeRow = (String, String, String, Vec<String>, Vec<String>);

/// The rows of behaviour PHP changed between minor versions, on tenant-app's
/// `FathomletController`: (the app's PHP range, method, what the target does, words, absent
/// words). The rows are tests/fixtures/php-range-paths.json, which cognate-go-gen's golden.rs
/// reads too.
fn php_range_paths() -> Vec<RangeRow> {
    serde_json::from_str(include_str!("fixtures/php-range-paths.json")).unwrap()
}

/// The marker of a row whose facts were taken with a given PHP: `<range>; facts taken with PHP
/// <version>`.
const FACTS_PHP: &str = "; facts taken with PHP ";

/// An app of the fixtures generated from a copy whose composer.json declares `require.php` = `range` (`""`:
/// the fixture as committed, which declares none; with [`FACTS_PHP`], the copy's facts'
/// `generator.php` is that version), with the copy's path taken out of every file.
fn app_with_php_range(name: &str, range: &str) -> BTreeMap<String, String> {
    let (range, facts_php) = match range.split_once(FACTS_PHP) {
        Some((range, php)) => (range, Some(php)),
        None => (range, None),
    };
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    copy_tree(&root().join("tests/fixtures").join(name).join("app"), &app);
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
    let generated = cognate_gen::generate(&opts).expect("generate");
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

/// PHP shows a stancl/tenancy tenant's attributes out of its `data` column, times included, and
/// `data` itself as null (examples/medialibrary/php/tests/Feature/TenantAttributesTest.php): a
/// handler that shows the columns answers 501.
#[test]
fn a_tenants_columns_are_not_its_attributes() {
    let mut bad = Vec::new();
    for body in [
        "return response()->json(Tenant::findOrFail($tenant));",
        "return response()->json(['at' => Tenant::findOrFail($tenant)->updated_at]);",
        "return response()->json(['data' => Tenant::findOrFail($tenant)->data]);",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = options("tenant-app");
        let app = dir.path().join("app");
        copy_app(&opts.app_dir, &app);
        let path = app.join("app/Http/Controllers/NoteController.php");
        let source = std::fs::read_to_string(&path).unwrap();
        let start = source
            .find("        $found = Tenant::find($tenant);")
            .unwrap();
        let end = start + source[start..].find("\n    }").unwrap();
        let changed = format!("{}        {body}{}", &source[..start], &source[end..]);
        std::fs::write(&path, changed).unwrap();
        opts.app_dir = app;
        let report = serde_json::to_value(cognate_gen::generate(&opts).unwrap().report).unwrap();
        let id = "handler:App\\Http\\Controllers\\NoteController@board";
        let unit = report["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == id)
            .unwrap();
        if unit["status"] == "generated" {
            bad.push(body);
        }
    }
    assert!(bad.is_empty(), "translated, unlike PHP: {bad:#?}");
}

/// The package's traits spread the `data` column of any model that uses them, not of its own
/// tenant alone.
#[test]
fn a_model_with_a_data_column_is_not_shown_by_its_columns() {
    let mut bad = Vec::new();
    for used in [
        r"Stancl\VirtualColumn\VirtualColumn",
        r"Stancl\Tenancy\Database\Concerns\HasDataColumn",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = options("tenant-app");
        let app = dir.path().join("app");
        copy_app(&opts.app_dir, &app);
        std::fs::write(
            app.join("app/Models/Tenant.php"),
            format!(
                "<?php\n\nnamespace App\\Models;\n\nclass Tenant extends \\Illuminate\\Database\\Eloquent\\Model\n{{\n    use \\{used};\n\n    public $incrementing = false;\n\n    protected $keyType = 'string';\n}}\n"
            ),
        )
        .unwrap();
        let path = app.join("app/Http/Controllers/NoteController.php");
        let source = std::fs::read_to_string(&path).unwrap();
        let start = source
            .find("        $found = Tenant::find($tenant);")
            .unwrap();
        let end = start + source[start..].find("\n    }").unwrap();
        let body = "return response()->json(Tenant::findOrFail($tenant));";
        let changed = format!("{}        {body}{}", &source[..start], &source[end..]);
        std::fs::write(&path, changed).unwrap();
        opts.app_dir = app;
        let report = serde_json::to_value(cognate_gen::generate(&opts).unwrap().report).unwrap();
        let id = "handler:App\\Http\\Controllers\\NoteController@board";
        let unit = report["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == id)
            .unwrap();
        if unit["status"] == "generated" {
            bad.push(used);
        }
    }
    assert!(bad.is_empty(), "translated, unlike PHP: {bad:#?}");
}

/// A tenant that is only found, named by its key, run in or initialized is translated in full.
#[test]
fn a_tenants_key_is_enough_to_run_in_it() {
    for (fixture, handler) in [
        ("tenant-app", "NoteController@board"),
        ("run-app", "BoardController@index"),
    ] {
        let report = serde_json::to_value(cognate_gen::generate(&options(fixture)).unwrap().report);
        let report = report.unwrap();
        let id = format!("handler:App\\Http\\Controllers\\{handler}");
        let unit = report["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == id)
            .unwrap();
        assert_eq!(unit["status"], "generated", "{id}: {}", unit["gaps"]);
    }
}

/// The runtime answers for the versions the app's PHP range admits (`src/php_version.rs`), and for all of 8.3 to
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
        let rules = &out["src/php_version.rs"];
        assert!(
            rules.contains(&format!("PHP: &[u32] = &[{versions}];")),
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
        ("~8.3.0", "ROUNDING: Rounding = Rounding::Php83;"),
        ("^8.4", "ROUNDING: Rounding = Rounding::Php84;"),
        ("^8.3", "ROUNDING: Rounding = Rounding::Both;"),
    ] {
        let out = app_with_php_range("services-app", range);
        assert!(out["src/php_round.rs"].contains(rule), "{range}: {rule}");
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
                out["src/php_round.rs"]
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
    // `number_format()` of a float has a guard, of an int none.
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
    let number =
        |file: &str, line: u32| format!("number_format() at app/Services/{file}.php:{line}");
    assert_eq!(
        guards("Text\\Cleaner"),
        [number("Text/Cleaner", 36), number("Text/Cleaner", 37)]
    );
    assert_eq!(guards("Odds\\Ladder"), [number("Odds/Ladder", 74)]);
}

/// `src/route_check.rs` without the list of the handlers it refuses before any middleware runs.
fn without_early_refusals(src: &str) -> String {
    let from = "    // No application middleware may write for a handler that cannot run.\n";
    let Some((head, rest)) = src.split_once(from) else {
        return src.to_owned();
    };
    let (_, tail) = rest.split_once("\n    }\n").unwrap();
    format!("{head}{tail}")
}

/// Behaviour PHP changed between minor versions keys on the app's declared PHP range (the root
/// composer.json's `require.php`), never on the PHP the facts were taken with: a PostgreSQL
/// `double precision` or `real` column without a cast, which PHP's PDO fetches as text on 8.3 and
/// as a float from 8.4, and `mb_strtolower()`, which lowercases a word-final capital sigma to
/// final sigma from 8.3. Such a use is generated only when every released PHP minor the range
/// admits behaves the same there and the target does what they do; otherwise it answers 501
/// naming the difference and the range, as it does when the range is missing or can't be read.
/// Rows (tests/fixtures/php-range-paths.json): `exact`, translated in full; `501`, a 501 whose
/// gaps name every word and none of the absent words (a `$hidden` column stays out of the JSON as
/// in PHP, a column cast to `float` is a float on every version). Facts taken with a PHP minor
/// newer than every one the generator lists (rows `<range>; facts taken with PHP <version>`) make
/// every such use a 501, as no range does, and the report warns, naming both versions. Writes,
/// filters, null tests and `mb_strtoupper()` never depend on the range, and nothing else moves:
/// every other unit, and every file but the controller's, the report, the rounding rule and the version
/// rules, is the same under every range.
#[test]
fn php_version_keyed_sites_follow_the_apps_declared_php_range() {
    let rows = php_range_paths();
    assert!(rows.len() > 100, "{} rows", rows.len());
    let keyed: std::collections::BTreeSet<&str> = rows
        .iter()
        .filter(|r| r.2 != "exact")
        .map(|r| r.1.as_str())
        .collect();
    let file = "src/http/handlers/fathomlet_controller.rs";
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
        let from = format!("pub async fn {}(", cognate_gen::names::snake(method));
        let at = src.find(&from).unwrap_or_else(|| panic!("{from}"));
        let body = &src[at..at + src[at..].find("\n}\n").unwrap()];
        let status = u["status"].as_str().unwrap_or("");
        let stub = body.contains("crate::php::not_translated(");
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
                || path == "src/php_round.rs"
                || path == "src/php_version.rs"
            {
                continue;
            }
            // The handlers refused before middleware are those the range leaves a 501, checked above.
            let same = if path == "src/route_check.rs" {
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

/// The Rust runtime's `mb_strtolower()` test (templates/laravel-rust/php.rs, `mb_case_tests`)
/// rebuilds php/tests/fixtures/mb-case.json's texts (php/tests/fixtures/mb-case-texts.php, which
/// PHP lowered) and checks the Rust target's answer to each against PHP's by its FNV-1a 64: its
/// seed, count and digests are the ones computed from mb-case.json itself.
#[test]
fn the_rust_runtimes_mb_case_digests_are_phps() {
    let template = include_str!("../templates/laravel-rust/php.rs");
    let (seed, count, texts, lower) =
        mb_case_digests(root().join("../../php/tests/fixtures/mb-case.json"));
    let block = &template[template
        .find("mod mb_case_tests {")
        .expect("php.rs's mb_case_tests")..];
    let value = |start: &str| -> String {
        let at = block.find(start).unwrap_or_else(|| panic!("no `{start}`")) + start.len();
        let rest = &block[at..];
        rest[..rest.find(';').unwrap()].trim_matches('"').to_owned()
    };
    let fix = "copy php/tests/fixtures/mb-case.json's digests into php.rs's mb_case_tests";
    assert_eq!(value("const MB_CASE_SEED: u32 = "), seed, "{fix}");
    assert_eq!(value("const MB_CASE_COUNT: usize = "), count, "{fix}");
    assert_eq!(value("const MB_CASE_TEXTS_DIGEST: &str = "), texts, "{fix}");
    let start = "const MB_CASE_LOWER_DIGESTS: &[&str] = &[";
    let list = &block[block.find(start).expect(start) + start.len()..];
    let got: Vec<&str> = list[..list.find("];").unwrap()]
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

/// One float writer per context, as PHP has: (fixture, controller, method, what the handler's
/// generated function has, what it hasn't). Text: a float a handler returns, casts to a string or
/// interpolates is php_rt's `float_to_string` (PHP's `(string)` at precision 14, reached as
/// `crate::php::float_text` or through `php_rt::to_str`; a `|` in a token: any one of its parts),
/// and a scalar a handler returns (a float, an int, a bool, null, json_encode()'s string) is
/// answered as
/// text/html with PHP's text of it, as `Router::toResponse` does. DB parameter: a float written
/// or filtered on is bound as the double PHP's text parses to. `crate::php::db_float_param`
/// selects `float_param` on PostgreSQL and `sqlite_float_param` on SQLite, where PHP stores
/// NAN and INF as text. A float passed to a view (a value, or a model's float field the view
/// reads) goes through `crate::php::view_float`, which answers 501 for NAN and INF: the view would
/// print "" and null where PHP prints NAN/INF and its @json throws. JSON is
/// `every_json_answer_goes_through_phps_float_writer`.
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
        &["float_text(|php_rt::to_str(", "Html::raw("],
        &["Json("],
    ),
    (
        "tenant-app",
        "FathomletController",
        "castText",
        &["float_text(|php_rt::to_str(", "Html::raw("],
        &["Json("],
    ),
    (
        "tenant-app",
        "FathomletController",
        "castWords",
        &["float_text(|php_rt::to_str(", "Html::raw("],
        &["Json("],
    ),
    (
        "tenant-app",
        "FathomletController",
        "castEncoded",
        &["Html::raw("],
        &["Json("],
    ),
    (
        "tenant-app",
        "FathomletController",
        "intReturn",
        &["Html::raw("],
        &["Json("],
    ),
    (
        "tenant-app",
        "FathomletController",
        "trueReturn",
        &["Html::raw("],
        &["Json("],
    ),
    (
        "tenant-app",
        "FathomletController",
        "falseReturn",
        &["Html::raw("],
        &["Json("],
    ),
    (
        "tenant-app",
        "FathomletController",
        "nullReturn",
        &["Html::raw("],
        &["Json("],
    ),
    (
        "tenant-app",
        "FathomletController",
        "castView",
        &["crate::php::view_float("],
        &[],
    ),
    (
        "tenant-app",
        "FathomletController",
        "castModelView",
        &["crate::php::view_float("],
        &[],
    ),
    (
        "tenant-app",
        "FathomletController",
        "store",
        &["crate::php::db_float_param("],
        &["Some(1.5_f64)"],
    ),
    (
        "tenant-app",
        "FathomletController",
        "since",
        &["crate::php::db_float_param("],
        &[".eq(1.5_f64)"],
    ),
    (
        "tenant-app",
        "GaugeController",
        "storePitch",
        &["crate::php::db_float_param("],
        &["Some(1.5_f64)"],
    ),
    (
        "errors-app",
        "ChronletController",
        "qrateCount",
        &["crate::php::db_float_param("],
        &[".eq(1.5_f64)"],
    ),
];

/// The 501s of a float PHP writes or reads in a way the targets don't model exactly, named by
/// what PHP does (the first two at generation time; the others at runtime, in the writers and the
/// view guard).
const FLOAT_REAL_GAP: &str = "PHP reads real through PostgreSQL's float4 text";
const FLOAT_NUMERIC_CAST_GAP: &str = "the numeric column needs PHP's (float) of its text";
const FLOAT_JSON_GAP: &str = "PHP's json_encode throws on NAN/INF: the PHP answer is a 500";
const FLOAT_NUMERIC_TEXT_GAP: &str = "PHP reads numeric NaN/Infinity as text";
const FLOAT_SQLITE_GAP: &str = "PHP stores NAN/INF as text on SQLite";
const FLOAT_VIEW_GAP: &str = "a view renders NAN/INF: PHP prints NAN/INF, and its @json throws";

/// tenant-app's routes with a 501 of a float: a write and a filter on a PostgreSQL `real`
/// column (both targets), and a model with a `float` cast on a `numeric(8,2)` column (`Plumb`,
/// this target: its f64 field is decoded from the numeric, not PHP's `(float)` of its text). A
/// float a view renders is exact here (`castView`, `castModelView`): its NAN/INF is `view_float`'s
/// runtime 501.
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
    (
        "PlumbController",
        "show",
        "501",
        &[FLOAT_NUMERIC_CAST_GAP, "`plumbs.depth`"],
    ),
    (
        "PlumbController",
        "depth",
        "501",
        &[FLOAT_NUMERIC_CAST_GAP, "`plumbs.depth`"],
    ),
    ("FathomletController", "readCast", "exact", &[]),
    (
        "FathomletController",
        "readDouble",
        "501",
        &["declares no PHP range"],
    ),
    (
        "GaugeController",
        "ballast",
        "501",
        &["unsupported type", "`Gauge::ballast`"],
    ),
    ("FathomletController", "castView", "exact", &[]),
    ("FathomletController", "castModelView", "exact", &[]),
];

/// Go receives the shared analysis of the same PHP model that the Rust CLI
/// keeps in PHP. Both the model and its two routes must remain available.
#[test]
fn the_numeric_cast_guard_leaves_the_shared_analysis_for_go_intact() {
    let opts = options("tenant-app");
    let (facts, db) = cognate_gen::load(&opts).unwrap();
    let shared = cognate_gen::analyze(&opts, facts, db).unwrap();
    let plumb = shared
        .app
        .models
        .iter()
        .find(|m| m.name == "Plumb")
        .unwrap();
    assert!(
        plumb
            .fields
            .iter()
            .any(|f| { f.name == "depth" && f.ty == cognate_gen::ir::FieldType::F64 })
    );
    let report = serde_json::to_value(&shared.report).unwrap();
    let gaps = cast_path_rows(
        &report,
        &[
            ("PlumbController", "show", "exact", &[]),
            ("PlumbController", "depth", "exact", &[]),
        ],
    );
    assert!(gaps.is_empty(), "{gaps:?}");
}

/// SQLite stores integers in tinyint(1). Only a boolean cast changes their JSON type.
#[test]
fn sqlite_tinyint_fields_follow_the_eloquent_cast() {
    use cognate_gen::report::Status;

    let mut opts = options("translate-app");
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    copy_tree(&opts.app_dir, &app);
    opts.app_dir = app;
    let file = opts.app_dir.join("app/Models/Post.php");
    let source = std::fs::read_to_string(&file).unwrap().replace(
        "protected $casts = ['published' => 'boolean'];",
        "protected $casts = ['published' => 'boolean', 'cast_flag' => 'bool'];\n    protected $hidden = ['secret_flag'];",
    );
    std::fs::write(file, source).unwrap();
    let policy = opts.app_dir.join("app/Policies/PostPolicy.php");
    let source = std::fs::read_to_string(&policy).unwrap().replace(
        "return $post->published;",
        "if ($user->id === 1) { return true; } return $post->published;",
    );
    std::fs::write(policy, source).unwrap();

    // The fixture's dynamic command could make a hidden attribute visible.
    // Compare it with a copy in which every visibility change can be ruled out.
    let command = opts.app_dir.join("app/Console/Commands/LoadDefinition.php");
    let dynamic_command = std::fs::read_to_string(&command).unwrap();
    let static_command = dynamic_command.replace("call_user_func($definition['label'])", "'label'");
    assert_ne!(dynamic_command, static_command);
    for (shared, dynamic) in [(true, false), (false, false), (false, true)] {
        std::fs::write(
            &command,
            if dynamic {
                &dynamic_command
            } else {
                &static_command
            },
        )
        .unwrap();
        let (mut facts, mut db) = cognate_gen::load(&opts).unwrap();
        let model = facts
            .models
            .iter_mut()
            .find(|m| m.table == "posts")
            .unwrap();
        let table = db.tables.iter_mut().find(|t| t.name == "posts").unwrap();
        let column = table
            .columns
            .iter()
            .find(|c| c.name == "published")
            .unwrap()
            .clone();
        let attribute = model
            .attributes
            .iter()
            .find(|a| a.name == "published")
            .unwrap()
            .clone();
        assert_eq!(column.ty, "tinyint(1)");
        for (name, cast, hidden) in [
            ("raw_flag", None, false),
            ("cast_flag", Some("bool"), false),
            ("secret_flag", None, true),
        ] {
            table.columns.push(cognate_gen::schema::Column {
                name: name.into(),
                nullable: true,
                default: None,
                ..column.clone()
            });
            model.attributes.push(cognate_gen::facts::PhpAttribute {
                name: name.into(),
                cast: cast.map(str::to_owned),
                hidden,
                ..attribute.clone()
            });
        }
        let generated = if shared {
            let analysis = cognate_gen::analyze(&opts, facts, db).unwrap();
            cognate_gen::render(analysis, &cognate_gen::target::default_target())
        } else {
            cognate_gen::generate_with(&opts, facts, db).unwrap()
        };
        let out: BTreeMap<_, _> = generated
            .files
            .into_iter()
            .map(|f| (f.path, f.contents))
            .collect();
        let code = &out["src/models/post.rs"];
        let expected = if shared {
            [
                ("published", "bool"),
                ("raw_flag", "Option<i64>"),
                ("cast_flag", "Option<bool>"),
                ("secret_flag", "Option<i64>"),
            ]
        } else {
            let policy = out
                .iter()
                .find_map(|(path, code)| {
                    (path.starts_with("src/policies/") && code.contains("pub struct PostPolicy;"))
                        .then_some(code)
                })
                .unwrap();
            assert!(policy.contains("-> laravel::Result<bool>"));
            assert!(policy.contains("return Ok(true);"));
            assert!(policy.contains("crate::php::tiny_read("));
            assert!(!policy.contains("Err(_) => return false"));
            let unit = generated
                .report
                .units
                .iter()
                .find(|u| u.id == "policy:App\\Policies\\PostPolicy")
                .unwrap();
            assert_eq!(unit.status, Status::Partial);
            assert!(
                unit.gaps
                    .iter()
                    .any(|gap| gap.evidence.contains("Post::published"))
            );
            assert!(
                handler_fn(&out, "PostController", "index")
                    .unwrap()
                    .contains("crate::php::sqlite_tiny(true)")
            );
            [
                ("published", "crate::php::SqliteTiny<bool>"),
                ("raw_flag", "Option<crate::php::SqliteTiny<i64>>"),
                ("cast_flag", "Option<crate::php::SqliteTiny<bool>>"),
                ("secret_flag", "Option<crate::php::SqliteTiny<i64>>"),
            ]
        };
        for (field, ty) in expected {
            assert!(code.contains(&format!("pub {field}: {ty},")), "{field}");
            assert_eq!(json_skips(code, field), field == "secret_flag", "{field}");
        }
        // Collection, model JSON, key access, count and exists must all remain available.
        for method in ["index", "show", "first", "stats"] {
            let id = format!("handler:App\\Http\\Controllers\\PostController@{method}");
            let unit = generated.report.units.iter().find(|u| u.id == id).unwrap();
            if !shared && matches!(method, "index" | "show") {
                assert_eq!(unit.status, Status::Partial, "{id}");
                for field in ["published", "raw_flag", "cast_flag"] {
                    assert!(
                        unit.gaps
                            .iter()
                            .any(|gap| gap.evidence.contains(&format!("posts.{field}"))),
                        "{id}: {field}"
                    );
                }
                let uri = if method == "index" {
                    "posts"
                } else {
                    "posts/{post}"
                };
                let route = generated
                    .report
                    .units
                    .iter()
                    .find(|u| u.id == format!("route:GET|HEAD {uri}"))
                    .unwrap();
                assert_eq!(route.status, Status::Partial, "{uri}");
                assert_eq!(route.details["body"], "translated", "{uri}");
                assert_eq!(route.gaps, unit.gaps, "{uri}");
                let hidden = unit
                    .gaps
                    .iter()
                    .find(|gap| gap.evidence.contains("posts.secret_flag"));
                assert_eq!(hidden.is_some(), dynamic, "{id} {:#?}", unit.gaps);
                if let Some(gap) = hidden {
                    assert!(gap.evidence.contains("LoadDefinition.php"), "{gap:?}");
                }
            } else {
                assert_eq!(unit.status, Status::Generated, "{id}");
                assert!(unit.gaps.is_empty(), "{id}");
            }
            let body = handler_fn(&out, "PostController", method).unwrap();
            assert!(!body.contains("crate::php::not_translated("), "{id}");
        }
    }
}

/// A numeric field affects the JSON that exposes it, including a loaded relation.
/// Exercise both the analysis shared with Go and the Rust generation entry point.
#[test]
fn sqlite_numeric_json_checks_only_visible_fields() {
    use cognate_gen::facts::PhpAttribute;
    use cognate_gen::report::Status;
    use cognate_gen::schema::Column;

    const GAP: &str = "JSON of a model with a SQLite numeric column";
    let fields = [
        ("raw_value", "numeric(24,2)", None),
        ("amount", "numeric(24,2)", Some("decimal:2")),
        ("secret_amount", "numeric(24,2)", Some("decimal:2")),
        ("password", "varchar", Some("hashed")),
    ];
    let cases = [
        ("one", "Book::findOrFail(1)", true),
        ("many", "Book::query()->get()", true),
        ("loaded", "Shelf::query()->with('books')->get()", true),
        ("plain", "Shelf::query()->get()", false),
        ("key", "['id' => Book::findOrFail(1)->id]", false),
        ("total", "['count' => Book::count()]", false),
        ("present", "['exists' => Book::exists()]", false),
    ];
    let mut opts = options("coll-app");
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    copy_tree(&opts.app_dir, &app);
    opts.app_dir = app;
    opts.decisions = None;
    let file = opts.app_dir.join("app/Models/Book.php");
    let book = std::fs::read_to_string(&file).unwrap().replace(
        "'price' => 'integer'",
        "'price' => 'integer', 'amount' => 'decimal:2', 'secret_amount' => 'decimal:2', 'password' => 'hashed'",
    );
    let controller = "app/Http/Controllers/NumericController.php";
    let mut php = String::from(
        "<?php\nnamespace App\\Http\\Controllers;\nuse App\\Models\\Book;\n\
         use App\\Models\\Shelf;\nclass NumericController {\n",
    );
    for (method, expr, _) in cases {
        php.push_str(&format!(
            "public function {method}() {{ return {expr}; }}\n"
        ));
    }
    php.push_str("}\n");
    std::fs::write(opts.app_dir.join(controller), php).unwrap();

    for visible in [Some("raw_value"), Some("amount"), None] {
        let hidden = fields
            .iter()
            .filter(|(name, _, _)| Some(*name) != visible)
            .map(|(name, _, _)| format!("'{name}'"))
            .collect::<Vec<_>>()
            .join(", ");
        let source = book.replace(
            "protected $guarded = [];",
            &format!("protected $guarded = [];\n    protected $hidden = [{hidden}];"),
        );
        std::fs::write(&file, source).unwrap();
        for shared in [true, false] {
            let (mut facts, mut db) = cognate_gen::load(&opts).unwrap();
            let mut route = facts.routes[0].clone();
            facts.routes.clear();
            for (i, (method, _, _)) in cases.into_iter().enumerate() {
                route.uri = format!("api/probe/{method}");
                route.action = format!("App\\Http\\Controllers\\NumericController@{method}");
                route.path = Some(format!("{controller}:{}", i + 6));
                route.order = Some(i);
                facts.routes.push(route.clone());
            }
            let model = facts
                .models
                .iter_mut()
                .find(|m| m.table == "books")
                .unwrap();
            let table = db.tables.iter_mut().find(|t| t.name == "books").unwrap();
            for (name, ty, cast) in fields {
                table.columns.push(Column {
                    name: name.into(),
                    ty: ty.into(),
                    nullable: true,
                    default: None,
                    auto_increment: false,
                    generated: false,
                    user_defined: false,
                });
                model.attributes.push(PhpAttribute {
                    name: name.into(),
                    cast: cast.map(str::to_owned),
                    hidden: Some(name) != visible,
                    appended: false,
                    fillable: true,
                    column: true,
                });
            }
            let generated = if shared {
                let analysis = cognate_gen::analyze(&opts, facts, db).unwrap();
                cognate_gen::render(analysis, &cognate_gen::target::default_target())
            } else {
                cognate_gen::generate_with(&opts, facts, db).unwrap()
            };
            let out: BTreeMap<_, _> = generated
                .files
                .into_iter()
                .map(|f| (f.path, f.contents))
                .collect();
            let code = &out["src/models/book.rs"];
            for (name, _, _) in fields {
                let ty = if name == "password" {
                    "PasswordHash"
                } else {
                    "crate::php::SqliteNumeric"
                };
                let field = format!("    pub {name}: Option<{ty}>,");
                assert!(code.contains(&field), "{name}");
                assert_eq!(
                    code.contains(&format!("#[serde(skip)]\n{field}")),
                    Some(name) != visible,
                    "{name}"
                );
            }
            for (method, _, shows_book) in cases {
                let id = format!("handler:App\\Http\\Controllers\\NumericController@{method}");
                let unit = generated.report.units.iter().find(|u| u.id == id).unwrap();
                let body = handler_fn(&out, "NumericController", method).unwrap();
                let context = format!("shared={shared}, visible={visible:?}, method={method}");
                let exposed = visible.filter(|_| shows_book);
                assert_eq!(
                    body.contains("crate::php::not_translated("),
                    exposed.is_some(),
                    "{context}"
                );
                if let Some(column) = exposed {
                    assert_eq!(unit.status, Status::Partial, "{context}");
                    let gap = unit
                        .gaps
                        .iter()
                        .find(|g| g.construct == GAP)
                        .unwrap_or_else(|| panic!("{context}: {:?}", unit.gaps));
                    assert!(
                        gap.evidence.contains(&format!("books.{column}")),
                        "{context}"
                    );
                    for (name, _, _) in fields {
                        if name != column {
                            assert!(
                                !gap.evidence.contains(&format!("books.{name}")),
                                "{context}"
                            );
                        }
                    }
                } else {
                    assert_eq!(unit.status, Status::Generated, "{context}");
                    assert!(unit.gaps.is_empty(), "{context}");
                }
            }
        }
    }
}

/// COUNT and EXISTS read scalars. They can filter on independent columns of
/// a model whose numeric cast prevents a row from being loaded or written.
#[test]
fn a_numeric_cast_allows_only_aggregates_that_do_not_use_the_cast() {
    const CONTROLLER: &str = "PlumbController";
    let mut opts = options("tenant-app");
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    copy_tree(&opts.app_dir, &app);
    opts.app_dir = app;
    let file = opts
        .app_dir
        .join("app/Http/Controllers/PlumbController.php");
    let source = std::fs::read_to_string(&file).unwrap();
    let original = [
        "return Plumb::findOrFail($id);",
        "return ['v' => Plumb::findOrFail($id)->depth];",
    ];
    for line in original {
        assert_eq!(source.matches(line).count(), 1, "{line}");
    }

    // Reuse both collected routes. Each pair is a fresh controller body.
    for (show, depth, allowed) in [
        ("Plumb::count()", "Plumb::exists()", true),
        (
            "Plumb::query()->where('id', $id)->count()",
            "Plumb::where('id', $id)->exists()",
            true,
        ),
        (
            "Plumb::where('weight', 1.5)->count()",
            "Plumb::query()->where('id', $id)->where('weight', 1.5)->exists()",
            true,
        ),
        (
            "Plumb::query()->where('depth', 1.5)->count()",
            "Plumb::where('depth', 1.5)->exists()",
            false,
        ),
        ("Plumb::create(['depth' => 1.5])", "Plumb::find($id)", false),
        ("Plumb::query()->first()", "Plumb::query()->get()", false),
        (
            "Plumb::query()->pluck('id')",
            "Plumb::query()->pluck('depth')",
            false,
        ),
    ] {
        let mut php = source.clone();
        for (line, call) in original.into_iter().zip([show, depth]) {
            let body = if allowed {
                format!("return ['v' => {call}];")
            } else if call.starts_with("Plumb::create(") {
                format!("{call}; return ['made' => true];")
            } else {
                format!("return {call};")
            };
            php = php.replacen(line, &body, 1);
        }
        std::fs::write(&file, php).unwrap();
        let (facts, mut db) = cognate_gen::load(&opts).unwrap();
        let table = db.tables.iter_mut().find(|t| t.name == "plumbs").unwrap();
        let mut weight = table
            .columns
            .iter()
            .find(|c| c.name == "depth")
            .unwrap()
            .clone();
        weight.name = "weight".to_owned();
        weight.ty = "double precision".to_owned();
        table.columns.push(weight);

        let generated = cognate_gen::generate_with(&opts, facts, db).unwrap();
        let report = serde_json::to_value(&generated.report).unwrap();
        let out: BTreeMap<_, _> = generated
            .files
            .into_iter()
            .map(|f| (f.path, f.contents))
            .collect();
        for (method, call, end) in [
            ("show", show, ".count().await?"),
            ("depth", depth, ".exists().await?"),
        ] {
            let body = handler_fn(&out, CONTROLLER, method).unwrap();
            if allowed {
                let gaps = cast_path_rows(&report, &[(CONTROLLER, method, "exact", &[])]);
                assert!(gaps.is_empty(), "{call}: {gaps:?}");
                assert!(
                    body.contains("Plumb::query()") && body.contains(end),
                    "{call}: {body}"
                );
                if call.contains("'id'") {
                    assert!(body.contains("Plumb::id"), "{call}: {body}");
                }
                if call.contains("'weight'") {
                    assert!(body.contains("Plumb::weight"), "{call}: {body}");
                    assert!(
                        body.contains("crate::php::db_float_param("),
                        "{call}: {body}"
                    );
                }
            } else {
                let gaps = cast_path_rows(
                    &report,
                    &[(
                        CONTROLLER,
                        method,
                        "501",
                        &[FLOAT_NUMERIC_CAST_GAP, "`plumbs.depth`"],
                    )],
                );
                assert!(gaps.is_empty(), "{call}: {gaps:?}");
                assert!(
                    body.contains("crate::php::not_translated("),
                    "{call}: {body}"
                );
            }
        }
    }
}

/// Whether `text` calls `name` (`Json(`) as a name of its own, not as the end of a longer one
/// (`ToJson(`, `isJson(`).
fn calls_name(text: &str, name: &str) -> bool {
    text.match_indices(name).any(|(at, _)| {
        text[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_alphanumeric() || c == '_'))
    })
}

#[test]
fn json_depth_is_checked_before_applying_the_status() {
    let out = outputs("flow-app");
    let handler = &out["src/http/handlers/admit_controller.rs"];
    for call in [
        ".checked()?.into_response()",
        ".checked()?.with_status(201)",
    ] {
        assert!(handler.contains(call), "missing {call}");
    }
}

/// Every answer's JSON goes through one writer, `crate::php::Json`, whose numbers are PHP's
/// (`php_rt::float_repr`: json_encode with serialize_precision -1, where serde's own writer
/// differs on 21 of 41 doubles) and which answers 501 for a NAN or INF, where PHP's json_encode
/// throws: every generated file that answers `Json(..)` imports it over the prelude's.
#[test]
fn every_json_answer_goes_through_phps_float_writer() {
    let mut bad = Vec::new();
    let mut files = 0;
    for fixture in FIXTURES {
        let out = outputs(fixture);
        for (path, text) in &out {
            if !path.ends_with(".rs") || path == "src/php.rs" || !calls_name(text, "Json(") {
                continue;
            }
            files += 1;
            if !text.contains("use crate::php::Json;") {
                bad.push(format!(
                    "{fixture}/{path}: `Json(..)` without `use crate::php::Json;`"
                ));
            }
        }
        let php = &out["src/php.rs"];
        for (what, words) in [
            ("the writer", "pub struct Json"),
            ("its NAN/INF 501", FLOAT_JSON_GAP),
            ("the numeric NaN/Infinity 501", FLOAT_NUMERIC_TEXT_GAP),
            ("the SQLite NAN/INF 501", FLOAT_SQLITE_GAP),
            ("the view NAN/INF 501", FLOAT_VIEW_GAP),
            ("the DB parameter writer", "pub fn float_param("),
            (
                "the SQLite DB parameter writer",
                "pub fn sqlite_float_param(",
            ),
        ] {
            if !php.contains(words) {
                bad.push(format!("{fixture}/src/php.rs: no {what} ({words:?})"));
            }
        }
    }
    assert!(files > 0);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The text and DB-parameter writers on every route of `FLOAT_WRITER_PATHS`, the 501s of
/// `FLOAT_GAP_PATHS`, and translate-app's health page, whose milliseconds are PHP's text of
/// `round()` (`float_text`, not Rust's `{:.0}`, which rounds half to even).
#[test]
fn every_float_reaches_text_and_the_database_through_phps_writer() {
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
            if calls_name(&body, w) || (!w.ends_with('(') && body.contains(w)) {
                bad.push(format!("{fixture} {controller}@{method}: {w:?}"));
            }
        }
    }
    for (fixture, writer) in [
        ("tenant-app", "float_param"),
        ("errors-app", "sqlite_float_param"),
    ] {
        let php = &by_fixture[fixture]["src/php.rs"];
        let alias = format!("pub use self::{writer} as db_float_param;");
        if !php.contains(&alias) || php.matches(" as db_float_param;").count() != 1 {
            bad.push(format!("{fixture}: expected {alias}"));
        }
    }
    let tenant = by_fixture
        .entry("tenant-app")
        .or_insert_with(|| outputs("tenant-app"));
    let report: serde_json::Value = serde_json::from_str(&tenant["cognate/report.json"]).unwrap();
    bad.extend(cast_path_rows(&report, FLOAT_GAP_PATHS));
    let health = &outputs("translate-app")["src/http/handlers/health.rs"];
    if health.contains("format!(\"{:.0}\"") || !health.contains("float_text(") {
        bad.push("translate-app health.rs: the milliseconds aren't `float_text`".to_owned());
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
fn a_builder_use_on_a_postgres_real_column_stays_501_until_it_has_the_real_column_rule() {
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
    let generated = cognate_gen::generate(&opts).expect("generate");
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
            .is_some_and(|b| b.contains("Err(crate::php::not_translated("));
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

/// SQLite stores Eloquent's midnight text in DATE columns. A guard on other
/// cells is needed only for a serialization that can expose the cast.
#[test]
fn sqlite_date_json_reports_only_exposed_casts() {
    use cognate_gen::facts::PhpAttribute;
    use cognate_gen::report::Status;
    use cognate_gen::schema::Column;

    let cases = [
        ("one", "Book::findOrFail(1)", true),
        ("many", "Book::query()->get()", true),
        ("loaded", "Shelf::query()->with('books')->get()", true),
        ("pluck", "Book::query()->pluck('observed_on')", true),
        ("fields", "Book::query()->get(['observed_on'])", true),
        ("ids", "Book::query()->get(['id'])", false),
        ("plain", "Shelf::query()->get()", false),
        ("key", "['id' => Book::findOrFail(1)->id]", false),
        ("total", "['count' => Book::count()]", false),
        ("present", "['exists' => Book::exists()]", false),
    ];
    let mut opts = options("coll-app");
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    copy_tree(&opts.app_dir, &app);
    opts.app_dir = app;
    opts.decisions = None;
    let model_path = opts.app_dir.join("app/Models/Book.php");
    let source = std::fs::read_to_string(&model_path)
        .unwrap()
        .replace(
            "'price' => 'integer'",
            "'price' => 'integer', 'observed_on' => 'date', 'secret_on' => 'immutable_date'",
        )
        .replace(
            "protected $guarded = [];",
            "protected $guarded = [];\n    protected $hidden = ['secret_on'];",
        );
    std::fs::write(model_path, source).unwrap();
    let controller = "app/Http/Controllers/DateCellController.php";
    let mut php = String::from(
        "<?php\nnamespace App\\Http\\Controllers;\nuse App\\Models\\Book;\n\
         use App\\Models\\Shelf;\nclass DateCellController {\n",
    );
    for (method, expr, _) in cases {
        php.push_str(&format!(
            "public function {method}() {{ return {expr}; }}\n"
        ));
    }
    php.push_str("}\n");
    std::fs::write(opts.app_dir.join(controller), php).unwrap();
    for rust in [false, true] {
        let (mut facts, mut db) = cognate_gen::load(&opts).unwrap();
        let mut route = facts.routes[0].clone();
        facts.routes.clear();
        for (i, (method, _, _)) in cases.into_iter().enumerate() {
            route.uri = format!("api/dates/{method}");
            route.action = format!("App\\Http\\Controllers\\DateCellController@{method}");
            route.path = Some(format!("{controller}:{}", i + 6));
            route.order = Some(i);
            facts.routes.push(route.clone());
        }
        let model = facts
            .models
            .iter_mut()
            .find(|m| m.table == "books")
            .unwrap();
        let table = db.tables.iter_mut().find(|t| t.name == "books").unwrap();
        for (name, cast) in [("observed_on", "date"), ("secret_on", "immutable_date")] {
            table.columns.push(Column {
                name: name.into(),
                ty: "date".into(),
                nullable: true,
                default: None,
                auto_increment: false,
                generated: false,
                user_defined: false,
            });
            model.attributes.push(PhpAttribute {
                name: name.into(),
                cast: Some(cast.into()),
                hidden: name == "secret_on",
                appended: false,
                fillable: true,
                column: true,
            });
        }
        let generated = if rust {
            cognate_gen::generate_with(&opts, facts, db).unwrap()
        } else {
            let analysis = cognate_gen::analyze(&opts, facts, db).unwrap();
            cognate_gen::render(analysis, &cognate_gen::target::default_target())
        };
        let out: BTreeMap<_, _> = generated
            .files
            .into_iter()
            .map(|f| (f.path, f.contents))
            .collect();
        let code = &out["src/models/book.rs"];
        assert!(code.contains("pub observed_on: Option<crate::php::SqliteDate>"));
        assert!(code.contains("#[serde(skip)]\n    pub secret_on: Option<crate::php::SqliteDate>"));
        assert!(out["src/php.rs"].contains("pub type DateColumn = SqliteDate;"));
        for (method, _, visible) in cases {
            let id = format!("handler:App\\Http\\Controllers\\DateCellController@{method}");
            let unit = generated.report.units.iter().find(|u| u.id == id).unwrap();
            let body = handler_fn(&out, "DateCellController", method).unwrap();
            assert!(!body.contains("crate::php::not_translated("), "{method}");
            if rust && visible {
                assert_eq!(unit.status, Status::Partial, "{method}");
                let gap = unit
                    .gaps
                    .iter()
                    .find(|g| g.construct == "SQLite date cast outside the supported JSON forms")
                    .unwrap_or_else(|| panic!("{method}: {:?}", unit.gaps));
                assert!(gap.evidence.contains("books.observed_on"));
                assert!(!gap.evidence.contains("books.secret_on"));
                let route = generated
                    .report
                    .units
                    .iter()
                    .find(|u| {
                        u.id.starts_with("route:")
                            && u.id.ends_with(&format!(" api/dates/{method}"))
                    })
                    .unwrap();
                assert_eq!(route.status, Status::Partial, "{method}");
                assert_eq!(route.details["body"], "translated", "{method}");
                assert!(route.gaps.contains(gap), "{method}");
            } else {
                assert_eq!(unit.status, Status::Generated, "{method}: {:?}", unit.gaps);
                assert!(unit.gaps.is_empty(), "{method}");
            }
        }
    }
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
        let generated = cognate_gen::generate(&opts).expect("generate");
        let report = serde_json::to_string(&generated.report).unwrap();
        wrong.extend(model_events::wrong(&row, &report));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Facts without `laravel.events` don't say who listens to `OrderShipped`: tx-app's
/// `OrderController@ship`, translated with them, answers 501.
#[test]
fn a_dispatched_event_answers_501_when_the_facts_have_no_listeners() {
    let ship = |without: bool| {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = options("tx-app");
        let mut facts: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&opts.php_facts).unwrap()).unwrap();
        if without {
            facts["laravel"].as_object_mut().unwrap().remove("events");
        }
        opts.php_facts = dir.path().join("php-facts.json");
        std::fs::write(&opts.php_facts, facts.to_string()).unwrap();
        let generated = cognate_gen::generate(&opts).expect("generate");
        let report = serde_json::to_value(&generated.report).unwrap();
        let unit = report["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == "handler:App\\Http\\Controllers\\OrderController@ship")
            .expect("the handler's unit")
            .clone();
        (unit["status"].clone(), report.to_string())
    };
    assert_eq!(ship(false).0, "generated");
    let (status, report) = ship(true);
    assert_ne!(status, "generated");
    assert!(
        report.contains("event `OrderShipped` dispatched"),
        "{report}"
    );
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
        let generated = cognate_gen::generate(&opts).unwrap();
        case.check(
            &generated,
            "src/http/handlers/post_controller.rs",
            "the handler answers `501 Not Implemented`",
            "Post::",
        );
    }
}

/// A broken file that isn't the running app's code (a test, a package) changes nothing.
#[test]
fn a_broken_file_outside_the_running_app_changes_nothing() {
    let mut opts = options("translate-app");
    let expected = cognate_gen::generate(&opts).unwrap();
    let dir = tempfile::tempdir().unwrap();
    opts.app_dir = unparsed_files::copy(&opts.app_dir, dir.path(), unparsed_files::write_unrelated);
    let generated = cognate_gen::generate(&opts).unwrap();
    let files = |g: &cognate_gen::Generated| -> BTreeMap<String, String> {
        let report = serde_json::to_string_pretty(&g.report).unwrap();
        g.files
            .iter()
            .map(|f| (f.path.clone(), f.contents.clone()))
            .chain([("the report".to_owned(), report)])
            .collect()
    };
    let (expected, got) = (files(&expected), files(&generated));
    let difference = unparsed_files::first_difference(&expected, &got);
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
        cognate_gen::generate(&opts).unwrap()
    };
    api_tokens::check(&generate, &opts.app_dir, &opts.php_facts, schema);
}

/// A model with local scopes stays in PHP when a global scope reaches it too.
#[test]
fn a_global_scope_keeps_a_models_local_scopes_in_php() {
    let opts = options("routes-app");
    let generate = |app: &std::path::Path, facts: &std::path::Path| {
        let mut opts = options("routes-app");
        (opts.app_dir, opts.php_facts) = (app.to_owned(), facts.to_owned());
        cognate_gen::generate(&opts).unwrap()
    };
    scope_guard::check(
        &generate,
        &opts.app_dir,
        &opts.php_facts,
        "src/models/parcel.rs",
    );
}

/// An API resource shows an enum column as its case's value.
#[test]
fn an_api_resource_shows_an_enums_value() {
    let opts = options("routes-app");
    let generate = |app: &std::path::Path, facts: &std::path::Path| {
        let mut opts = options("routes-app");
        (opts.app_dir, opts.php_facts) = (app.to_owned(), facts.to_owned());
        cognate_gen::generate(&opts).unwrap()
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
        cognate_gen::generate(&opts).unwrap()
    };
    framework_routes::check(&generate, &opts.app_dir, &opts.php_facts, "src/bridge.rs");
}

/// The logged-in user, `Auth::attempt()`, `login()` and `logout()` are the framework's own where the
/// app keeps the session, and named in the report where they can't be.
#[test]
fn a_handler_reads_the_user_and_logs_in_and_out() {
    let opts = options("diff-app");
    let generate = |app: &std::path::Path, facts: &std::path::Path| {
        let mut opts = options("diff-app");
        (opts.app_dir, opts.php_facts) = (app.to_owned(), facts.to_owned());
        cognate_gen::generate(&opts).unwrap()
    };
    login::check(&generate, &opts.app_dir, &opts.php_facts);
}

/// A macro PHP runs in place of a method, or JSON keys Eloquent doesn't change to snake case.
#[test]
fn what_a_provider_changes_isnt_translated_without_it() {
    let opts = options("diff-app");
    let generate = |app: &std::path::Path, facts: &std::path::Path| {
        let mut opts = options("diff-app");
        (opts.app_dir, opts.php_facts) = (app.to_owned(), facts.to_owned());
        cognate_gen::generate(&opts).unwrap()
    };
    silent_settings::check(&generate, &opts.app_dir, &opts.php_facts);
    silent_settings::signature(&generate, &opts.app_dir, &opts.php_facts);
}

/// `hasFile()` and `store()` of a file the handler validates.
#[test]
fn a_validated_file_is_stored_on_a_local_disk() {
    let opts = options("diff-app");
    let generate = |app: &std::path::Path, facts: &std::path::Path| {
        let mut opts = options("diff-app");
        (opts.app_dir, opts.php_facts) = (app.to_owned(), facts.to_owned());
        cognate_gen::generate(&opts).unwrap()
    };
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
        cognate_gen::generate(&opts).unwrap()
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
        cognate_gen::generate(&opts).unwrap()
    };
    form_requests::check(&generate, &opts.app_dir, &opts.php_facts);
}

#[test]
fn a_model_s_json_has_its_relations_in_load_order() {
    let opts = options("routes-app");
    let generate = |app: &std::path::Path, facts: &std::path::Path| {
        let mut opts = options("routes-app");
        (opts.app_dir, opts.php_facts) = (app.to_owned(), facts.to_owned());
        cognate_gen::generate(&opts).unwrap()
    };
    load_order::check(&generate, &opts.app_dir, &opts.php_facts);
}

#[test]
fn a_load_with_a_condition_answers_as_php_or_not_at_all() {
    let opts = options("routes-app");
    let generate = |app: &std::path::Path, facts: &std::path::Path| {
        let mut opts = options("routes-app");
        (opts.app_dir, opts.php_facts) = (app.to_owned(), facts.to_owned());
        cognate_gen::generate(&opts).unwrap()
    };
    load_shapes::check(&generate, &opts.app_dir, &opts.php_facts);
}

/// Generates tx-app from the facts as they are and as each case changes them, and checks the two.
fn check_middleware(
    cases: &[route_middleware::Case],
    also: fn(&route_middleware::Case, &cognate_gen::Generated),
) {
    let generate = |opts: &Options| cognate_gen::generate(opts).unwrap();
    let target = route_middleware::Target {
        routes: "src/routes/api.rs",
        line: "route.get(\"/orders/queue\"",
        refuses: |r| r.contains(".middleware(middleware::") && !r.contains("EnsureRole(&["),
        applies: |role| format!("middleware::ensure_role::EnsureRole(&[\"{role}\"])"),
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
        |opts| cognate_gen::generate(opts).unwrap(),
        "src/routes/web.rs",
        ".middleware(middleware::",
    );
}

/// What PHP runs before the `web` group's own middleware starts the generated `web` group.
#[test]
fn a_middleware_before_the_web_group_starts_it() {
    let opts = options("tx-app");
    let generate = |app: &std::path::Path, facts: &std::path::Path| {
        let mut opts = options("tx-app");
        (opts.app_dir, opts.php_facts) = (app.to_owned(), facts.to_owned());
        cognate_gen::generate(&opts).unwrap()
    };
    route_middleware::WebFirst {
        generate: &generate,
        routes: "src/routes/web.rs",
        group: "src/app.rs",
        line: "route.get(\"/api/orders/queue\"",
        prepended: "web.prepend(crate::http::middleware::ensure_role::EnsureRole(&[\"manager\"]));",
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
        cognate_gen::generate(&opts).unwrap()
    };
    route_middleware::BindsFirst {
        generate: &generate,
        routes: "src/routes/api.rs",
        line: "route.get(\"/orders/{order}/parent\"",
        bind: "middleware::bind_order::bind_order",
        role: "middleware::ensure_role::EnsureRole(&[\"manager\"])",
        file: "src/http/middleware/bind_order.rs",
        lookup: [
            "request.route(\"order\")",
            "None => return Err(crate::errors::Exception::model_not_found(",
        ],
    }
    .check(&opts.app_dir, &opts.php_facts);
}

/// A package's global middleware whose source was read is left out and reported, and Filament's
/// has its check on the `web` routes; with another source every route answers 501.
#[test]
fn a_read_package_middleware_is_left_out_and_another_version_refused() {
    let target = package_middleware::Target {
        files: &["src/inertia.rs", "src/lib.rs"],
        web_files: &["src/filament_notifications.rs"],
        registers: "src/app.rs",
        lines: [
            "middleware.append(crate::inertia::get_on_redirect);",
            "web.prepend(crate::filament_notifications::livewire_answers);",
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
                cognate_gen::generate(&opts).unwrap()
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
        cognate_gen::generate(&opts).unwrap()
    });
}

#[test]
fn installed_package_versions_guard_model_queries() {
    let opts = options("tenant-app");
    package_middleware::check_versions(&opts.app_dir, &opts.php_facts, &|app, facts| {
        let mut opts = options("tenant-app");
        (opts.app_dir, opts.php_facts) = (app, facts);
        cognate_gen::generate(&opts).unwrap()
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
        cognate_gen::generate(&opts).unwrap()
    });
}

/// A job sent in a transaction is part of it, or isn't, by the connection its table is on.
#[test]
fn a_job_in_a_transaction_needs_the_connection_of_its_table() {
    let app = options("tx-app").app_dir;
    queue_drivers::check_inside(&app, &|app| {
        let mut opts = options("tx-app");
        opts.app_dir = app;
        cognate_gen::generate(&opts).unwrap()
    });
}

/// The app's `database` queue has tables of its own, beside PHP's, and a handler that may send a
/// job asks for them before its first statement.
#[test]
fn a_database_queue_has_its_own_tables() {
    let got = cognate_gen::generate(&options("tx-app")).unwrap();
    let file = |path: &str| {
        let file = got.files.iter().find(|f| f.path == path);
        file.unwrap_or_else(|| panic!("no {path}")).contents.clone()
    };
    assert!(file("src/app.rs").contains(
        "crate::queue_tables::configure(config, env.get::<String>(\"COGNATE_QUEUE_PREFIX\"), true);"
    ));
    assert!(
        file("database/migrations/0001_01_01_000001_cognate_queue_tables.rs")
            .contains("crate::queue_tables::create(tx).await")
    );
    // Generated again from a database that has them: they are no table of PHP's.
    let base = "database/migrations/0001_01_01_000000_cognate_base_schema.rs";
    let mut opts = options("tx-app");
    let cognate_gen::SchemaSource::File(path) = &opts.schema else {
        panic!("the fixture's schema is a file");
    };
    let mut schema: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let column =
        |name: &str| serde_json::json!({"name": name, "type": "varchar", "nullable": false});
    let table = |name: &str, columns: &[&str]| {
        serde_json::json!({
            "name": name,
            "columns": columns.iter().map(|c| column(c)).collect::<Vec<_>>(),
            "primary_key": [], "indexes": [], "foreign_keys": [],
        })
    };
    let tables = schema["tables"].as_array_mut().unwrap();
    tables.push(table("own_jobs", &["id", "payload"]));
    tables.push(table(
        "own_job_batch_jobs",
        &["batch_id", "job_id", "status"],
    ));
    tables.push(table("other_jobs", &["id"]));
    for name in [
        "cognate_sessions",
        "cognate_go_cache",
        "cognate_cache_locks",
    ] {
        tables.push(own_store(name));
    }
    let saved = tempfile::tempdir().unwrap();
    let path = saved.path().join("schema.json");
    std::fs::write(&path, schema.to_string()).unwrap();
    opts.schema = cognate_gen::SchemaSource::File(path);
    let again = cognate_gen::generate(&opts).unwrap();
    let again = &again
        .files
        .iter()
        .find(|f| f.path == base)
        .unwrap()
        .contents;
    assert!(again.contains(".create(\"other_jobs\""));
    assert!(!again.contains(".create(\"own_"), "{again}");
    assert!(!again.contains(".create(\"cognate_"), "{again}");
    // Its cache has too, beside PHP's.
    assert!(
        file("database/migrations/0001_01_01_000002_cognate_cache_tables.rs")
            .contains("crate::own_stores::create_cache(tx).await")
    );
    let handlers = file("src/http/handlers/order_controller.rs");
    let bill = &handlers[handlers.find("pub async fn bill(").unwrap()..];
    let first = bill.lines().nth(1).unwrap();
    assert!(
        first.contains("crate::queueing::ready(&[")
            && first.contains("OrderController.php:43")
            && first.contains("inside: false"),
        "{first}"
    );
    // Through a function, in its transaction, which the row is part of.
    let store = &handlers[handlers.find("pub async fn store(").unwrap()..];
    let first = store.lines().nth(1).unwrap();
    assert!(
        first.contains("Checkout.php:18\", connection: None, after_commit: None, inside: false"),
        "{first}"
    );

    // An app that has no job has none of it.
    let got = cognate_gen::generate(&options("routes-app")).unwrap();
    assert!(!got.files.iter().any(|f| f.path.contains("queue")));
}

/// A table the generated apps make for their sessions or cache, as SQLite describes it.
fn own_store(name: &str) -> serde_json::Value {
    let columns: &[(&str, &str, bool)] = if name.ends_with("sessions") {
        &[
            ("id", "varchar", false),
            ("user_id", "integer", true),
            ("ip_address", "varchar", true),
            ("user_agent", "text", true),
            ("payload", "text", false),
            ("last_activity", "datetime", false),
        ]
    } else if name.ends_with("locks") {
        &[
            ("key", "varchar", false),
            ("owner", "varchar", false),
            ("expiration", "datetime", false),
        ]
    } else {
        &[
            ("key", "varchar", false),
            ("value", "text", false),
            ("expiration", "datetime", false),
        ]
    };
    let columns: Vec<_> = columns
        .iter()
        .map(|(name, ty, nullable)| serde_json::json!({"name": name, "type": ty, "nullable": nullable}))
        .collect();
    serde_json::json!({
        "name": name, "columns": columns, "primary_key": [], "indexes": [], "foreign_keys": [],
    })
}

/// `DB_CACHE_TABLE=cognate_cache` in PHP: its times are integers, the generated app's aren't. Left out of the
/// base schema it would be missing on a new database, and `migrate` can't make the app's own beside it.
#[test]
fn a_table_of_phps_with_the_name_of_the_apps_own_stops_the_generator() {
    let mut opts = options("tx-app");
    let cognate_gen::SchemaSource::File(path) = &opts.schema else {
        panic!("the fixture's schema is a file");
    };
    let schema = std::fs::read_to_string(path).unwrap();
    let saved = tempfile::tempdir().unwrap();
    let column =
        |name: &str, ty: &str| serde_json::json!({"name": name, "type": ty, "nullable": false});
    let edited = |name: &str, edit: &dyn Fn(&mut Vec<serde_json::Value>)| {
        let mut table = own_store(name);
        edit(table["columns"].as_array_mut().unwrap());
        table
    };
    let tables = [
        // Laravel PHP's own shape.
        edited("cognate_cache", &|c| c[2] = column("expiration", "integer")),
        edited("cognate_go_cache_locks", &|c| {
            c[2] = column("expiration", "integer");
        }),
        edited("cognate_go_sessions", &|c| {
            c[5] = column("last_activity", "integer");
        }),
        // No integer, and not the app's either.
        edited("cognate_cache", &|c| {
            *c = vec![column("expiration", "text"), column("payload", "text")];
        }),
        edited("cognate_cache", &|c| c[2] = column("expiration", "text")),
        edited("cognate_go_cache", &|c| c.push(column("tag", "varchar"))),
        edited("cognate_cache_locks", &|c| {
            c.pop();
        }),
        edited("cognate_sessions", &|c| c[1]["nullable"] = false.into()),
    ];
    for (at, table) in tables.into_iter().enumerate() {
        let name = table["name"].as_str().unwrap().to_owned();
        let mut schema: serde_json::Value = serde_json::from_str(&schema).unwrap();
        schema["tables"].as_array_mut().unwrap().push(table);
        let path = saved.path().join(format!("{at}.json"));
        std::fs::write(&path, schema.to_string()).unwrap();
        opts.schema = cognate_gen::SchemaSource::File(path);
        let Err(error) = cognate_gen::generate(&opts) else {
            panic!("{at}: {name} is no table of the app's");
        };
        assert!(error.to_string().contains(&format!("`{name}`")), "{error}");
    }
}

/// The environment chooses the connection when `config/queue.php` reads it from there: the
/// generated code answers 501 on those drivers at run time, also on the connections Laravel 12
/// and 13 add to the app's own. Only a default that is one of them is in the report.
#[test]
fn a_deferred_queue_the_environment_chooses_fails_closed() {
    use cognate_gen::report::Status;

    let arm = |name: &str, driver: &str| {
        format!("        \"{name}\" => return Err(unsent(&name, \"{driver}\")),\n")
    };
    let run = |edits: &[(&str, &str, &str)], laravel: Option<&str>| {
        let mut opts = options("tx-app");
        let dir = tempfile::tempdir().unwrap();
        opts.app_dir = queue_drivers::edited(&opts.app_dir, dir.path(), edits);
        if let Some(version) = laravel {
            let text = std::fs::read_to_string(&opts.php_facts).unwrap();
            let mut facts: serde_json::Value = serde_json::from_str(&text).unwrap();
            facts["generator"]["laravel"] = version.into();
            opts.php_facts = dir.path().join("facts.json");
            std::fs::write(&opts.php_facts, facts.to_string()).unwrap();
        }
        let got = cognate_gen::generate(&opts).unwrap();
        let file = got.files.iter().find(|f| f.path == "src/queueing.rs");
        let queueing = match file {
            Some(file) => file.contents.clone(),
            None => panic!("{laravel:?} {edits:?}: {:?}", queue_drivers::bill(&got)),
        };
        (got, queueing)
    };
    let bill = |got: &cognate_gen::Generated| {
        let (status, gaps) = queue_drivers::bill(got);
        (status, serde_json::to_string(&gaps).unwrap())
    };

    let (got, queueing) = run(&[], None);
    assert_eq!(bill(&got).0, Status::Generated);
    for driver in ["deferred", "background", "failover"] {
        assert!(
            queueing.contains(&arm(driver, driver)),
            "{driver}: {queueing}"
        );
    }
    // Laravel 11 adds none: PHP throws there. No model is translated for it, so the job is sent
    // where none is read, and reads none itself.
    let sent = [
        (
            "app/Http/Controllers/OrderController.php",
            "        return response()->json(['connection' => config('queue.default')]);",
            "        IssueInvoice::dispatch(1);\n\n        return response()->json(['queued' => true]);",
        ),
        (
            "app/Jobs/IssueInvoice.php",
            "Invoice::query()->where('order_id', $this->orderId)->count()",
            "$this->orderId",
        ),
    ];
    let (_, queueing) = run(&sent, Some("11.57.2"));
    assert!(!queueing.contains("return Err(unsent("), "{queueing}");
    // The app's own connection, by its driver.
    let own = [(
        "config/queue.php",
        "'driver' => 'redis'",
        "'driver' => 'failover'",
    )];
    let (got, queueing) = run(&own, None);
    assert_eq!(bill(&got).0, Status::Generated);
    assert!(queueing.contains(&arm("redis", "failover")), "{queueing}");

    let default = [(
        "config/queue.php",
        "env('QUEUE_CONNECTION', 'database')",
        "env('QUEUE_CONNECTION', 'deferred')",
    )];
    let (got, _) = run(&default, None);
    let (status, gaps) = bill(&got);
    assert_eq!(status, Status::Partial);
    for part in [
        "job on the queue driver `deferred`",
        "unless `QUEUE_CONNECTION`",
    ] {
        assert!(gaps.contains(part), "{gaps}");
    }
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
    let generate = |opts: &Options| cognate_gen::generate(opts).unwrap();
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
    copy_app(&opts.app_dir, &app);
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

/// What an expression in a `try` block throws reaches its catches.
#[test]
fn a_try_block_catches_what_an_expression_in_it_throws() {
    let dir = tempfile::tempdir().unwrap();
    let generated = cognate_gen::generate(&a_cast_in_a_try_block(dir.path())).expect("generate");
    let handlers = file_of(&generated, "src/http/handlers/try_controller.rs").unwrap();
    let (_, database) = handlers.split_once("pub async fn database(").unwrap();
    let (block, catch) = database.split_once(".await\n    {").unwrap();
    assert!(block.contains("match async {"), "{block}");
    let cast = block.split_once("crate::php::input_integer(").unwrap().1;
    assert!(cast.lines().next().unwrap().ends_with("?;"), "{block}");
    assert!(
        catch.contains("cognate_caught.is(\"Throwable\")"),
        "{catch}"
    );
}

/// PHP's CORS headers come from the app's own middleware (`src/cors.rs`), with the app's settings
/// or, where they can't be applied, with why.
#[test]
fn every_app_answers_cors_itself() {
    for fixture in FIXTURES {
        let out = outputs(fixture);
        let app = &out["src/app.rs"];
        assert!(
            app.contains("middleware.remove::<laravel::http::middleware::HandleCors>();"),
            "{fixture}"
        );
        assert_eq!(
            app.contains("middleware.prepend(crate::cors::handle_cors);"),
            out.contains_key("src/cors.rs"),
            "{fixture}"
        );
    }
    let set = &outputs("routes-app")["src/cors.rs"];
    for line in [
        "    paths: &[\"harbour/*\"],\n",
        "    origins: Some(&[\"https://quay.example\", \"https://*.pier.example\"]),\n",
        "    credentials: true,\n    unknown: None,\n",
    ] {
        assert!(set.contains(line), "{line}");
    }

    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("granary-app");
    let mut facts: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&opts.php_facts).unwrap()).unwrap();
    facts["laravel"]["http_middleware"]["settings"]["cors"]["config"]["max_age"] =
        serde_json::json!(60);
    let path = dir.path().join("php-facts.json");
    std::fs::write(&path, facts.to_string()).unwrap();
    opts.php_facts = path;
    let generated = cognate_gen::generate(&opts).expect("generate");
    let unknown = file_of(&generated, "src/cors.rs").unwrap();
    assert!(
        unknown.contains("    paths: &[\"api/*\", \"sanctum/csrf-cookie\"],\n")
            && unknown
                .contains("    unknown: Some(\"`cors.max_age` isn't what config/cors.php says"),
        "{unknown}"
    );
}

/// `auth` on a route without a session finds nobody logged in, as PHP's session guard does: the
/// `api` group and the routes in no group get a guard that says so, the `web` group doesn't.
#[test]
fn routes_without_a_session_have_a_guard_that_finds_nobody() {
    let out = outputs("diff-app");
    let guard = "Authenticate::via::<crate::http::middleware::NoSession>().optional()";
    assert!(out["src/app.rs"].contains(&format!("api.append(laravel::auth::{guard});")));
    assert!(
        out["src/http/middleware/mod.rs"]
            .contains("impl laravel::auth::RequestGuard for NoSession")
    );
    let plain = &out["src/routes/plain.rs"];
    assert_eq!(
        plain.matches(guard).count(),
        plain.matches("handlers::").count()
    );
    assert!(!out["src/routes/web.rs"].contains(guard));
    assert!(out["src/replay.rs"].contains("RequestUser::acting_as(extensions, user)"));
}

/// The generated app never takes a user another guard than the session's finds for a guest: a
/// named guard's middleware is a 501, and so is `auth` where the default guard reads a token.
#[test]
fn a_token_guards_user_is_not_a_guest() {
    let api = |default: Option<&str>, middleware: &str| {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = options("diff-app");
        let app = dir.path().join("app");
        copy_app(&opts.app_dir, &app);
        if let Some(default) = default {
            std::fs::create_dir_all(app.join("config")).unwrap();
            std::fs::write(
                app.join("config/auth.php"),
                format!("<?php\nreturn ['defaults' => ['guard' => {default}], 'guards' => ['web' => ['driver' => 'session', 'provider' => 'users'], 'api' => ['driver' => 'token', 'provider' => 'users']]];\n"),
            )
            .unwrap();
        }
        opts.app_dir = app;
        let mut facts: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&opts.php_facts).unwrap()).unwrap();
        for route in facts["laravel"]["routes"].as_array_mut().unwrap() {
            for m in route["middleware"].as_array_mut().unwrap() {
                if m == "auth" {
                    *m = middleware.into();
                }
            }
        }
        let path = dir.path().join("php-facts.json");
        std::fs::write(&path, facts.to_string()).unwrap();
        opts.php_facts = path;
        let generated = cognate_gen::generate(&opts).expect("generate");
        file_of(&generated, "src/routes/api.rs").unwrap()
    };
    let native = "laravel::auth::Authenticate)";
    for (default, middleware) in [
        (None, "auth"),
        (Some("'web'"), "auth"),
        (Some("env('AUTH_GUARD', 'web')"), "auth:web"),
    ] {
        assert!(
            api(default, middleware).contains(native),
            "{default:?} {middleware}"
        );
    }
    for (default, middleware) in [
        (None, "auth:sanctum"),
        (Some("'web'"), "auth:api"),
        (Some("'api'"), "auth"),
        (Some("env('AUTH_GUARD', 'api')"), "auth"),
        (Some("env('AUTH_GUARD')"), "auth"),
    ] {
        let api = api(default, middleware);
        assert!(!api.contains(native), "{default:?} {middleware}");
        assert!(
            api.contains(".middleware(middleware::"),
            "{default:?} {middleware}"
        );
    }
}

/// Asking who is logged in, in a handler, a view or a form request, is a 501 with its gap where the
/// default guard reads a token, on a route with no `auth` too: it is never answered with nobody.
#[test]
fn who_is_logged_in_is_a_501_where_a_token_says_it() {
    let order = |body: &str, view: &str| {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = options("granary-app");
        let app = dir.path().join("app");
        copy_app(&opts.app_dir, &app);
        for (path, text) in [
            (
                "config/auth.php",
                "<?php\nreturn ['defaults' => ['guard' => 'api'], 'guards' => ['web' => ['driver' => 'session', 'provider' => 'users'], 'api' => ['driver' => 'token', 'provider' => 'users']]];\n",
            ),
            ("resources/views/who.blade.php", view),
            (
                "app/Http/Requests/WhoRequest.php",
                "<?php\nnamespace App\\Http\\Requests;\nuse Illuminate\\Foundation\\Http\\FormRequest;\nclass WhoRequest extends FormRequest\n{\n    public function authorize(): bool\n    {\n        return $this->user() !== null;\n    }\n    public function rules(): array\n    {\n        return [];\n    }\n}\n",
            ),
        ] {
            let path = app.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let path = app.join("app/Http/Controllers/TryController.php");
        let text = std::fs::read_to_string(&path).unwrap();
        let (before, rest) = text.split_once("    public function order(").unwrap();
        let (_, after) = rest.split_once("\n    }\n").unwrap();
        std::fs::write(
            &path,
            format!("{before}    public function order({body}\n    }}\n{after}"),
        )
        .unwrap();
        opts.app_dir = app;
        let generated = cognate_gen::generate(&opts).expect("generate");
        let gaps: Vec<String> = generated
            .report
            .units
            .iter()
            .filter(|u| u.id == "handler:App\\Http\\Controllers\\TryController@order")
            .flat_map(|u| u.gaps.iter().map(|g| g.construct.clone()))
            .collect();
        let handlers = file_of(&generated, "src/http/handlers/try_controller.rs").unwrap();
        let (_, order) = handlers.split_once("pub async fn order(").unwrap();
        let (order, _) = order.split_once("\n}\n").unwrap();
        (gaps, order.contains("not_translated("), order.to_owned())
    };
    let json = |expr: &str| {
        order(
            &format!(
                "Request $request, int $id): JsonResponse\n    {{\n        return response()->json(['who' => {expr}]);"
            ),
            "",
        )
    };
    let view = |text: &str| {
        order(
            "int $id): \\Illuminate\\Contracts\\View\\View\n    {\n        return view('who');",
            text,
        )
    };
    // The same without the question is translated.
    for (gaps, refused, body) in [json("$id"), view("<p>quay</p>\n")] {
        assert!(gaps.is_empty() && !refused, "{gaps:?}\n{body}");
    }
    for expr in [
        "auth()->user()",
        "auth()->id()",
        "auth()->check()",
        "auth()->guest()",
        "\\Illuminate\\Support\\Facades\\Auth::user()",
        "\\Illuminate\\Support\\Facades\\Auth::id()",
        "\\Illuminate\\Support\\Facades\\Auth::check()",
        "\\Illuminate\\Support\\Facades\\Auth::guest()",
        "$request->user()",
        "$request->user()?->id",
        "request()->user()",
        "\\Illuminate\\Support\\Facades\\Gate::allows('dock')",
    ] {
        let (gaps, refused, body) = json(expr);
        assert!(!gaps.is_empty() && refused, "{expr}: {gaps:?}\n{body}");
    }
    for text in [
        "@auth\n<p>in</p>\n@endauth\n",
        "@guest\n<p>out</p>\n@endguest\n",
        "@can('dock')\n<p>in</p>\n@endcan\n",
        "<p>{{ auth()->id() }}</p>\n",
        "@if (Auth::check())\n<p>in</p>\n@endif\n",
    ] {
        let (gaps, refused, body) = view(text);
        assert!(!gaps.is_empty() && refused, "{text}: {gaps:?}\n{body}");
    }
    let (gaps, refused, body) = order(
        "\\App\\Http\\Requests\\WhoRequest $request, int $id): JsonResponse\n    {\n        return response()->json(['who' => $id]);",
        "",
    );
    assert!(!gaps.is_empty() && refused, "{gaps:?}\n{body}");
}

/// A generated page that only reads finds the user of PHP's session; what writes stays PHP's.
#[test]
fn a_page_reads_the_user_of_phps_session() {
    session_user::Target {
        generate: |opts| cognate_gen::generate(opts).unwrap(),
        routes: "src/routes/web.rs",
        page: "route.get(\"/notes/create\",",
        auth: "laravel::auth::Authenticate",
        verified: "crate::php_session::verified",
        app: "src/php_session.rs",
        finds: "pub async fn session_user(",
        checks: "const CHECKS_PASSWORD: bool = true;",
    }
    .check(&|| options("diff-app"));
}

/// A remember-me cookie logs its user in when the request first asks who is logged in. So every read
/// of the user says it asks, but the one a handler makes for its view, which asks for itself.
#[test]
fn every_read_of_the_user_says_it_asks() {
    let generated = cognate_gen::generate(&options("lodge-app")).unwrap();
    let file = |path: &str| {
        let file = generated.files.iter().find(|f| f.path == path);
        file.unwrap_or_else(|| panic!("no {path}")).contents.clone()
    };
    let mut asked = 0;
    for f in &generated.files {
        for line in f.contents.lines().filter(|l| l.contains("request.user::<")) {
            let told = line.matches("crate::php::asks(request.user::<").count();
            let given = usize::from(line.contains("\"cognate::user\": "));
            let read = line.matches("request.user::<").count();
            assert_eq!(read, told + given, "{line}");
            asked += told;
        }
    }
    assert!(asked > 0);
    let view = file("src/views.rs");
    let user = view.split("fn php_user(").nth(1).unwrap();
    let user = user.split("\n}").next().unwrap();
    assert!(user.contains("crate::php::user_asked()"));
    let session = file("src/php_session.rs");
    let pages = session.split("const USER_PAGES").nth(1).unwrap();
    let pages = pages.split("];").next().unwrap();
    let want = [("/desk", true), ("/login", true), ("/", false)];
    for (uri, asks) in want {
        assert_eq!(pages.contains(&format!("\"{uri}\"")), asks, "{uri}");
    }
    assert!(session.contains("const ALWAYS_ASKS: bool = true;"));
}

/// The touch keeps a guest's page only where nothing but `auth` decides the answer.
#[test]
fn the_touch_keeps_a_guests_page_only_where_auth_answers_first() {
    let opts = options("lodge-app");
    let (facts, db) = cognate_gen::load(&opts).unwrap();
    let app = cognate_gen::analyze(&opts, facts, db).unwrap().app;
    let pages = |change: &dyn Fn(&mut cognate_gen::ir::App)| {
        let mut app = app.clone();
        change(&mut app);
        let mut pages: Vec<String> = cognate_gen::flash::guest_pages(&app)
            .map(|r| r.uri.clone())
            .collect();
        pages.sort();
        pages
    };
    assert_eq!(
        pages(&|_| {}),
        ["/board", "/desk", "/keys", "/me", "/verify"]
    );
    // Something of the app's runs before it.
    let first = pages(&|app| {
        let mut web = app.routes.web.iter_mut();
        let desk = web.find(|r| r.uri == "/desk").unwrap();
        let own = cognate_gen::ir::MiddlewareRef::Stub("own::own".to_owned());
        desk.middleware.insert(0, own);
    });
    assert_eq!(first, ["/board", "/keys", "/me", "/verify"]);
    // Without a `login` route the guest gets an error, and the app's own callbacks may answer it.
    assert!(pages(&|app| app.http.login = None).is_empty());
    assert!(pages(&|app| app.error_json = None).is_empty());
}

#[test]
fn a_service_reached_without_middleware_still_has_its_hash_helper() {
    // PermitDesk::admit hashes a stamp in app_code, without a middleware
    // computing a hash of its own. Keep the service and its route intact.
    let mut opts = options("flow-app");
    let dir = tempfile::tempdir().unwrap();
    let mut facts: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&opts.php_facts).unwrap()).unwrap();
    for route in facts["laravel"]["routes"].as_array_mut().unwrap() {
        route["middleware"] = serde_json::json!([]);
    }
    opts.php_facts = dir.path().join("php-facts.json");
    std::fs::write(&opts.php_facts, facts.to_string()).unwrap();
    let generated = cognate_gen::generate(&opts).unwrap();
    let files: BTreeMap<_, _> = generated
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.contents.as_str()))
        .collect();
    assert!(
        files
            .get("src/app_code.rs")
            .is_some_and(|code| code.contains("middleware::sha256_hex("))
    );
    assert!(files["src/http/middleware/mod.rs"].contains("pub fn sha256_hex("));
}

/// Laravel's methods that don't read an argument, or for which it is what they have without it:
/// the change (`*`: any value), the call with its number of arguments, and the method in Laravel 13.
/// A name that isn't a parameter's is an `Error` in PHP, so none of those is here.
const DROPPED: &[(&str, &str, &str)] = &[
    ("*", "advance/1", "ProgressBar::advance(int $step = 1)"),
    ("*", "argument/1", "InteractsWithIO::argument($key = null)"),
    (
        "*",
        "callSilently/2",
        "CallsCommands::callSilently($command, array $arguments = [])",
    ),
    (
        "*",
        "callSilent/2",
        "CallsCommands::callSilent($command, array $arguments = [])",
    ),
    ("*", "create/1", "Builder::create(array $attributes = [])"),
    (
        "*",
        "createProgressBar/1",
        "SymfonyStyle::createProgressBar(int $max = 0)",
    ),
    ("*", "enum/1", "Rule::enum($type)"),
    ("*", "exists/2", "Rule::exists($table, $column = 'NULL')"),
    (
        "*",
        "firstOrCreate/2",
        "Builder::firstOrCreate(array $attributes = [], $values = [])",
    ),
    (
        "*",
        "firstOrNew/2",
        "Builder::firstOrNew(array $attributes = [], array $values = [])",
    ),
    ("*", "guard/1", "AuthManager::guard($name = null)"),
    ("*", "newLine/1", "InteractsWithIO::newLine($count = 1)"),
    ("*", "on/1", "Model::on($connection = null)"),
    ("*", "option/1", "InteractsWithIO::option($key = null)"),
    ("*", "query/0", "Model::query()"),
    (
        "*",
        "updateOrCreate/2",
        "Builder::updateOrCreate(array $attributes, $values = [])",
    ),
    (
        "False",
        "boolean/1",
        "InteractsWithData::boolean($key = null, $default = false)",
    ),
    (
        "False",
        "attempt/1",
        "SessionGuard::attempt(array $credentials = [], $remember = false)",
    ),
    (
        "False",
        "login/1",
        "SessionGuard::login(Authenticatable $user, $remember = false)",
    ),
    ("False", "migrate/0", "Store::migrate($destroy = false)"),
    (
        "False",
        "regenerate/0",
        "Store::regenerate($destroy = false)",
    ),
    (
        "Null",
        "detach/0",
        "InteractsWithPivotTable::detach($ids = null, $touch = true)",
    ),
    (
        "Null",
        "get/1",
        "PendingRequest::get(string $url, $query = null)",
    ),
    (
        "Null",
        "head/1",
        "PendingRequest::head(string $url, $query = null)",
    ),
    (
        "Null",
        "line/1",
        "InteractsWithIO::line($string, $style = null, $verbosity = null)",
    ),
    (
        "Null",
        "retry/2",
        "PendingRequest::retry($times, $sleepMilliseconds = 0, ?callable $when = null, ..)",
    ),
    (
        "Null",
        "belongsTo/1",
        "HasRelationships::belongsTo($related, $foreignKey = null, ..)",
    ),
    (
        "Null",
        "belongsTo/2",
        "HasRelationships::belongsTo($related, $foreignKey = null, $ownerKey = null, ..)",
    ),
    (
        "Null",
        "belongsToMany/1",
        "HasRelationships::belongsToMany($related, $table = null, ..)",
    ),
    (
        "Null",
        "belongsToMany/2",
        "HasRelationships::belongsToMany($related, $table = null, $foreignPivotKey = null, ..)",
    ),
    (
        "Null",
        "hasMany/1",
        "HasRelationships::hasMany($related, $foreignKey = null, ..)",
    ),
    (
        "Null",
        "morphMany/2",
        "HasRelationships::morphMany($related, $name, $type = null, ..)",
    ),
    (
        "Null",
        "morphTo/0",
        "HasRelationships::morphTo($name = null, ..)",
    ),
    (
        "Null",
        "withTimestamps/0",
        "BelongsToMany::withTimestamps($createdAt = null, ..)",
    ),
];

/// Calls that are read by their name alone, to refuse what they change, whatever they are given.
const REFUSING: &[&str] = &[
    // The model's queries: `global_scope`.
    "addGlobalScope/1",
    "addGlobalScope/2",
    // Its casts.
    "mergeCasts/1",
    // What `fill()` keeps.
    "mergeFillable/1",
    // `update() with options`.
    "update/2",
];

/// `show`: `Text Rule->enum/1`, `Null enum/1`.
fn dropped_as_php_does(show: &str) -> bool {
    let (change, call) = show.split_once(' ').unwrap();
    let call = call.rsplit("->").next().unwrap();
    let known = DROPPED.iter().any(|(any, known, _)| {
        *known == call && (*any == change || *any == "*" && change != "Name")
    });
    known || REFUSING.contains(&call)
}

/// The methods an app's classes declare, with whether each may read an argument it has no
/// parameter for.
struct Declared {
    methods: BTreeMap<String, Vec<(String, bool)>>,
}

impl Declared {
    fn of(facts: &cognate_gen::facts::Facts) -> Self {
        use cognate_gen::php::{Expr, visit_stmt};
        let mut methods: BTreeMap<String, Vec<(String, bool)>> = BTreeMap::new();
        for path in facts.app_php_files() {
            let Some(file) = facts.parse(&path) else {
                continue;
            };
            for class in &file.classes {
                for method in &class.methods {
                    let mut all = method.params.iter().any(|p| p.variadic);
                    for s in &method.body {
                        visit_stmt(s, &mut |e| {
                            all |= matches!(e, Expr::Call(f, _) if f.starts_with("func_"));
                        });
                    }
                    let known = methods.entry(method.name.to_ascii_lowercase());
                    known.or_default().push((class.fqn.clone(), all));
                }
            }
        }
        Self { methods }
    }

    /// Whether `call` in a method of `caller` is one of the app's own methods, which PHP gives an
    /// argument it has no parameter for without a word: `Class::method()` of the class that
    /// declares it, or the method of an object of a class that isn't a controller.
    fn ignores(&self, caller: &str, call: &cognate_gen::php_args::Called) -> bool {
        let Some(known) = self.methods.get(&call.method.to_ascii_lowercase()) else {
            return false;
        };
        let class = match call.on.as_str() {
            "$this" | "self" | "static" => Some(caller),
            on if on.contains('\\') => Some(on),
            _ => None,
        };
        let mut own = known
            .iter()
            .filter(|(c, _)| match class {
                Some(class) => c == class,
                None => !c.contains("\\Controllers\\"),
            })
            .peekable();
        own.peek().is_some() && own.all(|(_, all)| !all)
    }
}

/// What is translated of a PHP method.
#[derive(Debug, PartialEq)]
struct Shown {
    /// The body, with the rules the method validates by.
    text: String,
    /// Where it answers 501.
    stop: String,
    whole: bool,
    /// The line of the statement it answers 501 from.
    cut: Option<u32>,
}

/// Every translated body, by its PHP method.
fn translated(app: &cognate_gen::ir::App) -> BTreeMap<String, Shown> {
    use cognate_gen::php_ir::{ClassBody, MethodBody};
    let whole = |text, stop| Shown {
        text,
        stop,
        whole: true,
        cut: None,
    };
    // Only where: what the rest has isn't translated.
    let stops = |cut: &Option<cognate_gen::body::Cut>| cut.as_ref().map(|c| c.location.clone());
    let line = |cut: &Option<cognate_gen::body::Cut>| {
        let (_, line) = cut.as_ref()?.location.rsplit_once(':')?;
        line.parse().ok()
    };
    let mut out: BTreeMap<String, Shown> = app
        .handlers
        .iter()
        .flat_map(|m| &m.handlers)
        .filter_map(|h| match &h.body {
            cognate_gen::body::Body::Translated(t) => Some((
                h.php.replace('@', "::"),
                Shown {
                    text: format!("{:?} {:?}", t.params, t.stmts),
                    stop: format!("{:?} {:?}", stops(&t.cut), t.runtime_gaps),
                    whole: t.cut.is_none(),
                    cut: line(&t.cut),
                },
            )),
            cognate_gen::body::Body::Stub(_) => None,
        })
        .collect();
    for f in &app.app_fns {
        if let Ok(body) = &f.body {
            out.insert(
                f.key.clone(),
                Shown {
                    text: format!("{body:?}"),
                    stop: format!("{:?} {:?}", stops(&f.cut), f.runtime_gaps),
                    whole: f.cut.is_none(),
                    cut: line(&f.cut),
                },
            );
        }
    }
    for item in app.services.iter().flat_map(|m| &m.items) {
        let methods = match &item.body {
            ClassBody::Struct(s) => &s.methods,
            ClassBody::Enum(e) => &e.methods,
            ClassBody::Trait(_) => continue,
        };
        for m in methods {
            if let MethodBody::Translated { block, .. } = &m.body {
                let key = format!("{}::{}", item.class.fqn, m.member.php);
                out.insert(key, whole(format!("{block:?}"), String::new()));
            }
        }
    }
    let mut add = |key: String, text: String, stop: String| {
        out.insert(key, whole(text, stop));
    };
    for job in app.jobs.iter().filter(|j| j.body.is_some()) {
        let stop = format!("{:?}", job.runtime_gaps);
        let handle = format!("{}::handle", job.php_class);
        add(handle, format!("{:?}", job.body), stop);
        if let Some(failed) = &job.failed {
            let key = format!("{}::failed", job.php_class);
            add(key, format!("{failed:?}"), String::new());
        }
    }
    for command in app.commands.iter().filter(|c| c.body.is_some()) {
        let stop = format!("{:?}", command.runtime_gaps);
        let handle = format!("{}::handle", command.php_class);
        add(handle, format!("{:?}", command.body), stop);
    }
    for policy in &app.policies {
        for m in policy.methods.iter().filter(|m| m.body.is_some()) {
            let key = format!("{}::{}", policy.php_class, m.php);
            add(key, format!("{:?}", m.body), String::new());
        }
    }
    for stub in app.middleware.iter().filter(|m| m.body.is_some()) {
        let handle = format!("{}::handle", stub.php_class);
        add(handle, format!("{:?}", stub.body), String::new());
    }
    for input in app.inputs.iter().flat_map(|m| &m.inputs) {
        if let Some(body) = out.get_mut(&input.php.replace('@', "::")) {
            body.text.push_str(&format!("{input:?}"));
            body.stop.push_str(&format!("{:?}", input.untranslated));
        }
    }
    out
}

/// What changing the calls of an app showed.
#[derive(Default)]
struct Asked {
    analyses: usize,
    /// The calls changed in a translated body.
    calls: usize,
    /// The methods those calls are of.
    names: BTreeSet<String>,
    /// The translated bodies with a changed call, those with calls of a kind asked elsewhere, and
    /// those that aren't a method with a call.
    bodies: BTreeSet<String>,
    repeated: BTreeSet<String>,
    quiet: BTreeSet<String>,
    /// The methods with a call that have no translated body.
    others: BTreeSet<String>,
    /// The calls of a translated body that aren't in what is translated of it: after the
    /// statement it stops at, or read by nothing.
    unread: BTreeSet<String>,
    /// The number of calls not asked: at the statement their body answers 501 from, or after it.
    after_cut: usize,
    /// The changes that left a body as it was.
    dropped: BTreeMap<String, BTreeSet<String>>,
}

/// Changes the calls of the files `analyze` reads, one of a method at a time, and compares the
/// method's body with the one it has without the change. Each kind of call is asked once, `seen`
/// holds those.
fn ask(
    analyze: &dyn Fn() -> BTreeMap<String, Shown>,
    seen: &Mutex<BTreeSet<String>>,
    declared: &Declared,
) -> Asked {
    use cognate_gen::php_args::{Change, Changes, probed};
    const KINDS: [Change; 6] = [
        Change::Text,
        Change::Number,
        Change::Null,
        Change::False,
        Change::Array,
        Change::Name,
    ];
    let (plain, called) = probed(Changes::new(), analyze);
    let mut out = Asked {
        analyses: 1,
        ..Asked::default()
    };
    out.others = called
        .iter()
        .filter(|(method, calls)| !calls.is_empty() && !plain.contains_key(*method))
        .map(|(method, _)| method.clone())
        .collect();
    let same =
        |now: &BTreeMap<String, Shown>, method: &String| now.get(method) == plain.get(method);
    // A name PHP doesn't know is refused: another translation than the one without it is wrong too.
    let answers = |now: &BTreeMap<String, Shown>, method: &String| {
        now.get(method)
            .is_some_and(|body| body.stop == plain[method].stop)
    };
    // Which calls of a body that stops early come before that.
    let mut unread: BTreeSet<(&String, usize)> = BTreeSet::new();
    // From the statement it answers 501 at, nothing is translated, whatever a call there is given.
    for (method, calls) in &called {
        if let Some(cut) = plain.get(method).and_then(|body| body.cut) {
            let from = calls.iter().enumerate().filter(|(_, c)| c.line >= cut);
            unread.extend(from.map(|(nth, _)| (method, nth)));
        }
    }
    out.after_cut = unread.len();
    let stops: Vec<_> = called
        .iter()
        .filter(|(method, _)| plain.get(*method).is_some_and(|body| !body.whole))
        .collect();
    for nth in 0..stops
        .iter()
        .map(|(_, calls)| calls.len())
        .max()
        .unwrap_or(0)
    {
        let here = stops.iter().filter(|(_, calls)| nth < calls.len());
        let changes = here
            .clone()
            .map(|(method, _)| ((*method).clone(), (nth, Change::Other)))
            .collect();
        let (now, _) = probed(changes, analyze);
        out.analyses += 1;
        unread.extend(
            here.filter(|(method, _)| same(&now, method))
                .map(|(method, _)| (*method, nth)),
        );
    }
    let mut places: BTreeMap<&String, usize> = BTreeMap::new();
    loop {
        let mut changes = Changes::new();
        let mut asked = Vec::new();
        for (method, calls) in &called {
            if !plain.contains_key(method) {
                continue;
            }
            let place = places.entry(method).or_default();
            while *place < calls.len() * KINDS.len() {
                let (nth, kind) = (*place / KINDS.len(), KINDS[*place % KINDS.len()]);
                *place += 1;
                let call = &calls[nth];
                let show = match kind {
                    Change::Text => format!("{}->{}", call.on, call.method),
                    _ => call.method.clone(),
                };
                let show = format!("{kind:?} {show}/{}", call.args);
                if unread.contains(&(method, nth))
                    || (kind == Change::Name && !call.named)
                    || !seen.lock().unwrap().insert(show.clone())
                {
                    continue;
                }
                changes.insert(method.clone(), (nth, kind));
                asked.push((method, nth, show));
                break;
            }
        }
        if asked.is_empty() {
            break;
        }
        let (now, _) = probed(changes, analyze);
        out.analyses += 1;
        let drops = |(method, _, show): &(&String, usize, String)| {
            same(&now, method) || show.starts_with("Name ") && answers(&now, method)
        };
        let (kept, read): (Vec<_>, Vec<_>) = asked.into_iter().partition(drops);
        // A call that nothing reads keeps the body too when it is another method's.
        let now = if kept.is_empty() {
            BTreeMap::new()
        } else {
            let changes = kept
                .iter()
                .map(|(method, nth, _)| ((*method).clone(), (*nth, Change::Other)))
                .collect();
            out.analyses += 1;
            probed(changes, analyze).0
        };
        let (gone, kept): (Vec<_>, Vec<_>) = kept
            .into_iter()
            .partition(|(method, ..)| same(&now, method));
        for (method, nth, show) in gone {
            // Another body may have the call where it is read.
            seen.lock().unwrap().remove(&show);
            unread.insert((method, nth));
        }
        for (method, nth, show) in &kept {
            let caller = method.split_once("::").map_or("", |(class, _)| class);
            if !show.starts_with("Name ") && declared.ignores(caller, &called[*method][*nth]) {
                // Laravel's method of the same name is another one.
                seen.lock().unwrap().remove(show);
                continue;
            }
            let at = out.dropped.entry(show.clone()).or_default();
            at.insert((*method).clone());
        }
        for (method, nth, _) in read.into_iter().chain(kept) {
            out.calls += 1;
            out.names.insert(called[method][nth].method.clone());
            out.bodies.insert(method.clone());
        }
    }
    out.unread = unread
        .iter()
        .map(|(method, nth)| {
            let call = &called[*method][*nth];
            format!("{method} {}->{}", call.on, call.method)
        })
        .collect();
    for method in plain.into_keys() {
        if called.get(&method).is_none_or(Vec::is_empty) {
            out.quiet.insert(method);
        } else if !out.bodies.contains(&method) {
            out.repeated.insert(method);
        }
    }
    out
}

/// A translation that doesn't look at the arguments after the first, nor at their names, is found
/// for each change; one that does isn't. In a body that answers 501 from its last statement, only
/// the calls before that are asked.
#[test]
fn a_dropped_argument_is_found() {
    use cognate_gen::php::{Arg, Expr, Stmt, visit_stmt};
    let opts = options("routes-app");
    // The line of the statement a cut body answers 501 from.
    let last = |body: &[Stmt]| body.last().filter(|_| body.len() > 1).map(Stmt::line);
    let ask_reader = |reads: fn(&[Arg]) -> String, refuses: bool, cuts: bool| {
        let analyze = || {
            let (facts, _) = cognate_gen::load(&opts).unwrap();
            let mut bodies = BTreeMap::new();
            for path in facts.php_files_in("app/Http/Controllers") {
                let file = facts.parse(&path).unwrap();
                for class in &file.classes {
                    for method in &class.methods {
                        let mut body = String::new();
                        let cut = last(&method.body).filter(|_| cuts);
                        for s in &method.body {
                            // What stops the body is known by its name.
                            let runs = cut.is_none_or(|line| s.line() < line);
                            visit_stmt(s, &mut |e| {
                                if let Expr::MethodCall { method, args, .. }
                                | Expr::StaticCall { method, args, .. } = e
                                {
                                    let read = if runs { reads(args) } else { String::new() };
                                    body.push_str(&format!("{method}({read}) "));
                                }
                            });
                        }
                        let stop = if refuses { body.as_str() } else { "" };
                        let shown = Shown {
                            stop: stop.to_owned(),
                            text: body,
                            whole: cut.is_none(),
                            cut,
                        };
                        bodies.insert(format!("{}::{}", class.fqn, method.name), shown);
                    }
                }
            }
            bodies
        };
        let declared = Declared {
            methods: BTreeMap::new(),
        };
        ask(&analyze, &Mutex::default(), &declared)
    };
    let names = |args: &[Arg]| {
        let names: Vec<_> = args.iter().map(|a| &a.name).collect();
        format!("{names:?}")
    };
    let careless = ask_reader(|args| args.len().min(1).to_string(), false, false);
    let careful = ask_reader(names, true, false);
    // Translated as another call, not refused.
    let other = ask_reader(names, false, false);
    assert!(!other.dropped.is_empty());
    assert!(other.dropped.keys().all(|call| call.starts_with("Name ")));
    for kind in ["Text", "Number", "Null", "False", "Array", "Name"] {
        assert!(
            careless.dropped.keys().any(|call| call.starts_with(kind)),
            "{kind}: {:?}",
            careless.dropped
        );
    }
    assert!(careful.dropped.is_empty(), "{:?}", careful.dropped);
    assert_eq!(careless.calls, careful.calls);
    assert!(careful.calls > 50, "{}", careful.calls);
    // The calls before the last statement of each body, with their numbers of arguments.
    let mut early: BTreeSet<(String, String)> = BTreeSet::new();
    let mut ends: BTreeSet<String> = BTreeSet::new();
    let (facts, _) = cognate_gen::load(&opts).unwrap();
    for path in facts.php_files_in("app/Http/Controllers") {
        let file = facts.parse(&path).unwrap();
        for class in &file.classes {
            for method in &class.methods {
                let body = format!("{}::{}", class.fqn, method.name);
                let cut = last(&method.body);
                if cut.is_some() {
                    ends.insert(body.clone());
                }
                let runs = |s: &&Stmt| cut.is_none_or(|line| s.line() < line);
                for s in method.body.iter().filter(runs) {
                    visit_stmt(s, &mut |e| {
                        if let Expr::MethodCall { method, args, .. }
                        | Expr::StaticCall { method, args, .. } = e
                        {
                            early.insert((body.clone(), format!("{method}/{}", args.len())));
                        }
                    });
                }
            }
        }
    }
    let cut = ask_reader(|args| args.len().min(1).to_string(), false, true);
    assert_eq!(careless.after_cut, 0);
    assert!(cut.after_cut > 50, "{}", cut.after_cut);
    let mut found = 0;
    for (show, bodies) in &cut.dropped {
        let call = show.split_once(' ').unwrap().1;
        let call = call.rsplit("->").next().unwrap();
        for body in bodies {
            let of = (body.clone(), call.to_owned());
            assert!(early.contains(&of), "after the 501: {show} in {body}");
            found += usize::from(ends.contains(body));
        }
    }
    assert!(found > 0, "{:?}", cut.dropped);
}

/// An argument added to a call, or one with a name PHP's parameters don't have, is never dropped:
/// the body around the call isn't translated as it was.
#[test]
fn a_translated_call_reads_all_of_its_arguments() {
    use std::io::Write as _;
    let started = std::time::Instant::now();
    let all = Mutex::new(Asked::default());
    // Each thread has the same applications in every run, and asks a kind of call once.
    let seen: [Mutex<BTreeSet<String>>; 4] = Default::default();
    // The second round changes what the first had no call of, in what other bodies run: resources,
    // requests, models.
    let work = |thread: usize, known: Option<&BTreeSet<String>>| {
        let seen = &seen[thread];
        let mut known = known.cloned();
        for at in (thread..FIXTURES.len() + asked_calls::APPS.len()).step_by(4) {
            let dir;
            let (fixture, opts) = match FIXTURES.get(at) {
                Some(fixture) => (*fixture, options(fixture)),
                None => {
                    let (name, of) = asked_calls::APPS[at - FIXTURES.len()];
                    let mut opts = options(of);
                    let SchemaSource::File(schema) = &opts.schema else {
                        panic!("the fixture's schema is a file");
                    };
                    let schema = schema.clone();
                    dir = tempfile::tempdir().unwrap();
                    let (app, facts, schema) = asked_calls::write(
                        name,
                        &opts.app_dir,
                        &opts.php_facts,
                        &schema,
                        dir.path(),
                    );
                    (opts.app_dir, opts.php_facts) = (app, facts);
                    opts.schema = SchemaSource::File(schema);
                    (name, opts)
                }
            };
            let analyze = || {
                let (facts, db) = cognate_gen::load(&opts).unwrap();
                translated(&cognate_gen::analyze(&opts, facts, db).unwrap().app)
            };
            let declared = Declared::of(&cognate_gen::load(&opts).unwrap().0);
            if let Some(known) = &mut known {
                let run = |class: &str| {
                    ["\\Resources\\", "\\Requests\\", "\\Models\\"]
                        .iter()
                        .any(|within| class.contains(within))
                };
                let (bodies, called) =
                    cognate_gen::php_args::probed(cognate_gen::php_args::Changes::new(), analyze);
                for (method, calls) in &called {
                    let asked = calls.iter().all(|call| known.contains(&call.method));
                    if !run(method) || bodies.contains_key(method) || asked {
                        continue;
                    }
                    let whole = || {
                        let (facts, db) = cognate_gen::load(&opts).unwrap();
                        let app = cognate_gen::analyze(&opts, facts, db).unwrap().app;
                        let mut text = format!("{:?} {:?}", app.inputs, app.models);
                        for (method, body) in translated(&app) {
                            text.push_str(&format!("{method} {} {} ", body.text, body.stop));
                        }
                        let stop = text.clone();
                        let shown = Shown {
                            text,
                            stop,
                            whole: true,
                            cut: None,
                        };
                        BTreeMap::from([(method.clone(), shown)])
                    };
                    let one = ask(&whole, seen, &declared);
                    known.extend(one.names.iter().cloned());
                    let mut all = all.lock().unwrap();
                    all.analyses += one.analyses;
                    all.calls += one.calls;
                    all.names.extend(one.names);
                    let at = format!("{fixture} {method}");
                    if !one.bodies.is_empty() {
                        all.others.remove(&at);
                        all.bodies.insert(at.clone());
                    }
                    for call in one.dropped.into_keys() {
                        all.dropped.entry(call).or_default().insert(at.clone());
                    }
                }
                continue;
            }
            let one = ask(&analyze, seen, &declared);
            let here = |method: String| format!("{fixture} {method}");
            let mut all = all.lock().unwrap();
            all.analyses += one.analyses;
            all.calls += one.calls;
            all.after_cut += one.after_cut;
            all.bodies.extend(one.bodies.into_iter().map(here));
            all.repeated.extend(one.repeated.into_iter().map(here));
            all.quiet.extend(one.quiet.into_iter().map(here));
            all.unread.extend(one.unread.into_iter().map(here));
            all.names.extend(one.names);
            all.others.extend(one.others.into_iter().map(here));
            for (call, methods) in one.dropped {
                let known = all.dropped.entry(call).or_default();
                known.extend(methods.into_iter().map(here));
            }
        }
    };
    let round = |known: Option<&BTreeSet<String>>| {
        let work = &work;
        std::thread::scope(|scope| {
            for thread in 0..4 {
                std::thread::Builder::new()
                    .stack_size(256 << 20)
                    .spawn_scoped(scope, move || work(thread, known))
                    .unwrap();
            }
        });
    };
    round(None);
    let known = all.lock().unwrap().names.clone();
    round(Some(&known));
    let mut all = all.into_inner().unwrap();
    all.dropped.retain(|show, _| !dropped_as_php_does(show));
    let counts = format!(
        "{} calls of {} translated bodies changed; {} bodies with calls asked elsewhere, {} without a call, {} methods without a translated body, {} calls not in what is translated; {} calls not asked, from where their body answers 501; {} analyses in {:?}",
        all.calls,
        all.bodies.len(),
        all.repeated.len(),
        all.quiet.len(),
        all.others.len(),
        all.unread.len(),
        all.after_cut,
        all.analyses,
        started.elapsed(),
    );
    // Shown for a test that passes too.
    let _ = writeln!(std::io::stderr(), "{counts}");
    let names: Vec<_> = all.names.iter().map(String::as_str).collect();
    let _ = writeln!(std::io::stderr(), "asked methods: {}", names.join(" "));
    let _ = writeln!(std::io::stderr(), "not read: {:?}", all.unread);
    let others: Vec<_> = all.others.iter().collect();
    let _ = writeln!(std::io::stderr(), "not translated: {others:?}");
    let list: Vec<String> = all
        .dropped
        .iter()
        .map(|(call, at)| format!("{call} x{}: {}", at.len(), at.first().unwrap()))
        .collect();
    assert!(
        list.is_empty(),
        "{} calls drop an argument ({counts}):\n{}\nbodies without a call: {:?}",
        list.len(),
        list.join("\n"),
        all.quiet,
    );
    assert!(all.calls > 3000 && all.bodies.len() > 600, "{counts}");
    let missed: Vec<_> = asked_calls::NAMES
        .iter()
        .filter(|name| !all.names.contains(**name))
        .collect();
    assert!(missed.is_empty(), "never asked: {missed:?} ({counts})");
}

/// A route that isn't translated, or may stop at some request, is PHP's from the start; the page
/// at the same path stays the app's.
#[test]
fn what_may_answer_501_is_left_to_php() {
    let mut opts = options("lodge-app");
    opts.untranslated = cognate_gen::Untranslated::Php;
    let generated = cognate_gen::generate(&opts).unwrap();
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
    let routes = file("src/php_routes.rs");
    let row = |id: &str| {
        let name = format!("id: \"{id}\"");
        let row = routes.lines().find(|l| l.contains(&name));
        row.unwrap_or_else(|| panic!("{id}: {routes}"))
    };
    assert!(
        row("POST login").ends_with("php: true, looked_at: false },"),
        "{routes}"
    );
    assert!(row("GET|HEAD login").contains("php: false,"), "{routes}");
    assert!(
        row("POST board").ends_with("php: false, looked_at: true },"),
        "{routes}"
    );
    assert!(
        routes.contains("rules::judge::<crate::http::inputs::"),
        "{routes}"
    );
    // Behind the connector the request goes back to it.
    assert!(
        routes.contains("return Ok(next.run(named(request)).await);")
            && routes.contains("return reroute(&request).map("),
        "{routes}"
    );
}

/// A page that writes nothing in PHP's session and may stop is told apart from one that writes it: the
/// touch holds the session of the first only for what PHP would miss. One whose middleware writes the
/// session is PHP's from the start, and in neither list.
#[test]
fn a_page_that_may_stop_holds_the_session_only_for_php() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("lodge-app");
    opts.untranslated = cognate_gen::Untranslated::Php;
    let app = dir.path().join("app");
    copy_app(&opts.app_dir, &app);
    opts.app_dir = app.clone();
    let tables = |opts: &cognate_gen::Options| {
        let generated = cognate_gen::generate(opts).unwrap();
        let session = file_of(&generated, "src/php_session.rs").unwrap();
        ["SESSION_WRITERS", "SESSION_STOPS"].map(|name| {
            let table = session.split(&format!("const {name}: ")).nth(1).unwrap();
            table.split("];").next().unwrap().contains("\"/desk\"")
        })
    };
    assert_eq!(tables(&opts), [false, false]);
    let view = app.join("resources/views/desk.blade.php");
    let source = std::fs::read_to_string(&view).unwrap();
    let limited = source.replace("{{ $name }}", "{{ Str::limit($name, 40) }}");
    assert_ne!(source, limited);
    std::fs::write(&view, limited).unwrap();
    assert_eq!(tables(&opts), [false, true]);

    // One that takes the session's lock is PHP's, and the report says why.
    let known = opts.php_facts.clone();
    let mut facts: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&known).unwrap()).unwrap();
    let routes = facts["laravel"]["routes"].as_array_mut().unwrap();
    routes.iter_mut().find(|r| r["uri"] == "desk").unwrap()["session_lock"] = true.into();
    opts.php_facts = dir.path().join("locked.json");
    std::fs::write(&opts.php_facts, facts.to_string()).unwrap();
    assert_eq!(tables(&opts), [false, false]);
    let report = cognate_gen::generate(&opts).unwrap().report;
    let unit = report
        .units
        .iter()
        .find(|u| u.id == "route:GET|HEAD desk")
        .unwrap();
    assert_eq!(unit.status, cognate_gen::report::Status::Forwarded);
    assert!(
        unit.reasons[0].contains("the session's lock"),
        "{:?}",
        unit.reasons
    );
    opts.php_facts = known;

    std::fs::create_dir_all(app.join("app/Http/Middleware")).unwrap();
    std::fs::write(
        app.join("app/Http/Middleware/SendsHome.php"),
        "<?php\n\nnamespace App\\Http\\Middleware;\n\nuse Closure;\nuse Illuminate\\Http\\Request;\nuse Symfony\\Component\\HttpFoundation\\Response;\n\nclass SendsHome\n{\n    public function handle(Request $request, Closure $next): Response\n    {\n        if ($request->query('gone') === '1') {\n            return redirect('/')->with('status', 'Gone');\n        }\n\n        return $next($request);\n    }\n}\n",
    )
    .unwrap();
    let facts = std::fs::read_to_string(&opts.php_facts).unwrap();
    let mut facts: serde_json::Value = serde_json::from_str(&facts).unwrap();
    let routes = facts["laravel"]["routes"].as_array_mut().unwrap();
    let desk = routes.iter_mut().find(|r| r["uri"] == "desk").unwrap();
    for list in ["middleware", "middleware_expanded"] {
        if let Some(list) = desk[list].as_array_mut() {
            list.push("App\\Http\\Middleware\\SendsHome".into());
        }
    }
    opts.php_facts = dir.path().join("php-facts.json");
    std::fs::write(&opts.php_facts, facts.to_string()).unwrap();
    assert_eq!(tables(&opts), [false, false]);
}

/// An app that leaves PHP no route still gives it the input only it can judge, and starts without it.
/// PHP doesn't know a session of the app's own, so a route with one keeps its 501, and the report
/// says so.
#[test]
fn an_app_with_no_route_left_to_php_looks_at_its_input_too() {
    for (session, looked_at, may_stop) in [
        (
            false,
            &["POST api/new/kValid", "POST api/new/kPicked"][..],
            &[][..],
        ),
        (
            true,
            &["POST api/new/kValid"][..],
            &["POST api/new/kPicked"][..],
        ),
    ] {
        let mut opts = options("yard-app");
        opts.untranslated = cognate_gen::Untranslated::Php;
        let facts = std::fs::read_to_string(&opts.php_facts).unwrap();
        let mut facts: serde_json::Value = serde_json::from_str(&facts).unwrap();
        let routes = facts["laravel"]["routes"].as_array_mut().unwrap();
        for r in routes.iter_mut().filter(|r| r["uri"] == "api/new/kPicked") {
            if session {
                r["middleware"] = serde_json::json!(["web"]);
                r["middleware_expanded"] = serde_json::json!([
                    "Illuminate\\Cookie\\Middleware\\EncryptCookies",
                    "Illuminate\\Cookie\\Middleware\\AddQueuedCookiesToResponse",
                    "Illuminate\\Session\\Middleware\\StartSession",
                    "Illuminate\\View\\Middleware\\ShareErrorsFromSession",
                    "Illuminate\\Foundation\\Http\\Middleware\\PreventRequestForgery",
                    "Illuminate\\Routing\\Middleware\\SubstituteBindings",
                ]);
            }
        }
        let dir = tempfile::tempdir().unwrap();
        opts.php_facts = dir.path().join("php-facts.json");
        // The app without the routes it leaves to PHP.
        let generated = loop {
            std::fs::write(&opts.php_facts, facts.to_string()).unwrap();
            let generated = cognate_gen::generate(&opts).unwrap();
            let forwarded: BTreeSet<String> = generated
                .report
                .units
                .iter()
                .filter(|u| u.status == cognate_gen::report::Status::Forwarded)
                .filter_map(|u| u.id.strip_prefix("route:").map(str::to_owned))
                .collect();
            if forwarded.is_empty() {
                break generated;
            }
            let routes = facts["laravel"]["routes"].as_array_mut().unwrap();
            let all = routes.len();
            routes.retain(|r| {
                let label = [&r["method"], &r["uri"]].map(|t| t.as_str().unwrap_or_default());
                !forwarded.contains(&label.join(" "))
            });
            assert!(routes.len() < all, "{forwarded:?}");
        };
        let left = generated.report.routes.php.clone().expect("routes.php");
        assert_eq!(left.routes, 0, "{left:?}");
        for id in looked_at {
            assert!(left.looked_at.iter().any(|l| l == id), "{id}: {left:?}");
        }
        // Whatever stops that nothing foresaw is PHP's too, but for the one whose session it doesn't know.
        let kept = |id: &str| left.looked_at.iter().any(|l| l == id);
        assert!(kept("POST api/new/kPicked") != session, "{left:?}");
        assert!(left.looked_at.len() > looked_at.len(), "{left:?}");
        let stopping: Vec<&str> = left.may_answer_501.iter().map(|r| &*r.route).collect();
        assert_eq!(stopping, may_stop, "{left:?}");
        for r in &left.may_answer_501 {
            let told = |w: &str| w.contains("a session of its own") || w.contains(".php: ");
            assert!(r.why.iter().all(|w| told(w)), "{r:?}");
        }
        let file = |path: &str| {
            let file = generated.files.iter().find(|f| f.path == path);
            file.unwrap_or_else(|| panic!("{path}")).contents.as_str()
        };
        // It starts without PHP's address.
        let optional = "forwarding_routes(crate::php_routes::LEFT).optional()";
        assert!(file("src/bridge.rs").contains(optional));
        assert!(file("src/php_routes.rs").contains("async fn look("));
    }
}

/// An operation that stops only for a value of the request's own leaves its route to the app: the
/// look has the same check before the route's code.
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
                    "let size = crate::php::input_integer(size, 15)?;",
                ),
                (
                    "POST api/hampers/crew",
                    "crate::php::ids_fit(valid.value(\"skills\")?)",
                ),
                (
                    "POST api/hampers/seal",
                    "password(valid.value(\"word\")?)?;",
                ),
                (
                    "POST api/parcels",
                    "case::<crate::models::ParcelState>(valid.value(\"state\")?)?;",
                ),
            ],
            // Its text is trimmed: the look doesn't have the value the column gets.
            &["POST api/hampers/pack"],
        ),
        (
            "keyed-app",
            &[(
                "GET|HEAD api/posts-by-id/{post}",
                "crate::php::int_key(FRONT.parameter(\"GET|HEAD api/posts-by-id/{post}\", request, \"post\")",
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
        let generated = cognate_gen::generate(&opts).unwrap();
        let left = generated.report.routes.php.clone().expect("routes.php");
        let file = generated
            .files
            .iter()
            .find(|f| f.path == "src/php_routes.rs");
        let routes = &file.unwrap().contents;
        for (id, check) in checks {
            assert!(left.looked_at.iter().any(|l| l == id), "{id}: {left:?}");
            let arm = routes.split(&format!("        \"{id}\" => {{\n")).nth(1);
            let arm = arm
                .unwrap_or_else(|| panic!("{id}"))
                .split("\n        }\n")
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

/// The setting that names a query's connection is the same for every request: with PHP behind the
/// app it is checked once, when the app starts, and leaves no route to PHP.
#[test]
fn a_connections_setting_is_checked_at_the_start() {
    let mut opts = options("run-app");
    let stubs = cognate_gen::generate(&opts).unwrap();
    opts.untranslated = cognate_gen::Untranslated::Php;
    let generated = cognate_gen::generate(&opts).unwrap();
    let checked = |g: &cognate_gen::Generated| {
        let app = g.files.iter().find(|f| f.path == "src/app.rs");
        app.unwrap().contents.contains("(\"DB_CONNECTION (config('tenancy.database.central_connection'))\", crate::php::config_text(")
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
    let stubs = cognate_gen::generate(&opts).unwrap();
    opts.untranslated = cognate_gen::Untranslated::Php;
    let generated = cognate_gen::generate(&opts).unwrap();
    let checked = |g: &cognate_gen::Generated| {
        let app = g.files.iter().find(|f| f.path == "src/app.rs");
        app.unwrap()
            .contents
            .contains("the app can't send its jobs")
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
    copy_app(&opts.app_dir, &app);
    let file = app.join("app/Http/Controllers/PaymentController.php");
    let source = std::fs::read_to_string(&file).unwrap();
    let old = "(float $m): float => round(";
    assert_eq!(source.matches(old).count(), 1);
    let source = source.replace(old, "(float $m): int => (int) round(");
    std::fs::write(&file, source).unwrap();
    opts.app_dir = app;
    let generate = cognate_gen::generate;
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
        let file = g.files.iter().find(|f| f.path == "src/php_routes.rs");
        file.unwrap().contents.clone()
    };
    assert!(!file(&any).contains("OF_VERSION"));
    for part in [
        "cognate::PhpVersion::new(\"8.4\")",
        "if stops || unproven(id).await {",
        "refuse_unproven(&request).await?;",
    ] {
        assert!(file(&told).contains(part), "{part}");
    }
    // The app's own range has to admit it.
    opts.php = Some((8, 2));
    let refused = generate(&opts).err().unwrap().to_string();
    assert!(refused.contains("--php=8.2"), "{refused}");
}

/// In a service an integer read from a float may be any, one that is cut off at a count isn't past
/// it, and a counter doesn't come near the last integer.
#[test]
fn a_services_sum_stays_an_integer_where_its_parts_say_so() {
    let mut opts = options("handles-app");
    opts.untranslated = cognate_gen::Untranslated::Php;
    opts.php = Some((8, 4));
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    copy_app(&opts.app_dir, &app);
    // The routes' middleware is known: none of them is PHP's for a throttle.
    let facts = std::fs::read_to_string(&opts.php_facts).unwrap();
    let mut facts: serde_json::Value = serde_json::from_str(&facts).unwrap();
    for route in facts["laravel"]["routes"].as_array_mut().unwrap() {
        route["middleware_expanded"] = serde_json::json!([]);
    }
    opts.php_facts = dir.path().join("php-facts.json");
    std::fs::write(&opts.php_facts, facts.to_string()).unwrap();
    let file = app.join("app/Services/Handles/Counter.php");
    let source = std::fs::read_to_string(&file).unwrap();
    let old = "    public function count(): int\n    {\n        return $this->n;\n";
    assert_eq!(source.matches(old).count(), 1);
    opts.app_dir = app;
    let stops = |code: &str| {
        let new = format!("    public function count(): int\n    {{\n{code}");
        std::fs::write(&file, source.replace(old, &new)).unwrap();
        let generated = cognate_gen::generate(&opts).unwrap();
        let left = generated.report.routes.php.expect("routes.php");
        let kept = left.may_stop.iter().chain(&left.may_answer_501);
        let mut whys = (left.translated.iter().chain(kept))
            .flat_map(|r| &r.why)
            .filter(|w| w.contains("Counter::count`"));
        whys.any(|w| w.contains("may leave the integers"))
    };
    let window = |cut: &str| {
        format!(
            "        $strip = [$this->n, 2, 3];\n        $n = count($strip);\n        $off = (int) (mt_rand() / (mt_getrandmax() + 1) * $n);\n{cut}        $sum = 0;\n        for ($row = 0; $row < 3; $row++) {{\n            $sum = ($off + $row) % $n;\n        }}\n        return $sum;\n"
        )
    };
    assert!(stops(&window("")));
    for cut in ["$off >= $n", "$off > $n"] {
        let cut = format!("        if ({cut}) {{\n            $off = $n - 1;\n        }}\n");
        assert!(!stops(&window(&cut)), "{cut}");
    }
    let low = "        if ($off <= $n) {\n            $off = $n - 1;\n        }\n";
    assert!(stops(&window(low)));
}

/// A row written inside a transaction is undone when the request stops there, so what may stop
/// before the outermost commit isn't after anything the request did.
#[test]
fn a_stop_inside_a_transaction_comes_before_its_rows() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("flow-app");
    opts.untranslated = cognate_gen::Untranslated::Php;
    let app = dir.path().join("app");
    copy_app(&opts.app_dir, &app);
    let file = app.join("app/Services/PermitDesk.php");
    let source = std::fs::read_to_string(&file).unwrap();
    let start = source.find("        $owner = Holder::query()").unwrap();
    let end = source.find("        $stamp = ").unwrap();
    opts.app_dir = app;
    let stops = |new: &str| {
        let body = format!("{}{new}{}", &source[..start], &source[end..]);
        let body = body.replace(
            "use App\\Models\\Visit;\n",
            "use App\\Models\\Visit;\nuse Illuminate\\Support\\Facades\\DB;\n",
        );
        std::fs::write(&file, body).unwrap();
        let report = cognate_gen::generate(&opts).unwrap().report;
        let details = report.units.iter().map(|u| &u.details);
        let whys = details.filter_map(|d| d.get("stops_after_effect")?.as_array());
        let whys = whys.flatten().filter_map(|w| w.as_str());
        whys.filter(|w| w.contains("PermitDesk.php") && w.contains("an integer operation"))
            .count()
    };
    let find = "$owner = Holder::query()->firstOrCreate(['external_ref' => $holder], ['label' => $holder]);";
    let sum = "$owner->id * $permit->id";
    let inside = |then: &str| {
        format!(
            "        $spent = DB::transaction(function () use ($holder, $permit): int {{\n            {find}\n{then}        }});\n        $owner = Holder::query()->where('external_ref', $holder)->firstOrFail();\n"
        )
    };
    assert_eq!(stops(&inside(&format!("            return {sum};\n"))), 0);
    let after = format!("        $spent = {sum};\n");
    let committed = inside("            return $owner->id;\n") + &after;
    assert_eq!(stops(&committed), 1);
    assert_eq!(stops(&format!("        {find}\n{after}")), 1);
    assert_eq!(
        stops(&inside(&format!(
            "            DB::transaction(function () use ($permit) {{\n                $permit->update(['state' => 'held']);\n            }});\n            return {sum};\n"
        ))),
        0
    );
}

/// A stop only PHP's version decides leaves its route to PHP too once a row is written for good.
#[test]
fn a_trim_after_a_write_leaves_the_route_to_php() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("tx-app");
    opts.untranslated = cognate_gen::Untranslated::Php;
    let app = dir.path().join("app");
    copy_app(&opts.app_dir, &app);
    let file = app.join("app/Http/Controllers/OrderController.php");
    let source = std::fs::read_to_string(&file).unwrap();
    let start = source.find("        $order->status = 'revised';").unwrap();
    let end = start + source[start..].find("    }\n").unwrap();
    opts.app_dir = app;
    let phps = |body: &str| {
        let new = format!("{}{body}{}", &source[..start], &source[end..]);
        std::fs::write(&file, new).unwrap();
        let report = cognate_gen::generate(&opts).unwrap().report;
        let left = report.routes.php.expect("routes.php");
        let revise = |r: &&cognate_gen::report::RouteWhy| r.route.ends_with("/revise");
        let route = left.translated.iter().find(revise);
        assert!(route.is_some() || left.may_stop.iter().any(|r| revise(&r)));
        route.is_some_and(|r| r.why.iter().any(|w| w.contains("`trim()`")))
    };
    let write = "        $order->update(['status' => 'revised']);\n";
    let answer = "        return response()->json(['status' => trim($order->status)]);\n";
    let inside = "        DB::transaction(function () use ($order) {\n            $order->update(['status' => 'revised']);\n        });\n";
    assert!(!phps(answer));
    assert!(phps(&format!("{write}{answer}")));
    assert!(phps(&format!("{inside}{answer}")));
    let first = format!(
        "        $status = trim($order->status);\n{write}\n        return response()->json(['status' => $status]);\n"
    );
    assert!(!phps(&first));
}

/// Each way to write a row, then a read of a stored date the app may not hold: PHP can't start over
/// once the row is written, so the route is PHP's. One that isn't translated is PHP's anyway.
#[test]
fn every_way_to_write_a_row_counts_before_a_stop() {
    let band = "$band = Band::query()->orderBy('id')->firstOrFail();";
    let barge = "$barge = Barge::query()->orderBy('id')->firstOrFail();";
    let crew = "$crew = Crew::query()->orderBy('id')->firstOrFail();";
    let parcel = "$parcel = Parcel::query()->orderBy('id')->firstOrFail();";
    let gone = "$crew = Crew::withTrashed()->orderBy('id')->firstOrFail();";
    let drill = "$drill = Drill::query()->orderBy('id')->firstOrFail();";
    let writes: &[(&str, &str, &str)] = &[
        ("attach", band, "$band->skills()->attach(1);"),
        ("detach", band, "$band->skills()->detach(1);"),
        ("detachAll", band, "$band->skills()->detach();"),
        ("sync", band, "$band->skills()->sync([1]);"),
        (
            "syncWithoutDetaching",
            band,
            "$band->skills()->syncWithoutDetaching([1]);",
        ),
        (
            "syncWithPivotValues",
            band,
            "$band->trainings()->syncWithPivotValues([1], ['skill_id' => 1]);",
        ),
        ("toggle", band, "$band->skills()->toggle([1]);"),
        (
            "updateExistingPivot",
            band,
            "$band->trainings()->updateExistingPivot(1, ['updated_at' => null]);",
        ),
        (
            "pivotTable",
            band,
            "DB::table('band_skill')->insert(['band_id' => $band->id, 'skill_id' => 1]);",
        ),
        (
            "relatedCreate",
            barge,
            "$barge->crews()->create(['name' => 'a']);",
        ),
        ("touch", band, "$band->touch();"),
        ("save", band, "$band->name = 'a'; $band->save();"),
        (
            "saveQuietly",
            band,
            "$band->name = 'a'; $band->saveQuietly();",
        ),
        ("push", band, "$band->name = 'a'; $band->push();"),
        (
            "newSave",
            "",
            "$band = new Band; $band->name = 'a'; $band->save();",
        ),
        ("modelUpdate", band, "$band->update(['name' => 'a']);"),
        (
            "updateQuietly",
            band,
            "$band->updateQuietly(['name' => 'a']);",
        ),
        ("fillSave", band, "$band->fill(['name' => 'a'])->save();"),
        (
            "forceFillSave",
            band,
            "$band->forceFill(['name' => 'a'])->save();",
        ),
        ("increment", parcel, "$parcel->increment('grams');"),
        ("decrement", parcel, "$parcel->decrement('grams', 2);"),
        (
            "queryIncrement",
            "",
            "Parcel::query()->where('id', 1)->increment('grams');",
        ),
        (
            "queryDecrement",
            "",
            "Parcel::query()->where('id', 1)->decrement('grams');",
        ),
        ("create", "", "Band::create(['name' => 'a']);"),
        ("queryCreate", "", "Band::query()->create(['name' => 'a']);"),
        (
            "createQuietly",
            "",
            "Band::query()->createQuietly(['name' => 'a']);",
        ),
        ("firstOrCreate", "", "Band::firstOrCreate(['name' => 'a']);"),
        (
            "updateOrCreate",
            "",
            "Band::updateOrCreate(['name' => 'a'], ['name' => 'b']);",
        ),
        (
            "upsert",
            "",
            "Skill::upsert([['id' => 1, 'name' => 'a']], ['id'], ['name']);",
        ),
        (
            "queryUpsert",
            "",
            "Skill::query()->upsert([['id' => 1, 'name' => 'a']], ['id'], ['name']);",
        ),
        ("insert", "", "Skill::insert(['name' => 'a']);"),
        (
            "queryInsert",
            "",
            "Skill::query()->insert([['name' => 'a']]);",
        ),
        (
            "insertOrIgnore",
            "",
            "Skill::query()->insertOrIgnore(['id' => 1, 'name' => 'a']);",
        ),
        (
            "insertGetId",
            "",
            "Skill::query()->insertGetId(['name' => 'a']);",
        ),
        (
            "queryUpdate",
            "",
            "Skill::query()->where('id', 1)->update(['name' => 'a']);",
        ),
        (
            "queryDelete",
            "",
            "Skill::query()->where('id', 1)->delete();",
        ),
        (
            "queryForceDelete",
            "",
            "Crew::query()->where('id', 1)->forceDelete();",
        ),
        (
            "queryRestore",
            "",
            "Crew::onlyTrashed()->where('id', 1)->restore();",
        ),
        ("delete", band, "$band->delete();"),
        ("softDelete", crew, "$crew->delete();"),
        ("deleteQuietly", band, "$band->deleteQuietly();"),
        ("forceDelete", crew, "$crew->forceDelete();"),
        ("restore", gone, "$crew->restore();"),
        ("destroy", "", "Skill::destroy(1);"),
        ("truncate", "", "Skill::truncate();"),
        (
            "tableInsert",
            "",
            "DB::table('skills')->insert(['name' => 'a']);",
        ),
        (
            "tableUpdate",
            "",
            "DB::table('skills')->where('id', 1)->update(['name' => 'a']);",
        ),
        (
            "tableDelete",
            "",
            "DB::table('skills')->where('id', 1)->delete();",
        ),
        (
            "tableUpdateOrInsert",
            "",
            "DB::table('skills')->updateOrInsert(['id' => 1], ['name' => 'a']);",
        ),
        ("statement", "", "DB::statement('delete from skills');"),
        (
            "inTransaction",
            band,
            "DB::transaction(function () use ($band) { $band->skills()->attach(1); });",
        ),
        // A pivot model of the app's: `using()`, its class for the table, and its own rows.
        ("usingAttach", band, "$band->drills()->attach(1);"),
        ("usingDetach", band, "$band->drills()->detach(1);"),
        ("usingSync", band, "$band->drills()->sync([1]);"),
        ("usingToggle", band, "$band->drills()->toggle([1]);"),
        (
            "usingUpdate",
            band,
            "$band->drills()->updateExistingPivot(1, ['updated_at' => null]);",
        ),
        ("classAttach", band, "$band->drillsByClass()->attach(1);"),
        ("classSync", band, "$band->drillsByClass()->sync([1]);"),
        (
            "pivotCreate",
            "",
            "Drill::create(['band_id' => 1, 'skill_id' => 1]);",
        ),
        ("pivotSave", drill, "$drill->skill_id = 2; $drill->save();"),
        ("pivotDelete", drill, "$drill->delete();"),
        (
            "pivotQueryUpdate",
            "",
            "Drill::query()->where('band_id', 1)->update(['skill_id' => 2]);",
        ),
        (
            "pivotQueryDelete",
            "",
            "Drill::query()->where('band_id', 1)->delete();",
        ),
        ("nothing", band, ""),
    ];
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("routes-app");
    let app = dir.path().join("app");
    copy_app(&opts.app_dir, &app);
    opts.app_dir = app.clone();
    opts.untranslated = cognate_gen::Untranslated::Php;
    opts.php = Some((8, 4));
    let mut facts: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&opts.php_facts).unwrap()).unwrap();
    let mut controller = String::from(
        "<?php\n\nnamespace App\\Http\\Controllers;\n\nuse App\\Models\\Band;\nuse App\\Models\\Barge;\nuse App\\Models\\Crew;\nuse App\\Models\\Drill;\nuse App\\Models\\Parcel;\nuse App\\Models\\Skill;\nuse Illuminate\\Support\\Facades\\DB;\n\nclass EveryWriteController\n{\n",
    );
    let mut routes = Vec::new();
    for (order, (name, before, write)) in writes.iter().enumerate() {
        controller.push_str(&format!(
            "    public function {name}()\n    {{\n        {before}\n        {write}\n        $read = Barge::query()->orderBy('id')->firstOrFail();\n\n        return response()->json($read);\n    }}\n\n"
        ));
        routes.push(serde_json::json!({
            "domain": null, "method": "POST", "uri": format!("every/{name}"), "name": null,
            "action": format!("App\\Http\\Controllers\\EveryWriteController@{name}"),
            "middleware": [], "middleware_expanded": [], "wheres": {}, "defaults": [],
            "path": "app/Http/Controllers/EveryWriteController.php:9", "order": order,
        }));
    }
    controller.push_str("}\n");
    let file = app.join("app/Http/Controllers/EveryWriteController.php");
    std::fs::write(file, controller).unwrap();
    facts["laravel"]["routes"] = routes.into();
    std::fs::write(
        app.join("app/Models/Drill.php"),
        "<?php\n\nnamespace App\\Models;\n\nuse Illuminate\\Database\\Eloquent\\Relations\\Pivot;\n\nclass Drill extends Pivot\n{\n    protected $table = 'drills';\n\n    public $incrementing = true;\n\n    protected $guarded = [];\n}\n",
    )
    .unwrap();
    let file = app.join("app/Models/Band.php");
    let text = std::fs::read_to_string(&file).unwrap();
    let trainings = "    public function trainings()\n";
    assert_eq!(text.matches(trainings).count(), 1);
    let more = "    public function drills()\n    {\n        return $this->belongsToMany(Skill::class, 'drills')->using(Drill::class);\n    }\n\n    public function drillsByClass()\n    {\n        return $this->belongsToMany(Skill::class, Drill::class);\n    }\n\n";
    std::fs::write(
        &file,
        text.replace(trainings, &format!("{more}{trainings}")),
    )
    .unwrap();
    let columns = [
        ("id", "integer", false),
        ("band_id", "integer", false),
        ("skill_id", "integer", false),
        ("created_at", "datetime", true),
        ("updated_at", "datetime", true),
    ];
    let models = facts["laravel"]["models"].as_array_mut().unwrap();
    let band = models
        .iter_mut()
        .find(|m| m["class"] == "App\\Models\\Band")
        .unwrap();
    let relations = band["raw"]["relations"].as_array_mut().unwrap();
    for name in ["drills", "drillsByClass"] {
        relations.push(serde_json::json!({
            "name": name, "type": "BelongsToMany", "related": "App\\Models\\Skill"
        }));
    }
    let attributes = columns.map(|(name, ty, nullable)| {
        let cast = match (name, ty) {
            ("id", _) => Some("int"),
            (_, "datetime") => Some("datetime"),
            _ => None,
        };
        serde_json::json!({
            "name": name, "type": ty, "increments": name == "id", "nullable": nullable,
            "default": null, "unique": name == "id", "fillable": true, "hidden": false,
            "appended": null, "cast": cast,
        })
    });
    models.push(serde_json::json!({
        "class": "App\\Models\\Drill",
        "raw": {
            "class": "App\\Models\\Drill", "database": "sqlite", "table": "drills",
            "attributes": attributes, "relations": [], "events": [], "observers": [],
        },
    }));
    let SchemaSource::File(schema) = &opts.schema else {
        panic!("no schema file");
    };
    let mut schema: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(schema).unwrap()).unwrap();
    let columns = columns.map(|(name, ty, nullable)| {
        serde_json::json!({
            "name": name, "type": ty, "nullable": nullable, "auto_increment": name == "id",
        })
    });
    schema["tables"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "name": "drills", "columns": columns, "primary_key": ["id"], "indexes": [],
            "foreign_keys": [],
        }));
    let file = dir.path().join("schema.json");
    std::fs::write(&file, schema.to_string()).unwrap();
    opts.schema = SchemaSource::File(file);
    opts.php_facts = dir.path().join("php-facts.json");
    std::fs::write(&opts.php_facts, facts.to_string()).unwrap();
    let report = cognate_gen::generate(&opts).unwrap().report;
    let left = report.routes.php.expect("routes.php");
    let mut translated = 0;
    for (name, _, write) in writes {
        let id = format!("POST every/{name}");
        let unit = |id: &str| report.units.iter().find(|u| u.id == id).unwrap();
        let forwarded =
            unit(&format!("route:{id}")).status == cognate_gen::report::Status::Forwarded;
        assert_eq!(forwarded, !write.is_empty(), "{name}: {left:?}");
        // Whole code that is PHP's all the same.
        if let Some(r) = left.translated.iter().find(|r| r.route == id) {
            let far = |w: &String| w.ends_with("a stored far date");
            assert!(r.why.iter().any(far), "{r:?}");
            translated += 1;
        }
    }
    assert_eq!(translated, 32, "{left:?}");
}

/// A loop's condition is asked again after its body, and what a round did before it went on or left the
/// loop is done. PHP can't start over at the stored date the code reads then. Nor at one of a relation
/// that `refresh()` loads again.
#[test]
fn what_a_loop_did_counts_where_it_goes_on() {
    let write = "Skill::create(['name' => 'a']);";
    let far = "Barge::query()->orderBy('id')->firstOrFail()->created_at";
    let bodies = [
        (
            "nothing",
            format!("while ({far} === null) {{ $n = $n + 1; }}"),
            false,
        ),
        (
            "whileLoop",
            format!("while ({far} === null) {{ {write} }}"),
            true,
        ),
        (
            "onlyBefore",
            format!("$read = {far}; while ($n < 2) {{ {write} $n = $n + 1; }}"),
            false,
        ),
        (
            "condition",
            format!("for ($i = 0; {far} === null && $i < 9; $i++) {{ {write} }}"),
            true,
        ),
        (
            "step",
            format!("for ($i = 0; $i < 2; $i += {far} === null ? 1 : 2) {{ {write} }}"),
            true,
        ),
        (
            "stepContinue",
            format!(
                "for ($i = 0; $i < 2; $i += {far} === null ? 1 : 2) {{ if ($i === 0) {{ {write} continue; }} }}"
            ),
            true,
        ),
        (
            "whileContinue",
            format!(
                "while ({far} === null) {{ if ($n === 0) {{ {write} continue; }} $n = $n + 1; }}"
            ),
            true,
        ),
        (
            "eachContinue",
            format!(
                "foreach (Skill::query()->get() as $skill) {{ if ($skill->id === 1) {{ {write} continue; }} $read = {far}; }}"
            ),
            true,
        ),
        (
            "eachBreak",
            format!(
                "foreach (Skill::query()->get() as $skill) {{ if ($skill->id === 1) {{ {write} break; }} $n = $skill->id; }} $read = {far};"
            ),
            true,
        ),
        (
            "onlyBreak",
            format!(
                "foreach (Skill::query()->get() as $skill) {{ if ($skill->id === 1) {{ {write} break; }} $read = {far}; }}"
            ),
            false,
        ),
        (
            "whileBreak",
            format!("while ({far} === null) {{ {write} break; }}"),
            false,
        ),
        (
            "onlyContinue",
            format!(
                "foreach (Skill::query()->get() as $skill) {{ if ($skill->id === 1) {{ continue; }} $read = {far}; }}"
            ),
            false,
        ),
        (
            "refresh",
            format!(
                "$band = Band::query()->with('trainings')->firstOrFail(); {write} \
                 $band->refresh(); $n = $band->created_at === null ? 1 : 2;"
            ),
            true,
        ),
        (
            "refreshRelation",
            format!(
                "$anchor = Anchor::query()->with('barge')->firstOrFail(); {write} \
                 $anchor->refresh(); $n = $anchor->barge->created_at === null ? 1 : 2;"
            ),
            true,
        ),
        (
            "refreshPlain",
            format!(
                "$anchor = Anchor::query()->firstOrFail(); {write} \
                 $anchor->refresh(); $n = $anchor->id;"
            ),
            false,
        ),
    ];
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("routes-app");
    let app = dir.path().join("app");
    copy_app(&opts.app_dir, &app);
    opts.app_dir = app.clone();
    opts.untranslated = cognate_gen::Untranslated::Php;
    opts.php = Some((8, 4));
    let mut facts: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&opts.php_facts).unwrap()).unwrap();
    let mut controller = String::from(
        "<?php\n\nnamespace App\\Http\\Controllers;\n\nuse App\\Models\\Anchor;\nuse App\\Models\\Band;\nuse App\\Models\\Barge;\nuse App\\Models\\Skill;\n\nclass LoopController\n{\n",
    );
    let mut routes = Vec::new();
    for (order, (name, body, _)) in bodies.iter().enumerate() {
        controller.push_str(&format!(
            "    public function {name}()\n    {{\n        $n = 0;\n        {body}\n\n        return response()->json(['n' => $n]);\n    }}\n\n"
        ));
        routes.push(serde_json::json!({
            "domain": null, "method": "POST", "uri": format!("loop/{name}"), "name": null,
            "action": format!("App\\Http\\Controllers\\LoopController@{name}"),
            "middleware": [], "middleware_expanded": [], "wheres": {}, "defaults": [],
            "path": "app/Http/Controllers/LoopController.php:9", "order": order,
        }));
    }
    controller.push_str("}\n");
    std::fs::write(
        app.join("app/Http/Controllers/LoopController.php"),
        controller,
    )
    .unwrap();
    facts["laravel"]["routes"] = routes.into();
    opts.php_facts = dir.path().join("php-facts.json");
    std::fs::write(&opts.php_facts, facts.to_string()).unwrap();
    let report = cognate_gen::generate(&opts).unwrap().report;
    let left = report.routes.php.expect("routes.php");
    let mut bad = Vec::new();
    for (name, _, phps) in &bodies {
        let id = format!("POST loop/{name}");
        let unit = report
            .units
            .iter()
            .find(|u| u.id == format!("route:{id}"))
            .unwrap();
        let found = left.translated.iter().find(|r| r.route == id);
        let far = found.is_some_and(|r| r.why.iter().any(|w| w.ends_with("a stored far date")));
        let whole = unit.status != cognate_gen::report::Status::Forwarded;
        if far != *phps || whole == *phps {
            let whys = report
                .units
                .iter()
                .filter(|u| u.id.ends_with(&format!("@{name}")));
            let whys: Vec<_> = whys.flat_map(|u| &u.gaps).collect();
            bad.push(format!("{name}: {whys:?}"));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// A stored value the app can't hold leaves a route to PHP only where its code may look at it: once
/// the middleware wrote a row, dates are read as they are where nobody looks, and JSON read before the
/// write is looked at first where the code uses it after.
#[test]
fn what_a_route_may_look_at_after_a_write_is_listed() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("flow-app");
    opts.untranslated = cognate_gen::Untranslated::Php;
    opts.php = Some((8, 4));
    let app = dir.path().join("app");
    copy_app(&opts.app_dir, &app);
    opts.app_dir = app.clone();
    let SchemaSource::File(schema) = &opts.schema else {
        panic!("no schema file");
    };
    let mut schema: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(schema).unwrap()).unwrap();
    let seen_at = serde_json::json!({
        "name": "seen_at",
        "type": "timestamp(0) without time zone",
        "nullable": true,
        "auto_increment": false
    });
    let tables = schema["tables"].as_array_mut().unwrap();
    let clients = tables.iter_mut().find(|t| t["name"] == "clients").unwrap();
    clients["columns"].as_array_mut().unwrap().push(seen_at);
    let path = dir.path().join("schema.json");
    std::fs::write(&path, schema.to_string()).unwrap();
    opts.schema = SchemaSource::File(path.clone());

    // Without the router's order no route is left to PHP, and with an unknown group all are.
    let mut facts: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&opts.php_facts).unwrap()).unwrap();
    let routes = facts["laravel"]["routes"].as_array_mut().unwrap();
    let show = routes
        .iter()
        .find(|r| r["uri"].as_str().unwrap().ends_with("{visit}"));
    let mut state = show.unwrap().clone();
    state["uri"] = serde_json::json!("api/v1/visits/{visit}/state");
    state["action"] = serde_json::json!("App\\Http\\Controllers\\AdmitController@state");
    routes.push(state);
    for (order, route) in routes.iter_mut().enumerate() {
        route["order"] = serde_json::json!(order);
        route["middleware_expanded"] = serde_json::json!([
            "Illuminate\\Routing\\Middleware\\SubstituteBindings",
            "App\\Http\\Middleware\\ResolveClient"
        ]);
    }
    opts.php_facts = dir.path().join("php-facts.json");
    std::fs::write(&opts.php_facts, facts.to_string()).unwrap();

    let key = app.join("app/Http/Middleware/ResolveClient.php");
    let set = "        $request->attributes->set('client', $client);\n";
    let middleware = std::fs::read_to_string(&key).unwrap();
    assert_eq!(middleware.matches(set).count(), 1);
    let date = "        $client->forceFill(['seen_at' => now()])->saveQuietly();\n";
    let dated = |after: &str| {
        let next = "        return $next($request);\n";
        let text = middleware.replace(set, &format!("{date}{set}"));
        std::fs::write(&key, text.replace(next, &format!("{after}{next}"))).unwrap();
    };
    dated("");
    let model = app.join("app/Models/Client.php");
    let text = std::fs::read_to_string(&model).unwrap();
    let cast = "['scopes' => 'array']";
    assert_eq!(text.matches(cast).count(), 1);
    let text = text.replace(cast, "['scopes' => 'array', 'seen_at' => 'datetime']");
    std::fs::write(&model, &text).unwrap();
    let controller = app.join("app/Http/Controllers/AdmitController.php");
    let plain = std::fs::read_to_string(&controller).unwrap();
    let action = "    public function show(";
    assert_eq!(plain.matches(action).count(), 1);
    let other = "    public function state(Request $request, string $visit): JsonResponse\n    {\n        return response()->json(['id' => Visit::query()->firstOrFail()->id]);\n    }\n\n";
    let plain = plain.replace(action, &format!("{other}{action}"));
    let views = app.join("resources/views");
    std::fs::create_dir_all(&views).unwrap();
    std::fs::write(
        views.join("card.blade.php"),
        "<p>{{ $visit->seen_at }}</p>\n",
    )
    .unwrap();
    let client = "$request->attributes->get('client')";
    let mut bad = Vec::new();
    let listed = |name: &str| {
        let generated = cognate_gen::generate(&opts).unwrap();
        let file = generated
            .files
            .iter()
            .find(|f| f.path == "src/php_routes.rs");
        let list = file.unwrap().contents.split_once(name);
        list.is_some_and(|(_, list)| {
            let list = &list[..list.find("\n];").unwrap()];
            list.contains("\"GET|HEAD api/v1/visits/{visit}/state\"")
        })
    };
    let saves = |write: &str| {
        format!(
            "response()->json(['id' => $this->first()]);\n    }}\n\n    private function first(): int\n    {{\n        $first = Visit::query()->firstOrFail();\n        {write}\n\n        return $first->id;\n"
        )
    };
    let only = "response()->json(['id' => Visit::query()->firstOrFail()->id]);\n";
    for (code, may) in [
        (only.to_owned(), true),
        (
            format!(
                "response()->json(['id' => Visit::query()->firstOrFail()->id, 'since' => {client}->created_at === null]);\n"
            ),
            true,
        ),
        (
            "response()->json(Visit::query()->firstOrFail());\n".to_owned(),
            false,
        ),
        (
            "response()->json(Visit::query()->firstOrFail()->toArray());\n".to_owned(),
            false,
        ),
        (
            "response()->json(['at' => Visit::query()->firstOrFail()->created_at]);\n".to_owned(),
            false,
        ),
        (
            "response(view('card', ['visit' => Visit::query()->firstOrFail()]));\n".to_owned(),
            false,
        ),
        // What was set is compared with what the row held, the times too.
        (saves("$first->update(['note' => 'b']);"), false),
        (saves("$first->note = 'b'; $first->save();"), false),
        (
            saves("$first->forceFill(['created_at' => now()])->saveQuietly();"),
            false,
        ),
    ] {
        assert_eq!(plain.matches(only).count(), 1);
        std::fs::write(&controller, plain.replace(only, &code)).unwrap();
        if listed("const DATES_UNTAKEN: ") != may {
            bad.push(if may {
                "a date nobody looks at"
            } else {
                "a date it may show"
            });
        }
    }
    // JSON the middleware read before its write, which the route uses after it.
    for (code, may) in [
        (only.to_owned(), false),
        (
            format!("response()->json(['scopes' => {client}->scopes]);\n"),
            true,
        ),
    ] {
        std::fs::write(&controller, plain.replace(only, &code)).unwrap();
        if listed("const JSON_FIRST: ") != may {
            bad.push("JSON read before the write");
        }
    }
    assert!(bad.is_empty(), "{bad:?}");

    // Nobody answers for a row's date once no request reaches PHP, and the report says so.
    std::fs::write(&key, &middleware).unwrap();
    std::fs::write(
        &controller,
        plain.replace(action, &format!("{other}{action}")),
    )
    .unwrap();
    let routes = facts["laravel"]["routes"].as_array_mut().unwrap();
    routes.retain(|r| r["uri"].as_str().unwrap().ends_with("/state"));
    (routes[0]["middleware"], routes[0]["middleware_expanded"]) = Default::default();
    std::fs::write(&opts.php_facts, facts.to_string()).unwrap();
    opts.php = None;
    let report = cognate_gen::generate(&opts).unwrap().report;
    let left = report.routes.php.expect("routes.php");
    let id = "GET|HEAD api/v1/visits/{visit}/state";
    assert!(!left.looked_at.iter().any(|l| l == id), "{left:?}");
    let told = left.may_answer_501.iter().find(|r| r.route == id);
    let told = told.unwrap_or_else(|| panic!("{left:?}"));
    assert!(
        told.why.iter().any(|w| w.ends_with("a stored far date")),
        "{told:?}"
    );
}

/// Another ID for PHP's session waits for the answer where the `web` group holds it, and a stop leaves
/// it to PHP. A route outside that group sends it at once. Neither has a key the bridge lists.
#[test]
fn a_session_with_another_id_comes_before_a_stop_only_outside_the_web_group() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("tx-app");
    opts.untranslated = cognate_gen::Untranslated::Php;
    let app = dir.path().join("app");
    copy_app(&opts.app_dir, &app);
    let file = app.join("app/Http/Controllers/OrderController.php");
    let source = std::fs::read_to_string(&file).unwrap();
    let start = source.find("    public function revise(").unwrap();
    let end = start + source[start..].find("    }\n").unwrap();
    let new = "    public function revise(\\Illuminate\\Http\\Request $request, Order $order): JsonResponse\n    {\n        $request->session()->regenerate();\n\n        return response()->json(['status' => trim($order->status)]);\n";
    std::fs::write(
        &file,
        format!("{}{new}{}", &source[..start], &source[end..]),
    )
    .unwrap();
    opts.app_dir = app;
    let mut facts: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&opts.php_facts).unwrap()).unwrap();
    opts.php_facts = dir.path().join("php-facts.json");
    for web in [false, true] {
        let routes = facts["laravel"]["routes"].as_array_mut().unwrap();
        let revise = routes
            .iter_mut()
            .find(|r| r["uri"].as_str().unwrap().ends_with("/revise"));
        if web {
            let revise = revise.unwrap();
            revise["uri"] = serde_json::json!("desk/{order}/revise");
            revise["middleware"] = serde_json::json!(["web"]);
            revise["middleware_expanded"] = serde_json::json!([
                "Illuminate\\Session\\Middleware\\StartSession",
                "Illuminate\\Routing\\Middleware\\SubstituteBindings"
            ]);
        }
        std::fs::write(&opts.php_facts, facts.to_string()).unwrap();
        let generated = cognate_gen::generate(&opts).unwrap();
        let left = generated.report.routes.php.expect("routes.php");
        let is = |r: &&cognate_gen::report::RouteWhy| r.route.ends_with("/revise");
        let phps = left.translated.iter().find(is);
        assert_eq!(phps.is_some(), !web, "web: {web}, {left:?}");
        if web {
            assert!(left.may_stop.iter().any(|r| is(&r)), "{left:?}");
            let bridge = generated
                .files
                .iter()
                .find(|f| f.path == "src/bridge.rs")
                .unwrap();
            assert!(bridge.contents.contains("pub struct SessionWrites"));
        }
    }
}

/// Nothing follows the `throw` that ends a job, which Rust would warn about.
#[test]
fn a_job_that_ends_in_a_throw_returns_nothing_after_it() {
    let generated = cognate_gen::generate(&options("courier-app")).unwrap();
    let path = "src/jobs/reject_parcel.rs";
    let job = generated.files.iter().find(|f| f.path == path).unwrap();
    let thrown = job.contents.split("was refused").nth(1).unwrap();
    let rest = thrown.split("async fn ").next().unwrap();
    assert!(!rest.contains("Ok(())"), "{}", job.contents);
}

/// A MySQL app that leaves routes to PHP has each of its runtime's functions once.
#[test]
fn a_mysql_app_behind_php_names_no_function_twice() {
    let dir = tempfile::tempdir().unwrap();
    let function = regex::Regex::new(r"(?m)^(?:pub(?:\([^)]*\))? )?(?:async )?fn (\w+)").unwrap();
    for fixture in ["handles-app", "services-app"] {
        let mut opts = options(fixture);
        opts.untranslated = cognate_gen::Untranslated::Php;
        let SchemaSource::File(schema) = &opts.schema else {
            panic!("{fixture}: no schema file");
        };
        let schema = std::fs::read_to_string(schema).unwrap();
        let mut schema: serde_json::Value = serde_json::from_str(&schema).unwrap();
        schema["driver"] = serde_json::json!("mysql");
        let path = dir.path().join(format!("{fixture}.json"));
        std::fs::write(&path, schema.to_string()).unwrap();
        opts.schema = SchemaSource::File(path);
        let generated = cognate_gen::generate(&opts).unwrap();
        let file = generated.files.iter().find(|f| f.path == "src/php.rs");
        let mut seen = BTreeSet::new();
        for name in function.captures_iter(&file.unwrap().contents) {
            assert!(seen.insert(name[1].to_owned()), "{fixture}: `{}`", &name[1]);
        }
    }
}

/// What a stored value, a page, an answer or a caught error may stop at is counted after an effect.
#[test]
fn a_stop_at_a_stored_value_after_an_effect_is_counted() {
    let stored = [
        "a stored JSON text too deep or with a number too large",
        "a stored NaN or infinity",
        "a stored far date",
        "the JSON of NaN or infinity",
        "a page past the integers or its links",
    ];
    let caught = [
        "a caught error's message",
        "a `catch` of an error the generated code may not raise as PHP's",
    ];
    for (fixture, texts) in [
        ("tenant-app", stored.as_slice()),
        ("events-app", caught.as_slice()),
    ] {
        let mut opts = options(fixture);
        opts.untranslated = cognate_gen::Untranslated::Php;
        opts.php = Some((8, 4));
        let report = cognate_gen::generate(&opts).unwrap().report;
        let details = report.units.iter().map(|u| &u.details);
        let whys = details.filter_map(|d| d.get("stops_after_effect")?.as_array());
        let whys: Vec<&str> = whys.flatten().filter_map(|w| w.as_str()).collect();
        for text in texts {
            let counted = whys.iter().any(|w| w.ends_with(text));
            assert!(counted, "{fixture}: {text}: {whys:?}");
        }
    }
}

/// What PHP's float past 64 bits comes to is raised where it is an error of PHP's: PostgreSQL
/// refuses it, or an `int` parameter does.
#[test]
fn a_sum_past_64_bits_is_phps_error() {
    let dir = tempfile::tempdir().unwrap();
    let mut opts = options("flow-app");
    opts.untranslated = cognate_gen::Untranslated::Php;
    let app = dir.path().join("app");
    copy_app(&opts.app_dir, &app);
    let file = app.join("app/Services/PermitDesk.php");
    let source = std::fs::read_to_string(&file).unwrap();
    let old = "        $permit->increment('uses');\n";
    assert_eq!(source.matches(old).count(), 1);
    opts.app_dir = app;
    let generated = |new: &str| {
        let spend = "    private function spend(Permit $permit, int $by): void\n    {\n        $permit->update(['state' => 'spent']);\n    }\n}\n";
        let at = source.trim_end().strip_suffix('}').unwrap();
        std::fs::write(&file, format!("{}{spend}", at.replace(old, new))).unwrap();
        let out = cognate_gen::generate(&opts).unwrap();
        let files = out.files.into_iter().map(|f| f.contents);
        files
            .filter(|f| f.contains("fn ") || f.contains("func "))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let row_first = generated(old);
    let (update, sum) = (
        "uses += cognate_a0",
        "crate::php::column_add(permit.uses, cognate_a0)?",
    );
    assert!(row_first.find(update).unwrap() < row_first.find(sum).unwrap());
    let saved = generated(
        "        $permit->uses += 1;\n        $permit->state = 'held';\n        $permit->save();\n",
    );
    assert!(
        saved.contains("crate::php::saved_sum(permit.uses, "),
        "{saved}"
    );
    let passed = generated(
        "        $left = $owner->id - $permit->id;\n        if ($left !== 0) {\n            $this->spend($permit, $left);\n        }\n",
    );
    for part in [
        "crate::php::int_passed(",
        "PermitDesk::spend(): Argument #2 ($by) must be of type int, float given",
    ] {
        assert!(passed.contains(part), "{part}: {passed}");
    }
    let given = generated("        $this->spend($permit, -$owner->id);\n");
    let calls: Vec<&str> = given.lines().filter(|l| l.contains("spend(")).collect();
    assert!(
        given.contains("crate::php::int_passed(0_i64, owner.id, "),
        "{calls:#?}"
    );
    let last = generated(
        "        $permit->uses += 1;\n        $permit->save();\n        $permit->uses += 1;\n",
    );
    assert!(
        last.contains("crate::php::column_add(permit.uses, "),
        "{last}"
    );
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
    let generated = cognate_gen::generate_with(&opts, facts, db).unwrap();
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
    let bridge = file("src/bridge.rs");
    let built_in = ".forward_policy(include_str!(\"../cognate/forward-guard.json\"))";
    assert!(bridge.contains(built_in), "{bridge}");
}
