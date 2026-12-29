
/// PHP's rules on laravel-rust, with a job that writes a row: a `sync` job runs inside the
/// caller's transaction and rolls back with it; an after-commit job waits for the commit and
/// never runs when the transaction rolls back; a job PHP writes to its table before the commit is
/// part of the transaction.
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
            // As `handle()` of a job is in an app with tenants.
            here(async move {
                laravel::db::query!("INSERT INTO cognate_probe (marker) VALUES ({marker})")
                    .insert()
                    .await?;
                Ok(())
            })
            .await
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

    #[test]
    fn a_serving_app_names_the_worker_its_jobs_wait_for() {
        let database = connection("database", false);
        for (args, command) in [
            (&[][..], "serve"),
            (&["serve"], "serve"),
            (&["--port=80"], "serve"),
            (&["-q"], "serve"),
            (&["-q", "cache:clear"], "cache:clear"),
            (&["-vn", "--quiet", "migrate", "--force"], "migrate"),
            (&["-q", "--help"], "help"),
        ] {
            let args = args.iter().map(|arg| (*arg).to_owned());
            assert_eq!(crate::php_tables::command_of(args), command);
            if command != "serve" {
                continue;
            }
            let note = worker_note(command, &database).unwrap();
            assert!(note.contains("`queue:work database`"), "{note}");
        }
        assert_eq!(worker_note("queue:work", &database), None);
        assert_eq!(worker_note("serve", &connection("sync", false)), None);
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

    /// The same app with a second database, a tenant's.
    fn tenant_app() -> laravel::Application {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let [central, tenant] = ["central", "tenant"].map(|name| {
            let file = std::env::temp_dir().join(format!(
                "cognate-sync-{name}-{}-{n}.sqlite",
                std::process::id()
            ));
            let _ = std::fs::remove_file(&file);
            format!("sqlite://{}?mode=rwc", file.display())
        });
        crate::configure()
            .with_config(move |config, _| {
                config.database.add_connection(
                    "tenant",
                    laravel::config::database::ConnectionConfig::new(tenant.clone()),
                );
            })
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_envs([
                ("DATABASE_URL", central.as_str()),
                ("QUEUE_CONNECTION", "sync"),
                ("CACHE_STORE", "memory"),
                ("SESSION_DRIVER", "memory"),
            ])
            .create()
    }

    /// PHP runs a `sync` job in the process that sends it, so in the tenant that is started there,
    /// whether or not the job names it.
    #[laravel::test(app = tenant_app)]
    async fn a_sync_job_runs_in_the_tenant_it_was_sent_in() -> laravel::Result<()> {
        use laravel::db::using_connection;
        async fn both(marker: &str) -> laravel::Result<(i64, i64)> {
            let tenant = using_connection("tenant", rows(marker)).await?;
            Ok((rows(marker).await?, tenant))
        }
        probe_table().await?;
        using_connection("tenant", probe_table()).await?;
        let sync = connection("sync", false);

        run(probe("central"), &sync, None, None, "test").await?;
        assert_eq!(both("central").await?, (1, 0));
        using_connection("tenant", run(probe("sent"), &sync, None, None, "test")).await?;
        assert_eq!(both("sent").await?, (0, 1));

        // After the commit of the tenant's own transaction. `transaction` takes the default connection
        // when it is called, not when it is awaited.
        let inside = async {
            laravel::db::transaction(async |_tx| -> laravel::Result<()> {
                run(probe("waited"), &sync, Some(true), None, "test").await?;
                assert_eq!(rows("waited").await?, 0);
                Ok(())
            })
            .await
        };
        using_connection("tenant", inside).await?;
        assert_eq!(both("waited").await?, (0, 1));

        // Of one around the tenant that wasn't begun with `transaction`: where it began isn't known.
        let around = laravel::db::transaction(async |_tx| -> laravel::Result<()> {
            using_connection("tenant", run(probe("around"), &sync, Some(true), None, "test")).await
        })
        .await;
        crate::errors::guard_tests::assert_guard("around the tenant", &around.unwrap_err());
        assert_eq!(both("around").await?, (0, 0));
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

    /// The same app with the `database` queue as its default, which a test then sends to.
    fn database_app() -> laravel::Application {
        database_builder().create()
    }

    fn database_builder() -> laravel::foundation::ApplicationBuilder {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let file = std::env::temp_dir().join(format!(
            "cognate-queue-tables-{}-{n}.sqlite",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&file);
        crate::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_envs([
                ("DATABASE_URL", format!("sqlite://{}?mode=rwc", file.display()).as_str()),
                ("QUEUE_CONNECTION", "database"),
                // PHP's own setting, which its table keeps.
                ("DB_QUEUE_TABLE", "jobs"),
                ("CACHE_STORE", "memory"),
                ("SESSION_DRIVER", "memory"),
            ])
    }

    async fn queued(table: &str) -> laravel::Result<i64> {
        let jobs = laravel::db::default_connection()?.table(table);
        Ok(i64::try_from(jobs.count().await?).unwrap_or(i64::MAX))
    }

    static SITE: &[Site] = &[Site {
        at: "test",
        connection: Some("database"),
        after_commit: Some(true),
        inside: false,
        then: &[],
    }];

    async fn refused(name: &str, reason: &str) {
        for error in [
            ready(SITE).await.unwrap_err(),
            dispatch(probe("refused"), Some(true), Some("database"), None, "test")
                .await
                .unwrap_err(),
        ] {
            crate::errors::guard_tests::assert_guard(name, &error);
            let message = crate::errors::Exception::caught(&error, &[]).message;
            assert!(message.contains(reason), "{name}: {message}");
        }
    }

    #[laravel::test(app = database_app)]
    async fn the_database_queue_keeps_its_jobs_in_tables_of_its_own() -> laravel::Result<()> {
        // PHP's own tables are there, and stay empty.
        for table in [
            "CREATE TABLE jobs (id INTEGER PRIMARY KEY, payload TEXT, available_at INTEGER NOT NULL)",
            "CREATE TABLE failed_jobs (id INTEGER PRIMARY KEY, uuid TEXT, failed_at TIMESTAMP)",
        ] {
            laravel::db::default_connection()?
                .query(table)
                .statement()
                .await?;
        }
        refused("no table", "`cognate_jobs` isn't there").await;

        laravel::db::transaction(async |tx| crate::queue_tables::create(tx).await).await?;
        ready(SITE).await?;
        dispatch(probe("now"), None, Some("database"), Some("mail"), "test").await?;
        assert_eq!(queued("cognate_jobs").await?, 1);
        let row: Option<(String, i64)> = laravel::db::default_connection()?
            .table("cognate_jobs")
            .select(["queue", "attempts"])
            .first()
            .await?;
        assert_eq!(row, Some(("mail".to_owned(), 0)));

        // After the commit, and never on a rollback.
        laravel::db::transaction(async |_tx| -> laravel::Result<()> {
            dispatch(probe("later"), Some(true), Some("database"), None, "test").await?;
            assert_eq!(queued("cognate_jobs").await?, 1);
            Ok(())
        })
        .await?;
        assert_eq!(queued("cognate_jobs").await?, 2);
        let failed = laravel::db::transaction(async |_tx| -> laravel::Result<()> {
            dispatch(probe("never"), Some(true), Some("database"), None, "test").await?;
            Err(rollback())
        })
        .await;
        assert!(failed.is_err());
        assert_eq!(queued("cognate_jobs").await?, 2);
        assert_eq!(queued("jobs").await?, 0);
        assert_eq!(queued("failed_jobs").await?, 0);
        Ok(())
    }

    /// The prefix as its Redis keys have it, with a character a table's name can't.
    fn prefixed_app() -> laravel::Application {
        database_builder()
            .with_config(|config, _| {
                crate::queue_tables::configure(config, Some("acme.shop:".to_owned()), false);
            })
            .create()
    }

    #[laravel::test(app = prefixed_app)]
    async fn a_queue_prefix_with_a_colon_names_tables() -> laravel::Result<()> {
        laravel::db::transaction(async |tx| crate::queue_tables::create(tx).await).await?;
        ready(SITE).await?;
        dispatch(probe("now"), None, Some("database"), None, "test").await?;
        assert_eq!(queued("acme_shop_jobs").await?, 1);
        for table in ["acme_shop_failed_jobs", "acme_shop_job_batches", "acme_shop_job_batch_jobs"] {
            assert_eq!(queued(table).await?, 0, "{table}");
        }
        Ok(())
    }

    /// PHP takes the queue names `''` and `'0'` for none.
    #[laravel::test(app = database_app)]
    async fn a_job_without_a_queue_name_goes_to_the_connections() -> laravel::Result<()> {
        laravel::db::transaction(async |tx| crate::queue_tables::create(tx).await).await?;
        for name in [None, Some(""), Some("0"), Some("00")] {
            dispatch(probe("named"), None, Some("database"), name, "test").await?;
        }
        let rows: Vec<(String, i64)> = laravel::db::default_connection()?
            .table("cognate_jobs")
            .select(["queue", "attempts"])
            .get()
            .await?;
        let mut names: Vec<&str> = rows.iter().map(|row| row.0.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["00", "default", "default", "default"]);
        Ok(())
    }

    #[laravel::test(app = database_app)]
    async fn a_queue_table_of_php_is_refused_before_anything_is_written() -> laravel::Result<()> {
        let database = laravel::db::default_connection()?;
        database
            .query("CREATE TABLE cognate_jobs (id INTEGER PRIMARY KEY, payload TEXT, available_at INTEGER NOT NULL)")
            .statement()
            .await?;
        refused("PHP's table", "`cognate_jobs` is PHP's own").await;
        assert_eq!(queued("cognate_jobs").await?, 0);
        Ok(())
    }

    /// laravel-rust sends every job of a test to the default connection.
    fn within_app() -> laravel::Application {
        database_builder()
            .with_config(|config, _| {
                crate::queue_within::WITHIN.clone_into(&mut config.queue.default);
            })
            .create()
    }

    #[laravel::test(app = within_app)]
    async fn a_job_pushed_inside_a_transaction_is_part_of_it() -> laravel::Result<()> {
        laravel::db::transaction(async |tx| crate::queue_tables::create(tx).await).await?;
        let database = connection("database", false);
        let send = async |marker: &str, queue: Option<&str>| {
            let queue = queue.map(str::to_owned);
            let on = Some(String::new());
            push_inside(probe(marker), &database, queue, on).await.unwrap()
        };
        transaction(async |_tx| -> laravel::Result<()> {
            send("kept", Some("mail")).await?;
            // Before the commit, in the transaction.
            assert_eq!(queued("cognate_jobs").await?, 1);
            let undone = transaction(async |_tx| -> laravel::Result<()> {
                send("savepoint", None).await?;
                assert_eq!(queued("cognate_jobs").await?, 2);
                Err(rollback())
            })
            .await;
            assert!(undone.is_err());
            assert_eq!(queued("cognate_jobs").await?, 1);
            Ok(())
        })
        .await?;
        let failed = transaction(async |_tx| -> laravel::Result<()> {
            send("undone", None).await?;
            assert_eq!(queued("cognate_jobs").await?, 2);
            Err(rollback())
        })
        .await;
        assert!(failed.is_err());
        let rows: Vec<(String, i64, String)> = laravel::db::default_connection()?
            .table("cognate_jobs")
            .select(["queue", "attempts", "payload"])
            .get()
            .await?;
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].0.as_str(), rows[0].1), ("mail", 0));
        assert!(rows[0].2.contains("kept"), "{}", rows[0].2);
        Ok(())
    }

    #[laravel::test(app = probe_app)]
    async fn a_job_a_test_would_send_elsewhere_fails_closed_inside_a_transaction() -> laravel::Result<()> {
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
