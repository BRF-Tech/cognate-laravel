//! Replaying a recording against the targets and building the report.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::compare::{
    self, Difference, FactContext, Noise, Observation, apply_id_map, flat_ids, id_map, schema_of,
    wildcard,
};
use crate::config::{Clock, Config, NoiseScope, glob};
use crate::http::{self, Client};
use crate::normalize::Normalizer;
use crate::pg::{self, PgConn};
use crate::recording::{RecordedRequest, Recording};
use crate::report::{
    Fidelity, Generator, Outcome, RecordingInfo, Report, RequestResult, RouteResult, Settings,
    StatusMismatch, Summary, Tally, TargetAnswer, TargetInfo, TestResult,
};
use crate::snapshot::{DbState, Snapshot, diff_states};
use crate::target::{self, PhpTarget, Target, TargetDb};
use crate::{Error, Result, db, io_error};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reset {
    /// Every request starts from its recorded snapshot.
    Request,
    /// Each test starts from the snapshot of its first request; later requests of the test
    /// see what the earlier ones wrote on that target.
    Test,
}

#[derive(Debug, Clone)]
pub enum Candidate {
    /// An app copy (`cognate-diff copy`), started as a PHP target.
    App(PathBuf),
    /// Anything listening on a base URL.
    Url {
        url: String,
        /// `path/to/db.sqlite` or `pgsql:cognate_<name>`; reset before and read after each request.
        db: Option<String>,
        token: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct Options {
    pub recording: PathBuf,
    pub app: Option<PathBuf>,
    pub candidate: Option<Candidate>,
    pub secondary: bool,
    pub config: Option<PathBuf>,
    pub out: Option<PathBuf>,
    pub work: Option<PathBuf>,
    pub reset: Reset,
    pub php: String,
    pub env: Vec<(String, String)>,
    /// Globs over the route key (`POST posts*`) or the test name.
    pub only: Vec<String>,
    pub limit: Option<usize>,
    pub progress: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            recording: PathBuf::new(),
            app: None,
            candidate: None,
            secondary: true,
            config: None,
            out: None,
            work: None,
            reset: Reset::Request,
            php: "php".to_owned(),
            env: Vec::new(),
            only: Vec::new(),
            limit: None,
            progress: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Driver {
    Sqlite,
    Pg,
    None,
}

/// The snapshot a target's database is reset to, built once per snapshot hash.
enum Template {
    Sqlite(PathBuf),
    Pg(String),
}

struct Prepared {
    hash: String,
    template: Template,
    before: DbState,
}

/// Per-request work kept for the second pass (route-wide noise).
struct Pending {
    result: RequestResult,
    noise: Noise,
    candidate: Vec<Difference>,
    /// The recorded request failed for a setup reason (`crate::setup`).
    setup: Option<crate::setup::SetupGap>,
}

fn log(progress: bool, message: &str) {
    if progress {
        eprintln!("[cognate-diff] {message}");
    }
}

fn database_label(db: &TargetDb) -> Option<String> {
    match db {
        TargetDb::None => None,
        TargetDb::Sqlite(p) => Some(p.display().to_string()),
        TargetDb::Pg { database, .. } => Some(format!("pgsql:{database}")),
    }
}

pub fn run(o: &Options) -> Result<Report> {
    let rec = Recording::load(&o.recording)?;
    let config = match &o.config {
        Some(p) => Config::load(p)?,
        None => Config::default(),
    };
    let app = match o.app.clone().or_else(|| rec.app_copy()) {
        Some(a) => a,
        None => {
            return Err(Error::Config(
                "no app copy: pass --app (the recording's manifest.json names none)".to_owned(),
            ));
        }
    };

    let mut drivers: BTreeMap<String, usize> = BTreeMap::new();
    for r in &rec.requests {
        if let Some(d) = &r.db_driver {
            *drivers.entry(d.clone()).or_default() += 1;
        }
    }
    let driver_name = drivers
        .iter()
        .max_by_key(|(_, n)| **n)
        .map(|(d, _)| d.clone());
    let driver = match driver_name.as_deref() {
        Some("sqlite") => Driver::Sqlite,
        Some("pgsql") => Driver::Pg,
        _ => Driver::None,
    };

    let mut env = target::phpunit_env(&app);
    env.extend(config.env.clone());
    env.extend(o.env.iter().cloned());
    let connection = rec
        .context
        .db_connection
        .clone()
        .unwrap_or_else(|| driver_name.clone().unwrap_or_else(|| "sqlite".to_owned()));
    if let Some(app_env) = &rec.context.app_env {
        env.entry("APP_ENV".to_owned())
            .or_insert_with(|| app_env.clone());
    }

    let work = match &o.work {
        Some(w) => w.clone(),
        None => rec
            .dir
            .parent()
            .map(|p| p.join("replay"))
            .unwrap_or_else(|| rec.dir.join("replay")),
    };
    let snap_dir = work.join("snap");
    fs::create_dir_all(&snap_dir).map_err(|e| io_error("can't create", &snap_dir, e))?;

    let pg_conn = if driver == Driver::Pg {
        let conn = PgConn::from_env(&env);
        conn.query("postgres", "SELECT 1").map_err(|e| {
            Error::Database(format!(
                "the recording is on PostgreSQL (experimental); give the server with --env DB_HOST=... --env DB_PORT=... --env DB_USERNAME=...: {e}"
            ))
        })?;
        Some(conn)
    } else {
        None
    };

    let target_db = |name: &str| -> Result<TargetDb> {
        Ok(match driver {
            Driver::Sqlite => {
                TargetDb::Sqlite(work.join("targets").join(name).join("database.sqlite"))
            }
            Driver::Pg => {
                let database = format!("cognate_t_{name}");
                pg::check_name(&database)?;
                TargetDb::Pg {
                    conn: pg_conn.clone().expect("pg connection"),
                    database,
                }
            }
            Driver::None => TargetDb::None,
        })
    };
    let start = |name: &str, dir: &Path| -> Result<Target> {
        let tdir = work.join("targets").join(name);
        fs::create_dir_all(&tdir).map_err(|e| io_error("can't create", &tdir, e))?;
        target::start_php(PhpTarget {
            name,
            app: dir,
            dir: &tdir,
            php: &o.php,
            env: &env,
            db: target_db(name)?,
            connection: &connection,
        })
    };

    let mut targets: Vec<Target> = Vec::new();
    log(
        o.progress,
        &format!("starting primary on {}", app.display()),
    );
    targets.push(start("primary", &app)?);
    if o.secondary {
        targets.push(start("secondary", &app)?);
    }
    match &o.candidate {
        Some(Candidate::App(dir)) => {
            log(
                o.progress,
                &format!("starting candidate on {}", dir.display()),
            );
            targets.push(start("candidate", dir)?);
        }
        Some(Candidate::Url { url, db, token }) => {
            let tdb = match db.as_deref() {
                None => TargetDb::None,
                Some(spec) => match spec.strip_prefix("pgsql:") {
                    Some(name) => {
                        pg::check_name(name)?;
                        TargetDb::Pg {
                            conn: pg_conn.clone().unwrap_or_else(|| PgConn::from_env(&env)),
                            database: name.to_owned(),
                        }
                    }
                    None => TargetDb::Sqlite(PathBuf::from(
                        spec.strip_prefix("sqlite:").unwrap_or(spec),
                    )),
                },
            };
            targets.push(Target::url("candidate", url, token.clone(), tdb));
        }
        None => {}
    }
    let has_secondary = targets.iter().any(|t| t.name == "secondary");
    let has_candidate = targets.iter().any(|t| t.name == "candidate");

    let normalizer = Normalizer::new(
        &config,
        &rec.context.morph_map,
        rec.context.session_cookie.clone(),
    );
    // A difference of format only is reported beside the others, unless the times are compared as
    // written (`off`) or not at all (`mask`).
    let time_forms =
        (config.compare.timestamps == crate::config::Timestamps::Canonical).then(|| {
            Normalizer::new(
                &config,
                &rec.context.morph_map,
                rec.context.session_cookie.clone(),
            )
            .with_time_forms()
        });
    let client = Client::new(Duration::from_secs(config.compare.timeout.max(1)));

    let selected: Vec<&RecordedRequest> = rec
        .requests
        .iter()
        .filter(|r| {
            o.only.is_empty()
                || o.only.iter().any(|g| {
                    glob(g, &r.route_key()) || r.test.as_deref().is_some_and(|t| glob(g, t))
                })
        })
        .take(o.limit.unwrap_or(usize::MAX))
        .collect();

    let mut prepared: Option<Prepared> = None;
    let mut last_after: BTreeMap<String, DbState> = BTreeMap::new();
    let mut last_test: Option<String> = None;
    let mut pending: Vec<Pending> = Vec::new();
    let total = selected.len();

    for (i, r) in selected.iter().enumerate() {
        if o.progress && (i % 25 == 0) && i > 0 {
            log(true, &format!("{i}/{total} requests"));
        }
        let route = r.route_key();
        let mut result = RequestResult {
            seq: r.seq,
            test: r.test.clone(),
            source: r.source.clone(),
            route: route.clone(),
            method: r.method.clone(),
            uri: r.uri.clone(),
            outcome: Outcome::Skipped,
            reason: None,
            setup_gap: None,
            recorded_status: r.response.as_ref().and_then(|x| x.status),
            targets: BTreeMap::new(),
            differences: Vec::new(),
            time_forms: Vec::new(),
            noise_filtered: Vec::new(),
            baseline: Vec::new(),
            id_map: BTreeMap::new(),
        };
        let first_of_test = r.test != last_test || r.test_seq == Some(1);
        last_test = r.test.clone();

        if let Some(reason) = r.unreplayable() {
            result.reason = Some(reason);
            pending.push(Pending {
                result,
                noise: Noise::default(),
                candidate: Vec::new(),
                setup: None,
            });
            continue;
        }

        // The database each target starts from.
        if driver != Driver::None {
            let Some(hash) = r.snapshot.clone() else {
                result.reason = Some(format!(
                    "no database snapshot was recorded{}",
                    r.snapshot_error
                        .as_deref()
                        .map(|e| format!(": {e}"))
                        .unwrap_or_default()
                ));
                pending.push(Pending {
                    result,
                    noise: Noise::default(),
                    candidate: Vec::new(),
                    setup: None,
                });
                continue;
            };
            if r.db_driver.as_deref() != driver_name.as_deref() {
                result.reason = Some(format!(
                    "recorded on {}, the run replays {}",
                    r.db_driver.as_deref().unwrap_or("no database"),
                    driver_name.as_deref().unwrap_or("none")
                ));
                pending.push(Pending {
                    result,
                    noise: Noise::default(),
                    candidate: Vec::new(),
                    setup: None,
                });
                continue;
            }
            if prepared.as_ref().map(|p| p.hash.as_str()) != Some(hash.as_str()) {
                match prepare_snapshot(&rec, &hash, driver, &snap_dir, pg_conn.as_ref()) {
                    Ok(p) => prepared = Some(p),
                    Err(e) => {
                        prepared = None;
                        result.outcome = Outcome::Error;
                        result.reason = Some(format!("the snapshot can't be restored: {e}"));
                        pending.push(Pending {
                            result,
                            noise: Noise::default(),
                            candidate: Vec::new(),
                            setup: None,
                        });
                        continue;
                    }
                }
            }
        }

        let request = match http::prepare(&rec, r, true, config.compare.clock == Clock::Recorded) {
            Ok(p) => p,
            Err(e) => {
                result.outcome = Outcome::Error;
                result.reason = Some(e.to_string());
                pending.push(Pending {
                    result,
                    noise: Noise::default(),
                    candidate: Vec::new(),
                    setup: None,
                });
                continue;
            }
        };

        let mut observations: BTreeMap<String, Observation> = BTreeMap::new();
        let mut afters: BTreeMap<String, DbState> = BTreeMap::new();
        let mut befores: BTreeMap<String, DbState> = BTreeMap::new();
        for t in targets.iter_mut() {
            let mut obs = Observation::default();
            let reset_now =
                o.reset == Reset::Request || first_of_test || !last_after.contains_key(&t.name);
            let mut rebuilt = false;
            let before = if reset_now {
                if let Some(p) = &prepared {
                    match reset_db(&t.db, &p.template) {
                        Ok(()) => rebuilt = !matches!(t.db, TargetDb::None),
                        Err(e) => obs.db_error = Some(format!("reset: {e}")),
                    }
                }
                prepared.as_ref().map(|p| p.before.clone())
            } else {
                last_after.get(&t.name).cloned()
            };
            match client.send(&t.base_url, &request, t.token.as_deref(), rebuilt) {
                Ok(a) => {
                    obs.status = Some(a.status);
                    obs.headers = a.headers;
                    obs.body = a.body;
                    obs.ms = a.ms;
                }
                Err(e) => obs.error = Some(e),
            }
            if !t.alive() {
                return Err(Error::Target(format!(
                    "the {} PHP server stopped while replaying #{} {} {}:\n{}",
                    t.name,
                    r.seq,
                    r.method,
                    r.uri,
                    t.log_tail(20)
                )));
            }
            if obs.db_error.is_none()
                && let Some(before) = before
            {
                match dump_db(&t.db) {
                    Ok(Some(after)) => {
                        obs.db = Some(diff_states(&before, &after));
                        befores.insert(t.name.clone(), before);
                        afters.insert(t.name.clone(), after);
                    }
                    Ok(None) => {}
                    Err(e) => obs.db_error = Some(format!("dump: {e}")),
                }
            }
            result.targets.insert(
                t.name.clone(),
                TargetAnswer {
                    status: obs.status,
                    ms: obs.ms,
                    error: obs.error.clone(),
                    db_error: obs.db_error.clone(),
                },
            );
            observations.insert(t.name.clone(), obs);
        }
        for (name, after) in afters.iter() {
            last_after.insert(name.clone(), after.clone());
        }

        let primary = &observations["primary"];
        if let Some(e) = primary.error.as_ref().or(primary.db_error.as_ref()) {
            result.outcome = Outcome::Error;
            result.reason = Some(format!("primary: {e}"));
            pending.push(Pending {
                result,
                noise: Noise::default(),
                candidate: Vec::new(),
                setup: None,
            });
            continue;
        }
        let schema = afters
            .get("primary")
            .or_else(|| befores.get("primary"))
            .map(schema_of)
            .unwrap_or_default();
        let lits = |name: &str| {
            targets
                .iter()
                .find(|t| t.name == name)
                .map(|t| t.literals.clone())
                .unwrap_or_default()
        };
        let no_ids = BTreeMap::new();
        let primary_lits = lits("primary");
        let primary_facts = |normalizer: &Normalizer| {
            compare::facts(
                primary,
                &FactContext {
                    normalizer,
                    config: &config,
                    literals: &primary_lits,
                    ids: &no_ids,
                },
                primary.db.as_ref(),
            )
        };
        let p_facts = primary_facts(&normalizer);
        let mut facts_of = |name: &str, normalizer: &Normalizer| -> Option<compare::Facts> {
            let obs = observations.get(name)?;
            let mut changes = obs.db.clone();
            let mut flat = BTreeMap::new();
            if let (Some(p), Some(c)) = (primary.db.as_ref(), changes.as_mut()) {
                let map = id_map(p, c, &schema);
                apply_id_map(c, &map, &schema);
                flat = flat_ids(&map);
                if !map.is_empty() {
                    result.id_map.insert(name.to_owned(), map);
                }
            }
            let l = lits(name);
            Some(compare::facts(
                obs,
                &FactContext {
                    normalizer,
                    config: &config,
                    literals: &l,
                    ids: &flat,
                },
                changes.as_ref(),
            ))
        };
        let s_facts = facts_of("secondary", &normalizer);
        let c_facts = facts_of("candidate", &normalizer);
        let forms = time_forms.as_ref().and_then(|n| {
            let p = primary_facts(n);
            let c = compare::diff(&p, &facts_of("candidate", n)?);
            let s = facts_of("secondary", n).map(|s| compare::diff(&p, &s));
            Some((c, Noise::from_diff(&s.unwrap_or_default())))
        });

        let baseline = s_facts
            .as_ref()
            .map(|s| compare::diff(&p_facts, s))
            .unwrap_or_default();
        let noise = Noise::from_diff(&baseline);
        let unstable = baseline.iter().any(|d| d.path == "status");
        result.baseline = baseline;
        let candidate = c_facts
            .as_ref()
            .map(|c| compare::diff(&p_facts, c))
            .unwrap_or_default();
        // A text that differs otherwise too isn't compared for its formats: its lines are.
        if let Some((forms, noise)) = forms {
            let text = candidate.iter().any(|d| d.lines.is_some());
            result.time_forms = forms
                .into_iter()
                .filter(|d| !noise.explains(d) && !(text && d.lines.is_some()))
                .filter(|d| candidate.iter().all(|c| c.path != d.path))
                .collect();
        }
        result.outcome = if unstable {
            Outcome::Unstable
        } else {
            Outcome::Pass
        };
        pending.push(Pending {
            result,
            noise,
            candidate,
            setup: crate::setup::classify(&rec, r),
        });
    }
    for t in targets.iter_mut() {
        t.stop();
    }

    // Route-wide noise: a field pattern noisy on one request of a route is noisy on all.
    let mut route_noise: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for p in &pending {
        for path in &p.noise.paths {
            if path != "status" {
                route_noise
                    .entry(p.result.route.clone())
                    .or_default()
                    .insert(wildcard(path));
            }
        }
    }

    let mut summary = Summary {
        requests: pending.len(),
        ..Summary::default()
    };
    let mut fidelity = Fidelity::default();
    let mut routes: BTreeMap<String, RouteResult> = BTreeMap::new();
    let mut tests: BTreeMap<String, TestResult> = BTreeMap::new();
    let mut requests = Vec::new();
    for p in pending {
        let Pending {
            mut result,
            noise,
            candidate,
            setup,
        } = p;
        // A request that failed in the recording for a setup reason, which the primary repeats
        // (a 5xx): it measures the copy, not the code. When the primary answers otherwise (the
        // copy was fixed since), the request is judged as usual.
        let primary_failed = result
            .targets
            .get("primary")
            .and_then(|t| t.status)
            .is_some_and(|s| s >= 500);
        if let Some(gap) = setup
            && primary_failed
            && matches!(result.outcome, Outcome::Pass | Outcome::Unstable)
        {
            result.outcome = Outcome::SetupGap;
            result.reason = Some(format!(
                "the request failed in the recording for a setup reason ({}, from {}), and the primary fails the same way",
                gap.kind, gap.evidence
            ));
            result.setup_gap = Some(gap);
            summary.replayed += 1;
        }
        if matches!(result.outcome, Outcome::Pass | Outcome::Unstable) {
            summary.replayed += 1;
            let shared = route_noise.get(&result.route);
            for d in candidate {
                if config.ignores(&result.route, &d.path) {
                    summary.ignored += 1;
                } else if config.compare.noise != NoiseScope::Off
                    && d.path != "status"
                    && (noise.explains(&d)
                        || (config.compare.noise == NoiseScope::Route
                            && d.lines.is_none()
                            && shared.is_some_and(|s| s.contains(&wildcard(&d.path)))))
                {
                    result.noise_filtered.push(d.path);
                } else {
                    result.differences.push(d);
                }
            }
            summary.noise_filtered += result.noise_filtered.len();
            summary.differences += result.differences.len();
            result.time_forms.retain(|d| {
                !config.ignores(&result.route, &d.path) && !result.noise_filtered.contains(&d.path)
            });
            if result.outcome == Outcome::Pass && !result.differences.is_empty() {
                result.outcome = Outcome::Fail;
            } else if result.outcome == Outcome::Pass && !result.time_forms.is_empty() {
                result.outcome = Outcome::TimeForm;
            }
            fidelity.compared += 1;
            let primary_status = result.targets.get("primary").and_then(|t| t.status);
            if primary_status == result.recorded_status {
                fidelity.status_matches += 1;
            } else if fidelity.mismatches.len() < 100 {
                fidelity.mismatches.push(StatusMismatch {
                    seq: result.seq,
                    route: result.route.clone(),
                    test: result.test.clone(),
                    recorded: result.recorded_status,
                    primary: primary_status,
                });
            }
        }
        match result.outcome {
            Outcome::Pass => summary.passed += 1,
            Outcome::Fail => summary.failed += 1,
            Outcome::Unstable => summary.unstable += 1,
            Outcome::Skipped => summary.skipped += 1,
            Outcome::Error => summary.errors += 1,
            Outcome::SetupGap => summary.setup_gaps += 1,
            Outcome::TimeForm => summary.time_forms += 1,
        }
        let route = routes
            .entry(result.route.clone())
            .or_insert_with(|| RouteResult {
                route: result.route.clone(),
                tally: Tally::default(),
                differences: 0,
                noise: route_noise
                    .get(&result.route)
                    .map(|s| s.iter().cloned().collect())
                    .unwrap_or_default(),
            });
        route.tally.add(result.outcome);
        route.differences += result.differences.len();
        let test_name = result.test.clone().unwrap_or_default();
        let test = tests
            .entry(test_name.clone())
            .or_insert_with(|| TestResult {
                test: test_name.clone(),
                recorded: rec.tests.get(&test_name).map(|t| t.status.clone()),
                tally: Tally::default(),
            });
        test.tally.add(result.outcome);
        requests.push(result);
    }
    summary.noise_fields = route_noise
        .values()
        .flatten()
        .collect::<BTreeSet<_>>()
        .len();
    summary.normalised = normalizer.cookie_rule_counts();
    summary.outcome = if !has_candidate {
        "baseline"
    } else if summary.failed > 0 || summary.errors > 0 || summary.time_forms > 0 {
        "fail"
    } else {
        "pass"
    };

    let report = Report {
        schema: crate::SCHEMA,
        generated_at: crate::time::now_utc(),
        generator: Generator {
            name: "cognate-diff",
            version: env!("CARGO_PKG_VERSION"),
        },
        recording: RecordingInfo {
            dir: rec.dir.display().to_string(),
            app: rec.app_name(),
            requests: rec.requests.len(),
            tests: rec.tests.len().max(
                rec.requests
                    .iter()
                    .filter_map(|r| r.test.as_ref())
                    .collect::<BTreeSet<_>>()
                    .len(),
            ),
            invalid_lines: rec.invalid_lines,
            db_driver: driver_name.clone(),
        },
        targets: targets
            .iter()
            .map(|t| TargetInfo {
                name: t.name.clone(),
                kind: t.kind,
                base_url: t.base_url.clone(),
                app: t.app.as_ref().map(|a| a.display().to_string()),
                database: database_label(&t.db),
                log: t.log.as_ref().map(|l| l.display().to_string()),
            })
            .collect(),
        settings: Settings {
            reset: match o.reset {
                Reset::Request => "request",
                Reset::Test => "test",
            },
            clock: config.compare.clock,
            timestamps: config.compare.timestamps,
            noise: if has_secondary {
                config.compare.noise
            } else {
                NoiseScope::Off
            },
            headers: config.compare.headers.clone(),
            ignore_tables: config.compare.ignore_tables.clone(),
            ignore_rules: config.ignore.len(),
            replace_rules: config.replace.len(),
            config: o.config.as_ref().map(|c| c.display().to_string()),
            normalizers: vec![
                "timestamps",
                "csrf-and-session",
                "cookie-attr-case",
                "cookie-attr-order",
                "cookie-clock",
                "encrypted-payloads",
                "json-key-order",
                "morph-aliases",
                "auto-increment-ids",
                "target-paths",
                "user-rules",
            ],
            only: o.only.clone(),
        },
        summary,
        fidelity,
        routes: routes.into_values().collect(),
        tests: tests.into_values().collect(),
        requests,
    };
    let out = o.out.clone().unwrap_or_else(|| work.join("diff.json"));
    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| io_error("can't create", parent, e))?;
    }
    fs::write(&out, report.to_json() + "\n").map_err(|e| io_error("can't write", &out, e))?;
    log(o.progress, &format!("report: {}", out.display()));
    Ok(report)
}

fn prepare_snapshot(
    rec: &Recording,
    hash: &str,
    driver: Driver,
    snap_dir: &Path,
    pg_conn: Option<&PgConn>,
) -> Result<Prepared> {
    match driver {
        Driver::Sqlite => {
            let path = snap_dir.join(format!("{hash}.sqlite"));
            if !path.is_file() {
                let snapshot = Snapshot::load(&rec.snapshot_path(hash)?)?;
                db::build(&snapshot, &path)?;
            }
            Ok(Prepared {
                hash: hash.to_owned(),
                before: db::dump(&path)?,
                template: Template::Sqlite(path),
            })
        }
        Driver::Pg => {
            let conn =
                pg_conn.ok_or_else(|| Error::Database("no PostgreSQL connection".to_owned()))?;
            let name = pg::template_name(hash);
            if !conn.database_exists(&name)? {
                let snapshot = Snapshot::load(&rec.snapshot_path(hash)?)?;
                let ddl_hash = snapshot.pg_ddl.clone().ok_or_else(|| {
                    Error::Database(format!(
                        "the snapshot has no schema dump ({})",
                        snapshot
                            .pg_ddl_error
                            .as_deref()
                            .unwrap_or("pg_dump was not run")
                    ))
                })?;
                let ddl_path = rec.ddl_path(&ddl_hash)?;
                let ddl = fs::read_to_string(&ddl_path)
                    .map_err(|e| io_error("can't read", &ddl_path, e))?;
                conn.build_template(&name, &ddl, &snapshot)?;
            }
            Ok(Prepared {
                hash: hash.to_owned(),
                before: conn.dump(&name)?,
                template: Template::Pg(name),
            })
        }
        Driver::None => Err(Error::Database("no database driver".to_owned())),
    }
}

fn reset_db(db: &TargetDb, template: &Template) -> Result<()> {
    match (db, template) {
        (TargetDb::Sqlite(path), Template::Sqlite(t)) => db::reset(t, path),
        (TargetDb::Pg { conn, database }, Template::Pg(t)) => conn.reset(t, database),
        (TargetDb::None, _) => Ok(()),
        _ => Err(Error::Database(
            "the target's database driver differs from the recording's".to_owned(),
        )),
    }
}

fn dump_db(db: &TargetDb) -> Result<Option<DbState>> {
    match db {
        TargetDb::None => Ok(None),
        TargetDb::Sqlite(path) => db::dump(path).map(Some),
        TargetDb::Pg { conn, database } => conn.dump(database).map(Some),
    }
}

/// Drops the PostgreSQL databases a run created (`cognate_t_*` and `cognate_snap_*`).
pub fn drop_pg_databases(conn: &PgConn) -> Result<Vec<String>> {
    let rows = conn.query(
        "postgres",
        "SELECT datname FROM pg_database WHERE datname LIKE 'cognate!_%' ESCAPE '!' ORDER BY 1",
    )?;
    let mut dropped = Vec::new();
    for row in rows {
        if let Some(name) = row.first()
            && pg::check_name(name).is_ok()
        {
            conn.drop_database(name)?;
            dropped.push(name.clone());
        }
    }
    Ok(dropped)
}
