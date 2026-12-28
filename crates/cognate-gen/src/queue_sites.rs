//! Where a translated body may send a queued job: through the app's functions it calls, and through
//! the jobs that run in the same request on the `sync` driver. A target checks these places before
//! the body's first statement, so a job it can't send never leaves PHP's work half done.

use std::collections::BTreeMap;

use crate::body::app::AppS;
use crate::body::{Body, tx};
use crate::body::{S, walk};
use crate::ir::{App, ConfigBool, MiddlewareRef, QueueConfig, RouteTarget};
use crate::report::{Gap, GapClass, Report, Status};

/// The gap of a dispatch that may run inside a transaction, in an app whose `database` queue is on a
/// connection that isn't read (`body_tx.rs`).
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
    /// It may run inside a transaction (told only where that stops it: `PUSHED_INSIDE`).
    pub inside: bool,
    /// The places the job's own code sends jobs from.
    pub then: Vec<QueueSite>,
    /// The job's PHP class, when its `handle()` isn't translated: sent, it would fail each time.
    pub unwritten: Option<String>,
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
            if j.body.is_none() {
                s.unwritten = Some(j.php_class.clone());
            }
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
                        unwritten: None,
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

/// The first job among `sites`, and what those jobs send, whose own code isn't translated: its PHP
/// class and where it is sent.
pub fn unwritten(sites: &[QueueSite]) -> Option<(&str, &str)> {
    sites.iter().find_map(|s| {
        let own = s.unwritten.as_deref().map(|class| (class, s.at.as_str()));
        own.or_else(|| unwritten(&s.then))
    })
}

/// What of `sites` answers 501 before the body runs, as far as the app's files say: the run-time
/// check (`crate::queueing::ready`, `php.QueueReady`) on the connections they name.
fn refused(q: &QueueConfig, sites: &[QueueSite], inside: bool, out: &mut Vec<Gap>) {
    for s in sites {
        let mut add = |gap: Gap| {
            let same = |g: &Gap| g.construct == gap.construct && g.location == gap.location;
            if !out.iter().any(same) {
                out.push(gap);
            }
        };
        if let Some(class) = &s.unwritten {
            add(Gap {
                class: GapClass::NotYet,
                construct: "a queued job that isn't translated".to_owned(),
                location: Some(s.at.clone()),
                evidence: format!("see the unit `job:{class}`; it isn't sent"),
                bridge: None,
            });
        }
        if let Some((gap, _)) = tx::unsent_gap(q, s.connection.as_deref(), &s.job, &s.at) {
            add(gap);
            continue;
        }
        let Some((name, driver, _)) = tx::sent_to(q, s.connection.as_deref()) else {
            continue;
        };
        let configured = q.connections.iter().find(|(n, ..)| n == name);
        let waits = s.after_commit.unwrap_or_else(|| {
            configured.is_some_and(|(.., after)| match after {
                ConfigBool::Literal(b) | ConfigBool::Env(_, b) => *b,
            })
        });
        let inside = (inside || s.inside) && !waits;
        match driver {
            "sync" => refused(q, &s.then, inside, out),
            "database" if inside && q.database.is_none() => {
                add(tx::pushed_inside_gap(&s.job, &s.at))
            }
            _ => {}
        }
    }
}

/// Writes into the report what stops a request before a job is sent, where the body's own gaps
/// don't say it: a job sent by a job that runs in the request, or by a middleware, and a job that
/// isn't translated. A unit that has one isn't `generated`.
pub fn note_refusals(app: &App, report: &mut Report) {
    let Some(q) = &app.queue else {
        return;
    };
    let find = |body: &[S], gaps: &[Gap]| {
        let mut out = Vec::new();
        refused(q, &queue_sites(app, body, Some(gaps)), false, &mut out);
        out
    };
    let mut found: BTreeMap<String, Vec<Gap>> = Default::default();
    for h in app.handlers.iter().flat_map(|m| &m.handlers) {
        if let Body::Translated(t) = &h.body
            && t.cut.is_none()
        {
            let gaps = find(&t.stmts, &t.runtime_gaps);
            for route in &h.routes {
                let of = found.entry(format!("route:{route}")).or_default();
                of.extend(gaps.iter().cloned());
            }
            found.insert(format!("handler:{}", h.php), gaps);
        }
    }
    for c in &app.commands {
        if let Some(body) = &c.body {
            found.insert(format!("command:{}", c.name), find(body, &c.runtime_gaps));
        }
    }
    let registered = app.routes.web.iter().chain(&app.routes.api);
    for r in registered.chain(&app.routes.plain) {
        for m in &app.middleware {
            let runs = r.middleware.iter().any(|x| {
                matches!(x, MiddlewareRef::Stub(path) if path.split("::").next() == Some(&m.module))
            });
            let Some(body) = m.body.as_ref().filter(|_| runs) else {
                continue;
            };
            let gaps = find(body, &[]);
            let routes: Vec<String> = match &r.target {
                RouteTarget::Handler { .. } => {
                    vec![format!("{} {}", r.methods.join("|"), r.php_uri)]
                }
                RouteTarget::Dispatch { function } => app
                    .dispatchers
                    .iter()
                    .filter(|d| &d.function == function)
                    .flat_map(|d| &d.candidates)
                    .map(|c| c.php_route.clone())
                    .collect(),
            };
            for route in routes {
                let of = found.entry(format!("route:{route}")).or_default();
                of.extend(gaps.iter().cloned());
            }
            found.insert(format!("middleware:{}", m.php_class), gaps);
        }
    }
    for unit in &mut report.units {
        // A route that isn't `generated` says already which of its parts isn't.
        let open = match unit.status {
            Status::Generated => true,
            Status::Partial => unit.kind != crate::report::Kind::Route,
            _ => false,
        };
        let Some(gaps) = found.remove(&unit.id).filter(|_| open) else {
            continue;
        };
        for gap in gaps {
            let same = |g: &Gap| g.construct == gap.construct && g.location == gap.location;
            if !unit.gaps.iter().any(same) {
                unit.gaps.push(gap);
                unit.status = unit.status.with_gap();
            }
        }
    }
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

/// The queue checks of `sites` that depend on the environment or on what is installed: they belong with
/// the other run-time guards. What the app's files settle is a gap (`note_refusals`).
fn guards(config: &QueueConfig, sites: &[QueueSite], out: &mut Vec<String>) {
    use crate::ir::ConfigText;
    for site in sites {
        let connection = match (&site.connection, &config.default) {
            (Some(name), _) | (None, ConfigText::Literal(name)) => name,
            (None, ConfigText::Env(var, _)) => {
                out.push(format!(
                    "{}: queue readiness depends on {var} (driver and transaction timing)",
                    site.at
                ));
                continue;
            }
        };
        // A missing connection is PHP's own exception at dispatch.
        let found = config.connections.iter().find(|(n, ..)| n == connection);
        match found.map(|(_, driver, _)| driver.as_str()) {
            Some("sync") => guards(config, &site.then, out),
            Some("database") => out.push(format!(
                "{}: queue connection `{connection}` needs the target's own database queue tables",
                site.at
            )),
            Some("redis") => out.push(format!(
                "{}: queue connection `{connection}` needs a Redis connection the target can use and its own table of failed jobs",
                site.at
            )),
            _ => {}
        }
    }
}

/// The places the routes this app answers may send a job from, which an app that leaves its other
/// routes to PHP checks when it starts: no request may find out that a queue can't be used.
pub fn at_start(app: &App) -> Vec<QueueSite> {
    let mut found: Vec<QueueSite> = Vec::new();
    if app.queue.is_none() || !app.bridge.leaves_routes {
        return found;
    }
    let mut add = |sites: Vec<QueueSite>| {
        for site in sites {
            if !found.contains(&site) {
                found.push(site);
            }
        }
    };
    let of_php = |id: &str| app.bridge.routes.iter().any(|r| r.php && r.id == id);
    crate::late::visit_routes(app, |id, module, function, route, unavailable| {
        if unavailable || of_php(&id) {
            return;
        }
        for m in &app.middleware {
            let runs = route.middleware.iter().any(|x| {
                matches!(x, MiddlewareRef::Stub(path) if path.split("::").next() == Some(&m.module))
            });
            if let Some(body) = m.body.as_ref().filter(|_| runs) {
                add(queue_sites(app, body, None));
            }
        }
        let modules = app.handlers.iter().filter(|m| m.module == module);
        for h in modules.flat_map(|m| &m.handlers) {
            if let Body::Translated(t) = &h.body
                && h.function == function
                && t.cut.is_none()
            {
                add(queue_sites(app, &t.stmts, Some(&t.runtime_gaps)));
            }
        }
    });
    found
}

/// Record only the checks the target actually runs at the start of a handler, and that the start of
/// the app ([`at_start`]) doesn't.
pub fn readiness(app: &App) -> BTreeMap<String, Vec<String>> {
    let mut found = BTreeMap::new();
    let Some(config) = app.queue.as_ref().filter(|_| !app.bridge.leaves_routes) else {
        return found;
    };
    for h in app.handlers.iter().flat_map(|module| &module.handlers) {
        let Body::Translated(t) = &h.body else {
            continue;
        };
        let mut checks = Vec::new();
        let sites = queue_sites(app, &t.stmts, Some(&t.runtime_gaps));
        guards(config, &sites, &mut checks);
        if checks.is_empty() {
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
pub fn note(report: &mut Report, found: &BTreeMap<String, Vec<String>>) {
    for unit in &mut report.units {
        if !matches!(unit.status, Status::Generated | Status::Partial)
            || unit.details.get("body").and_then(|b| b.as_str()) == Some("stub")
        {
            continue;
        }
        let Some(checks) = found.get(&unit.id) else {
            continue;
        };
        let guards = unit
            .details
            .entry(crate::guards::DETAIL.to_owned())
            .or_insert_with(|| serde_json::json!([]));
        if let Some(list) = guards.as_array_mut() {
            list.extend(checks.iter().cloned().map(serde_json::Value::String));
        }
    }
}
