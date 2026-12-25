//! Where a translated body may send a queued job: through the app's functions it calls, and through
//! the jobs that run in the same request on the `sync` driver. A target checks these places before
//! the body's first statement, so a job it can't send never leaves PHP's work half done.

use std::collections::BTreeMap;

use crate::body::app::AppS;
use crate::body::{S, walk};
use crate::ir::App;
use crate::report::Gap;

/// The gap of a dispatch that may run inside a transaction (`body_tx.rs`).
pub const PUSHED_INSIDE: &str = "job pushed to a queue inside a transaction";

/// A place that may send a job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueSite {
    /// The job's generated name.
    pub job: String,
    /// `file:line` of the dispatch.
    pub at: String,
    /// The connection the job names (`None`: `queue.default`).
    pub connection: Option<String>,
    /// What the job says about it (`None`: the connection decides).
    pub after_commit: Option<bool>,
    /// It may run inside a transaction.
    pub inside: bool,
    /// The places the job's own code sends jobs from.
    pub then: Vec<QueueSite>,
}

/// The dispatches `body` may reach. `gaps`: its run-time gaps, which name those that may run
/// inside a transaction (`None`: not known, so each may).
pub fn queue_sites(app: &App, body: &[S], gaps: Option<&[Gap]>) -> Vec<QueueSite> {
    sites(app, body, gaps, &mut Vec::new())
}

fn sites(app: &App, body: &[S], gaps: Option<&[Gap]>, within: &mut Vec<String>) -> Vec<QueueSite> {
    let mut out = sent(app, body);
    for s in &mut out {
        // The analysis gives no gap to a dispatch on `sync`, which may then be inside one too.
        s.inside = s.after_commit != Some(true)
            && (s.connection.as_deref() == Some("sync")
                || gaps.is_none_or(|gaps| {
                    gaps.iter().any(|g| {
                        g.construct == PUSHED_INSIDE && g.location.as_deref() == Some(&s.at)
                    })
                }));
        if within.contains(&s.job) {
            continue;
        }
        within.push(s.job.clone());
        for j in app.jobs.iter().filter(|j| j.name == s.job) {
            if let Some(body) = &j.body {
                s.then
                    .extend(sites(app, body, Some(&j.runtime_gaps), within));
            }
            if let Some((_, body)) = &j.failed {
                // Its run-time gaps would keep the job untranslated.
                s.then.extend(sites(app, body, None, within));
            }
        }
        within.pop();
    }
    out
}

/// The dispatches in `body` and in the app's functions it reaches, each place once.
pub fn sent(app: &App, body: &[S]) -> Vec<QueueSite> {
    let mut out: Vec<QueueSite> = Vec::new();
    let mut add = |body: &[S]| {
        walk::each_call_in_stmts(body, &mut |v| {
            if let walk::Visit::Dispatch(AppS::Dispatch {
                path,
                after_commit,
                connection,
                site,
                ..
            }) = v
            {
                let job = path.rsplit("::").next().unwrap_or(path);
                if !out.iter().any(|s| s.at == *site && s.job == job) {
                    out.push(QueueSite {
                        job: job.to_owned(),
                        at: site.clone(),
                        connection: connection.clone(),
                        after_commit: *after_commit,
                        inside: false,
                        then: Vec::new(),
                    });
                }
            }
        });
    };
    add(body);
    let reached = walk::reached(app, body, &|_| false);
    for f in app
        .app_fns
        .iter()
        .filter(|f| reached.functions.contains(&f.rust))
    {
        if let Ok(stmts) = &f.body {
            add(stmts);
        }
    }
    out
}

/// Keep the in-handler check for direct calls and for registrations without a writer.
/// Only queue-sending handlers need this lookup.
pub fn checks_before_middleware(app: &App, handler: &crate::ir::Handler) -> bool {
    if app.writing_middleware.is_empty()
        || !matches!(&handler.body, crate::body::Body::Translated(t) if t.cut.is_none())
    {
        return false;
    }
    let mut found = false;
    crate::late::each_registration(app, |_, module, function, writes, unavailable| {
        if writes && !unavailable && function == handler.function {
            found |= app
                .handlers
                .iter()
                .any(|m| m.module == module && m.handlers.iter().any(|h| std::ptr::eq(h, handler)));
        }
    });
    found
}

/// The handlers whose queue readiness has to be checked before middleware can write.
/// Whole-route refusals still take precedence over these checks.
pub fn early(app: &App) -> BTreeMap<String, &crate::ir::Handler> {
    let mut routes = BTreeMap::new();
    if app.queue.is_none() || app.writing_middleware.is_empty() {
        return routes;
    }
    let mut handlers = BTreeMap::new();
    for module in &app.handlers {
        for h in &module.handlers {
            if let crate::body::Body::Translated(t) = &h.body
                && t.cut.is_none()
                && !sent(app, &t.stmts).is_empty()
            {
                handlers.insert((module.module.as_str(), h.function.as_str()), h);
            }
        }
    }
    crate::late::each_registration(app, |id, module, function, writes, unavailable| {
        if writes
            && !unavailable
            && let Some(&h) = handlers.get(&(module, function))
        {
            routes.insert(id, h);
        }
    });
    routes
}

/// A fixed refusal makes the route partial. A check that depends on the environment
/// or on the installed queue tables belongs with the other run-time guards.
#[derive(Debug, Default, Clone)]
pub struct Readiness {
    fixed: Vec<Gap>,
    runtime: Vec<String>,
}

impl Readiness {
    fn inspect(
        &mut self,
        config: &crate::ir::QueueConfig,
        sites: &[QueueSite],
        tenant_workers_blocked: bool,
        in_transaction: bool,
    ) {
        use crate::ir::{ConfigBool, ConfigText};
        for site in sites {
            let connection = match (&site.connection, &config.default) {
                (Some(name), _) | (None, ConfigText::Literal(name)) => name,
                (None, ConfigText::Env(var, _)) => {
                    self.runtime.push(format!("{}: queue readiness depends on {var} (driver, transaction timing and worker support)", site.at));
                    continue;
                }
            };
            let Some((_, driver, after)) = config
                .connections
                .iter()
                .find(|(name, _, _)| name == connection)
            else {
                // A missing connection is PHP's own exception at dispatch.
                continue;
            };
            let inside = in_transaction || site.inside;
            let waits = site.after_commit.or(match after {
                ConfigBool::Literal(value) => Some(*value),
                ConfigBool::Env(..) => None,
            });
            let reason = match driver.as_str() {
                "sync" => {
                    self.inspect(
                        config,
                        &site.then,
                        tenant_workers_blocked,
                        inside && waits == Some(false),
                    );
                    continue;
                }
                "database" if tenant_workers_blocked => "a queue worker in an app with tenants",
                "database" if inside && waits == Some(false) => PUSHED_INSIDE,
                "database" => {
                    self.runtime.push(format!("{}: queue connection `{connection}` needs the target's own database queue tables and compatible transaction timing", site.at));
                    continue;
                }
                _ => "unsupported queue driver",
            };
            self.fixed.push(Gap {
                class: crate::report::GapClass::NotYet,
                construct: format!("{reason} (queue `{connection}`, driver `{driver}`)"),
                location: Some(site.at.clone()),
                evidence: format!(
                    "{} selects this connection before the handler runs",
                    config.source
                ),
                bridge: None,
            });
        }
    }
}

/// Record only the checks the target actually runs at the start of a handler.
pub fn readiness(app: &App, tenant_workers_blocked: bool) -> BTreeMap<String, Readiness> {
    let mut found = BTreeMap::new();
    let Some(config) = &app.queue else {
        return found;
    };
    for h in app.handlers.iter().flat_map(|module| &module.handlers) {
        let crate::body::Body::Translated(t) = &h.body else {
            continue;
        };
        let sites = queue_sites(app, &t.stmts, Some(&t.runtime_gaps));
        let mut checks = Readiness::default();
        checks.inspect(config, &sites, tenant_workers_blocked, false);
        if checks.fixed.is_empty() && checks.runtime.is_empty() {
            continue;
        }
        for route in &h.routes {
            found.insert(format!("route:{route}"), checks.clone());
        }
        found.insert(format!("handler:{}", h.php), checks);
    }
    found
}

/// Apply after the target has identified its stubs and recorded other run-time guards.
pub fn note(report: &mut crate::report::Report, found: &BTreeMap<String, Readiness>) {
    use crate::report::Status;
    for unit in &mut report.units {
        if !matches!(unit.status, Status::Generated | Status::Partial)
            || unit.details.get("body").and_then(|b| b.as_str()) == Some("stub")
        {
            continue;
        }
        let Some(checks) = found.get(&unit.id) else {
            continue;
        };
        if !checks.fixed.is_empty() {
            unit.status = unit.status.with_gap();
            unit.gaps.extend_from_slice(&checks.fixed);
        }
        if !checks.runtime.is_empty() {
            let guards = unit
                .details
                .entry(crate::guards::DETAIL.to_owned())
                .or_insert_with(|| serde_json::json!([]));
            if let Some(list) = guards.as_array_mut() {
                list.extend(
                    checks
                        .runtime
                        .iter()
                        .cloned()
                        .map(serde_json::Value::String),
                );
            }
        }
    }
}
