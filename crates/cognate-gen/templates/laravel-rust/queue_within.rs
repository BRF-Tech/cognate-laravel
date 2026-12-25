
//! A job of the `database` queue sent inside a transaction on the jobs' own connection. PHP writes its
//! row there at once, so a rollback takes the job back. laravel-rust writes a job only once the
//! transaction has ended, so this app gives it a queue connection whose driver writes the row in the
//! caller's transaction. The payload is laravel-rust's own, and so is the worker.

#![allow(dead_code)]

use std::time::Duration;

use laravel::config::Config;
use laravel::config::queue::ConnectionConfig;
use laravel::container::Registrar;
use laravel::context::Context;
use laravel::db::{Connection, values};
use laravel::queue::{Driver, Reservation, ReservedJob};
use laravel::time::Timestamp;

/// The queue connection of a job written in the caller's transaction. Nothing waits on it: the row is
/// one of the `database` connection's, whose worker takes it.
pub const WITHIN: &str = "cognate_within";

/// Adds the connection to laravel-rust's configuration.
pub fn configure(config: &mut Config) {
    config
        .queue
        .add_connection(WITHIN, ConnectionConfig::custom(WITHIN));
}

/// Gives laravel-rust its driver.
pub fn register(app: &mut Registrar) {
    app.queue()
        .extend(WITHIN, |_app, _definition| async { Ok(Within) });
}

/// Where a job's row goes: the connection and its open transaction, which is in the context.
#[derive(Clone)]
struct Place {
    context: Context,
    connection: Connection,
    table: String,
}

tokio::task_local! {
    static PLACE: Place;
}

/// laravel-rust's row for a job (laravel-rust-queue 0.1.5 `src/queue/database.rs`), in the caller's
/// transaction.
struct Within;

/// Nothing is ever taken from `Within`.
enum Nothing {}

fn only_sends<T>() -> laravel::Result<T> {
    Err(crate::php::not_translated(format!(
        "taking jobs from the queue connection `{WITHIN}`: they are on `database` (`queue:work database`)"
    )))
}

impl Driver for Within {
    type Job = Nothing;

    async fn push(&self, queue: &str, payload: String, delay: Duration) -> laravel::Result<()> {
        let Ok(Place {
            context,
            connection,
            table,
        }) = PLACE.try_with(Clone::clone)
        else {
            return Err(crate::php::not_translated(format!(
                "a job sent to the queue connection `{WITHIN}` itself"
            )));
        };
        let now = Timestamp::now();
        let row = values! {
            queue: queue,
            payload: payload,
            attempts: 0,
            available_at: now.checked_add(delay).unwrap_or(Timestamp::MAX),
            created_at: now,
        };
        let insert = async move { connection.table(table.as_str()).insert(row).await };
        context.scope(insert).await.map(drop)
    }

    async fn reserve(&self, _queues: &[String]) -> laravel::Result<Option<Nothing>> {
        only_sends()
    }

    async fn clear(&self, _queue: &str) -> laravel::Result<u64> {
        only_sends()
    }
}

impl ReservedJob for Nothing {
    fn queue(&self) -> &str {
        match *self {}
    }

    fn payload(&self) -> &str {
        match *self {}
    }

    fn attempts(&self) -> u32 {
        match *self {}
    }

    async fn renew(&self) -> laravel::Result<Reservation> {
        match *self {}
    }

    async fn delete(&self) -> laravel::Result<Reservation> {
        match *self {}
    }

    async fn release(&self, _delay: Duration) -> laravel::Result<Reservation> {
        match *self {}
    }
}

/// Writes the job's row on `connection`, in its open transaction. `None`: where the transaction began
/// isn't known.
pub async fn push<J>(
    job: J,
    target: &crate::queueing::Target,
    queue: Option<String>,
    connection: Connection,
) -> Option<laravel::Result<()>>
where
    J: laravel::queue::Job + Send + 'static,
{
    let config = laravel::config();
    if config.app.env.as_str() == "testing" && config.queue.default != WITHIN {
        return Some(Err(crate::php::not_translated(format!(
            "a job on the queue connection `{}` inside a transaction in the testing environment, where laravel-rust sends it to `{}`",
            target.connection, config.queue.default
        ))));
    }
    let Some(ConnectionConfig::Database(jobs)) = config.queue.connections.get(&target.connection)
    else {
        return None;
    };
    let central = config.database.default.as_str();
    let table = if connection.name() == central {
        jobs.table.clone()
    } else {
        match schema(central, &jobs.table).await {
            Ok(schema) => format!("{schema}.{}", jobs.table),
            Err(error) => return Some(Err(error)),
        }
    };
    let place = Place {
        context: Context::current()?,
        connection,
        table,
    };
    let queue = queue.unwrap_or_else(|| jobs.queue.clone());
    let sent = async move {
        laravel::queue::dispatch(job)
            .on_connection(WITHIN)
            .on_queue(queue)
            .await
            .map(drop)
    };
    PLACE.scope(place, crate::queueing::outside(sent)).await
}

/// The schema of the central table `table`. A tenant's connection is on the same database with a
/// schema of its own first, so the table needs its schema's name there.
async fn schema(central: &str, table: &str) -> laravel::Result<String> {
    let schema = laravel::db::connection(central)?
        .query(
            "SELECT n.nspname::text FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace WHERE c.oid = to_regclass($1)",
        )
        .bind(table.to_owned())
        .scalar::<String>()
        .await?;
    schema.ok_or_else(|| {
        crate::php::not_translated(format!("a job in a tenant's transaction: `{table}` isn't there"))
    })
}
