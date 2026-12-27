
/// Two tenants with a database each beside the central one, on a real server. Every database has
/// `barges` with its own names, so a query in the wrong one shows.
#[cfg(test)]
mod tenants {
    use std::sync::Arc;

    use cognate::{BridgeError, BridgeFuture, CallOptions, PhpBridge, PhpContext};
    use laravel::http::Method;
    use laravel::testing::{MakesConsoleRequests, MakesHttpRequests};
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
        laravel::db::default_connection()?.query("INSERT INTO barges (name) VALUES (?)").bind(name).insert().await?;
        Ok(())
    }

    /// Gives the current database these buoys and no others.
    async fn buoys(rows: &'static str) -> laravel::Result<()> {
        let db = laravel::db::default_connection()?;
        db.query("TRUNCATE buoys").statement().await?;
        db.query(laravel::db::AssertSqlSafe(format!("INSERT INTO buoys VALUES {rows}"))).insert().await?;
        Ok(())
    }

    /// The buoys of the current database.
    async fn floating() -> laravel::Result<String> {
        let rows = laravel::db::default_connection()?
            .query("SELECT GROUP_CONCAT(CONCAT_WS(' ', id, name, buoy_id) ORDER BY id) FROM buoys")
            .scalar::<String>()
            .await?;
        Ok(rows.unwrap())
    }

    async fn backend() -> laravel::Result<String> {
        let id = laravel::db::default_connection()?
            .query("SELECT CAST(CONNECTION_ID() AS CHAR CHARACTER SET utf8mb4)")
            .scalar::<String>()
            .await?;
        Ok(id.unwrap())
    }

    /// A query of each of these tenants, one after another.
    async fn others(keys: std::ops::RangeInclusive<u32>) -> laravel::Result<()> {
        for key in keys {
            let key = key.to_string();
            assert_eq!(run_in(&key, names()).await?, format!("tenant_many_{key}:m{key}"));
        }
        Ok(())
    }

    /// Requests of one tenant while those of others start and end: queries with a pause between
    /// them, a transaction that commits, and one that rolls back.
    async fn requests(key: &'static str, worker: i64) -> laravel::Result<()> {
        let place = format!("tenant_many_{key}:m{key}");
        for round in 0..20 {
            run_in(key, async {
                assert_eq!(home().await?, place);
                pause(round % 4).await;
                assert_eq!(home().await?, place);
                let id = 10 + worker * 1000 + round;
                let sent = laravel::db::transaction(async |_tx| -> laravel::Result<()> {
                    laravel::db::default_connection()?
                        .query("INSERT INTO barges (id, name) VALUES (?, CONCAT('row of ', DATABASE()))")
                        .bind(id)
                        .insert()
                        .await?;
                    pause(3).await;
                    assert_eq!(home().await?, place);
                    if round % 2 == 1 { Err(laravel::abort(418)) } else { Ok(()) }
                })
                .await;
                match sent {
                    Err(error) if round % 2 == 1 && error.status().as_u16() == 418 => {}
                    sent => sent?,
                }
                pause(1).await;
                assert_eq!(home().await?, place);
                Ok(())
            })
            .await?;
        }
        Ok(())
    }

    async fn home() -> laravel::Result<String> {
        let home = laravel::db::default_connection()?
            .query("SELECT CONCAT(DATABASE(), ':', name) FROM barges WHERE id = 1")
            .scalar::<String>()
            .await?;
        Ok(home.unwrap())
    }

    async fn pause(milliseconds: i64) {
        tokio::time::sleep(std::time::Duration::from_millis(milliseconds.unsigned_abs())).await;
    }

    /// Asserts that `key` is the tenant, for a query and for a bridge call.
    async fn is(key: Option<&str>, before: &str) -> laravel::Result<()> {
        assert_eq!(cognate::current_context("tenant").map(|t| t.id).as_deref(), key);
        let place = match key {
            Some("1") => "tenant_north:n1,n2,n3",
            Some(_) => "tenant-South1:s1,s2,s3",
            None => before,
        };
        assert_eq!(names().await?, place);
        Ok(())
    }

    fn end(fails: bool) -> laravel::Result<()> {
        if fails { Err(laravel::abort(418)) } else { Ok(()) }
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
            assert!(run_in("2", async { Ok(laravel::db::default_connection()?.query("SELECT nothing FROM barges").select().await?) }).await.is_err());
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

        // A tenant in use is never closed, however many others come and go: between two queries,
        // in a transaction and after it.
        run_in("1", async {
            let own = backend().await?;
            others(101..=110).await?;
            assert_eq!(backend().await?, own);
            laravel::db::transaction(async |_tx| -> laravel::Result<()> {
                assert_eq!(backend().await?, own);
                others(101..=110).await?;
                assert_eq!(backend().await?, own);
                Ok(())
            })
            .await?;
            assert_eq!(backend().await?, own);
            // More of them than the server takes connections.
            others(101..=160).await?;
            assert_eq!(names().await?, "tenant_north:n1,n2,n3");
            Ok(())
        })
        .await?;
        assert_eq!(run_in("101", names()).await?, "tenant_many_101:m101");

        // Another tenant's write inside a transaction isn't part of it, and the way back is.
        run_in("1", async {
            let own = backend().await?;
            let sent = laravel::db::transaction(async |_tx| -> laravel::Result<()> {
                write("open").await?;
                run_in("2", async {
                    assert_eq!(names().await?, "tenant-South1:s1,s2,s3");
                    write("apart").await
                })
                .await?;
                assert_eq!(central(names()).await?, before);
                assert_eq!(backend().await?, own);
                assert_eq!(names().await?, "tenant_north:n1,n2,n3,open");
                Err(laravel::abort(418))
            })
            .await;
            assert_eq!(sent.unwrap_err().status().as_u16(), 418);
            assert_eq!(names().await?, "tenant_north:n1,n2,n3");
            Ok(())
        })
        .await?;
        run_in("2", async {
            assert_eq!(names().await?, "tenant-South1:s1,s2,s3,apart");
            laravel::db::default_connection()?.query("DELETE FROM barges WHERE name = 'apart'").delete().await?;
            Ok(())
        })
        .await?;

        // central() leaves the tenant: its database and the context of a bridge call. It is back
        // afterwards, also when the callback fails, and so is the one around another tenant's run().
        is(None, &before).await?;
        run_in("1", async {
            for fails in [false, true] {
                let sent = central(async {
                    is(None, &before).await?;
                    let sent = run_in("2", async {
                        is(Some("2"), &before).await?;
                        central(async {
                            is(None, &before).await?;
                            end(fails)
                        })
                        .await
                    })
                    .await;
                    is(None, &before).await?;
                    sent
                })
                .await;
                assert_eq!(sent.map_err(|e| e.status().as_u16()), if fails { Err(418) } else { Ok(()) });
                is(Some("1"), &before).await?;
                let sent = run_in("2", async {
                    is(Some("2"), &before).await?;
                    end(fails)
                })
                .await;
                assert_eq!(sent.map_err(|e| e.status().as_u16()), if fails { Err(418) } else { Ok(()) });
                is(Some("1"), &before).await?;
            }
            Ok(())
        })
        .await?;
        is(None, &before).await?;

        // In central() a transaction holds the central connection, and another tenant's code in it
        // uses that one for a central model.
        let sent = run_in("1", central(async {
            laravel::db::transaction(async |_tx| -> laravel::Result<()> {
                write("open").await?;
                run_in("2", async {
                    let read = laravel::db::using_connection("mysql", names()).await?;
                    assert_eq!(read, format!("{before},open"));
                    assert_eq!(names().await?, "tenant-South1:s1,s2,s3");
                    laravel::db::using_connection("mysql", write("lost")).await
                })
                .await?;
                Err(laravel::abort(418))
            })
            .await
        }))
        .await;
        assert_eq!(sent.unwrap_err().status().as_u16(), 418);
        assert_eq!(names().await?, before);

        // Twice as many tenants at once as keep unused connections.
        let two = |key| async move {
            let (first, second) = tokio::join!(requests(key, 0), requests(key, 1));
            first.and(second)
        };
        let all = tokio::join!(
            two("151"), two("152"), two("153"), two("154"), two("155"), two("156"), two("157"), two("158"),
        );
        for done in [all.0, all.1, all.2, all.3, all.4, all.5, all.6, all.7] {
            done?;
        }
        for key in 151..=158 {
            let rows = run_in(&key.to_string(), async {
                let rows = laravel::db::default_connection()?
                    .query("SELECT CONCAT(COUNT(*), ' ', COUNT(DISTINCT name), ' ', MIN(name)) FROM barges WHERE id > 1")
                    .scalar::<String>()
                    .await?;
                laravel::db::default_connection()?.query("DELETE FROM barges WHERE id > 1").delete().await?;
                Ok(rows.unwrap())
            })
            .await?;
            assert_eq!(rows, format!("20 1 row of tenant_many_{key}"));
        }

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
            Ok::<(), laravel::Error>(())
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
            let central = vec!["north", "south", "gone"];
            for (route, header, status, names) in [
                ("harbor", Some("north"), 200, vec!["n1", "n2", "n3"]),
                // A model on the central connection reads there, though the tenant has the table.
                ("quays", Some("north"), 200, central.clone()),
                ("quays", Some("south"), 200, central),
                ("quays", None, 401, vec![]),
                ("quayon", Some("north"), 200, vec!["south"]),
                ("quayonwhere", Some("north"), 200, vec!["south"]),
                ("harbor", Some("gone"), 500, vec![]),
                ("harbor", Some("south"), 200, vec!["s1", "s2", "s3"]),
                ("harbor", Some("nobody"), 404, vec![]),
                ("harbor", None, 401, vec![]),
                ("harbor", Some("north"), 200, vec!["n1", "n2", "n3"]),
            ] {
                let mut request = app.request(Method::POST, &format!("/api/check/{route}")).header("host", "localhost").header("accept", "application/json");
                if let Some(name) = header {
                    request = request.header("x-harbor", name);
                }
                let response = request.await;
                assert_eq!(response.status().as_u16(), status, "{route} {header:?}");
                if status == 200 {
                    let rows: Vec<Value> = serde_json::from_str(&response.text()).unwrap();
                    let got: Vec<_> = rows.iter().map(|r| r["name"].as_str().unwrap()).collect();
                    assert_eq!(got, names, "{route} {header:?}");
                }
            }
            // A write of a model on the central connection is made there, and stays when the
            // tenant's transaction is undone. One this app doesn't translate writes nowhere.
            // Without a tenant both are one connection, so its transaction takes both back.
            let (all, tenant) = ("north,south,gone", "tenant_north:n1,n2,n3");
            let mut wrong = Vec::new();
            for (route, status, central) in [
                // PHP reads the tenant's rows for the value of a central query: here they would
                // be read in the central database too.
                ("quaycount", 501, all),
                ("quaygiven", 501, all),
                ("quaynamed", 501, all),
                ("quayset", 200, "north,set,gone"),
                ("quaydrop", 200, "north,gone"),
                ("quayfirst", 204, "north,south,gone,first"),
                ("quayupsert", 204, "north,renamed,gone"),
                ("quaygone", 204, "north,gone"),
                ("quayundone", 500, "north,kept,gone,too"),
                ("centralundone", 500, all),
                ("quaymade", 501, all),
                ("quayfilled", 501, all),
                ("quaysaved", 501, all),
                ("quayforced", 501, all),
                ("quaydraft", 204, "north,south,gone,draft"),
                ("quayread", 501, all),
                // A write that names the central connection for a model that has none of its own.
                ("quaybarge", 204, "north,south,gone,named"),
                ("quaybargenew", 204, "north,south,gone,named"),
                ("quaybargeold", 204, all),
                // No tenant is current in central().
                ("quayoutside", 204, all),
                // PHP is still in no tenant in the catch, where it writes the central database.
                ("quaylost", 501, all),
                ("quaylostnew", 501, all),
                ("quaylostsave", 501, all),
                ("quaylostdrop", 501, all),
                ("quaycaught", 418, all),
            ] {
                let request = app.request(Method::POST, &format!("/api/check/{route}")).header("host", "localhost").header("accept", "application/json").header("x-harbor", "north");
                let answered = request.await.status().as_u16();
                let (here, there) = app
                    .scope(async || -> laravel::Result<_> {
                        let rows = (names().await?, run_in("1", names()).await?);
                        let db = laravel::db::default_connection()?;
                        db.query("DELETE FROM barges").delete().await?;
                        db.query("INSERT INTO barges (id, name) VALUES (1, 'north'), (2, 'south'), (3, 'gone')").insert().await?;
                        Ok(rows)
                    })
                    .await
                    .unwrap();
                let home = std::env::var("DB_DATABASE").unwrap();
                let (got, want) = ((answered, here, there.as_str()), (status, format!("{home}:{central}"), tenant));
                if got != want {
                    wrong.push(format!("{route} read {got:?}; want {want:?}"));
                }
            }
            assert!(wrong.is_empty(), "{}", wrong.join("\n"));
            // The observer of such a model writes a row that names no connection: it is in the
            // database that was current, the tenant's here, and its transaction is the tenant's.
            // Without a tenant, and in central(), both are one database.
            // With a unique name the observer's own insert can fail as createOrFirst() expects its
            // model's to: PHP reads the model's row again, and has it unless a transaction took it back.
            let unique = async |query: &'static str| {
                app.scope(async || -> laravel::Result<_> {
                    run_in("1", async {
                        laravel::db::default_connection()?.query(query).statement().await?;
                        Ok(())
                    })
                    .await?;
                    laravel::db::default_connection()?.query(query).statement().await?;
                    Ok(())
                })
                .await
                .unwrap();
            };
            unique("ALTER TABLE barges ADD UNIQUE barges_name (name)").await;
            for (route, harbor, status, central, own) in [
                ("berthmade", Some("north"), 204, "north,south,gone,made", ",opened made"),
                ("berthchanged", Some("north"), 204, "north,renamed,gone", ",changed renamed"),
                ("berthdouble", Some("north"), 204, "north,south,gone,double,beside", ",opened double"),
                ("berthclash", Some("north"), 204, "north,south,gone,clash", ""),
                ("berthrefused", Some("north"), 500, "north,south,gone,refused", ""),
                ("berthundone", Some("north"), 500, "north,south,gone,kept", ""),
                ("berthcentral", Some("north"), 500, all, ""),
                ("berthnew", Some("north"), 204, "north,south,gone,new", ",opened new"),
                ("berthsaved", Some("north"), 204, "north,saved,gone", ",changed saved"),
                ("homemade", None, 204, "north,south,gone,made,opened made", ""),
                ("homechanged", None, 204, "north,renamed,gone,changed renamed", ""),
                ("homeundone", None, 500, all, ""),
                ("homeclash", None, 204, "north,south,gone,homeclash", ""),
                ("homeclashed", None, 500, all, ""),
                ("homesaved", None, 204, "north,saved,gone,changed saved", ""),
            ] {
                let mut request = app.request(Method::POST, &format!("/api/check/{route}")).header("host", "localhost").header("accept", "application/json");
                if let Some(name) = harbor {
                    request = request.header("x-harbor", name);
                }
                let response = request.await;
                let answered = response.status().as_u16();
                let (here, there) = app
                    .scope(async || -> laravel::Result<_> {
                        let rows = (names().await?, run_in("1", names()).await?);
                        run_in("1", async {
                            laravel::db::default_connection()?.query("DELETE FROM barges WHERE name NOT IN ('n1', 'n2', 'n3')").delete().await?;
                            Ok(())
                        })
                        .await?;
                        let db = laravel::db::default_connection()?;
                        db.query("DELETE FROM barges").delete().await?;
                        db.query("INSERT INTO barges (id, name) VALUES (1, 'north'), (2, 'south'), (3, 'gone')").insert().await?;
                        Ok(rows)
                    })
                    .await
                    .unwrap();
                let home = std::env::var("DB_DATABASE").unwrap();
                let (got, want) = ((answered, here, there), (status, format!("{home}:{central}"), format!("{tenant}{own}")));
                if got != want {
                    wrong.push(format!("{route} read {got:?}; want {want:?}: {}", response.text()));
                }
            }
            assert!(wrong.is_empty(), "{}", wrong.join("\n"));
            unique("ALTER TABLE barges DROP INDEX barges_name").await;
            // A model that names the connection `mysql` stays in the central database: PHP's answers
            // and the rows of the three databases (mysql-own-connection/answers.json). What this
            // target doesn't translate with tenants answers 501 and writes nowhere, and so does
            // `undone`, tenants or not: its firstOrCreate() gives nothing beyond what it looks for.
            let recorded: Value = serde_json::from_str(&std::fs::read_to_string(std::env::var("MYSQL_BUOYS").unwrap()).unwrap()).unwrap();
            let recorded = recorded["answers"].as_array().unwrap();
            assert_eq!(recorded.len(), 51);
            let seed = json!({"central": "1 north,2 south 1,3 gone 1", "north": "1 n1,2 n2 1", "south": "1 s1"});
            for case in recorded {
                app.scope(async || -> laravel::Result<_> {
                    buoys("(1, 'north', NULL), (2, 'south', 1), (3, 'gone', 1)").await?;
                    run_in("1", buoys("(1, 'n1', NULL), (2, 'n2', 1)")).await?;
                    run_in("2", buoys("(1, 's1', NULL)")).await
                })
                .await
                .unwrap();
                let (action, harbor) = (case["action"].as_str().unwrap(), case["harbor"].as_str());
                let place = if harbor.is_some() { "harbor" } else { "open" };
                let mut request = app.request(Method::POST, &format!("/api/buoys/{place}/{action}")).header("host", "localhost").header("accept", "application/json");
                if let Some(name) = harbor {
                    request = request.header("x-harbor", name);
                }
                let response = request.await;
                let (status, body) = (response.status().as_u16(), response.text());
                let rows = app
                    .scope(async || -> laravel::Result<_> {
                        Ok(json!({"central": floating().await?, "north": run_in("1", floating()).await?, "south": run_in("2", floating()).await?}))
                    })
                    .await
                    .unwrap();
                let refused = ["made", "saved", "changed", "crossed", "undone"].contains(&action);
                let same = if refused {
                    status == 501 && rows == seed
                } else {
                    // The text of an error is another check's.
                    status == case["status"] && rows == case["rows"] && (status != 200 || body == case["body"].as_str().unwrap())
                };
                if !same {
                    wrong.push(format!("buoys {action} for {harbor:?} answered {status} {body:.300} with {rows}; PHP: {case}"));
                }
            }
            assert!(wrong.is_empty(), "{}", wrong.join("\n"));
            // One worker: a tenant's job that fails, a central one, another tenant's, then one that a
            // tenant's request sent in central() and one it sent after that.
            for (path, harbor) in [("movefirst", Some("north")), ("movethird", None), ("movesecond", Some("south")), ("quaymove", Some("north"))] {
                let mut request = app.request(Method::POST, format!("/api/check/{path}")).header("host", "localhost").header("accept", "application/json");
                if let Some(name) = harbor {
                    request = request.header("x-harbor", name);
                }
                assert_eq!(request.await.status().as_u16(), 204, "{path}");
            }
            let home = std::env::var("DB_DATABASE").unwrap();
            let rows = async || -> laravel::Result<[String; 4]> {
                let jobs = laravel::db::default_connection()?
                    .query("SELECT CONCAT((SELECT COUNT(*) FROM cognate_jobs), ' ', (SELECT COUNT(*) FROM cognate_failed_jobs))")
                    .scalar::<String>()
                    .await?;
                Ok([jobs.unwrap(), names().await?, run_in("1", names()).await?, run_in("2", names()).await?])
            };
            let sent = app.scope(async || rows().await).await.unwrap();
            assert_eq!(sent, ["5 0".to_owned(), format!("{home}:north,south,gone"), "tenant_north:n1,n2,n3".to_owned(), "tenant-South1:s1,s2,s3".to_owned()]);
            app.command("queue:work database --stop-when-empty --sleep=0").await.assert_successful();
            let done = app.scope(async || rows().await).await.unwrap();
            assert_eq!(done, ["0 1".to_owned(), format!("{home}:north,moved,moved"), "tenant_north:moved,stuck,moved".to_owned(), "tenant-South1:s1,moved,s3".to_owned()]);
        });
    }

    /// The application without a setting that names the central connection (test-mysql.sh): PHP
    /// reads the current connection then, the tenant's (kept-columns/connections.php).
    #[test]
    #[ignore = "asks the application of those settings"]
    fn a_connection_without_a_name_is_the_tenants() {
        tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap().block_on(async {
            let app = crate::configure()
                .for_testing(env!("CARGO_MANIFEST_DIR"))
                .with_services(|app| {
                    app.singleton_as(|_| async { Ok(Arc::new(Php) as Arc<dyn PhpBridge>) });
                })
                .create();
            let mut wrong = Vec::new();
            for route in ["quays", "quayset"] {
                let response = app.request(Method::POST, &format!("/api/check/{route}")).header("host", "localhost").header("accept", "application/json").header("x-harbor", "north").await;
                let (status, body) = (response.status().as_u16(), response.text());
                let rows: Vec<Value> = serde_json::from_str(&body).unwrap_or_default();
                let read: Vec<_> = rows.iter().filter_map(|r| r["name"].as_str()).collect();
                let tenants = route == "quays" && status == 200 && read == ["n1"];
                if status != 501 && !tenants {
                    wrong.push(format!("{route} answered {status} {body:.600}"));
                }
            }
            let rows = app.scope(async || -> laravel::Result<_> { Ok((names().await?, run_in("1", names()).await?)) }).await.unwrap();
            let home = std::env::var("DB_DATABASE").unwrap();
            assert!(wrong.is_empty(), "{}", wrong.join("\n"));
            assert_eq!(rows, (format!("{home}:north,south,gone"), "tenant_north:n1".to_owned()));
        });
    }
}
