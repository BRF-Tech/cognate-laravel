
//! A job a translated body dispatches, run by PHP's production rules (Laravel 13
//! `Queue::shouldDispatchAfterCommit`, `Queue::enqueueUsing`, `SyncQueue::push`), decided at run
//! time from the PHP app's `config/queue.php` (`target` below):
//!
//! - after commit (`ShouldQueueAfterCommit`, `->afterCommit()`, `$afterCommit`, or the
//!   connection's `after_commit`): held until the current transaction commits and dropped when it
//!   rolls back; run now outside a transaction (`laravel::db::after_commit`);
//! - the `sync` driver: run in place, in the caller's transaction, so a rollback undoes what the
//!   job wrote (`run_here`: with `laravel::queue::dispatch_sync` it runs in a fresh context that keeps the
//!   caller's transaction, laravel-rust-core 0.1.5 `src/context/mod.rs:656-661`);
//! - the `deferred`, `background` and `failover` drivers: laravel-rust has none of them, so the
//!   dispatch answers 501 before the job goes anywhere (`unsent`);
//! - the `database` driver: laravel-rust's own queue, in this app's own tables
//!   (`src/queue_tables.rs`), pushed at once outside a transaction with `laravel::queue::dispatch`.
//!   Inside one PHP pushes it before the commit, which laravel-rust doesn't do (it holds every
//!   dispatch until the commit: laravel-rust-queue 0.1.5 `src/queue/dispatch.rs:173`), so that
//!   path answers 501 (`crate::php::not_translated`), never a silent wait;
//! - any other driver answers 501.
//!
//! A handler, a middleware or a command that may send a job asks `ready` first, so a 501 of these
//! comes before its first write.

#![allow(dead_code)]

/// Where PHP sends a job: the connection, its driver and its `after_commit`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub connection: String,
    pub driver: String,
    pub after_commit: bool,
}

/// `X::dispatch(..)`: `after_commit` as the job sets it (`None`: the connection decides), the
/// connection and queue the job names, and where PHP dispatches it.
pub async fn dispatch<J>(
    job: J,
    after_commit: Option<bool>,
    connection: Option<&str>,
    queue: Option<&str>,
    site: &'static str,
) -> laravel::Result<()>
where
    J: laravel::queue::Job + Send + 'static,
{
    let target = target(connection)?;
    // Also before a job that waits: its 501 after the commit would come too late.
    sendable(&target).await?;
    run(job, &target, after_commit, queue.map(str::to_owned), site).await
}

/// PHP's rules for one job and one connection.
pub async fn run<J>(
    job: J,
    target: &Target,
    after_commit: Option<bool>,
    queue: Option<String>,
    site: &'static str,
) -> laravel::Result<()>
where
    J: laravel::queue::Job + Send + 'static,
{
    crate::php::check_json_gap()?;
    if after_commit.unwrap_or(target.after_commit) {
        if target.driver == "sync" && began_inside().await? {
            return Err(crate::php::not_translated(format!(
                "a `sync` job sent in a tenant after the commit of a transaction the tenant is inside of ({site}): PHP runs it when the tenant has ended"
            )));
        }
        let target = target.clone();
        // A replayed request's frozen clock (`crate::clock`) goes with the job: the callback runs
        // outside the request's future, and a `sync` job PHP runs at the commit reads the
        // request's time (`Carbon::setTestNow()` holds for the whole PHP request).
        let frozen = crate::clock::frozen_at();
        return laravel::db::after_commit(move || async move {
            match frozen {
                Some(at) => crate::clock::frozen(at, push(job, &target, queue)).await,
                None => push(job, &target, queue).await,
            }
            .map_err(crate::errors::Exception::after_commit)
        })
        .await
        .map_err(crate::errors::Exception::committed);
    }
    if target.driver == "sync" {
        return run_here(job).await;
    }
    if in_transaction().await? {
        return Err(pushed_inside(target, site));
    }
    push(job, target, queue).await
}

/// Whether another connection than the configured default is current (a tenant's), and began to be inside
/// the open transaction, which is of another one.
async fn began_inside() -> laravel::Result<bool> {
    let current = laravel::db::default_connection()?;
    Ok(current.name() != laravel::config().database.default
        && !current.in_transaction()
        && in_transaction().await?)
}

tokio::task_local! {
    /// The default connection where a `sync` job was sent.
    static HERE: String;
}

/// Runs a `sync` job now. laravel-rust gives it a fresh context, which keeps the open transaction but
/// not the current default connection, a tenant's: `here` puts that back.
async fn run_here<J>(job: J) -> laravel::Result<()>
where
    J: laravel::queue::Job + Send + 'static,
{
    let job = laravel::queue::dispatch_sync(job);
    match laravel::db::default_connection() {
        Ok(current) => HERE.scope(current.name().to_owned(), job).await,
        Err(_) => job.await,
    }
}

/// The body of a job that names no tenant: a `sync` one stays in the tenant it was sent in, as in PHP,
/// and a worker's runs centrally.
pub async fn here<F: std::future::Future>(body: F) -> F::Output {
    match HERE.try_with(Clone::clone) {
        Ok(name) => laravel::db::using_connection(name, body).await,
        Err(_) => body.await,
    }
}

/// The job, sent now: in place on the `sync` driver, to laravel-rust's connection of the same
/// name otherwise.
async fn push<J>(job: J, target: &Target, queue: Option<String>) -> laravel::Result<()>
where
    J: laravel::queue::Job + Send + 'static,
{
    crate::php::check_json_gap()?;
    if target.driver == "sync" {
        return run_here(job).await;
    }
    let mut pending = laravel::queue::dispatch(job).on_connection(target.connection.clone());
    if let Some(queue) = queue {
        pending = pending.on_queue(queue);
    }
    pending.await.map(drop)
}

/// Whether a transaction is open: `laravel::db::after_commit` runs its callback right away only
/// outside one (laravel-rust-core 0.1.5 `src/db/callbacks.rs:390-424`). Inside one the callback
/// waits for the commit and does nothing then.
pub async fn in_transaction() -> laravel::Result<bool> {
    let ran = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = std::sync::Arc::clone(&ran);
    laravel::db::after_commit(move || async move {
        seen.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    })
    .await?;
    Ok(!ran.load(std::sync::atomic::Ordering::SeqCst))
}

/// PHP's `env($name)` as text: the words `true` and `false` become `1` and `""` (PHP's string
/// of the value), `null` and `empty` nothing and `""`; quotes around the value are dropped.
fn env_text(name: &str) -> Option<Option<String>> {
    let raw = std::env::var(name).ok()?;
    Some(match raw.to_ascii_lowercase().as_str() {
        "true" | "(true)" => Some("1".to_owned()),
        "false" | "(false)" | "empty" | "(empty)" => Some(String::new()),
        "null" | "(null)" => None,
        _ => Some(
            raw.strip_prefix('"')
                .and_then(|r| r.strip_suffix('"'))
                .unwrap_or(&raw)
                .to_owned(),
        ),
    })
}

/// PHP's `env($name, $default)` in a condition: PHP's truthiness of the value.
fn env_truthy(name: &str, default: bool) -> bool {
    match env_text(name) {
        None => default,
        Some(None) => false,
        Some(Some(v)) => !(v.is_empty() || v == "0"),
    }
}

/// The 501 for a job on a connection whose driver laravel-rust hasn't got (Laravel 13
/// `DeferredQueue::push`, `BackgroundQueue::push`, `FailoverQueue::attemptOnAllConnections`).
fn unsent(name: &str, driver: &str) -> laravel::Error {
    let how = match driver {
        "deferred" => "runs it after the answer, and drops it when the answer is an error",
        "background" => {
            "runs it in a process it starts after the answer, and drops it when the answer is an error"
        }
        _ => "tries that connection's own list of connections in turn",
    };
    crate::php::not_translated(format!(
        "a job on the queue connection `{name}` (driver `{driver}`): PHP {how}, laravel-rust can't"
    ))
}

/// `QueueManager::resolve`'s error for a connection `config/queue.php` doesn't define.
fn not_configured(name: &str) -> laravel::Error {
    crate::errors::Exception {
        classes: &["InvalidArgumentException", "LogicException", "Exception", "Throwable"],
        message: format!("The [{name}] queue connection has not been configured."),
        status: None,
        props: Vec::new(),
        errors: serde_json::Value::Null,
    }
    .raise()
}
