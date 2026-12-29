
/// A place that may send a job, and the places the job's own code sends jobs from.
pub struct Site {
    /// Where PHP dispatches it.
    pub at: &'static str,
    /// The connection the job names (`None`: `queue.default`).
    pub connection: Option<&'static str>,
    /// What the job says about it (`None`: the connection decides).
    pub after_commit: Option<bool>,
    /// It may run inside a transaction (told only where that may stop it: `jobs_connection`).
    pub inside: bool,
    pub then: &'static [Site],
}

/// Answers a request that may send a job this app can't send, before anything of it runs: a 501
/// once a row is written would leave PHP's work half done. A connection PHP doesn't have is PHP's
/// own exception, thrown where the job is sent.
pub async fn ready(sites: &'static [Site]) -> laravel::Result<()> {
    let mut left: Vec<(&Site, bool)> = sites.iter().rev().map(|site| (site, false)).collect();
    while let Some((site, inside)) = left.pop() {
        let target = match target(site.connection) {
            Ok(target) => target,
            Err(guard) if guard.status().as_u16() == 501 => return Err(guard),
            Err(_) => continue,
        };
        let inside = inside || site.inside;
        let waits = site.after_commit.unwrap_or(target.after_commit);
        if target.driver == "sync" {
            left.extend(site.then.iter().rev().map(|then| (then, inside && !waits)));
            continue;
        }
        sendable(&target).await?;
        if inside && !waits && target.driver == "database" && jobs_connection().is_none() {
            return Err(pushed_inside(&target, site.at));
        }
    }
    Ok(())
}

/// The 501 of a job PHP pushes before the commit, where the transaction or the jobs' connection
/// isn't known.
fn pushed_inside(target: &Target, site: &str) -> laravel::Error {
    crate::php::not_translated(format!(
        "a job dispatched to the `{}` queue inside a transaction ({site}): PHP pushes it before the commit, and whether the row belongs to the transaction isn't known here (see cognate/report.json)",
        target.connection
    ))
}

/// Whether this app can send a job to `target`: in place, or to its own `database` queue, whose
/// tables are there (src/queue_tables.rs).
async fn sendable(target: &Target) -> laravel::Result<()> {
    use laravel::config::queue::ConnectionConfig;
    let name = &target.connection;
    if target.driver == "sync" {
        return Ok(());
    }
    // cognate: redis
    if target.driver != "database" {
        return Err(crate::php::not_translated(format!(
            "a job on the queue connection `{name}` (driver `{}`): the generated app sends jobs on the `sync` and `database` drivers",
            target.driver
        )));
    }
    let config = laravel::config();
    let Some(ConnectionConfig::Database(jobs)) = config.queue.connections.get(name) else {
        return Err(crate::php::not_translated(format!(
            "a job on the queue connection `{name}`, which laravel-rust's configuration hasn't got with the driver `database`"
        )));
    };
    own_table(name, jobs.connection.as_deref(), &jobs.table, "available_at").await?;
    failed_table(name).await
}

/// The failed jobs' table, which every driver's worker writes.
async fn failed_table(name: &str) -> laravel::Result<()> {
    use laravel::config::queue::FailedJobs;
    let config = laravel::config();
    if let FailedJobs::Database(failed) = &config.queue.failed {
        own_table(name, failed.connection.as_deref(), &failed.table, "failed_at").await?;
    }
    Ok(())
}

/// Refuses a queue table that isn't there, or that is PHP's. `time` is a column laravel-rust keeps
/// as a timestamp; PHP's `failed_jobs`, whose `failed_at` is one too, has no `job_id`.
async fn own_table(
    queue: &str,
    connection: Option<&str>,
    table: &str,
    time: &str,
) -> laravel::Result<()> {
    static FOUND: std::sync::Mutex<std::collections::BTreeSet<(String, String)>> =
        std::sync::Mutex::new(std::collections::BTreeSet::new());
    let database = match connection {
        Some(name) => laravel::db::connection(name).map_err(|_| {
            crate::php::not_translated(format!(
                "a job on the queue connection `{queue}`: its database connection `{name}` isn't in laravel-rust's configuration"
            ))
        })?,
        None => laravel::db::default_connection()?,
    };
    let key = (database.name().to_owned(), table.to_owned());
    // Each test has a database of its own.
    let keep = laravel::config().app.env.as_str() != "testing";
    let found = || FOUND.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if keep && found().contains(&key) {
        return Ok(());
    }
    let columns = database.schema().columns(table).await?;
    let Some(at) = columns.iter().find(|column| column.name == time) else {
        let program = crate::php_tables::program();
        let option = if key.0 == laravel::config().database.default {
            String::new()
        } else {
            format!(" --database={}", key.0)
        };
        return Err(crate::php::not_translated(format!(
            "a job on the queue connection `{queue}`: its table `{table}` isn't there. `{program} migrate --force{option}` makes it, and leaves PHP's tables as they are"
        )));
    };
    let kind = at.type_name.to_ascii_lowercase();
    let own = kind.contains("timestamp") || kind.contains("datetime");
    if !own || (time == "failed_at" && !columns.iter().any(|column| column.name == "job_id")) {
        return Err(crate::php::not_translated(format!(
            "a job on the queue connection `{queue}`: its table `{table}` is PHP's own, which only PHP's workers read (COGNATE_QUEUE_PREFIX names this app's)"
        )));
    }
    if keep {
        found().insert(key);
    }
    Ok(())
}

/// Says once, when the app starts to serve, that the jobs of `queue.default` wait for this app's
/// own worker (`src/app.rs`). Nothing else would: a job no worker takes is no error.
pub fn note_worker() {
    if let Ok(target) = target(None)
        && let Some(note) = worker_note(std::env::args().nth(1).as_deref(), &target)
    {
        // cognate: the redis queues' names
        tracing::warn!("{note}");
    }
}

/// `command`: the program's first argument; without one, or with a flag, it serves.
fn worker_note(command: Option<&str>, target: &Target) -> Option<String> {
    let serves = command.is_none_or(|c| c == "serve" || c.starts_with('-'));
    (serves && matches!(target.driver.as_str(), "database" | "redis")).then(|| {
        format!(
            "cognate: jobs on the queue connection `{0}` wait until this app's own worker runs: `queue:work {0}`. PHP's queue:work and Horizon don't read them.",
            target.connection
        )
    })
}
