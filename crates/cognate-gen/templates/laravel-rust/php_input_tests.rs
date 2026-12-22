
/// The rules above on laravel-rust itself (the version this app pins): which source PHP reads
/// per shape, laravel-rust's input tree as PHP's `input()` in every order the readers may come
/// in, each other reader on its own source, and the body check.
#[cfg(test)]
mod tests {
    use super::*;

    fn run<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(future)
    }

    fn request(method: &str, uri: &str, content_type: Option<&str>, body: &[u8]) -> Request {
        let mut http = laravel::axum::http::Request::builder().method(method).uri(uri);
        if let Some(content_type) = content_type {
            http = http.header("content-type", content_type);
        }
        if !body.is_empty() {
            http = http.header("content-length", body.len().to_string());
        }
        Request::from_http(http.body(laravel::axum::body::Body::from(body.to_vec())).unwrap())
    }

    fn map(pairs: &[(&str, &str)]) -> Map<String, Value> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), Value::String((*v).to_owned())))
            .collect()
    }

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.insert(
                laravel::axum::http::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                laravel::axum::http::HeaderValue::from_str(value).unwrap(),
            );
        }
        headers
    }

    #[laravel::query]
    struct NameQuery {
        name: Option<String>,
        extra: Option<String>,
    }

    const MULTIPART: &[u8] = b"--X\r\nContent-Disposition: form-data; name=\"name\"\r\n\r\nm\r\n--X--\r\n";

    /// (shape, method, Content-Type, body, PHP's `input()` with the query `name=q&extra=x`, the
    /// JSON body when it is JSON).
    #[allow(clippy::type_complexity)]
    const SHAPES: &[(&str, &str, Option<&str>, &[u8], &[(&str, &str)], Option<&[(&str, &str)]>)] = &[
        ("GET, no body", "GET", None, b"", &[("name", "q"), ("extra", "x")], None),
        ("HEAD, no body", "HEAD", None, b"", &[("name", "q"), ("extra", "x")], None),
        ("GET, a form body (PHP ignores it)", "GET", Some("application/x-www-form-urlencoded"), b"name=b&other=1", &[("name", "q"), ("extra", "x")], None),
        ("GET, a JSON body (JSON wins)", "GET", Some("application/json"), br#"{"name":"j"}"#, &[("name", "j"), ("extra", "x")], Some(&[("name", "j")])),
        ("POST, a form", "POST", Some("application/x-www-form-urlencoded"), b"name=b&other=1", &[("name", "b"), ("other", "1"), ("extra", "x")], None),
        ("POST, an uppercase form type", "POST", Some("APPLICATION/X-WWW-FORM-URLENCODED"), b"name=b", &[("name", "b"), ("extra", "x")], None),
        ("POST, JSON", "POST", Some("application/json"), br#"{"name":"j"}"#, &[("name", "j"), ("extra", "x")], Some(&[("name", "j")])),
        ("POST, JSON with a charset", "POST", Some("application/json; charset=utf-8"), br#"{"other":"o"}"#, &[("other", "o"), ("name", "q"), ("extra", "x")], Some(&[("other", "o")])),
        ("POST, a +json type", "POST", Some("application/vnd.api+json"), br#"{"name":"j"}"#, &[("name", "j"), ("extra", "x")], Some(&[("name", "j")])),
        ("POST, no body", "POST", None, b"", &[("name", "q"), ("extra", "x")], None),
        ("POST, text/plain", "POST", Some("text/plain"), b"name=t", &[("name", "q"), ("extra", "x")], None),
        ("POST, multipart text", "POST", Some("multipart/form-data; boundary=X"), MULTIPART, &[("name", "m"), ("extra", "x")], None),
        ("PUT, a lowercase form", "PUT", Some("application/x-www-form-urlencoded"), b"name=b", &[("name", "b"), ("extra", "x")], None),
        ("PUT, text/plain (an empty bag on 8.3 and 8.4)", "PUT", Some("text/plain"), b"name=t", &[("name", "q"), ("extra", "x")], None),
        ("PATCH, JSON", "PATCH", Some("application/json"), br#"{"name":"j"}"#, &[("name", "j"), ("extra", "x")], Some(&[("name", "j")])),
        ("DELETE, no body", "DELETE", None, b"", &[("name", "q"), ("extra", "x")], None),
        ("POST, a form equal to the query", "POST", Some("application/x-www-form-urlencoded"), b"name=q&extra=x", &[("name", "q"), ("extra", "x")], None),
        ("POST, JSON `[]` (an empty bag)", "POST", Some("application/json"), b"[]", &[("name", "q"), ("extra", "x")], None),
        ("POST, JSON `null` (an empty bag)", "POST", Some("application/json"), b"null", &[("name", "q"), ("extra", "x")], None),
    ];

    /// The orders the readers may come in: input first, JSON first, query first, input twice,
    /// JSON after input after query.
    const ORDERS: &[&str] = &["input", "json", "query", "input twice", "query input json"];

    #[test]
    fn the_input_tree_is_phps_input_in_every_order_and_the_other_readers_keep_their_sources() {
        run(async {
            for (shape, method, content_type, body, input, json) in SHAPES {
                let input = map(input);
                for order in ORDERS {
                    let mut request = request(method, "/x?name=q&extra=x", *content_type, body);
                    let source = php_source(request.method(), request.headers(), Some(13));
                    assert!(!matches!(source, Source::NotHere(_)), "{shape}: {source:?}");
                    arm(&mut request);
                    let check_query = |request: &Request| {
                        let query: NameQuery = run_query(request);
                        assert_eq!(query.name.as_deref(), Some("q"), "{shape}, {order}: query()");
                        assert_eq!(query.extra.as_deref(), Some("x"), "{shape}, {order}: query()");
                    };
                    let check_json = |request: &Request| {
                        if let Some(json) = json {
                            let body: Map<String, Value> = request.json().unwrap();
                            assert_eq!(body, map(json), "{shape}, {order}: json()");
                        }
                    };
                    match *order {
                        "input" => {
                            assert_eq!(input_tree(&mut request).await.unwrap(), input, "{shape}, {order}");
                            check_json(&request);
                            check_query(&request);
                        }
                        "json" => {
                            request.load_input().await.unwrap();
                            check_json(&request);
                            assert_eq!(input_tree(&mut request).await.unwrap(), input, "{shape}, {order}");
                        }
                        "query" => {
                            check_query(&request);
                            assert_eq!(input_tree(&mut request).await.unwrap(), input, "{shape}, {order}");
                            check_query(&request);
                        }
                        "input twice" => {
                            assert_eq!(input_tree(&mut request).await.unwrap(), input, "{shape}, {order}");
                            assert_eq!(input_tree(&mut request).await.unwrap(), input, "{shape}, {order}");
                        }
                        _ => {
                            check_query(&request);
                            assert_eq!(input_tree(&mut request).await.unwrap(), input, "{shape}, {order}");
                            check_json(&request);
                            check_query(&request);
                        }
                    }
                    if *content_type != Some("multipart/form-data; boundary=X") {
                        assert_eq!(
                            request.content().map(|b| b.to_vec()).unwrap_or_default(),
                            body.to_vec(),
                            "{shape}, {order}: content()"
                        );
                    }
                }
            }
        });
    }

    fn run_query(request: &Request) -> NameQuery {
        futures_lite_block(request.query::<NameQuery>()).unwrap()
    }

    /// Polls a future that never waits (`query()` reads only the URI) to its end.
    fn futures_lite_block<F: std::future::Future>(future: F) -> F::Output {
        let waker = std::task::Waker::noop();
        let mut cx = std::task::Context::from_waker(waker);
        let mut future = std::pin::pin!(future);
        loop {
            if let std::task::Poll::Ready(output) = future.as_mut().poll(&mut cx) {
                return output;
            }
        }
    }

    #[test]
    fn query_input_survives_a_body_without_an_object() {
        run(async {
            let uri = "/x?name=first&name=%20last%20&filter%5Bkey%5D=a%2Bb";
            for (method, kind, raw) in [
                ("GET", None, ""),
                ("POST", Some("text/plain"), "name=body"),
                ("POST", Some("application/json"), ""),
                ("POST", Some("application/json"), "[]"),
                ("POST", Some("application/json"), "null"),
            ] {
                let mut req = request(method, uri, kind, raw.as_bytes());
                arm(&mut req);
                req.transform_input(|values| {
                    if let Some(Value::String(name)) = values.get_mut("name") {
                        *name = format!("{}!", name.trim());
                    }
                });
                for _ in 0..2 {
                    let input = input_tree(&mut req).await.unwrap();
                    assert_eq!(input.get("name").and_then(Value::as_str), Some("last!"), "{method} {kind:?}");
                    assert_eq!(input["filter"]["key"], "a+b");
                    assert_eq!(run_query(&req).name.as_deref(), Some("last!"));
                    assert_eq!(req.uri().to_string(), uri);
                    assert_eq!(req.content().unwrap().as_ref(), raw.as_bytes());
                }
            }
        });
    }

    /// A transform a later middleware adds (as `TrimStrings` does) sees the merged input.
    #[test]
    fn a_later_transform_applies_to_the_merged_input() {
        run(async {
            let mut request = request("POST", "/x?extra=%20x%20", Some("application/json"), br#"{"name":" j "}"#);
            arm(&mut request);
            request.transform_input(|map| {
                for value in map.values_mut() {
                    if let Value::String(text) = value {
                        *text = text.trim().to_owned();
                    }
                }
            });
            let input = input_tree(&mut request).await.unwrap();
            assert_eq!(input, map(&[("name", "j"), ("extra", "x")]));
        });
    }

    /// Which source PHP reads, and the rule a shape not read here names. Sources: Symfony
    /// `Request::createFromGlobals` (Request.php:300-323) for non-POST bodies, Laravel
    /// `InteractsWithContentTypes::isJson` for JSON (Laravel 13 any letter case, 12 exact case).
    #[test]
    fn php_reads_each_shape_from_this_source() {
        let cases: &[(&str, &[(&str, &str)], Option<u64>, Source)] = &[
            ("GET", &[], Some(13), Source::Query),
            ("GET", &[("content-type", "application/x-www-form-urlencoded")], Some(13), Source::Query),
            ("POST", &[("content-type", "application/json")], Some(12), Source::Json),
            ("POST", &[("content-type", "Application/JSON")], Some(13), Source::Json),
            ("POST", &[("content-type", "multipart/form-data; boundary=X")], Some(13), Source::Body),
            ("POST", &[("content-type", "text/plain")], Some(13), Source::Empty),
            ("POST", &[], Some(13), Source::Empty),
            ("PUT", &[("content-type", "application/x-www-form-urlencoded; charset=utf-8")], Some(13), Source::Body),
            ("PUT", &[("content-type", "text/plain"), ("content-length", "6")], Some(13), Source::Empty),
            // Q2: no Content-Type and no body: an empty bag on 8.3 and 8.4.
            ("PUT", &[("content-length", "0")], Some(13), Source::Empty),
            ("DELETE", &[], Some(13), Source::Empty),
            ("OPTIONS", &[("content-type", "text/plain")], Some(13), Source::Empty),
        ];
        for (method, pairs, major, want) in cases {
            let got = php_source(&Method::from_bytes(method.as_bytes()).unwrap(), &headers(pairs), *major);
            assert_eq!(got, *want, "{method} {pairs:?} on {major:?}");
        }
    }

    /// The shapes PHP reads differently by its version or the app's Laravel major: `501`.
    #[test]
    fn a_shape_php_reads_by_version_is_not_here() {
        let cases: &[(&str, &[(&str, &str)], Option<u64>, &str)] = &[
            // Q2 (Symfony Request.php:300-323): PHP 8.3 parses a PUT/PATCH/DELETE body without a
            // Content-Type as a form, PHP 8.4 doesn't.
            ("PUT", &[("content-length", "6")], Some(13), "a non-POST body without a Content-Type"),
            ("PATCH", &[("transfer-encoding", "chunked")], Some(13), "a non-POST body without a Content-Type"),
            ("DELETE", &[("content-length", "1")], Some(12), "a non-POST body without a Content-Type"),
            // PHP 8.4's request_parse_body() reads any letter case, 8.3's parse_str only lowercase.
            ("PUT", &[("content-type", "Application/x-www-form-urlencoded")], Some(13), "a non-POST form whose Content-Type isn't lowercase"),
            // PHP 8.4 reads a PUT multipart form, 8.3 doesn't.
            ("PUT", &[("content-type", "multipart/form-data; boundary=X")], Some(13), "a non-POST multipart form"),
            // Laravel 12 isJson is case-sensitive (L13 ignoreCase: true): laravel-rust reads it as
            // JSON, Laravel 12 doesn't.
            ("POST", &[("content-type", "Application/JSON")], Some(12), "a Content-Type laravel-rust reads as JSON and PHP doesn't"),
            ("POST", &[("content-type", "APPLICATION/JSON")], None, "a JSON Content-Type in mixed case"),
            ("POST", &[("content-type", "text/json")], Some(13), "a Content-Type PHP reads as JSON and laravel-rust doesn't"),
            ("POST", &[("content-type", "application/jsonx")], Some(13), "a Content-Type PHP reads as JSON and laravel-rust doesn't"),
            ("OPTIONS", &[("content-type", "application/x-www-form-urlencoded")], Some(13), "a form on a method PHP reads no body for"),
            ("POST", &[("content-type", "application/x-www-form-urlencoded,text/plain")], Some(13), "a Content-Type PHP's SAPI cuts"),
        ];
        for (method, pairs, major, rule) in cases {
            let got = php_source(&Method::from_bytes(method.as_bytes()).unwrap(), &headers(pairs), *major);
            match got {
                Source::NotHere(why) => assert!(why.starts_with(rule), "{method} {pairs:?}: {why}"),
                other => panic!("{method} {pairs:?} on {major:?}: {other:?}, want {rule}"),
            }
        }
    }

    fn checked(content_type: &str, body: &[u8]) -> laravel::Result<Request> {
        run(async {
            let mut request = request("POST", "/x?name=q", Some(content_type), body);
            arm(&mut request);
            check_json(request).await
        })
    }

    /// Only the server's typed body timeout is a 408. An ordinary I/O
    /// error stays a 400 even if its message or error kind suggests a timeout.
    #[test]
    fn a_broken_body_stream_stays_a_bad_request() {
        use http_body_util::{BodyExt, Limited};
        use laravel::axum::body::Body;
        use std::io::{Error, ErrorKind};

        run(async {
            for kind in [ErrorKind::UnexpectedEof, ErrorKind::TimedOut] {
                // Fail the first frame with a plain I/O error.
                let stream = Limited::new(Body::from("x"), 0)
                    .map_err(move |_| Error::new(kind, "the request body stopped arriving"));
                let mut http = request("POST", "/x", Some("application/json"), b"").into_http();
                *http.body_mut() = Body::new(stream);
                let error = check_json(Request::from_http(http)).await.err().expect("400");
                assert_eq!(error.status().as_u16(), 400, "{kind:?}");
            }
        });
    }

    #[test]
    fn json_value_strings_must_decode() {
        let error = checked("application/json", br#"{"name":"\ud800"}"#).err().expect("501");
        crate::errors::guard_tests::assert_guard("a lone surrogate", &error);
        checked("application/json", br#"{"name":"\ud83d\ude00"}"#).unwrap();
    }

    /// The final rows: `[]`, `null`, an empty body exact; an invalid body and one of whitespace
    /// alone `501` (laravel-rust answers them `400`); a non-empty list or a scalar marked for the
    /// readers.
    #[test]
    fn the_json_body_check() {
        for body in [&b"[]"[..], b"null", b"", br#"{"name":"j"}"#, b" {\"name\":\"j\"} "] {
            let request = checked("application/json", body).unwrap();
            assert!(request.extension::<NonObjectJson>().is_none(), "{body:?}");
        }
        for body in [&br#"{"name":"#[..], b"   ", b"\n", b"\xef\xbb\xbf{}", b"{\"a\":1}x"] {
            let error = checked("application/json", body).err().expect("501");
            crate::errors::guard_tests::assert_guard(&format!("{body:?}"), &error);
        }
        for body in [&br#"["j"]"#[..], br#""s""#, b"1", b"true", b"[[]]"] {
            let request = checked("application/json", body).unwrap();
            assert!(request.extension::<NonObjectJson>().is_some(), "{body:?}");
        }
    }

    /// Laravel 12's `json()` reads `getContent() ?: '[]'`, so a body `0` is `[]` there and `[0 =>
    /// 0]` on 13: a scalar, marked on both, so a rule key that is a number answers `501` on both.
    /// Never make it exact for one major.
    #[test]
    fn a_zero_body_is_a_scalar_on_both_majors() {
        for major in [Some(12), Some(13)] {
            assert_eq!(php_source(&Method::POST, &headers(&[("content-type", "application/json")]), major), Source::Json);
        }
        let mut request = checked("application/json", b"0").unwrap();
        assert!(request.extension::<NonObjectJson>().is_some());
        run(async {
            let error = before_validate(&mut request, true).await.err().expect("501");
            crate::errors::guard_tests::assert_guard("a scalar body with a rule key that is a number", &error);
            before_validate(&mut request, false).await.unwrap();
        });
    }

    /// A `lowercase` or `uppercase` rule of a value PHP's `===` refuses and laravel-rust's text
    /// comparison takes (a number, a boolean), of an array (PHP throws), or of a text the PHP
    /// versions map differently answers `501`; any other text, `null` and a missing key go on.
    #[test]
    fn a_case_rule_this_code_doesnt_follow_is_a_guard() {
        let rules = RuleKeys {
            odd: false,
            lowercase: &["low"],
            uppercase: &["up"],
        };
        run(async {
            for (body, stops) in [
                ("{}", false),
                (r#"{"low":"abc","up":"ABC"}"#, false),
                (r#"{"low":"ABC","up":"straße"}"#, false),
                (r#"{"low":null,"other":1}"#, false),
                ("{\"low\":\"\u{19B}\",\"up\":\"\u{A7DC}\"}", false),
                ("{\"low\":\"\u{A7DC}\"}", true),
                ("{\"up\":\"\u{19B}\"}", true),
                (r#"{"low":1}"#, true),
                (r#"{"up":true}"#, true),
                (r#"{"up":["A"]}"#, true),
            ] {
                let mut request = request("POST", "/x", Some("application/json"), body.as_bytes());
                let answer = before_validate(&mut request, rules).await;
                assert_eq!(answer.is_err(), stops, "{body}");
                if let Err(error) = answer {
                    crate::errors::guard_tests::assert_guard(body, &error);
                }
            }
        });
    }

    /// The bytes go on as they came: the raw body, the JSON body and the query read the same as
    /// on the request without the check, and `Content-Length` / `Transfer-Encoding` stay.
    #[test]
    fn the_check_puts_the_same_bytes_back() {
        run(async {
            let body = br#"{"name":"j","list":[1,2.50,"x"],"n":1.0e3}"#;
            let mut plain = request("POST", "/x?name=q", Some("application/json"), body);
            plain.headers_mut().insert(header::TRANSFER_ENCODING, laravel::http::HeaderValue::from_static("identity"));
            let mut with = request("POST", "/x?name=q", Some("application/json"), body);
            with.headers_mut().insert(header::TRANSFER_ENCODING, laravel::http::HeaderValue::from_static("identity"));
            arm(&mut with);
            let mut with = check_json(with).await.unwrap();
            assert_eq!(with.header("content-length"), plain.header("content-length"));
            assert_eq!(with.header("transfer-encoding"), plain.header("transfer-encoding"));
            plain.load_input().await.unwrap();
            with.load_input().await.unwrap();
            assert_eq!(with.content(), plain.content());
            assert_eq!(with.content().map(|b| b.to_vec()), Some(body.to_vec()));
            let (a, b): (Value, Value) = (with.json().unwrap(), plain.json().unwrap());
            assert_eq!(a, b);
            let (a, b) = (run_query(&with), run_query(&plain));
            assert_eq!((a.name, a.extra), (b.name, b.extra));
        });
    }

    /// A body over the limit without a `Content-Length` (one with it is answered `413` before
    /// routing's middleware): laravel-rust's own `413`, with its own text, never a `501`.
    #[test]
    fn a_body_over_the_limit_gets_laravel_rusts_own_413() {
        run(async {
            let mut body = b"{\"pad\":\"".to_vec();
            body.resize(BODY_LIMIT + 10, b'x');
            body.extend_from_slice(b"\"}");
            let chunked = |body: Vec<u8>| {
                Request::from_http(
                    laravel::axum::http::Request::builder()
                        .method("POST")
                        .uri("/x")
                        .header("content-type", "application/json")
                        .body(laravel::axum::body::Body::from(body))
                        .unwrap(),
                )
            };
            let mut plain = chunked(body.clone());
            let want = plain.load_input().await.err().expect("413");
            let mut with = chunked(body);
            arm(&mut with);
            let mut with = check_json(with).await.unwrap();
            let got = with.load_input().await.err().expect("413");
            assert_eq!(want.status().as_u16(), 413);
            assert_eq!(got.status(), want.status());
            assert_eq!(got.to_string(), want.to_string());
        });
    }

    /// A shape not read here answers `501` at every reader.
    #[test]
    fn a_reader_answers_501_for_a_shape_not_read_here() {
        run(async {
            let mut request = request("PUT", "/x?name=q", None, b"name=b");
            arm(&mut request);
            assert!(matches!(request.extension::<InputSource>(), Some(InputSource(Source::NotHere(_)))));
            for error in [
                input_tree(&mut request).await.err().expect("501"),
                before_validate(&mut request, false).await.err().expect("501"),
            ] {
                crate::errors::guard_tests::assert_guard("a PUT without a Content-Type", &error);
            }
        });
    }

    // PHP counterparts: an authorized request validates name as required|string|in:A,B,
    // or display-name as nullable|string. Return only the submitted value.
    #[laravel::input]
    struct RequiredName {
        #[validate(required, one_of(["A", "B"]))]
        name: String,
    }

    #[laravel::input]
    struct OptionalName {
        #[serde(rename = "display-name")]
        display_name: Option<String>,
    }

    #[derive(Clone)]
    struct AuthorizationProbe {
        calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        rule_calls: std::sync::Arc<std::sync::atomic::AtomicUsize>,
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

        async fn rules(
            &self,
            request: &Request,
            rules: laravel::validation::Rules,
        ) -> laravel::Result<laravel::validation::Rules> {
            let probe = request.extension::<AuthorizationProbe>().expect("original request");
            assert_eq!(request.uri().to_string(), probe.uri);
            assert_eq!(request.method(), &probe.method);
            assert_eq!(request.header("x-allowed"), Some("yes"));
            probe.rule_calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if request.header("x-reject") == Some("rules") {
                return Err(laravel::abort_with(403, "Rejected by rule selection."));
            }
            Ok(rules)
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
            rule_calls: Default::default(),
            uri: request.uri().to_string(),
            method: request.method().clone(),
        };
        request.extensions_mut().insert(probe.clone());
        let result = if request.path() == "/optional" {
            validate::<OptionalName>(&mut request, false, &["display-name"], true)
                .await
                .map(|v| v.display_name.unwrap_or_default())
        } else {
            let query_text = request.path() != "/unsupported";
            validate::<RequiredName>(&mut request, false, &["name"], query_text).await.map(|v| v.name)
        };
        assert_eq!(probe.calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        let checks = probe.rule_calls.load(std::sync::atomic::Ordering::SeqCst);
        if request.path() == "/check" && result.is_ok() {
            assert_eq!(checks, 1);
        }
        if request.header("x-allowed") != Some("yes") {
            assert_eq!(checks, 0);
        }
        if let Err(error) = &result
            && error.status().as_u16() == 501
        {
            crate::errors::guard_tests::assert_guard("a missing query field in validation", error);
        }
        Ok(Response::new(result?))
    }

    fn validation_app() -> laravel::Application {
        laravel::Application::configure()
            .with_middleware(|middleware, _| {
                middleware.prepend(merge_input);
            })
            .with_routing(|routing, _| {
                routing.routes(|route| {
                    route.get("/check", validate_name);
                    route.post("/check", validate_name);
                    route.get("/unsupported", validate_name);
                    route.get("/optional", validate_name);
                });
            })
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_envs([("SESSION_DRIVER", "memory"), ("CACHE_STORE", "memory"), ("QUEUE_CONNECTION", "sync")])
            .create()
    }

    #[laravel::test(app = validation_app)]
    async fn query_validation_propagates_rule_selection_errors(app: laravel::Application) {
        use laravel::testing::MakesHttpRequests;

        let response = app.request(Method::GET, "/check?name=A")
            .header("accept", "application/json")
            .header("x-allowed", "yes")
            .header("x-reject", "rules")
            .body("")
            .await;
        response.assert_status(403);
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
            (Method::GET, "/unsupported?name=A", None, "", "yes", 501, ""),
            (Method::GET, "/unsupported?name=A", None, "", "no", 403, ""),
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

    /// laravel-rust runs a middleware's future on any thread: every future here is `Send`.
    #[test]
    fn the_futures_are_send() {
        fn send<F: Send>(_: F) {}
        send(check_json(request("POST", "/x", Some("application/json"), b"{}")));
        let mut request = request("POST", "/x", Some("application/json"), b"{}");
        send(input_tree(&mut request));
        send(before_validate(&mut request, false));
    }
}
