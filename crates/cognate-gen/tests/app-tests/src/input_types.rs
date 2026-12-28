//! `$request->input('key')` where the code reads text, of a JSON body that has another value there.
//! PHP keeps the value as it is: a `string` parameter raises a TypeError for a number and `===`
//! differs, so the app must not take it for its text.
use app::http::middleware::{input_scalar, input_text, input_value};
use app::http::php_input::arm;
use app::http::rules::{Rule::Text, Rules, check, opt_text, request_data};
use app::php::input_text_or;
use laravel::http::Request;

fn request(kind: &str, body: String) -> Request {
    let req = laravel::axum::http::Request::builder()
        .method("POST")
        .uri("/")
        .header("content-type", kind)
        .header("content-length", body.len().to_string())
        .body(laravel::axum::body::Body::from(body))
        .unwrap();
    let mut request = Request::from_http(req);
    arm(&mut request);
    request
}

fn json(value: &str) -> Request {
    request("application/json", format!(r#"{{"word":{value}}}"#))
}

#[tokio::test]
async fn only_text_is_read_as_text() -> laravel::Result<()> {
    for value in [
        "1", "-1", "0", "1.0", "1e19", "9223372036854775807", "9223372036854775808", "true",
        "false", "[1]", r#"{"a":1}"#,
    ] {
        let read = input_text(&mut json(value), "word").await;
        assert!(read.is_err(), "{value}: {read:?}");
        let sent = input_value(&mut json(value), "word").await?;
        let read = input_text_or(sent, "none");
        assert!(read.is_err(), "{value} with a default: {read:?}");
    }
    for (value, text) in [
        (r#""7""#, Some("7")),
        (r#"" a ""#, Some("a")),
        (r#""""#, None),
        ("null", None),
    ] {
        let read = input_text(&mut json(value), "word").await?;
        assert_eq!(read.as_deref(), text, "{value}");
        let sent = input_value(&mut json(value), "word").await?;
        assert_eq!(input_text_or(sent, "none")?.as_deref(), text, "{value}");
    }
    assert_eq!(input_text(&mut json("1"), "other").await?, None);
    // A form has only text.
    let mut form = request("application/x-www-form-urlencoded", "word=7".to_owned());
    assert_eq!(input_text(&mut form, "word").await?.as_deref(), Some("7"));
    // `$request->boolean('key')` takes a number and `true`.
    for value in ["1", "true"] {
        let read = input_scalar(&mut json(value), "word").await?;
        assert_eq!(read.as_deref(), Some("1"), "{value}");
    }
    Ok(())
}

/// Without the rule `string` a validated number stays one.
#[tokio::test]
async fn a_rule_that_takes_a_number_does_not_make_it_text() -> laravel::Result<()> {
    let rules = Rules {
        fields: &[("word", &[Text("nullable"), Text("max:9")])],
        ..Rules::default()
    };
    for (value, read) in [("7", None), ("true", None), (r#""7""#, Some("7"))] {
        let data = request_data(&mut json(value)).await?;
        let valid = check(&rules, &data, &vec![], &[]).await?.unwrap();
        let text = opt_text("word", valid["word"].clone());
        assert_eq!(text.ok().flatten().as_deref(), read, "{value}");
    }
    Ok(())
}

/// `find()` of a list is a collection in PHP: not a model, and not none.
#[test]
fn a_list_is_no_key() {
    for value in [serde_json::json!([1]), serde_json::json!({ "a": 1 })] {
        assert!(app::errors::json_key_text(&value).is_err(), "{value}");
    }
}
