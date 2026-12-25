//! What a PHP redirect reads and leaves in the session: `back()`, `->with()`, `->withErrors()`,
//! `->withInput()` and `->onlyInput()`, in laravel-rust's own session or on the way to PHP's
//! (src/php_session.rs). A request without one answers the `500` PHP answers.

use laravel::http::Request;
use serde::Serialize;
use serde_json::{Map, Value};

// cognate: pages

/// `->with($key, $value)`.
pub fn with(request: &Request, key: &str, value: impl Serialize) -> laravel::Result<()> {
    request.session()?.flash(key, value);
    Ok(())
}

/// `->withErrors([$field => $messages])`: the default bag, beside the session's other bags.
pub fn errors(request: &Request, fields: Vec<(&str, Vec<String>)>) -> laravel::Result<()> {
    let session = request.session()?;
    let mut bag = Map::new();
    for (field, messages) in fields {
        let mut unique: Vec<String> = Vec::new();
        for m in messages {
            if !unique.contains(&m) {
                unique.push(m);
            }
        }
        bag.insert(field.to_owned(), Value::from(unique));
    }
    let mut bags = session.get::<Map<String, Value>>("errors").unwrap_or_default();
    bags.insert("default".to_owned(), Value::Object(bag));
    session.flash("errors", bags);
    Ok(())
}

/// `->withInput()`, or `->onlyInput(...$only)`: `$request->input()` for `old()`.
pub async fn input(request: &mut Request, only: Option<&[&str]>) -> laravel::Result<()> {
    let mut input = crate::http::php_input::input_tree(request).await?;
    if let Some(only) = only {
        // PHP's only() goes over the keys: theirs is the order, not the request's.
        input = only
            .iter()
            .filter_map(|key| Some(((*key).to_owned(), input.remove(*key)?)))
            .collect();
    }
    request.session()?.flash("_old_input", input);
    Ok(())
}

