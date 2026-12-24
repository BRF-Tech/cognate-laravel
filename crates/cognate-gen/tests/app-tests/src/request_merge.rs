//! The same input, query and validated values as the PHP request in request-merge.php.
use app::http::middleware::{input_scalar, input_value, query_text};
use app::http::php_input::{all, arm, before_validate, merge};
use app::http::rules::{Rule::Text, Rules, check, request_data};
use app::php::{filter_bool, input_filled, input_integer};
use laravel::http::Request;
use serde_json::{Value, json};

#[tokio::test]
async fn request_merge_matches_php() -> laravel::Result<()> {
    let cases: Value =
        serde_json::from_str(include_str!("../../fixtures/request-merge.json")).unwrap();
    for (name, method, kind, body) in [
        ("GET", "GET", "", ""),
        (
            "POST",
            "POST",
            "application/x-www-form-urlencoded",
            "code=body",
        ),
        ("JSON", "POST", "application/json", r#"{"code":"body"}"#),
    ] {
        let req = laravel::axum::http::Request::builder()
            .method(method)
            .uri("/?code=query&other=keep")
            .header("content-type", kind)
            .header("content-length", body.len().to_string())
            .body(laravel::axum::body::Body::from(body))
            .unwrap();
        let mut request = Request::from_http(req);
        arm(&mut request);
        let before = input_value(&mut request, "code").await?;
        merge(
            &mut request,
            json!({"code":"new", "copy":before, "empty":"", "flag":false}),
        )?;
        merge(
            &mut request,
            json!({"code":" final ", "n":7, "nullable":null}),
        )?;
        before_validate(&mut request, false).await?;
        let fields = Rules {
            fields: &[
                ("code", &[Text("required"), Text("string")]),
                ("n", &[Text("required"), Text("integer")]),
                ("flag", &[Text("boolean")]),
            ],
            ..Rules::default()
        };
        let data = request_data(&mut request).await?;
        let validated = check(&fields, &data, &vec![], &[]).await?.unwrap();
        let actual = json!([
            before,
            input_value(&mut request, "code").await?,
            query_text(&request, "code")?,
            all(&mut request).await?,
            validated,
            input_value(&mut request, "code").await?,
            input_value(&mut request, "copy").await?,
            query_text(&request, "copy")?,
            input_filled(input_value(&mut request, "empty").await?),
            input_filled(input_value(&mut request, "flag").await?),
            filter_bool(input_scalar(&mut request, "flag").await?),
            input_integer(input_value(&mut request, "n").await?, 0)?,
            input_integer(input_value(&mut request, "nullable").await?, 9)?
        ]);
        assert_eq!(actual.to_string(), cases[name].to_string(), "{name}");
    }
    Ok(())
}
