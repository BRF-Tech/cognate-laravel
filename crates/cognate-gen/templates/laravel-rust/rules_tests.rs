
/// Laravel's own answers to every rule are checked where the generator is; here, how a request
/// reaches the rules in this app.
#[cfg(test)]
mod tests {
    use super::*;
    use laravel::axum::http::Method;
    use laravel::http::Response;

    /// `tags.*` over a list with a list in it: Laravel 13.50 keeps the input's order, earlier ones
    /// put the items that hold keys last.
    #[test]
    fn a_star_opens_in_the_order_of_the_apps_laravel() {
        let data = serde_json::json!({ "tags": ["a", ["b"], "c", []] });
        let Value::Object(data) = data else { unreachable!() };
        assert_eq!(open("tags.*", &data, true).unwrap(), ["tags.0", "tags.1", "tags.2", "tags.3"]);
        assert_eq!(open("tags.*", &data, false).unwrap(), ["tags.0", "tags.2", "tags.3", "tags.1"]);
    }

    // PHP counterparts: an authorized request validates name as required|string|in:A,B,
    // or display-name as nullable|string. Return only the submitted value.
    #[laravel::input]
    struct RequiredName {}

    #[laravel::input]
    struct OptionalName {}

    impl Input for RequiredName {
        const RULES: Rules<'static> = Rules {
            fields: &[("name", &[Rule::Text("required"), Rule::Text("string"), Rule::Text("in:A,B")])],
            messages: &[],
            attributes: &[],
            unread: None,
            lines: None,
        };
    }

    impl Input for OptionalName {
        const RULES: Rules<'static> = Rules {
            fields: &[("display-name", &[Rule::Text("nullable"), Rule::Text("string")])],
            messages: &[],
            attributes: &[],
            unread: None,
            lines: None,
        };
    }

    #[derive(Clone)]
    struct AuthorizationProbe {
        calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        uri: String,
        method: Method,
    }

    fn permitted(request: &Request) -> bool {
        let probe = request.extension::<AuthorizationProbe>().expect("original request");
        assert_eq!(request.uri().to_string(), probe.uri);
        assert_eq!(request.method(), &probe.method);
        probe.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        request.header("x-allowed") == Some("yes")
    }

    impl laravel::validation::ValidatesRequest for RequiredName {
        async fn authorize(request: &Request) -> laravel::Result<bool> {
            Ok(permitted(request))
        }
    }

    impl laravel::validation::ValidatesRequest for OptionalName {
        async fn authorize(request: &Request) -> laravel::Result<bool> {
            Ok(permitted(request))
        }
    }

    async fn validate_name(mut request: Request) -> laravel::Result<Response> {
        let probe = AuthorizationProbe {
            calls: Default::default(),
            uri: request.uri().to_string(),
            method: request.method().clone(),
        };
        request.extensions_mut().insert(probe.clone());
        let result = if request.path() == "/optional" {
            validate::<OptionalName>(&mut request, &[]).await.and_then(|v| opt_text("display-name", v.value("display-name")?))
        } else {
            validate::<RequiredName>(&mut request, &[]).await.and_then(|v| opt_text("name", v.index("name")?))
        };
        assert_eq!(probe.calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        Ok(Response::new(result?.unwrap_or_default()))
    }

    fn validation_app() -> laravel::Application {
        laravel::Application::configure()
            .with_middleware(|middleware, _| {
                middleware.prepend(crate::http::php_input::merge_input);
                middleware.prepend(crate::http::php_input::clear_names);
            })
            .with_routing(|routing, _| {
                routing.routes(|route| {
                    route.get("/check", validate_name);
                    route.post("/check", validate_name);
                    route.get("/optional", validate_name);
                });
            })
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_envs([("SESSION_DRIVER", "memory"), ("CACHE_STORE", "memory"), ("QUEUE_CONNECTION", "sync")])
            .create()
    }

    #[laravel::test(app = validation_app)]
    async fn validation_reads_query_without_a_body_object(app: laravel::Application) {
        use laravel::testing::MakesHttpRequests;

        let mut observed = Vec::new();
        let json = Some("application/json");
        for (method, path, kind, body) in [
            (Method::GET, "/check?name=A", None, ""),
            (Method::POST, "/check?name=A", Some("text/plain"), "name=B"),
            (Method::POST, "/check?name=A", json, ""),
            (Method::POST, "/check?name=A", json, "[]"),
            (Method::POST, "/check?name=A", json, "null"),
            (Method::POST, "/check?name=A", json, r#"["B"]"#),
            (Method::POST, "/check?name=A", json, r#""B""#),
            (Method::GET, "/optional?display-name=A", None, ""),
        ] {
            let mut request = app.request(method, path).header("accept", "application/json").header("x-allowed", "yes");
            if let Some(kind) = kind {
                request = request.header("content-type", kind);
            }
            let response = request.body(body).await;
            let status = response.status().as_u16();
            let text = if status == 200 { response.text() } else { String::new() };
            observed.push((status, text));
        }
        assert_eq!(observed, vec![(200, "A".to_owned()); 8]);
    }

    #[laravel::test(app = validation_app)]
    async fn validation_keeps_body_priority_and_authorization(app: laravel::Application) {
        use laravel::testing::MakesHttpRequests;

        let json = Some("application/json");
        let form = Some("application/x-www-form-urlencoded");
        for (method, path, kind, body, allowed, status, value) in [
            (Method::POST, "/check?name=A", json, "{}", "yes", 200_u16, "A"),
            (Method::POST, "/check?name=A", json, r#"{"name":"B"}"#, "yes", 200, "B"),
            (Method::POST, "/check?name=A", json, r#"{"name":null}"#, "yes", 422, ""),
            (Method::POST, "/check?name=A", form, "name=B", "yes", 200, "B"),
            (Method::POST, "/check?name=A", form, "other=B", "yes", 200, "A"),
            (Method::GET, "/check", None, "", "yes", 422, ""),
            (Method::GET, "/check?name=C", None, "", "yes", 422, ""),
            (Method::GET, "/check?other=C", None, "", "yes", 422, ""),
            (Method::GET, "/optional?other=C", None, "", "yes", 200, ""),
            (Method::GET, "/check?name=A", None, "", "no", 403, ""),
            (Method::GET, "/optional?display-name=A", None, "", "no", 403, ""),
            (Method::POST, "/check?name=A", Some("text/plain"), "name=B", "no", 403, ""),
            (Method::POST, "/check?name=A", json, r#"{"name":"B"}"#, "no", 403, ""),
        ] {
            let mut request = app.request(method, path).header("accept", "application/json").header("x-allowed", allowed);
            if let Some(kind) = kind {
                request = request.header("content-type", kind);
            }
            let response = request.body(body).await;
            response.assert_status(status);
            if status == 200 {
                assert_eq!(response.text(), value, "{path} {kind:?}");
            }
        }
    }

    /// PCRE's reading of a pattern, and the ones left as a guard.
    #[test]
    fn patterns_match_as_in_php() {
        for (rule, text, want) in [
            ("/^[a-z]+$/", "ab\n", Some(true)),
            ("/^[a-z]+$/D", "ab\n", Some(false)),
            ("~^\\w{2,3}$~i", "aB3", Some(true)),
            ("/^.$/", "\u{e9}", Some(false)),
            ("/^.$/u", "\u{e9}", Some(true)),
            ("#^a|b#", "xb", Some(true)),
            ("/^\\w$/u", "\u{e9}", None),
            ("/(?=a)a/", "a", None),
            ("/(a)\\1/", "aa", None),
            ("/a++b/", "aab", None),
            ("/a$b/", "ab", None),
            ("/[a&&b]/", "a", None),
            ("abc", "abc", None),
        ] {
            assert_eq!(pattern(rule, text), want, "{rule} {text:?}");
        }
    }

    /// The numbers' texts compare as numbers.
    #[test]
    fn numbers_compare_whatever_their_text() {
        for (a, b, want) in [
            ("7", "7.0", Ordering::Equal),
            ("1e2", "99.5", Ordering::Greater),
            ("-2", "-10", Ordering::Greater),
            ("0", "-0.0", Ordering::Equal),
            ("9223372036854775808", "9223372036854775807", Ordering::Greater),
        ] {
            assert_eq!(decimal_cmp(a, b), Some(want), "{a} {b}");
        }
        assert_eq!(multiple("7.5", "2.5"), Some(true));
        assert_eq!(multiple("7", "0"), Some(false));
    }

    /// The content names the type, the disk's root holds the bytes under a random name.
    #[test]
    fn a_file_is_stored_under_a_random_name() {
        let dir = std::env::temp_dir().join(format!("cognate-{}", laravel::str::random(12)));
        std::fs::create_dir_all(&dir).unwrap();
        let from = dir.join("sent");
        let to = dir.join("disk/covers/a.png");
        std::fs::write(&from, b"\x89PNG").unwrap();
        write_file(&from, &to, Some(true)).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"\x89PNG");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
