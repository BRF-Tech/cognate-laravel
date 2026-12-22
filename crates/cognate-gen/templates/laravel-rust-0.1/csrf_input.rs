
#[laravel::query]
struct CsrfQuery {
    _token: Option<serde_json::Value>,
}

/// PHP takes the body key even when its value is null. The framework builds a form or
/// JSON object's transformed input lazily, so force the tree before consulting the query.
/// The flag means the native field reader cannot see this query value.
async fn csrf_input(request: &mut Request) -> laravel::Result<(serde_json::Value, bool)> {
    use serde_json::Value;

    request.load_input().await?;
    let mut input = request.parse::<serde_json::Map<String, Value>>()?;
    if let Some(field) = input.remove("_token") {
        return Ok((field, false));
    }
    if request.uri().query().is_none() {
        return Ok((Value::Null, false));
    }
    // There is no input tree for a text body, empty JSON or a JSON list. As in
    // merge_input, query() only reads the URI and runs the input transforms.
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut probe = std::pin::pin!(request.query::<CsrfQuery>());
    let std::task::Poll::Ready(query) = std::future::Future::poll(probe.as_mut(), &mut cx) else {
        return Err(crate::php::not_translated("reading the CSRF token from the query"));
    };
    let field = query?._token;
    let from_query = field.is_some();
    Ok((field.unwrap_or(Value::Null), from_query))
}

#[cfg(test)]
pub async fn check_csrf_sources(app: &laravel::Application) {
    use laravel::testing::MakesHttpRequests;

    let form = "application/x-www-form-urlencoded";
    let json = "application/json";
    let good = "cognate-boot-token";
    // Query, body type, body, X-CSRF-TOKEN and the expected status. An explicit falsey
    // field suppresses the query key even when the header then supplies the token.
    for (query, kind, body, header, expected) in [
        (good, "text/plain", "hello", "bad", 200_u16),
        ("bad", "text/plain", "", good, 419),
        (good, json, "[]", "bad", 200),
        (good, json, "{}", "bad", 200),
        (good, json, r#"{"_token":"bad"}"#, good, 419),
        ("bad", json, r#"{"_token":"cognate-boot-token"}"#, "bad", 200),
        (good, json, r#"{"_token":null}"#, "bad", 419),
        ("bad", json, r#"{"_token":false}"#, good, 200),
        ("bad", json, r#"{"_token":1}"#, good, 419),
        ("bad", json, r#"{"_token":["value"]}"#, good, 419),
        ("bad", form, "_token=cognate-boot-token", "bad", 200),
        (good, form, "_token=bad", good, 419),
        (good, form, "_token=", "bad", 419),
        ("bad", form, "_token=0", good, 200),
        ("bad", form, "_token=00", good, 419),
        (good, form, "other=x", "bad", 200),
    ] {
        let response = app
            .post(format!("/cognate-boot-csrf?_token={query}"))
            .with_session(serde_json::json!({ "_token": good }))
            .header("sec-fetch-site", "cross-site")
            .header("accept", "application/json")
            .header("content-type", kind)
            .header("x-csrf-token", header)
            .body(body)
            .await;
        response.assert_status(expected).assert_header_missing("x-csrf-error");
        if expected == 200 {
            assert_eq!(response.text(), "accepted");
        }
    }
    app.post("/cognate-boot-csrf?_token=cognate-boot-token")
        .with_session(serde_json::json!({ "_token": good }))
        .header("sec-fetch-site", "cross-site")
        .await
        .assert_status(200_u16);
}
