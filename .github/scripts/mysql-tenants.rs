
/// Two tenants with a database each beside the central one, on a real server. Every database has
/// `barges` with its own names, so a query in the wrong one shows.
#[cfg(test)]
mod tenants {
    use std::sync::Arc;

    use cognate::{BridgeError, BridgeFuture, CallOptions, PhpBridge, PhpContext};
    use laravel::http::Method;
    use laravel::testing::MakesHttpRequests;
    use serde_json::{Value, json};

    use crate::bridge::{central, run_in};

    /// Stands in for PHP, which says where a tenant's data is.
    struct Php;

    impl PhpBridge for Php {
        fn call_with<'a>(&'a self, _: &'a str, _: &'a str, _: Value, _: CallOptions) -> BridgeFuture<'a, Value> {
            Box::pin(async { Err(BridgeError::Unsupported("call_with")) })
        }

        fn resolve_context<'a>(&'a self, name: &'a str, _: &'a str, value: &'a str) -> BridgeFuture<'a, Option<PhpContext>> {
            let mut data = json!({"driver": "mysql", "connection": "mysql", "database": "tenant_north", "own_connection": false});
            match value {
                "1" => {}
                "2" => data["database"] = json!("tenant-South1"),
                "3" => data["database"] = json!("tenant_gone"),
                "4" => data["own_connection"] = json!(true),
                // An older PHP package.
                "5" => drop(data.as_object_mut().unwrap().remove("own_connection")),
                many => data["database"] = json!(format!("tenant_many_{many}")),
            }
            let context = PhpContext { name: name.to_owned(), id: value.to_owned(), data: data.as_object().unwrap().clone() };
            Box::pin(async { Ok(Some(context)) })
        }
    }

    async fn names() -> laravel::Result<String> {
        let names = laravel::db::default_connection()?
            .query("SELECT CONCAT(DATABASE(), ':', GROUP_CONCAT(name ORDER BY id)) FROM barges")
            .scalar::<String>()
            .await?;
        Ok(names.unwrap())
    }

    async fn write(name: &'static str) -> laravel::Result<()> {
        laravel::db::default_connection()?.query("INSERT INTO barges (name) VALUES (?)").bind(name).execute().await?;
        Ok(())
    }

    async fn backend() -> laravel::Result<String> {
        let id = laravel::db::default_connection()?
            .query("SELECT CAST(CONNECTION_ID() AS CHAR CHARACTER SET utf8mb4)")
            .scalar::<String>()
            .await?;
        Ok(id.unwrap())
    }

    async fn scenario() -> laravel::Result<()> {
        let home = std::env::var("DB_DATABASE").unwrap();
        let before = format!("{home}:north,south,gone");
        assert_eq!(names().await?, before);
        run_in("1", async {
            assert_eq!(names().await?, "tenant_north:n1");
            run_in("2", async {
                assert_eq!(names().await?, "tenant-South1:s1");
                write("s2").await?;
                assert_eq!(central(names()).await?, before);
                assert_eq!(names().await?, "tenant-South1:s1,s2");
                Ok(())
            })
            .await?;
            write("n2").await?;
            assert_eq!(names().await?, "tenant_north:n1,n2");
            // The inner tenant fails and the outer one goes on.
            let failed = run_in("2", async {
                write("s3").await?;
                Err::<(), _>(laravel::abort(418))
            })
            .await;
            assert_eq!(failed.unwrap_err().status().as_u16(), 418);
            write("n3").await?;
            assert_eq!(names().await?, "tenant_north:n1,n2,n3");
            // So does a statement that fails.
            assert!(run_in("2", async { Ok(laravel::db::default_connection()?.query("SELECT nothing FROM barges").execute().await?) }).await.is_err());
            assert_eq!(names().await?, "tenant_north:n1,n2,n3");
            Ok(())
        })
        .await?;
        assert_eq!(names().await?, before);

        // A database that isn't there: the write fails, and isn't made in the central one.
        assert!(run_in("3", write("lost")).await.is_err());
        for key in ["4", "5"] {
            let error = run_in(key, write("lost")).await.unwrap_err();
            assert!(error.to_string().contains("own_connection"), "{error}");
        }
        assert_eq!(names().await?, before);

        // New physical connections go to the same places.
        for (key, name, want) in [
            ("1", "mysql@tenant_north", "tenant_north:n1,n2,n3"),
            ("2", "mysql@tenant-South1", "tenant-South1:s1,s2,s3"),
        ] {
            let old = run_in(key, backend()).await?;
            laravel::db::connection(name)?.disconnect();
            assert_ne!(run_in(key, backend()).await?, old);
            assert_eq!(run_in(key, names()).await?, want);
        }

        // More tenants, one after another, than the server takes connections.
        run_in("1", async {
            for key in 101..=160 {
                let key = key.to_string();
                assert_eq!(run_in(&key, names()).await?, format!("tenant_many_{key}:m{key}"));
            }
            assert_eq!(names().await?, "tenant_north:n1,n2,n3");
            Ok(())
        })
        .await?;
        assert_eq!(run_in("101", names()).await?, "tenant_many_101:m101");

        // Both tenants and the central database at once.
        let read = |key: Option<&'static str>, want: String| async move {
            for _ in 0..40 {
                let got = match key {
                    Some(key) => run_in(key, names()).await?,
                    None => names().await?,
                };
                assert_eq!(got, want);
                tokio::task::yield_now().await;
            }
            laravel::Result::Ok(())
        };
        let (north, south) = ("tenant_north:n1,n2,n3", "tenant-South1:s1,s2,s3");
        let all = tokio::join!(
            read(Some("1"), north.to_owned()),
            read(Some("2"), south.to_owned()),
            read(None, before.clone()),
            read(Some("2"), south.to_owned()),
            read(Some("1"), north.to_owned()),
        );
        for done in [all.0, all.1, all.2, all.3, all.4] {
            done?;
        }
        Ok(())
    }

    #[test]
    fn a_tenants_queries_stay_in_its_database() {
        tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap().block_on(async {
            let app = crate::configure()
                .for_testing(env!("CARGO_MANIFEST_DIR"))
                .with_services(|app| {
                    app.singleton_as(|_| async { Ok(Arc::new(Php) as Arc<dyn PhpBridge>) });
                })
                .create();
            app.scope(async || scenario().await).await.unwrap();
            // A middleware's tenant holds for its request alone.
            for (header, status, names) in [
                (Some("north"), 200, vec!["n1", "n2", "n3"]),
                (Some("gone"), 500, vec![]),
                (Some("south"), 200, vec!["s1", "s2", "s3"]),
                (Some("nobody"), 404, vec![]),
                (None, 401, vec![]),
                (Some("north"), 200, vec!["n1", "n2", "n3"]),
            ] {
                let mut request = app.request(Method::POST, "/api/check/harbor").header("host", "localhost").header("accept", "application/json");
                if let Some(name) = header {
                    request = request.header("x-harbor", name);
                }
                let response = request.await;
                assert_eq!(response.status().as_u16(), status, "{header:?}");
                if status == 200 {
                    let rows: Vec<Value> = serde_json::from_str(&response.text()).unwrap();
                    let got: Vec<_> = rows.iter().map(|r| r["name"].as_str().unwrap()).collect();
                    assert_eq!(got, names, "{header:?}");
                }
            }
        });
    }
}
