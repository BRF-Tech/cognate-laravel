//! Where a translated body may send a queued job: through the app's functions it calls, and through
//! the jobs that run in the same request on the `sync` driver. A target checks these places before
//! the body's first statement, so a job it can't send never leaves PHP's work half done.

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
fn sent(app: &App, body: &[S]) -> Vec<QueueSite> {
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
