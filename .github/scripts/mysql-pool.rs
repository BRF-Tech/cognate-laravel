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
}
