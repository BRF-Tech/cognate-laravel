//! What Filament's global middleware `PublishNotifications` changes in an answer
//! (vendor/filament/notifications/src/Http/Middleware/PublishNotifications.php, Filament 4.15.2
//! and 5.10.2 on): when a request with an `X-Livewire` header gets a JSON object whose
//! `components` is a list, it adds the notifications waiting in PHP's session. This app doesn't
//! see them, so that answer is a `501` here. Every other answer is PHP's as it is.

use laravel::axum::body::{Body, Bytes, HttpBody, to_bytes};
use laravel::axum::http::Method;
use laravel::http::{Next, Request, Response, middleware};
use serde_json::{Map, Value};

const WHY: &str = "Filament's PublishNotifications may add the session's notifications to this answer to a Livewire request";

/// Appended to the `web` group in `src/app.rs`, right after the route check: a route outside the
/// group has no session, so no notifications. A write is refused before it runs.
#[middleware]
pub async fn livewire_answers(request: Request, next: Next) -> laravel::Result<Response> {
    if !request.headers().contains_key("x-livewire") {
        return Ok(next.run(request).await);
    }
    if !matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    ) {
        return Err(crate::php::not_translated(WHY));
    }
    let (parts, body) = next.run(request).await.into_http().into_parts();
    // PHP reads no streamed answer either.
    let body = if body.size_hint().exact().is_some() {
        let bytes: Bytes = to_bytes(body, usize::MAX)
            .await
            .map_err(|_| laravel::abort(500))?;
        if publishes(&bytes) {
            return Err(crate::php::not_translated(WHY));
        }
        Body::from(bytes)
    } else {
        body
    };
    Ok(Response::from_http(
        laravel::axum::http::Response::from_parts(parts, body),
    ))
}

/// Whether PHP takes this body for a Livewire answer. JSON nested deeper than `serde_json` reads
/// counts as one.
fn publishes(body: &[u8]) -> bool {
    match serde_json::from_slice::<Map<String, Value>>(body) {
        Ok(answer) => answer.get("components").is_some_and(Value::is_array),
        Err(error) => error.to_string().starts_with("recursion limit"),
    }
}

#[cfg(test)]
mod tests {
    use super::publishes;

    #[test]
    fn only_an_object_with_a_list_of_components_is_a_livewire_answer() {
        for (body, expected) in [
            (r#"{"components":[]}"#, true),
            (r#" {"id":1,"components":[{"effects":{}}]}"#, true),
            (r#"{"components":{"a":1}}"#, false),
            (r#"{"Components":[]}"#, false),
            (r#"{"data":{"components":[]}}"#, false),
            (r#"[{"components":[]}]"#, false),
            ("<p>components</p>", false),
            ("", false),
        ] {
            assert_eq!(publishes(body.as_bytes()), expected, "{body}");
        }
        let deep = format!(r#"{{"a":{}{}}}"#, "[".repeat(200), "]".repeat(200));
        assert!(publishes(deep.as_bytes()));
    }
}
