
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
//!   (`src/queue_tables.rs`), pushed at once with `laravel::queue::dispatch`. Inside a transaction
//!   laravel-rust would hold it until the commit (laravel-rust-queue 0.1.5
//!   `src/queue/dispatch.rs:173`); PHP writes the row in the transaction when the jobs are on its
//!   connection, and beside it when they are on another (`push_inside`);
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
    let queue = queue.filter(|queue| named(queue)).map(str::to_owned);
    run(job, &target, after_commit, queue, site).await
}

/// PHP sends a job on the queue `''` or `'0'` to the connection's own (`$queue ?: $this->default` in
/// `DatabaseQueue::getQueue()` and `RedisQueue::getQueue()`).
fn named(queue: &str) -> bool {
    !matches!(queue, "" | "0")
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
        // The commit runs in a task of its own, which knows no tenant.
        let mut tenant = current_tenant();
        if target.driver == "sync" && began_inside().await? {
            tenant = BEGAN_IN.try_with(Clone::clone).map_err(|_| {
                crate::php::not_translated(format!(
                    "a job sent after the commit of a transaction the generated code didn't open here ({site})"
                ))
            })?;
        }
        let target = target.clone();
        // A replayed request's frozen clock (`crate::clock`) goes with the job: the callback runs
        // outside the request's future, and a `sync` job PHP runs at the commit reads the
        // request's time (`Carbon::setTestNow()` holds for the whole PHP request).
        let frozen = crate::clock::frozen_at();
        return laravel::db::after_commit(move || async move {
            let pushed = async {
                if target.driver == "sync" {
                    run_at_commit(job, tenant).await
                } else {
                    push(job, &target, queue).await
                }
            };
            match frozen {
                Some(at) => crate::clock::frozen(at, pushed).await,
                None => pushed.await,
            }
            .map_err(crate::errors::Exception::after_commit)
        })
        .await
        .map_err(crate::errors::Exception::committed);
    }
    if target.driver == "sync" {
        return run_here(job, None).await;
    }
    if !in_transaction().await? {
        return push(job, target, queue).await;
    }
    // PHP pushes it at once.
    let pushed = if target.driver == "database" {
        push_inside(job, target, queue, jobs_connection()).await
    } else {
        outside(push(job, target, queue)).await
    };
    pushed.unwrap_or_else(|| Err(pushed_inside(target, site)))
}

/// Whether the open transaction is of another connection than the current one: a tenant was started
/// inside it.
async fn began_inside() -> laravel::Result<bool> {
    Ok(!laravel::db::default_connection()?.in_transaction() && in_transaction().await?)
}

/// Where a `sync` job runs.
#[derive(Clone)]
struct Here {
    /// The default connection.
    connection: String,
    /// The tenant PHP's payload names, where it isn't the one the job was sent in (`run_at_commit`).
    tenant: Option<Option<String>>,
}

tokio::task_local! {
    static HERE: Here;
}

/// Runs a `sync` job now. laravel-rust gives it a fresh context, which keeps the open transaction but
/// not the current default connection, a tenant's: `here` puts that back.
async fn run_here<J>(job: J, tenant: Option<Option<String>>) -> laravel::Result<()>
where
    J: laravel::queue::Job + Send + 'static,
{
    let connection = laravel::db::default_connection()?.name().to_owned();
    HERE.scope(Here { connection, tenant }, laravel::queue::dispatch_sync(job))
        .await
}

tokio::task_local! {
    /// The tenant the open transaction was begun in.
    static BEGAN_IN: Option<String>;
}

/// The key of the tenant the running code is in.
fn current_tenant() -> Option<String> {
    // cognate: the current tenant
}

/// A `sync` job that waited for the commit. PHP makes its payload and runs it only then
/// (`SyncQueue::push`), in `tenant`: one started inside the transaction has ended.
async fn run_at_commit<J>(job: J, tenant: Option<String>) -> laravel::Result<()>
where
    J: laravel::queue::Job + Send + 'static,
{
    crate::php::check_json_gap()?;
    // cognate: the tenant at the commit
}

/// The tenant a job runs in: the one it names, except in `run_at_commit`.
pub fn tenant(named: Option<String>) -> Option<String> {
    match HERE.try_with(|here| here.tenant.clone()) {
        Ok(Some(at_commit)) => at_commit,
        _ => named,
    }
}

/// The body of a job that names no tenant: a `sync` one stays in the tenant it was sent in, as in PHP,
/// and a worker's runs centrally.
pub async fn here<F: Future>(body: F) -> F::Output {
    match HERE.try_with(|here| here.connection.clone()) {
        Ok(name) => laravel::db::using_connection(name, body).await,
        Err(_) => body.await,
    }
}

/// A job of the `database` queue while a transaction is open. On its connection PHP's row is part of
/// it, and goes with a rollback, a savepoint's too; on another one the row is written at once, and
/// stays. `php`: the jobs' connection (`jobs_connection`).
async fn push_inside<J>(
    job: J,
    target: &Target,
    queue: Option<String>,
    php: Option<String>,
) -> Option<laravel::Result<()>>
where
    J: laravel::queue::Job + Send + 'static,
{
    let php = php?;
    let connection = if php.is_empty() {
        laravel::db::default_connection()
    } else if php == laravel::config().database.default {
        laravel::db::connection(&php)
    } else {
        return outside(push(job, target, queue)).await;
    };
    match connection {
        Ok(connection) if connection.in_transaction() => {
            crate::queue_within::push(job, target, queue, connection).await
        }
        Ok(_) => outside(push(job, target, queue)).await,
        Err(error) => Some(Err(error)),
    }
}

tokio::task_local! {
    /// The context as it was before the open transaction began.
    static OUTSIDE: laravel::context::Context;
}

/// `DB::transaction()`. PHP pushes a job at once, also inside one; laravel-rust would hold it until
/// the commit. The context from before the transaction isn't in it, so what `outside` runs there
/// isn't held.
pub async fn transaction<T, F>(callback: F) -> laravel::Result<T>
where
    F: AsyncFnOnce(&mut laravel::db::Transaction<'_>) -> laravel::Result<T>,
{
    let transaction = laravel::db::transaction(callback);
    if OUTSIDE.try_with(|_| ()).is_ok() {
        return transaction.await;
    }
    let transaction = BEGAN_IN.scope(current_tenant(), transaction);
    match laravel::context::Context::current() {
        Some(context) => OUTSIDE.scope(context, transaction).await,
        None => transaction.await,
    }
}

/// Runs `push` outside the open transaction, or answers `None` where that isn't known.
pub async fn outside<F: Future>(push: F) -> Option<F::Output> {
    let context = OUTSIDE.try_with(Clone::clone).ok()?;
    Some(context.scope(push).await)
}

/// The job, sent now: in place on the `sync` driver, to laravel-rust's connection of the same
/// name otherwise.
async fn push<J>(job: J, target: &Target, queue: Option<String>) -> laravel::Result<()>
where
    J: laravel::queue::Job + Send + 'static,
{
    crate::php::check_json_gap()?;
    if target.driver == "sync" {
        return run_here(job, None).await;
    }
    // cognate: the redis queue's name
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
