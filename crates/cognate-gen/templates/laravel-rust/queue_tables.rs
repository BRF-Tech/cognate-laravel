
//! The tables of this app's `database` queue: its own, never PHP's. Laravel Rust's jobs hold their
//! times as timestamps where PHP's `jobs` table has integers, and neither side's worker can read the
//! other's payload, so the two sides can't share a table. `COGNATE_QUEUE_PREFIX` names them
//! (`cognate_`: `cognate_jobs`, `cognate_failed_jobs`, `cognate_job_batches` and
//! `cognate_job_batch_jobs`); the migration `cognate_queue_tables` makes them. `DB_QUEUE_TABLE` is
//! PHP's own setting, and isn't read here.

use laravel::config::Config;
use laravel::config::queue::{ConnectionConfig, FailedJobs};
use laravel::db::Transaction;

/// Points laravel-rust's queue at the app's own tables. They stay on the default connection of the
/// configuration while a tenant's is current: one worker reads them. `named`: they are on
/// `DB_QUEUE_CONNECTION`, as in PHP, whose `config/queue.php` reads it.
pub fn configure(config: &mut Config, prefix: Option<String>, named: bool) {
    let prefix = prefix
        .filter(|prefix| !prefix.is_empty())
        .unwrap_or_else(|| "cognate_".to_owned());
    let prefix = table_prefix(&prefix);
    let central = config.database.default.clone();
    for connection in config.queue.connections.values_mut() {
        if let ConnectionConfig::Database(jobs) = connection {
            jobs.table = format!("{prefix}jobs");
            // PHP takes an empty name for the default connection.
            jobs.connection = jobs
                .connection
                .take()
                .filter(|name| named && !name.is_empty());
            jobs.connection.get_or_insert_with(|| central.clone());
        }
    }
    if let FailedJobs::Database(failed) = &mut config.queue.failed {
        failed.table = format!("{prefix}failed_jobs");
        failed.connection.get_or_insert_with(|| central.clone());
    }
    let batches = &mut config.queue.batches;
    batches.table = format!("{prefix}job_batches");
    batches.jobs_table = format!("{prefix}job_batch_jobs");
    batches.connection.get_or_insert(central);
}

/// `prefix` as a table's name takes it: `_` for whatever isn't an ASCII letter, a digit or `_`. Redis keys keep it
/// as it is, and there it usually ends in `:`.
pub(crate) fn table_prefix(prefix: &str) -> String {
    prefix
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect()
}

/// The migration: the tables of `laravel::queue::tables!()`, under this app's names.
pub async fn create(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    let config = laravel::config();
    let queue = &config.queue;
    if let Some(ConnectionConfig::Database(jobs)) = queue.connections.get("database") {
        tx.schema()
            .create(jobs.table.as_str(), |table| {
                table.id();
                table.string("queue");
                table.long_text("payload");
                table.integer("attempts").default(0);
                table.timestamp("reserved_at").nullable();
                table.timestamp("available_at");
                table.timestamp("created_at");

                table.index(["queue", "id"]);
            })
            .await?;
    }
    if let FailedJobs::Database(failed) = &queue.failed {
        tx.schema()
            .create(failed.table.as_str(), |table| {
                table.id();
                table.string("job_id").length(36).unique();
                table.string("connection");
                table.string("queue");
                table.long_text("payload");
                table.long_text("error");
                table.timestamp("failed_at");

                table.index(["connection", "queue", "failed_at"]);
            })
            .await?;
    }
    tx.schema()
        .create(queue.batches.table.as_str(), |table| {
            table.string("id").length(36).primary();
            table.string("name").nullable();
            table.integer("total_jobs");
            table.integer("pending_jobs");
            table.integer("failed_jobs");
            table.long_text("options");
            table.timestamp("created_at");
            table.timestamp("cancelled_at").nullable();
            table.timestamp("finished_at").nullable();
        })
        .await?;
    tx.schema()
        .create(queue.batches.jobs_table.as_str(), |table| {
            table.string("batch_id").length(36);
            table.string("job_id").length(36);
            table.string("status").length(16);

            table.primary(["batch_id", "job_id"]);
        })
        .await
}
