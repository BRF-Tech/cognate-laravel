//! Cognate for Laravel generators: write a Laravel Rust app from a Laravel PHP app's facts, by
//! rules, deterministically (no LLM). Used by `cargo cognate generate`; see `docs/generate.md`.
//!
//! Inputs: `php-facts.json` (`cognate.php-facts/1`), optionally `audit.json`
//! (`cognate.audit/1`), the live database schema, and the app's PHP sources (only read; `.env*`
//! is never opened). Output: a Laravel Rust crate and `cognate/report.json`
//! (`cognate.generate/2`), which says for every unit what was generated, what was stubbed and
//! why, and which decisions are left to a human.
//!
//! Layers: [`facts`] and [`php`] read; [`models`], [`config`], [`routes`], [`inputs`] and
//! [`body`] decide, into the release-independent [`ir`] (the application services and the
//! handlers' islands as the typed tree of [`php_ir`], the `withExceptions` callbacks as that of
//! [`error_ir`]); a [`target`] writes code for one Laravel Rust release.

pub mod asks;
pub mod attributes;
pub mod blade;
pub mod body;
pub mod bridge_php;
pub mod cache_store;
pub mod classes;
pub mod config;
pub mod connector;
pub mod csrf;
pub mod decisions;
pub mod derive;
pub mod diff_coverage;
pub mod disks;
pub mod dont_flash;
pub mod dynamic;
pub mod effects;
pub mod enums;
pub mod error_ir;
pub mod error_pages;
pub mod exceptions;
pub mod facts;
pub mod flash;
pub mod form_request;
pub mod forwarded;
pub mod guards;
pub mod health;
mod hooks;
pub mod http_middleware;
pub mod http_settings;
pub mod inputs;
mod int_range;
pub mod ir;
pub mod lang;
pub mod laravel_rules;
pub mod late;
pub mod macros;
pub mod middleware_calls;
pub mod model_events;
pub mod model_writes;
pub mod models;
pub mod mysql;
mod mysql_queries;
pub mod names;
mod number_use;
mod open_stops;
/// Not an API: public only for the two commands, which run all of `generate` on it.
#[doc(hidden)]
pub mod own_stack;
pub mod php;
#[doc(hidden)]
pub mod php_args;
/// The generated crate's list of the characters PHP's versions change the case of differently,
/// compiled here too, as its translator is ([`lang`]).
#[path = "../templates/laravel-rust/php_case.rs"]
#[allow(dead_code)]
mod php_case;
pub mod php_ir;
pub mod php_range;
pub mod php_routes;
/// The generated crate's PHP rules that differ between versions, as the translator needs them.
#[path = "../templates/laravel-rust/php_version.rs"]
mod php_version;
/// The generated crate's sums of a column, tested here.
#[cfg(test)]
mod php_sums {
    include!("../templates/laravel-rust/php_sums.rs");

    #[test]
    fn a_column_holds_its_sum_or_says_why() {
        assert_eq!(sum_to_save(40, 2, false, 64), Ok(42));
        assert_eq!(sum_to_save(i64::MIN, 1, true, 64), Ok(i64::MIN));
        let past = 9_223_372_036_854_775_808.0;
        for (a, b, minus, bits, why) in [
            (i64::MAX, 1, false, 64, Unsaved::Float(past)),
            (-2, i64::MAX, true, 64, Unsaved::Float(-past)),
            (i64::MAX, i64::MIN, true, 64, Unsaved::Float(past * 2.0)),
            (
                i64::from(i32::MAX),
                1,
                false,
                32,
                Unsaved::Range(1 << 31, "integer"),
            ),
            (-32_768, 1, true, 16, Unsaved::Range(-32_769, "smallint")),
        ] {
            assert_eq!(sum_to_save(a, b, minus, bits), Err(why));
        }
    }
}
pub mod queue_redis;
pub mod queue_sites;
mod reach;
mod relation_keys;
pub mod report;
pub mod resolve;
pub mod review;
pub mod route_conditions;
pub mod route_order;
pub mod routes;
pub mod schema;
mod service_stops;
pub mod services;
pub mod sifted;
pub mod sources;
#[cfg(test)]
mod stop_sites;
pub mod symfony_rules;
pub mod target;
mod tenancy;
pub mod unparsed;
pub mod uri;
pub mod view_files;
pub mod view_ns;
pub mod view_origin;
mod written_list;

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Component, Path, PathBuf};

use crate::report::{Deferred, Kind, Report, Status, Unit};
use crate::target::{OutFile, Target};

#[derive(Debug)]
pub struct Error(String);

impl Error {
    pub fn new(message: String) -> Self {
        Self(message)
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<String> for Error {
    fn from(message: String) -> Self {
        Self(message)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Where the database schema comes from.
#[derive(Debug, Clone)]
pub enum SchemaSource {
    /// A `cognate.db-schema/1` file.
    File(PathBuf),
    /// A MySQL 8.4 database, through the mysql client, and the database of one tenant.
    MySql {
        database: String,
        tenant: Option<String>,
    },
    /// A SQLite database file (opened read-only).
    Sqlite(PathBuf),
    /// A PostgreSQL database, through `psql` and the `DB_*` variables; schemas in order.
    Postgres {
        database: String,
        schemas: Vec<String>,
    },
}

/// What becomes of a route that may answer 501 (`--untranslated`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Untranslated {
    /// PHP answers it, through the bridge ([`php_routes`]).
    #[default]
    Php,
    /// The generated app answers it, with the 501: for an app that runs without PHP, and to see
    /// what is missing.
    Stub,
}

impl Untranslated {
    /// The option's value, `php` or `501`.
    ///
    /// # Errors
    ///
    /// Any other text.
    pub fn from_option(value: &str) -> std::result::Result<Self, String> {
        match value {
            "php" => Ok(Self::Php),
            "501" => Ok(Self::Stub),
            other => Err(format!(
                "--untranslated takes `php` or `501`, not `{other}`"
            )),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Options {
    pub app_dir: PathBuf,
    pub php_facts: PathBuf,
    pub audit: Option<PathBuf>,
    pub schema: SchemaSource,
    /// The generated crate's package name; default: `<app>-rust`.
    pub package: Option<String>,
    /// Where the generated crate takes the `cognate` crate from (when the app uses the bridge).
    pub cognate: ir::CognateDep,
    /// A `cognate.decisions/1` file: a human's answers to `needs_decision` questions.
    pub decisions: Option<PathBuf>,
    /// A `cognate.diff/1` report of this app's generated crate as the candidate: the report
    /// says, per route, whether a recorded request ran it and passed (`diff_coverage`).
    pub diff: Option<PathBuf>,
    /// The `web` routes keep PHP's session through the bridge, though nothing the generated app
    /// answers needs it: some of the app's pages stay in PHP, and a visitor has one login.
    pub php_session: bool,
    /// Who answers the routes that may answer 501.
    pub untranslated: Untranslated,
    /// The one PHP version the PHP app runs (`--php`): the generated code does what it does where
    /// the versions composer.json admits differ.
    pub php: Option<php_range::Minor>,
}

/// What `generate` produces: the files and the report. Nothing is written yet.
pub struct Generated {
    pub files: Vec<OutFile>,
    pub report: Report,
    pub schema: schema::DbSchema,
}

/// What the decisions found, before any target writes code: the release-independent IR, the
/// report (its `target` is filled in by [`render`]) and the review list. A second target renders
/// the same analysis.
#[derive(Clone)]
pub struct Analysis {
    pub app: ir::App,
    pub report: Report,
    /// `cognate/review.json`, when the review list isn't empty.
    pub review: Option<OutFile>,
    /// The portable request policy shared by all PHP forwarders and the receiver.
    pub forward_guard: Option<OutFile>,
    pub schema: schema::DbSchema,
}

/// Runs the generators, on a stack of their own ([`own_stack`]): the caller's doesn't limit how
/// deep the app's PHP may nest. [`load`], [`generate_with`], [`analyze`] and [`render`] run on the
/// caller's: the facts they pass on stay on one thread.
pub fn generate(options: &Options) -> Result<Generated> {
    own_stack::run(|| {
        let (facts, db) = load(options)?;
        generate_with(options, facts, db)
    })?
}

/// Reads the inputs `generate` runs on: the facts and the database schema.
pub fn load(options: &Options) -> Result<(facts::Facts, schema::DbSchema)> {
    let facts = facts::Facts::load(
        &options.app_dir,
        &options.php_facts,
        options.audit.as_deref(),
    )?;
    let db = match &options.schema {
        SchemaSource::File(p) => schema::from_file(p)?,
        SchemaSource::MySql { database, tenant } => mysql::read(database, tenant.as_deref())?,
        SchemaSource::Sqlite(p) => schema::from_sqlite(p)?,
        SchemaSource::Postgres { database, schemas } => {
            schema::from_pgsql(&schema::PgConn::from_env(), database, schemas)?
        }
    };
    Ok((facts, db))
}

/// Runs the generators on loaded inputs, for this version's target.
pub fn generate_with(
    options: &Options,
    facts: facts::Facts,
    db: schema::DbSchema,
) -> Result<Generated> {
    let front = php_routes::Front {
        name: "rust",
        http: None,
        reads_all: false,
    };
    let analyze =
        |options: &Options, facts, db| analyze_with_models(options, facts, db, ModelRules::Rust);
    php_routes::settle(options, facts, db, front, &analyze, &render_rust)
}

/// [`render`] for this version's target, with what only the rendered code says in the report.
fn render_rust(analysis: Analysis) -> Generated {
    let not_here = analysis.app.rust_order.not_here.clone();
    let guards = guards::found(&analysis.app, &Default::default(), &|unit| {
        not_here.iter().any(|(id, _)| id == unit)
    });
    let queues = queue_sites::readiness(&analysis.app);
    let late = late::found(&analysis.app, None);
    let effects = if analysis.app.bridge.leaves_routes {
        effects::stops(&analysis.app, None)
    } else {
        Default::default()
    };
    let mut generated = render(analysis, &target::default_target());
    route_order_notes(&mut generated, &not_here);
    guards::note(&mut generated.report, &guards);
    late::note(&mut generated.report, &late);
    effects::note(&mut generated.report, &effects);
    if !queues.is_empty() {
        queue_sites::note(&mut generated.report, &queues);
        generated.report.finish();
    }
    generated
}

/// The routes the Laravel Rust target answers with 501 because it can't keep PHP's order for
/// them (`routes.rs`, "PHP's order across patterns"): a gap on each route's unit and a review
/// entry, in the report and `cognate/review.json`. Only this target's: Laravel Go keeps PHP's
/// order with its own routing.
fn route_order_notes(generated: &mut Generated, not_here: &[(String, String)]) {
    if not_here.is_empty() {
        return;
    }
    let report = &mut generated.report;
    for (unit_id, why) in not_here {
        let Some(u) = report.units.iter_mut().find(|u| &u.id == unit_id) else {
            continue;
        };
        u.status = u.status.with_gap();
        // The route answers 501 as a whole.
        report::Report::whole_stub(u);
        *report
            .routes
            .stub_categories
            .entry("route order".to_owned())
            .or_default() += 1;
        u.gaps.push(report::Gap {
            class: report::GapClass::NoEquivalent,
            construct: "a route PHP orders differently from the generated app's router".to_owned(),
            location: None,
            evidence: why.clone(),
            bridge: None,
        });
        report.review.push(report::Review {
            unit: unit_id.clone(),
            kind: "route-order".to_owned(),
            question: "Which handler answers the paths this route shares with the route PHP orders differently?".to_owned(),
            found: vec![why.clone()],
            why: "the generated app answers this route with 501 (not translated here): it can't keep PHP's order for the pair, and either handler could be the wrong one".to_owned(),
            proposed: serde_json::Value::Null,
            options: vec![
                "serve the route from PHP: the connector keeps both routes of the pair there".to_owned(),
            ],
            owner_fix: vec![
                "register the more specific route first, or give both routes the same middleware and domain, and no optional parameter, wildcard or text after a parameter".to_owned(),
            ],
        });
    }
    report.review.sort_by(|a, c| a.unit.cmp(&c.unit));
    report.finish();
    generated.files.retain(|f| f.path != "cognate/review.json");
    generated.files.push(OutFile {
        path: "cognate/review.json".to_owned(),
        contents: review::file(&report.review),
    });
    generated.files.sort_by(|a, b| a.path.cmp(&b.path));
}

/// Writes an analysis as one target's code: the target's files, then `cognate/review.json`, and
/// the report naming the target.
pub fn render(analysis: Analysis, target: &dyn Target) -> Generated {
    let Analysis {
        app,
        mut report,
        review,
        forward_guard,
        schema,
    } = analysis;
    let mut files = target.render(&app);
    files.extend(review);
    files.extend(forward_guard);
    report.known_differences = target.known_differences(&app);
    report.target = report::Target {
        id: target.id(),
        laravel_rust: target.version(),
    };
    Generated {
        files,
        report,
        schema,
    }
}

/// Runs the decisions on loaded inputs: the IR and the report, independent of any target.
pub fn analyze(options: &Options, facts: facts::Facts, db: schema::DbSchema) -> Result<Analysis> {
    analyze_with_models(options, facts, db, ModelRules::Shared)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ModelRules {
    Shared,
    Rust,
}

fn analyze_with_models(
    options: &Options,
    mut facts: facts::Facts,
    db: schema::DbSchema,
    rules: ModelRules,
) -> Result<Analysis> {
    if let Some(minor) = options.php {
        facts.php_range = facts.php_range.settled(minor)?;
    }
    let driver = db.database()?;
    facts.mysql = driver == ir::Driver::MySql;
    facts.php_answers = options.untranslated == Untranslated::Php;
    db.own_names_are_free()?;
    let generated_tables = db.generated_tables();
    let mysql = if driver == ir::Driver::MySql {
        let mut own = db.clone();
        own.tables.retain(|t| !generated_tables.contains(&t.name));
        Some(ir::MySqlMigration {
            statements: mysql::ddl(&own)?,
            settings: config::mysql_settings(&facts)?,
            rule_values: mysql::rule_values(facts.laravel_version.as_deref()),
        })
    } else {
        None
    };
    let mut units: Vec<Unit> = Vec::new();
    let mut warnings = facts.warnings.clone();
    let (laravel_rules, unknown) = laravel_rules::read(facts.laravel_version.as_deref());
    warnings.extend(unknown);
    warnings.extend(route_conditions::notes(&facts));

    let mut m = match rules {
        ModelRules::Shared => models::analyze(&facts, &db, driver),
        ModelRules::Rust => models::analyze_rust(&facts, &db, driver),
    };
    units.extend(m.units);
    let mut fields: BTreeMap<String, Vec<(String, ir::FieldType, bool)>> = BTreeMap::new();
    for model in &m.models {
        fields.insert(
            model.name.clone(),
            model
                .fields
                .iter()
                .filter(|f| !f.hidden)
                .map(|f| (f.name.clone(), f.ty.clone(), f.nullable))
                .collect(),
        );
    }

    let mut relations: routes::Relations = BTreeMap::new();
    for model in &m.models {
        relations.insert(
            model.name.clone(),
            model
                .relations
                .iter()
                // An ordered relation is reached only through its query (v0.11).
                .filter(|r| r.order.is_empty())
                .map(|r| (r.php_name.clone(), r.field.clone()))
                .collect(),
        );
    }

    let mut c = config::analyze(&facts);
    let (connection, notes) = config::connection_settings(&facts, driver, &db.schemas)?;
    if let Some(unit) = c.units.iter_mut().find(|u| u.id == "config:database") {
        unit.reasons.extend(notes);
    }
    units.extend(c.units);

    // Application services: every class under app/** and Modules/** the generators above don't
    // own (models, handlers, jobs, commands, policies live in directories it skips). Analyzed
    // before the routes: handler and middleware bodies call them through the catalog.
    let mut owned: std::collections::BTreeSet<String> =
        m.models.iter().map(|x| x.class.clone()).collect();
    owned.extend(m.kept.keys().cloned());
    owned.extend(classes::owned(&facts));
    let svc = services::analyze(&facts, &owned);
    let decided = match &options.decisions {
        Some(path) => decisions::load(path)?,
        None => Vec::new(),
    };
    // Jobs, commands and policies are translated with the handlers' app-level rules (the app's
    // own methods, the translated services), after the handlers.
    let tokens = body::login::tokens(&facts, &m.models, &db);
    let analyze_once = |session: routes::PhpSession, failing: &BTreeMap<String, report::Gap>| {
        routes::analyze_with_tables(
            &facts,
            &m.structs,
            &m.kept,
            fields.clone(),
            relations.clone(),
            (!svc.modules.is_empty()).then_some(&svc.catalog),
            &decided,
            &m.models,
            &m.query_only,
            Some(driver),
            rules == ModelRules::Rust && driver == ir::Driver::Sqlite,
            session,
            &tokens,
            failing,
            &|app, fields, relations| {
                classes::analyze(&facts, app.structs, fields, relations, Some(app))
            },
        )
    };
    // Code that sends a job whose body isn't generated is refused before it writes, so it is
    // analyzed again with the jobs found so far. That may stop a job that sends one: until no
    // other job is found, which is at most once for each.
    let analyze_routes = |session: routes::PhpSession| {
        let mut failing = BTreeMap::new();
        loop {
            let r = analyze_once(session, &failing);
            let known = failing.len();
            for (job, gap) in &r.failing_jobs {
                failing.entry(job.clone()).or_insert_with(|| gap.clone());
            }
            if failing.len() == known {
                return r;
            }
        }
    };
    let mut r = analyze_routes(routes::PhpSession::Own);
    let authenticates_sessions = facts
        .http_middleware
        .as_ref()
        .is_some_and(http_middleware::HttpMiddleware::web_authenticates_sessions);
    let first_wiring = r.wiring(&facts);
    // Whether the web routes keep PHP's session is known once the bodies are translated; then a
    // redirect that needs the session, the framework's own login (`body_login.rs`), a route that
    // asks who is logged in and a view that reads what the session keeps are gaps.
    if (r.redirect_session
        || r.own_login
        || r.views_read_session
        || authenticates_sessions
        || r.routes.web.iter().any(routes::asks_login))
        && !r.routes.web.is_empty()
        && (options.php_session || first_wiring.shares_session())
    {
        // Why the app needs PHP is what the first pass found: with PHP's session a page that reads
        // the logged-in user is a gap of its own, which would hide it.
        let first: BTreeMap<String, Vec<report::Bridged>> = r
            .units
            .into_iter()
            .filter(|u| u.status == Status::Forwarded)
            .map(|u| (u.id, u.bridged))
            .collect();
        let tenants = first_wiring.tenant || first_wiring.queue_tenant || first_wiring.end_tenant;
        r = analyze_routes(if tenants {
            routes::PhpSession::PhpWithTenants
        } else {
            routes::PhpSession::Php
        });
        for u in &mut r.units {
            if u.status == Status::Forwarded
                && let Some(bridged) = first.get(&u.id)
            {
                u.bridged.clone_from(bridged);
            }
        }
    }
    // Add the required table descriptors only after the model and relation
    // analysis. In particular, a polymorphic relation must never see them.
    m.models.extend(
        m.query_only
            .into_iter()
            .filter(|model| r.aggregate_tables.contains(&model.class)),
    );
    let jobs = std::mem::replace(
        &mut r.classes,
        classes::Output {
            jobs: Vec::new(),
            commands: Vec::new(),
            policies: Vec::new(),
            units: Vec::new(),
            coverage: report::Coverage::default(),
        },
    );
    units.extend(jobs.units);
    // The app's own methods the handlers call (`src/app_code.rs`), one unit each.
    for f in &r.app_fns {
        let mut unit = Unit::new(
            Kind::Function,
            format!("function:{}", f.key),
            if f.body.is_ok()
                && f.cut.is_none()
                && f.runtime_gaps.is_empty()
                && f.tx_runtime_gaps.is_empty()
            {
                Status::Generated
            } else {
                Status::Partial
            },
        )
        .file("src/app_code.rs")
        .source(Some(f.source.clone()))
        .detail("rust", &f.rust);
        // A function whose body isn't translated isn't written: nothing of it runs.
        unit = report::counts(
            unit,
            1,
            usize::from(f.body.is_ok() && f.cut.is_none()),
            f.counts.expressions,
            if f.body.is_ok() {
                f.counts.translated
            } else {
                0
            },
        );
        if let Err(gaps) = &f.body {
            unit = unit.reason("not translated: the calls of it are gaps");
            unit.gaps = gaps.clone();
        } else if let Some(cut) = &f.cut {
            // Translated up to a guard prefix: its callers stop where it stops (501), so it isn't
            // translated in full and doesn't count as such.
            unit = unit
                .reason(format!(
                    "guard prefix: translated up to {} (its first {}), 501 from there; nothing before it writes",
                    cut.location, cut.reason
                ))
                .detail("cut", &cut.location)
                .detail("cut_reason", cut.reason);
            unit.gaps = cut.gaps.clone();
        } else if !f.runtime_gaps.is_empty() || !f.tx_runtime_gaps.is_empty() {
            unit = unit.reason(
                "The analysis covers the full body. The listed gaps identify paths that require a 501 response.",
            );
            unit.gaps = f.runtime_gaps.clone();
            for g in &f.tx_runtime_gaps {
                if !unit.gaps.contains(g) {
                    unit.gaps.push(g.clone());
                }
            }
        }
        units.push(unit);
    }
    for d in &r.decided {
        if d.answer == "anyone" {
            warnings.push(format!(
                "decision `{}` ({} at {}) lets anyone submit `{}`: an explicit human answer, never a default",
                d.decision, d.by, d.at, d.unit
            ));
        }
    }
    let mut bridge = r.wiring(&facts);
    bridge.php_session = options.php_session && !r.routes.web.is_empty();
    if r.routes.web.is_empty() || !bridge.shares_session() {
        // The app's own session keeps what its redirects flash.
        bridge.session_flash.clear();
    }
    units.extend(r.units);
    let disks = r.disks;
    // `adapter_call`: each wired package call is `bridged` on its handler's unit.
    for a in &r.adapters {
        if let Some(u) = units.iter_mut().find(|u| u.id == a.unit) {
            u.bridged.push(report::Bridged {
                strategy: report::Bridge::AdapterCall,
                construct: a.package.clone(),
                location: Some(a.location.clone()),
                how: format!(
                    "`{}` through the bridge: the adapter `{}.{}` (cognate/bridge-adapters.json; `cargo cognate bridge adapters` writes the PHP class {}){}",
                    a.method
                        .chain
                        .iter()
                        .map(|(m, _)| format!("->{m}()"))
                        .collect::<String>(),
                    a.service,
                    a.method.name,
                    a.class,
                    a.evidence
                        .as_ref()
                        .map(|e| format!(". Why PHP: {e}"))
                        .unwrap_or_default()
                ),
            });
        }
    }
    // `session_write`: each write to the PHP session is `bridged` on its handler's unit; its keys
    // go to the PHP side's allow list (`routes::Output::wiring`).
    for (unit, w) in &r.session_writes {
        if let Some(u) = units.iter_mut().find(|u| &u.id == unit) {
            let keys: Vec<String> = w
                .keys
                .iter()
                .map(|(k, how)| {
                    if how == &format!("'{k}'") {
                        format!("`{k}`")
                    } else {
                        format!("`{k}` (`{how}`)")
                    }
                })
                .collect();
            u.bridged.push(report::Bridged {
                strategy: report::Bridge::SessionWrite,
                construct: w.construct.clone(),
                location: Some(w.location.clone()),
                how: if keys.is_empty() {
                    "through the bridge (POST /_cognate-bridge/session/write), sent with the response".to_owned()
                } else {
                    format!(
                        "through the bridge (POST /_cognate-bridge/session/write), sent with the response; keys {}, listed in cognate-bridge.session.keys",
                        keys.join(", ")
                    )
                },
            });
        }
    }
    let request_context = r.request_context;
    let paginates = r.pages;
    let likes = r.likes;
    let request_properties = r.request_properties.clone();
    let (pivot_writes, pivots) = (r.pivot_writes, r.pivots);
    let (redirect_session, pulls_intended) = (r.redirect_session, r.pulls_intended);
    let reads = |class| {
        let http = facts.http_middleware.as_ref();
        http.is_some_and(|http| http.reads(class))
    };
    let filament_notifications =
        !r.routes.web.is_empty() && reads(http_middleware::FILAMENT_NOTIFICATIONS);
    let inertia_redirects = reads(http_middleware::INERTIA_REDIRECTS);
    let records = r.records.clone();
    // The `web` group's CSRF middleware, as the app configures it. It matters where the
    // generated app answers the group's requests with PHP's session: a bridge app.
    let csrf_settings = csrf_config(&facts, &r.routes);
    let php_session = bridge.shares_session() && !r.routes.web.is_empty();
    bridge_package_config(&mut units, &bridge);
    let mut coverage = r.coverage;
    for f in &r.app_fns {
        coverage.methods_total += 1;
        coverage.expressions_total += f.counts.expressions;
        if f.body.is_ok() {
            coverage.expressions_translated += f.counts.translated;
            if f.cut.is_none() {
                coverage.methods_translated += 1;
            }
        }
    }
    coverage.methods_total += jobs.coverage.methods_total;
    coverage.methods_translated += jobs.coverage.methods_translated;
    coverage.expressions_total += jobs.coverage.expressions_total;
    coverage.expressions_translated += jobs.coverage.expressions_translated;

    units.extend(svc.units);
    coverage.methods_total += svc.coverage.methods_total;
    coverage.methods_translated += svc.coverage.methods_translated;
    coverage.expressions_total += svc.coverage.expressions_total;
    coverage.expressions_translated += svc.coverage.expressions_translated;

    // The base migration: every table of the default schema except Laravel's own `migrations` and the
    // queue's of an app that was generated before.
    let default_schema = db.schemas.first().cloned();
    let mut migration = ir::Migration {
        mysql,
        ..Default::default()
    };
    for t in &db.tables {
        if t.name == "migrations" {
            migration.skipped.push((
                t.name.clone(),
                "Laravel's migration history is excluded from the generated base schema".to_owned(),
            ));
            continue;
        }
        if t.schema.is_some() && t.schema != default_schema {
            migration.skipped.push((
                format!("{}.{}", t.schema.as_deref().unwrap_or(""), t.name),
                "a table outside the default schema (a tenant schema): stancl/tenancy has no counterpart in the generated app, so per-tenant schemas aren't created".to_owned(),
            ));
            continue;
        }
        if generated_tables.contains(&t.name) {
            migration.skipped.push((
                t.name.clone(),
                "a table of a generated app's own, which that app's migration makes".to_owned(),
            ));
            continue;
        }
        migration.tables.push(t.clone());
    }
    for v in &db.views {
        if driver == ir::Driver::MySql {
            migration.skipped.push((
                v.name.clone(),
                "a view: MySQL keeps its text with the name of its own database, so the generated migration doesn't create it".to_owned(),
            ));
            continue;
        }
        if v.schema.is_none() || v.schema == default_schema {
            migration.views.push(v.clone());
        }
    }
    let mut mig = Unit::new(
        Kind::Migration,
        "migration:base",
        if migration
            .skipped
            .iter()
            .any(|(t, _)| t != "migrations" && !generated_tables.contains(t))
        {
            Status::Partial
        } else {
            Status::Generated
        },
    )
    .file("database/migrations/0001_01_01_000000_cognate_base_schema.rs")
    .detail("tables", migration.tables.len())
    .detail("views", migration.views.len());
    for (t, why) in &migration.skipped {
        mig = mig.reason(format!("`{t}` left out: {why}"));
    }
    units.push(mig);

    // Localization: generated when the app has language files or a translated body uses them.
    let uses = lang_uses(&r.handlers, &jobs.jobs, &jobs.commands, &jobs.policies)
        + r.middleware
            .iter()
            .filter(|m| m.body.as_deref().is_some_and(body::sets_request_locale))
            .count()
        + r.app_fns.iter().filter(|f| f.locale).count();
    let loaded = facts.lang();
    let lang = (loaded.has_files || uses > 0).then(|| loaded.lang.clone());
    let lang_summary = lang.as_ref().map(|l| {
        let mut locales: Vec<String> = l.json.iter().map(|(loc, _)| loc.clone()).collect();
        locales.extend(l.groups.iter().map(|g| g.locale.clone()));
        locales.sort();
        locales.dedup();
        let setting = |s: &ir::LangSetting| match &s.env {
            Some(env) => format!("env('{env}', '{}')", s.default),
            None => format!("'{}'", s.default),
        };
        report::LangSummary {
            locales,
            groups: l.groups.len(),
            lines: l.groups.iter().map(|g| lang_leaves(&g.lines)).sum(),
            json_lines: l.json.iter().map(|(_, lines)| lines.len()).sum(),
            locale: setting(&l.locale),
            fallback_locale: setting(&l.fallback),
            uses,
        }
    });
    if lang.is_some() {
        units.extend(loaded.units.iter().cloned());
        warnings.extend(loaded.warnings.iter().cloned());
    }

    // The app's exception rendering: `withExceptions` render callbacks.
    let exc = exceptions::analyze(&facts, lang.is_some());
    // Laravel's HTML error pages, after the render callbacks (PHP runs those first).
    let pages = error_pages::analyze(&facts, lang.is_some(), &exc);
    units.extend(exc.units);
    units.push(pages.unit);
    let mut views = r.views;
    for (path, template) in pages.views {
        if !views.iter().any(|(p, _)| *p == path) {
            views.push((path, template));
        }
    }
    views.sort_by(|a, b| a.0.cmp(&b.0));
    // Services (and methods) only forwarded routes reach run in PHP: their package constructs
    // are bridged and their untranslated methods counted as forwarded, not as gaps.
    forwarded::bridge_forward_only_services(&facts, &bridge, &mut units, &mut coverage);

    // (c) gaps: every dynamic construct in a unit's PHP, wherever its translation stopped.
    dynamic::annotate(&facts, &mut units);

    // Files the PHP parser can't read in full: nothing read from them counts as complete.
    if let Some(at) = facts.unexpected_unparsed() {
        return Err(Error::new(format!(
            "{at}: the PHP parser can't read this file in full, and the generator read it"
        )));
    }
    unparsed::note(&facts, &mut units, &mut warnings);

    let package = options
        .package
        .clone()
        .unwrap_or_else(|| package_name(&facts.app_name()));
    let has_services = !svc.modules.is_empty();
    let config_used = config::used(&facts);
    let mut app = ir::App {
        package,
        php_app: facts.app_name(),
        driver,
        requires_db_sticky: c.requires_db_sticky,
        journal_mode: c.journal_mode,
        connection,
        models: m.models,
        enums: m.enums,
        morphs: m.morphs,
        migration,
        sections: c.sections,
        routes: r.routes,
        writing_middleware: r
            .middleware
            .iter()
            .filter(|m| m.body.is_some() && !flash::writes_nothing(&facts, m))
            .map(|m| (m.module.clone(), m.php_class.clone()))
            .collect(),
        middleware: r.middleware,
        handlers: r.handlers,
        inputs: r.inputs,
        dispatchers: r.dispatchers,
        rust_order: r.rust_order,
        health: r.health,
        views,
        jobs: jobs.jobs,
        commands: jobs.commands,
        policies: jobs.policies,
        bridge,
        cognate: options.cognate.clone(),
        disks,
        redirects: r.redirects,
        lang,
        services: svc.modules,
        service_calls: svc.calls,
        error_render: exc.render,
        error_pages: pages.pages,
        error_json: pages.json,
        php_config: config::php_config(
            &facts,
            &svc.config_keys
                .iter()
                .chain(r.config_keys.iter())
                .cloned()
                // `config($key)` with a computed key (in a service or an island) reads any of
                // the app's own settings.
                .chain(if !has_services {
                    std::collections::BTreeSet::new()
                } else {
                    let mut files = config::app_files(&facts);
                    files.extend(config_used.read.iter().cloned());
                    files
                })
                .collect(),
            &config_used.set,
        ),
        timezone: lang::app_setting(&facts, "timezone", "APP_TIMEZONE", "UTC", &mut Vec::new()),
        app_fns: r
            .app_fns
            .iter()
            .filter(|f| f.body.is_ok())
            .cloned()
            .collect(),
        queue: r.queue.clone(),
        request_context,
        likes,
        request_properties,
        pages: paginates,
        pivot_writes,
        pivots,
        redirect_session,
        pulls_intended,
        filament_notifications,
        inertia_redirects,
        laravel_major: csrf::laravel_major(&facts),
        laravel_rules,
        symfony_rules: symfony_rules::read(&facts),
        rounding: facts.php_range.rounding().ok(),
        php_versions: facts.php_range.versions(),
        guards: guards::Guards::default(),
        records,
        http_client: r.http_client,
        php_cache: r.php_cache.clone(),
        progress_newline_by_step: progress_newline_by_step(&facts),
        guzzle_major: guzzle_major(&facts),
        csrf: csrf_settings,
        http: facts.http_settings.clone(),
        flash_readers: r.flash_readers.clone(),
        session_writers: r.session_writers.clone(),
        session_stops: Vec::new(),
        tokens: r.own_tokens.then(|| tokens.ok()).flatten(),
        validates_first: r.validates_first.clone(),
    };
    // The calls that round a float, when the app's PHP versions round some differently.
    app.guards = guards::read(&facts, &app, &units);
    app.bridge.leaves_routes = options.untranslated == Untranslated::Php;
    if app.bridge.leaves_routes {
        app.bridge.stored = effects::stored(&app);
    }
    app.bridge.php = options.php.map(|(major, minor)| format!("{major}.{minor}"));
    let mut review_items = r.review;
    if php_session && let Some(item) = csrf::review(&app.csrf) {
        review_items.push(item);
        review_items.sort_by(|a, c| a.unit.cmp(&c.unit));
    }
    let mut review_file = None;
    if !review_items.is_empty() {
        // Dated like the facts it was read from, so the same inputs give the same bytes.
        let at = facts
            .php_facts_generated_at
            .as_deref()
            .map(|d| d.chars().take(10).collect::<String>())
            .unwrap_or_else(|| "undated".to_owned());
        review::finish(&mut review_items, &at);
        review_file = Some(OutFile {
            path: "cognate/review.json".to_owned(),
            contents: review::file(&review_items),
        });
    }

    warnings.extend(r.queue.as_ref().and_then(body::tx::worker_warning));
    if facts.audit.is_none() {
        warnings.push("no audit.json given: package routes and config files are recognised by namespace and name only".to_owned());
    }
    let forward_guard = facts.forward_guard.as_ref().map(|policy| {
        for kind in ["raw", "uploads", "headers", "warnings"] {
            if let Some(entries) = policy[kind].as_array() {
                for entry in entries.iter().filter_map(|v| v.as_str()) {
                    warnings.push(format!("PHP request guard ({kind}): {entry}"));
                }
            }
        }
        // A prefix has no matched ID. Preserve router order, including earlier
        // routes with no permissions, and share the connector's compiled patterns.
        let mut policy = policy.clone();
        if policy.get("raw").is_some() || policy.get("uploads").is_some() {
            let mut ordered: Vec<_> = facts.routes.iter().collect();
            ordered.sort_by_key(|r| r.order.unwrap_or(usize::MAX));
            policy["routes"] = serde_json::Value::Array(
                ordered
                    .into_iter()
                    .map(|r| {
                        let domain = r.domain.as_deref();
                        let compiled = connector::compile(&r.uri, domain, &r.wheres);
                        serde_json::json!({
                            "id": connector::route_id(&r.methods, domain, &r.uri),
                            "methods": r.methods,
                            "regex": compiled.regex,
                            "host_regex": compiled.host_regex,
                            "scheme": r.scheme,
                            "approx": !compiled.approx.is_empty(),
                        })
                    })
                    .collect(),
            );
        }
        OutFile {
            path: "cognate/forward-guard.json".to_owned(),
            contents: serde_json::to_string_pretty(&policy).expect("JSON policy") + "\n",
        }
    });
    app.bridge.forward_policy = forward_guard.as_ref().map(|f| f.contents.clone());
    let deferred = deferred(&facts);
    let mut report = Report {
        schema: report::SCHEMA,
        generator: report::Generator {
            name: "cognate-gen",
            version: env!("CARGO_PKG_VERSION"),
        },
        // The target that renders the analysis names itself (`render`).
        target: report::Target {
            id: "",
            laravel_rust: "",
        },
        inputs: report::Inputs {
            app: facts.app_name(),
            php_facts: report::InputFile {
                schema: facts.php_facts_schema.clone(),
                generated_at: facts.php_facts_generated_at.clone(),
                sources: facts.sources.clone(),
            },
            audit: facts.audit.as_ref().map(|a| report::InputFile {
                schema: a["schema"].as_str().unwrap_or("").to_owned(),
                generated_at: a["generated_at"].as_str().map(str::to_owned),
                sources: None,
            }),
            database: report::DatabaseInput {
                driver: db.driver.clone(),
                schemas: db.schemas.clone(),
                tables: db.tables.len(),
                views: db.views.len(),
            },
        },
        summary: report::Summary::default(),
        routes: r.summary,
        coverage,
        lang: lang_summary,
        session: (!app.routes.web.is_empty()).then_some(if php_session { "php" } else { "own" }),
        needs_php: report::NeedsPhp::of(&app.bridge, &units),
        units,
        needs_decision: r.decisions,
        decided: r.decided,
        derived: r.derived,
        review: review_items,
        gaps: Vec::new(),
        bridge: report::BridgeSummary::default(),
        deferred,
        known_differences: Vec::new(),
        warnings,
        diff_coverage: None,
    };
    if driver == ir::Driver::Postgres {
        report_postgres_rollbacks(&app, &mut report);
    }
    queue_sites::note_refusals(&app, &mut report);
    report.finish();
    if let Some(path) = &options.diff {
        let results = diff_coverage::load(path)?;
        diff_coverage::apply(&mut report, &results, &app.csrf.checked_routes);
    }
    Ok(Analysis {
        app,
        report,
        review: review_file,
        forward_guard,
        schema: db,
    })
}

/// The handler runs in full. A PostgreSQL rollback after a caught statement error
/// changes the response without introducing a stub or changing the translated code.
fn report_postgres_rollbacks(app: &ir::App, report: &mut Report) {
    use body::tx::InsertCatch;
    let mut affected = std::collections::BTreeMap::new();
    for handler in app.handlers.iter().flat_map(|module| &module.handlers) {
        if let body::Body::Translated(t) = &handler.body
            && t.cut.is_none()
            && let Some(catch) = body::tx::insert_catch(&t.stmts)
        {
            let why = match catch {
                InsertCatch::AbortedCommit => concat!(
                    "PostgreSQL can roll back a transaction after a caught insert error. ",
                    "The generated handler returns 500 on that rollback even when PHP returns success."
                ),
                InsertCatch::QueryException => concat!(
                    "The generated handler cannot match a PostgreSQL insert error to PHP's ",
                    "QueryException inside this transaction. It rolls back and returns 501."
                ),
            };
            affected.insert(format!("handler:{}", handler.php), why);
            affected.extend(handler.routes.iter().map(|r| (format!("route:{r}"), why)));
        }
    }
    for unit in &mut report.units {
        if unit.status == Status::Generated
            && let Some(&why) = affected.get(&unit.id)
        {
            unit.status = Status::Partial;
            unit.reasons.push(why.to_owned());
            if unit.kind == Kind::Route {
                report.warnings.push(format!("{} - {why}", unit.id));
            }
        }
    }
}

/// The `web` group's CSRF configuration (`csrf.rs`), with the routes that leave the middleware
/// out mapped to the Laravel Rust routes that answer them. A Laravel Rust route that stands for
/// PHP routes with and without the middleware can't be checked as PHP checks each: unread.
fn csrf_config(facts: &facts::Facts, routes: &ir::Routes) -> ir::CsrfConfig {
    let read = csrf::analyze(facts);
    let mut config = read.config;
    let same = |w: &ir::Route, x: &csrf::ExcludedRoute| {
        w.php_uri.trim_start_matches('/') == x.uri.trim_start_matches('/')
            && w.domain == x.domain
            && w.methods.iter().any(|m| x.methods.contains(m))
    };
    for x in &read.excluded {
        for w in routes.web.iter().filter(|w| same(w, x)) {
            let entry = ir::CsrfExcludedRoute {
                methods: x.methods.clone(),
                domain: x.domain.clone(),
                uri: w.uri.clone(),
                php: format!("{} {}", x.methods.join("|"), x.uri),
            };
            if !config.excluded_routes.contains(&entry) {
                config.excluded_routes.push(entry);
            }
        }
    }
    let excluded_php = |w: &ir::Route| read.excluded.iter().any(|x| same(w, x));
    for w in routes.web.iter().filter(|w| !excluded_php(w)) {
        if config.excluded_routes.iter().any(|e| {
            e.uri == w.uri
                && e.domain == w.domain
                && w.methods.iter().any(|m| {
                    e.methods.contains(m) && !matches!(m.as_str(), "GET" | "HEAD" | "OPTIONS")
                })
        }) {
            config.unread.push(format!(
                "The generated route {} {} combines PHP routes with and without CSRF middleware",
                w.methods.join("|"),
                w.php_uri
            ));
        }
    }
    config
}

/// A package's own config file stays with the package in PHP. When the Rust app reaches the
/// package through the bridge, the config's (b) gap becomes a bridged construct; config files
/// only PHP reads (module discovery) need nothing on the Rust side.
fn bridge_package_config(units: &mut [Unit], bridge: &ir::BridgeWiring) {
    for u in units.iter_mut().filter(|u| u.kind == Kind::Config) {
        let mut kept = Vec::new();
        for g in std::mem::take(&mut u.gaps) {
            let package = g
                .construct
                .strip_suffix(" configuration")
                .filter(|_| g.class == report::GapClass::ThirdParty)
                .map(str::to_owned);
            let Some(package) = package else {
                kept.push(g);
                continue;
            };
            if let Some(f) = bridge
                .forward
                .iter()
                .find(|f| f.packages.contains(&package))
            {
                u.bridged.push(report::Bridged {
                    strategy: report::Bridge::HttpForward,
                    construct: g.construct.clone(),
                    location: g.location.clone(),
                    how: format!(
                        "`{package}` reads these settings in PHP. The generated app forwards its routes under `{}`",
                        f.prefix
                    ),
                });
            } else if package == "nwidart/laravel-modules" {
                u.reasons.push("The PHP app uses this package for module discovery. The generator reads `Modules/` directly.".to_owned());
            } else {
                kept.push(g);
            }
        }
        u.gaps = kept;
    }
}

/// How many translated bodies translate or read the locale (handlers, helpers, jobs, commands,
/// policy abilities).
fn lang_uses(
    handlers: &[ir::HandlerModule],
    jobs: &[ir::Job],
    commands: &[ir::Command],
    policies: &[ir::Policy],
) -> usize {
    let starts_with_locale = |stmts: &Option<Vec<body::S>>| matches!(stmts.as_deref(), Some([body::S::Let { name, .. }, ..]) if name == body::LOCALE_VAR);
    let handlers = handlers
        .iter()
        .flat_map(|m| m.handlers.iter().chain(m.helpers.iter()))
        .filter(|h| match &h.body {
            body::Body::Translated(t) => t
                .params
                .iter()
                .any(|p| matches!(p, body::HParam::Locale { .. })),
            body::Body::Stub(_) => false,
        })
        .count();
    let jobs = jobs.iter().filter(|j| starts_with_locale(&j.body)).count();
    let commands = commands
        .iter()
        .filter(|c| starts_with_locale(&c.body))
        .count();
    let policies = policies
        .iter()
        .flat_map(|p| p.methods.iter())
        .filter(|m| starts_with_locale(&m.body))
        .count();
    handlers + jobs + commands + policies
}

fn lang_leaves(lines: &[(String, ir::LangNode)]) -> usize {
    lines
        .iter()
        .map(|(_, n)| match n {
            ir::LangNode::Group(items) => lang_leaves(items),
            _ => 1,
        })
        .sum()
}

/// What isn't generated yet, counted from the audit when there is one. Jobs, commands and
/// policies are generated since v0.2 (see `classes`).
fn deferred(facts: &facts::Facts) -> Vec<Deferred> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    if let Some(units) = facts
        .audit
        .as_ref()
        .and_then(|a| a["inventory"]["units"].as_array())
    {
        for u in units {
            let layer = u["layer"].as_str().unwrap_or("");
            let kind = match layer {
                "test" => "feature tests (#[laravel::test])",
                "form_request" => "form requests",
                "listener" | "event" | "events_listeners" => "events and listeners",
                "notification_mail" | "notification" | "mail" => "notifications and mail",
                _ => continue,
            };
            *counts.entry(kind).or_default() += 1;
        }
    }
    let note = |k: &str| match k {
        "feature tests (#[laravel::test])" => {
            "planned for v0.3: the differential test replays the same requests against both apps meanwhile"
        }
        _ => "planned for v0.3",
    };
    let mut out: Vec<Deferred> = counts
        .into_iter()
        .map(|(k, n)| Deferred {
            kind: k.to_owned(),
            count: n,
            note: note(k).to_owned(),
        })
        .collect();
    if out.is_empty() {
        out.push(Deferred {
            kind: "feature tests (#[laravel::test])".to_owned(),
            count: 0,
            note: format!(
                "{} (no audit.json to count them)",
                note("feature tests (#[laravel::test])")
            ),
        });
    }
    out
}

/// `my-shop` -> `my-shop-rust`.
pub fn package_name(app: &str) -> String {
    let mut s: String = app
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    while s.contains("--") {
        s = s.replace("--", "-");
    }
    let s = s.trim_matches('-');
    let s = if s.is_empty() || s.starts_with(|c: char| c.is_ascii_digit()) {
        format!("app-{s}")
    } else {
        s.to_owned()
    };
    format!("{s}-rust")
}

/// The marker that says a directory holds generated output (so it may be overwritten).
pub const MARKER: &str = "cognate/report.json";

/// Writes the files, `cognate/report.json` and `cognate/schema.json` into `out`. Refuses a
/// non-empty directory without the marker, and a directory inside the app.
pub fn write(generated: &Generated, app_dir: &Path, out: &Path) -> Result<Vec<PathBuf>> {
    let app = app_dir
        .canonicalize()
        .unwrap_or_else(|_| app_dir.to_path_buf());
    let out_abs = absolute(out);
    if out_abs.starts_with(&app) {
        return Err(Error::new(format!(
            "refusing to write into the app itself: {}",
            out.display()
        )));
    }
    if out.exists() {
        let non_empty = std::fs::read_dir(out)
            .map(|mut d| d.next().is_some())
            .unwrap_or(false);
        if non_empty && !out.join(MARKER).is_file() {
            return Err(Error::new(format!(
                "{} isn't empty and wasn't written by Cognate for Laravel (no {MARKER}); pick another --out",
                out.display()
            )));
        }
        // A later installation can still load a manifest or PHP config left
        // by a previous run. Refuse before writing even the first new file.
        let mut stale = Vec::new();
        for rel in [
            "cognate/bridge-adapters.json",
            "cognate/forward-guard.json",
            "cognate/php/cognate-bridge.php",
        ] {
            if generated.files.iter().any(|file| file.path == rel) {
                continue;
            }
            match out.join(rel).symlink_metadata() {
                Ok(_) => stale.push(rel),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(Error::new(format!(
                        "can't inspect {}: {e}",
                        out.join(rel).display()
                    )));
                }
            }
        }
        if !stale.is_empty() {
            return Err(Error::new(format!(
                "{} contains bridge files this run would leave behind: {}. Choose an empty --out or review and remove those files first.",
                out.display(),
                stale.join(", ")
            )));
        }
    }
    let mut written = Vec::new();
    let mut put = |rel: &str, contents: &str| -> Result<()> {
        let rel_path = Path::new(rel);
        if rel_path
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
        {
            return Err(Error::new(format!("refusing the output path {rel}")));
        }
        let path = out.join(rel_path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| Error::new(format!("can't create {}: {e}", parent.display())))?;
        }
        std::fs::write(&path, contents)
            .map_err(|e| Error::new(format!("can't write {}: {e}", path.display())))?;
        written.push(path);
        Ok(())
    };
    for f in &generated.files {
        put(&f.path, &f.contents)?;
    }
    let schema = serde_json::to_string_pretty(&generated.schema)
        .map_err(|e| Error::new(e.to_string()))?
        + "\n";
    put("cognate/schema.json", &schema)?;
    let report = serde_json::to_string_pretty(&generated.report)
        .map_err(|e| Error::new(e.to_string()))?
        + "\n";
    put(MARKER, &report)?;
    Ok(written)
}

fn absolute(p: &Path) -> PathBuf {
    if let Ok(c) = p.canonicalize() {
        return c;
    }
    let base = std::env::current_dir().unwrap_or_default();
    let joined = base.join(p);
    let mut out = PathBuf::new();
    for c in joined.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// A short terminal summary of a report.
pub fn summary(report: &Report) -> String {
    let mut s = String::new();
    use std::fmt::Write as _;
    let _ = writeln!(
        s,
        "target {} ({})",
        report.target.id,
        report.target.version()
    );
    for (kind, statuses) in &report.summary.by_kind {
        let parts: Vec<String> = statuses.iter().map(|(k, v)| format!("{v} {k}")).collect();
        let _ = writeln!(s, "  {kind:<11} {}", parts.join(", "));
    }
    let r = &report.routes;
    let _ = writeln!(
        s,
        "routes: {} in route:list, {} registered, {} complete (body translated and every middleware mapped), {} with a translated body behind a stubbed middleware",
        r.total, r.registered, r.complete, r.body_only
    );
    if r.forwarded > 0 {
        let _ = writeln!(
            s,
            "forwarded to PHP: {} (PHP answers these routes; none is counted as complete)",
            r.forwarded
        );
    }
    if let Some(p) = &r.php {
        s.push_str(&php_routes::summary(p));
    }
    let c = &report.coverage;
    let _ = writeln!(
        s,
        "bodies: {}/{} handler bodies translated; {}/{} PHP expressions in translated statements",
        c.methods_translated, c.methods_total, c.expressions_translated, c.expressions_total
    );
    if c.methods_forwarded > 0 {
        let _ = writeln!(
            s,
            "  {} more bodies run in PHP: methods of classes only forwarded package code uses",
            c.methods_forwarded
        );
    }
    if report.needs_php.is_empty() {
        s.push_str("needs the PHP app: no, the generated app runs on its own\n");
    } else {
        s.push_str("needs the PHP app: yes");
        if report.session == Some("php") {
            s.push_str(", and web routes use its session");
        }
        s.push_str(". The app runs on its own once these are changed or removed:\n");
        for n in &report.needs_php {
            let _ = writeln!(s, "  {}: {}", n.part, n.why);
        }
    }
    if let Some(d) = &report.diff_coverage {
        let _ = writeln!(s, "{}", diff_coverage::summary_line(d));
    }
    s.push_str(&late::summary(report));
    if !report.needs_decision.is_empty() {
        let _ = writeln!(
            s,
            "needs_decision: {} (the code denies until decided)",
            report.needs_decision.len()
        );
    }
    if !report.review.is_empty() {
        let _ = writeln!(
            s,
            "review: {} (cognate/review.json; the generated code refuses until answered)",
            report.review.len()
        );
    }
    for d in &report.known_differences {
        let _ = writeln!(
            s,
            "known difference: {} (`{}`, {}): {}",
            d.what,
            d.path,
            d.treatment(),
            d.why
        );
    }
    for w in &report.warnings {
        let _ = writeln!(s, "warning: {w}");
    }
    s
}

/// How the app's own Symfony Console breaks the progress bar's lines when the output isn't
/// decorated: 8.1's `ProgressBar::overwrite()` breaks before every redraw past step 0
/// (`elseif ($this->step > 0)`), 7.4 and 8.2 before every redraw but the first
/// (`elseif (null !== $this->previousMessage)`). Read from the app's `vendor/`; without it, the
/// later form.
fn progress_newline_by_step(facts: &facts::Facts) -> bool {
    std::fs::read_to_string(
        facts
            .app_dir
            .join("vendor/symfony/console/Helper/ProgressBar.php"),
    )
    .is_ok_and(|source| source.contains("elseif ($this->step > 0)"))
}

/// The major version of the app's Guzzle (its default `User-Agent` is `GuzzleHttp/<major>`,
/// `Client::defaultUserAgent()`): `ClientInterface::MAJOR_VERSION` in the app's `vendor/`, else
/// the version `composer.lock` pins, else 7 (Laravel 13's minimum).
fn guzzle_major(facts: &facts::Facts) -> u32 {
    if let Ok(source) = std::fs::read_to_string(
        facts
            .app_dir
            .join("vendor/guzzlehttp/guzzle/src/ClientInterface.php"),
    ) && let Some(rest) = source.split("MAJOR_VERSION = ").nth(1)
        && let Ok(n) = rest
            .chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>()
            .parse()
    {
        return n;
    }
    if let Ok(text) = std::fs::read_to_string(facts.app_dir.join("composer.lock"))
        && let Ok(lock) = serde_json::from_str::<serde_json::Value>(&text)
        && let Some(v) = lock["packages"].as_array().and_then(|p| {
            p.iter()
                .find(|x| x["name"] == "guzzlehttp/guzzle")
                .and_then(|x| x["version"].as_str())
        })
        && let Ok(n) = v
            .trim_start_matches('v')
            .split('.')
            .next()
            .unwrap_or("")
            .parse()
    {
        return n;
    }
    7
}
