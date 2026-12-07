//! Queued calls: a call put on the PHP app's queue instead of run now.
//!
//! [`PhpBridge::dispatch`](crate::PhpBridge::dispatch) sends `POST /_cognate-bridge/queue/dispatch`, signed
//! like any call. PHP checks the call (the method is exposed, the arguments decode, the user and
//! the contexts exist), signs an envelope of its own and pushes a
//! `Cognate\Bridge\Queue\BridgeJob@call` job on its queue: database, redis, sqs or Horizon, like
//! any job. A worker runs it later, with retries; the outcome comes back to the Rust app as the
//! `cognate.job` callback. See docs/bridge.md, "Queued calls".

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::bridge::{CallOptions, PhpContext, PhpUserData};

/// How to queue a call. The idempotency key is required on the wire: when none is set, the client
/// makes one, so a repeated dispatch (a retry after a timeout) never pushes a second job.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct DispatchOptions {
    /// What a call has too: contexts, the acting user, the idempotency key, the schema digest,
    /// the timeout of the dispatch request itself.
    pub call: CallOptions,
    /// One of PHP's `cognate-bridge.queue.queues`; PHP's default queue when `None`.
    pub queue: Option<String>,
    /// Seconds before the job may run.
    pub delay: Option<u32>,
    /// How many times the worker tries it (capped by PHP's `max_tries`).
    pub tries: Option<u32>,
    /// Seconds one try may take (capped by PHP's `max_timeout`).
    pub timeout: Option<u32>,
    /// Seconds to wait before each retry.
    pub backoff: Option<Vec<u32>>,
    /// Whether PHP sends the outcome back as the `cognate.job` callback (default: yes).
    pub callback: Option<bool>,
}

impl DispatchOptions {
    /// Default options.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Uses this idempotency key, so a second dispatch with it pushes nothing.
    #[must_use]
    pub fn idempotency_key(mut self, key: impl Into<String>) -> Self {
        self.call.idempotency_key = Some(key.into());
        self
    }

    /// Sends the schema digest the caller was generated from: PHP refuses the dispatch
    /// (`409 schema_mismatch`) when its schema differs.
    #[must_use]
    pub fn schema(mut self, digest: impl Into<String>) -> Self {
        self.call = self.call.schema(digest);
        self
    }

    /// Runs the job in a PHP context, such as a tenant.
    #[must_use]
    pub fn context(mut self, context: &PhpContext) -> Self {
        self.call = self.call.context(context);
        self
    }

    /// Runs the job as this PHP user; the worker loads the user again when the job runs, and
    /// fails the job (never falls back to a guest) when the user is gone.
    #[must_use]
    pub fn acting_as(mut self, user: &PhpUserData) -> Self {
        self.call = self.call.acting_as(user);
        self
    }

    /// Puts the job on this queue.
    #[must_use]
    pub fn queue(mut self, queue: impl Into<String>) -> Self {
        self.queue = Some(queue.into());
        self
    }

    /// Waits this many seconds before the job may run.
    #[must_use]
    pub const fn delay(mut self, seconds: u32) -> Self {
        self.delay = Some(seconds);
        self
    }

    /// Tries the job this many times.
    #[must_use]
    pub const fn tries(mut self, tries: u32) -> Self {
        self.tries = Some(tries);
        self
    }

    /// Gives each try this many seconds.
    #[must_use]
    pub const fn timeout(mut self, seconds: u32) -> Self {
        self.timeout = Some(seconds);
        self
    }

    /// Waits these many seconds before each retry.
    #[must_use]
    pub fn backoff(mut self, seconds: impl IntoIterator<Item = u32>) -> Self {
        self.backoff = Some(seconds.into_iter().collect());
        self
    }

    /// Whether the outcome comes back as a callback.
    #[must_use]
    pub const fn callback(mut self, callback: bool) -> Self {
        self.callback = Some(callback);
        self
    }

    /// The `job` object of the dispatch body.
    pub(crate) fn job(&self) -> Value {
        let mut job = Map::new();
        if let Some(queue) = &self.queue {
            job.insert("queue".to_owned(), json!(queue));
        }
        if let Some(delay) = self.delay {
            job.insert("delay".to_owned(), json!(delay));
        }
        if let Some(tries) = self.tries {
            job.insert("tries".to_owned(), json!(tries));
        }
        if let Some(timeout) = self.timeout {
            job.insert("timeout".to_owned(), json!(timeout));
        }
        if let Some(backoff) = &self.backoff {
            job.insert("backoff".to_owned(), json!(backoff));
        }
        if let Some(callback) = self.callback {
            job.insert("callback".to_owned(), json!(callback));
        }
        Value::Object(job)
    }
}

/// A queued job, as PHP pushed it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Dispatched {
    /// The job's ID: the `job` of its `cognate.job` callback.
    pub job: String,
    /// The PHP queue connection.
    pub connection: String,
    /// The queue, when not the connection's default.
    #[serde(default)]
    pub queue: Option<String>,
    /// Unix time after which the job fails without running.
    pub expires_at: i64,
    /// The idempotency key the dispatch used.
    #[serde(default)]
    pub idempotency_key: String,
    /// Whether this answer is the first dispatch's (same idempotency key): no second job was
    /// pushed.
    #[serde(default)]
    pub replayed: bool,
}

/// The outcome of a queued call, as the `cognate.job` callback carries it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct JobOutcome {
    /// The job's ID ([`Dispatched::job`]).
    pub job: String,
    /// The idempotency key of the dispatch.
    pub idempotency_key: String,
    /// The service called.
    pub service: String,
    /// The method called.
    pub method: String,
    /// The contexts it ran in.
    #[serde(default)]
    pub context: BTreeMap<String, String>,
    /// `completed`, `failed` or `expired`.
    pub status: String,
    /// The method's result, when completed.
    #[serde(default)]
    pub result: Option<Value>,
    /// The error, as a call would have answered it, when failed or expired.
    #[serde(default)]
    pub error: Option<Value>,
    /// How many times a worker took the job.
    #[serde(default)]
    pub attempts: Option<u32>,
}

impl JobOutcome {
    /// Whether the call completed.
    #[must_use]
    pub fn completed(&self) -> bool {
        self.status == "completed"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_options_set_are_sent() {
        assert_eq!(DispatchOptions::new().job(), json!({}));
        assert_eq!(
            DispatchOptions::new()
                .queue("bridge")
                .delay(5)
                .tries(2)
                .backoff([1, 10])
                .callback(false)
                .job(),
            json!({ "queue": "bridge", "delay": 5, "tries": 2, "backoff": [1, 10], "callback": false })
        );
    }
}
