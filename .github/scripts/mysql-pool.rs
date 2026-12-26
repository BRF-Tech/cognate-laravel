#[cfg(test)]
mod live {
    use super::*;
    use laravel::db::DatabaseManager;

    #[test]
    fn mysql_pool_and_reconnect() {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            for (zone, expected) in [("", "+03:00"), ("-05:30", "-05:30")] {
                let mut config = Database::default();
                configure(&mut config, |key| std::env::var(key).ok(), zone, "utf8mb4_unicode_ci");
                let manager = DatabaseManager::new(&config, ".");
                let connection = manager.connection("mysql").unwrap();
                let mut seen = std::collections::HashSet::new();
                for _ in 0..2 {
                    // Hold the first checkout until the second physical connection is open.
                    let mut first = connection.begin().await.unwrap();
                    let mut second = connection.begin().await.unwrap();
                    for tx in [&mut first, &mut second] {
                        let id = tx.query("SELECT CAST(CONNECTION_ID() AS CHAR CHARACTER SET utf8mb4)")
                            .scalar::<String>().await.unwrap().unwrap();
                        assert!(seen.insert(id), "expected a new physical connection");
                        let zone = tx.query("SELECT CAST(@@session.time_zone AS CHAR CHARACTER SET utf8mb4)")
                            .scalar::<String>().await.unwrap().unwrap();
                        assert_eq!(zone, expected);
                    }
                    drop(second);
                    drop(first);
                    connection.disconnect();
                }
                connection.close().await;
            }
        });
    }

    /// What the driver itself says of a time that `Timestamp` doesn't hold, through the type of a
    /// generated column and through the framework's own.
    #[test]
    fn a_late_time_is_a_named_501() {
        async fn refused<T: laravel::db::Decode>(connection: &laravel::db::Connection) -> laravel::Error {
            let read = connection.query("SELECT CAST('9999-12-31 23:59:59' AS DATETIME)").scalar::<T>().await;
            read.err().expect("a time past the last one was read")
        }
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let mut config = Database::default();
            configure(&mut config, |key| std::env::var(key).ok(), "", "utf8mb4_unicode_ci");
            let connection = DatabaseManager::new(&config, ".").connection("mysql").unwrap();
            for error in [refused::<crate::clock::DbTime>(&connection).await, refused::<laravel::time::Timestamp>(&connection).await] {
                let caught = crate::errors::Exception::caught(&error, &[]);
                assert_eq!((caught.classes, caught.status), (crate::errors::NOT_TRANSLATED, Some(501)), "{error:#}");
            }
            connection.close().await;
        });
    }
}
