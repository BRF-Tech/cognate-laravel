
/// PHP's rules on laravel-rust, with a job that writes a row: a `sync` job runs inside the
/// caller's transaction and rolls back with it; an after-commit job waits for the commit and
/// never runs when the transaction rolls back; a job PHP would push before the commit fails
/// closed inside a transaction.
#[cfg(test)]
mod tests {
    use super::*;

    /// A pool of connections to a database file of the test's own, without the test
    /// transaction `refresh_database` wraps around a test: a job's query that didn't belong to
    /// the caller's transaction would take another connection, and its row would stay after
    /// the rollback (or wait for the transaction's lock).
    fn probe_app() -> laravel::Application {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let file = std::env::temp_dir().join(format!(
            "cognate-queueing-{}-{n}.sqlite",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&file);
        crate::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_envs([
                ("DATABASE_URL", format!("sqlite://{}?mode=rwc", file.display()).as_str()),
                ("QUEUE_CONNECTION", "sync"),
                ("CACHE_STORE", "memory"),
                ("SESSION_DRIVER", "memory"),
            ])
            .create()
    }

    #[derive(laravel::queue::Queueable)]
    pub struct CognateProbe {
        pub marker: String,
    }

    #[laravel::queue::job(name = "cognate::queueing::CognateProbe")]
    impl CognateProbe {
        async fn handle(self) -> laravel::Result<()> {
            let marker = self.marker;
            laravel::db::query!("INSERT INTO cognate_probe (marker) VALUES ({marker})")
                .insert()
                .await?;
            Ok(())
        }
    }

    #[derive(laravel::queue::Queueable)]
    pub struct CognateStop {
        pub guard: bool,
    }

    #[laravel::queue::job(name = "cognate::queueing::CognateStop")]
    impl CognateStop {
        async fn handle(self) -> laravel::Result<()> {
            Err(if self.guard {
                crate::php::not_translated("the probe's job")
            } else {
                crate::errors::Exception::http(409, "busy")
            })
        }
    }

    async fn probe_table() -> laravel::Result<()> {
        laravel::db::query!("CREATE TABLE IF NOT EXISTS cognate_probe (marker TEXT NOT NULL)")
            .statement()
            .await?;
        Ok(())
    }

    async fn rows(marker: &str) -> laravel::Result<i64> {
        Ok(
            laravel::db::query!("SELECT COUNT(*) FROM cognate_probe WHERE marker = {marker}")
                .scalar::<i64>()
                .await?
                .unwrap_or(0),
        )
    }

    fn probe(marker: &str) -> CognateProbe {
        CognateProbe {
            marker: marker.to_owned(),
        }
    }

    fn rollback() -> laravel::Error {
        crate::errors::Exception::http(500, "roll back")
    }

    fn connection(driver: &str, after_commit: bool) -> Target {
        Target {
            connection: driver.to_owned(),
            driver: driver.to_owned(),
            after_commit,
        }
    }

    #[laravel::test(app = probe_app)]
    async fn a_sync_job_runs_in_the_callers_transaction_and_rolls_back_with_it() -> laravel::Result<()> {
        probe_table().await?;
        let sync = connection("sync", false);
        laravel::db::transaction(async |_tx| -> laravel::Result<()> {
            run(probe("kept"), &sync, None, None, "test").await?;
            // It ran in place, before the commit.
            assert_eq!(rows("kept").await?, 1);
            Ok(())
        })
        .await?;
        assert_eq!(rows("kept").await?, 1);

        let failed = laravel::db::transaction(async |_tx| -> laravel::Result<()> {
            run(probe("undone"), &sync, None, None, "test").await?;
            assert_eq!(rows("undone").await?, 1);
            Err(rollback())
        })
        .await;
        assert!(failed.is_err());
        // The rollback undid what the job wrote.
        assert_eq!(rows("undone").await?, 0);
        Ok(())
    }

    #[laravel::test(app = probe_app)]
    async fn an_after_commit_job_waits_for_the_commit_and_never_runs_on_a_rollback() -> laravel::Result<()> {
        probe_table().await?;
        // The connection's `after_commit`, and the job's own `afterCommit` on a connection that
        // doesn't say so.
        for (target, job_says) in [
            (connection("sync", true), None),
            (connection("sync", false), Some(true)),
        ] {
            let later = format!("later {job_says:?}");
            laravel::db::transaction(async |_tx| -> laravel::Result<()> {
                run(probe(&later), &target, job_says, None, "test").await?;
                // Held until the commit.
                assert_eq!(rows(&later).await?, 0);
                Ok(())
            })
            .await?;
            assert_eq!(rows(&later).await?, 1);

            let never = format!("never {job_says:?}");
            let failed = laravel::db::transaction(async |_tx| -> laravel::Result<()> {
                run(probe(&never), &target, job_says, None, "test").await?;
                Err(rollback())
            })
            .await;
            assert!(failed.is_err());
            assert_eq!(rows(&never).await?, 0);

            // Outside a transaction it runs right away.
            let now = format!("now {job_says:?}");
            run(probe(&now), &target, job_says, None, "test").await?;
            assert_eq!(rows(&now).await?, 1);
        }
        Ok(())
    }

    /// PHP runs an after-commit `sync` job inside `DB::transaction()`: what it throws leaves the
    /// call as it was thrown, so a `catch` of its class takes it and none takes Cognate's 501.
    #[laravel::test(app = probe_app)]
    async fn what_an_after_commit_job_throws_leaves_the_transaction_as_it_was_thrown() -> laravel::Result<()> {
        use crate::errors::Exception;
        let target = connection("sync", true);
        for guard in [false, true] {
            let at_the_commit = laravel::db::transaction(async |_tx| -> laravel::Result<()> {
                run(CognateStop { guard }, &target, None, None, "test").await
            })
            .await
            .map_err(Exception::committed)
            .unwrap_err();
            let outside_one = run(CognateStop { guard }, &target, None, None, "test")
                .await
                .unwrap_err();
            for (name, error) in [("at the commit", at_the_commit), ("outside one", outside_one)] {
                if guard {
                    crate::errors::guard_tests::assert_guard(name, &error);
                    continue;
                }
                let thrown = Exception::caught(&error, &[]);
                assert_eq!(thrown.classes, crate::errors::HTTP_EXCEPTION, "{name}: {error:?}");
                assert_eq!(thrown.message, "busy", "{name}");
                assert_eq!(error.status().as_u16(), 409, "{name}");
            }
        }
        Ok(())
    }

    #[test]
    fn a_job_on_a_driver_laravel_rust_has_not_got_fails_closed() {
        for driver in ["deferred", "background", "failover"] {
            crate::errors::guard_tests::assert_guard(driver, &unsent("later", driver));
        }
    }

    #[laravel::test(app = probe_app)]
    async fn a_job_php_pushes_before_the_commit_fails_closed_inside_a_transaction() -> laravel::Result<()> {
        probe_table().await?;
        let database = connection("database", false);
        assert!(!in_transaction().await?);
        // Outside a transaction it is pushed now (a test sends every job to `sync`).
        run(probe("pushed"), &database, None, None, "test").await?;
        assert_eq!(rows("pushed").await?, 1);

        let inside = laravel::db::transaction(async |_tx| -> laravel::Result<bool> {
            let open = in_transaction().await?;
            let pushed = run(probe("held"), &database, None, None, "test").await;
            crate::errors::guard_tests::assert_guard("a job pushed inside a transaction", &pushed.unwrap_err());
            Ok(open)
        })
        .await?;
        assert!(inside);
        assert_eq!(rows("held").await?, 0);
        Ok(())
    }
}
