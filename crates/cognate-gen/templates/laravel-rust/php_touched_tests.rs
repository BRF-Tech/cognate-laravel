
/// What the app leaves of a request PHP takes over.
#[cfg(test)]
mod again_tests {
    use super::{hands_over, stopped, unmarked, watched, Reads};

    /// A pool of connections to a database file of the test's own.
    fn dated_app() -> laravel::Application {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let file = std::env::temp_dir().join(format!("cognate-again-{}-{n}.sqlite", std::process::id()));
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

    async fn date(at: &str) -> laravel::Result<()> {
        laravel::db::query!("UPDATE cognate_keys SET seen_at = {at} WHERE id = 1")
            .statement()
            .await?;
        Ok(())
    }

    /// The write of a middleware two routes share, then a stop nothing foresaw.
    async fn stops(dates_again: &'static [&'static str]) -> laravel::Result<bool> {
        watched(dates_again, Reads::default(), async {
            unmarked("Key: seen_at", date("t1")).await?;
            stopped();
            Ok(hands_over().await)
        })
        .await
    }

    #[laravel::test(app = dated_app)]
    async fn only_a_route_that_reads_no_date_goes_to_php_after_the_write() -> laravel::Result<()> {
        laravel::db::query!("CREATE TABLE cognate_keys (id INTEGER PRIMARY KEY, seen_at TEXT)")
            .statement()
            .await?;
        laravel::db::query!("INSERT INTO cognate_keys VALUES (1, 't0')").insert().await?;
        assert!(!stops(&[]).await?, "a route that reads the date");
        assert!(!stops(&["User: seen_at"]).await?, "a route that may date another row");
        assert!(stops(&["User: seen_at", "Key: seen_at"]).await?, "a route that reads neither");
        // PHP's own write, as it answers: the row is as if it had answered alone.
        date("t2").await?;
        let row = laravel::db::query!("SELECT seen_at FROM cognate_keys WHERE id = 1");
        assert_eq!(row.scalar::<String>().await?.as_deref(), Some("t2"));

        laravel::db::query!("CREATE TRIGGER cognate_seen AFTER UPDATE ON cognate_keys BEGIN SELECT 1; END")
            .statement()
            .await?;
        assert!(!stops(&["Key: seen_at"]).await?, "a table with a trigger");
        Ok(())
    }
    /// Whether the app holds the date it reads.
    async fn reads() -> bool {
        let row = laravel::db::query!("SELECT seen_at FROM cognate_keys WHERE id = 1");
        row.scalar::<crate::clock::DbTime>().await.is_ok()
    }

    /// PHP parses a time of the year 0 as its text has it.
    #[laravel::test(app = dated_app)]
    async fn the_year_0_is_read_as_php_reads_it() -> laravel::Result<()> {
        laravel::db::query!("CREATE TABLE cognate_keys (id INTEGER PRIMARY KEY, seen_at DATETIME)")
            .statement()
            .await?;
        laravel::db::query!("INSERT INTO cognate_keys VALUES (1, '0000-03-15 01:02:03')")
            .insert()
            .await?;
        assert!(reads().await);
        Ok(())
    }

    /// PHP reads a date only when the code asks for it. Before its first effect PHP can still take
    /// the request over.
    #[laravel::test(app = dated_app)]
    async fn a_date_nobody_looks_at_stops_nothing_after_the_write() -> laravel::Result<()> {
        laravel::db::query!("CREATE TABLE cognate_keys (id INTEGER PRIMARY KEY, seen_at TEXT)")
            .statement()
            .await?;
        laravel::db::query!("INSERT INTO cognate_keys VALUES (1, '12000-01-01 00:00:00')")
            .insert()
            .await?;
        for untaken in [false, true] {
            let how = Reads { dates_untaken: untaken, ..Reads::default() };
            let found = watched(&[], how, async {
                let before = reads().await;
                date("12000-01-02 00:00:00").await?;
                Ok::<_, laravel::Error>((before, reads().await))
            });
            assert_eq!(found.await?, (false, untaken));
        }
        Ok(())
    }

    /// PHP reads INF for a number past a float's range and throws once it is in an answer. The app
    /// finds it as it reads the row, before the route's first effect.
    #[laravel::test(app = dated_app)]
    async fn json_the_app_cannot_use_stops_before_the_first_effect() -> laravel::Result<()> {
        laravel::db::query!("CREATE TABLE cognate_keys (id INTEGER PRIMARY KEY, seen_at TEXT)")
            .statement()
            .await?;
        laravel::db::query!("INSERT INTO cognate_keys VALUES (1, 't0')").insert().await?;
        let deep = format!("{}{}", "[".repeat(400), "]".repeat(400));
        for (text, fits) in [(r#"{"a":[1e999]}"#, false), (deep.as_str(), false), (r#"{"a":[1.5]}"#, true)] {
            date(text).await?;
            for json_first in [false, true] {
                let how = Reads { json_first, ..Reads::default() };
                let found = watched(&[], how, async {
                    let read = || async {
                        let row = laravel::db::query!("SELECT seen_at FROM cognate_keys WHERE id = 1");
                        row.scalar::<crate::php::PhpJson>().await.is_ok()
                    };
                    let before = read().await;
                    date(text).await?;
                    Ok::<_, laravel::Error>((before, read().await))
                });
                assert_eq!(found.await?, (fits || !json_first, true), "{text}");
            }
        }
        Ok(())
    }
}
