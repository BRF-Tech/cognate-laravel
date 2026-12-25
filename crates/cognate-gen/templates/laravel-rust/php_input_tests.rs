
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
        read_query::<NameQuery>(request).unwrap().unwrap()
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

    #[test]
    fn php_field_names_keep_their_keys() {
        for (raw, want) in [
            ("a[]=1&a[5]=2&a[]=3", r#"{"a":{"0":"1","5":"2","6":"3"}}"#),
            ("a[-5]=1&a[]=2", r#"{"a":{"-5":"1","-4":"2"}}"#),
            ("a[08]=1&a[-0]=2&a[%2B1]=3&a[]=4", r#"{"a":{"08":"1","-0":"2","+1":"3","0":"4"}}"#),
            ("a[9223372036854775807]=1&a[4]=2&a[]=3", r#"{"a":{"9223372036854775807":"1","4":"2"}}"#),
            ("a[[b.c=1&x[[y]]=2&b[c][d=3", r#"{"a__b_c":"1","x":{"[y":"2"},"b":{"c":"3"}}"#),
        ] {
            assert_eq!(Value::Object(php_form(raw.as_bytes())).to_string(), want, "{raw}");
        }
    }

    /// The names PHP itself reads are in the app tests of the generator
    /// (tests/fixtures/skein-values.php): here, how a form's bytes may arrive.
    #[test]
    fn a_form_keeps_every_value_of_an_array() {
        let want = serde_json::json!({"a": {"0": "x", "k": "y", "1": "z"}, "b_c": "\u{fffd}"});
        let encoded = b"a[]=x&a%5Bk%5D=y&a[]=z&b.c=%FF".to_vec();
        let mut parts = Vec::new();
        for (name, value) in [("a[]", &b"x"[..]), ("a[k]", b"y"), ("a[]", b"z"), ("b.c", b"\xff")] {
            parts.extend_from_slice(format!("--X\r\ncontent-disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes());
            parts.extend_from_slice(value);
            parts.extend_from_slice(b"\r\n");
            parts.extend_from_slice(b"--X\r\nContent-Disposition: form-data; filename=\"f;\"; name=\"a[]\"\r\n\r\n\r\n--Y\r\n");
        }
        parts.extend_from_slice(b"--X--\r\n");
        let last = |text: &str| Map::from_iter([("d".to_owned(), serde_json::json!({"0": text, "e": "2"}))]);
        for (kind, body) in [("application/x-www-form-urlencoded", encoded), ("multipart/form-data; boundary=\"X\"", parts)] {
            for size in [1, 2, 7, body.len()] {
                let mut form = form_of(kind);
                body.chunks(size).for_each(|chunk| form.push(chunk));
                let names = form.names().unwrap();
                assert_eq!(Value::Object(names.clone()), want, "{kind} in {size}");
                // assert_eq! doesn't look at the order.
                assert_eq!(names["a"].as_object().unwrap().keys().collect::<Vec<_>>(), ["0", "k", "1"], "{kind} in {size}");
            }
            run(async {
                let mut request = request("POST", "/x?a[]=q&d[]=1&d[e]=2", Some(kind), &body);
                arm(&mut request);
                let mut want = want.as_object().unwrap().clone();
                want.extend(last("1"));
                assert_eq!(input_tree(&mut request).await.unwrap(), want, "{kind}");
            });
        }
    }

    #[test]
    fn upload_names_are_checked_separately_from_text_fields() {
        let part = |name: &str, file: &str, body: &str| {
            format!("--X\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{file}\"\r\n\r\n{body}\r\n")
        };
        let first = part("doc_name", "first.txt", "first");
        for (files, refused) in [
            (first.clone(), false),
            (part("doc_name", "", ""), false),
            (part("doc.name", "doc.txt", "x"), true),
            (part("doc name", "", ""), true),
            (part("doc_name[", "doc.txt", "x"), true),
            (part("doc_name[]tail", "doc.txt", "x"), true),
            (first.clone() + &part("doc_name", "second.txt", "second"), true),
            (first.clone() + &part("doc_name[]", "second.txt", "second"), true),
        ] {
            let body = format!("{files}--X\r\nContent-Disposition: form-data; name=\"text.key\"\r\n\r\nok\r\n--X--\r\n");
            for size in [1, 7, body.len()] {
                let mut parts = Parts::new("X");
                body.as_bytes().chunks(size).for_each(|chunk| parts.push(chunk));
                assert!(parts.done);
                assert_eq!(parts.uploads.unsupported, refused);
                assert_eq!(php_fields(parts.fields.into_iter())["text_key"], "ok");
            }
        }
    }

    /// The depth and the keys past which PHP drops a value.
    #[test]
    fn phps_limits_of_a_name() {
        let deep = |n: usize| format!("a{}=x", "[b]".repeat(n));
        assert_eq!(php_form(deep(64).as_bytes()).len(), 1);
        assert!(php_form(deep(65).as_bytes()).is_empty());
        let last = php_form(b"a[9223372036854775807]=x&a[]=y");
        assert_eq!(Value::Object(last), serde_json::json!({"a": {"9223372036854775807": "x"}}));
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
