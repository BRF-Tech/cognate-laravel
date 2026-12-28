
// The look before the route's code (src/php_routes.rs) ------------------------------------------

tokio::task_local! {
    /// Set while [`judge`] runs the rules: `exists` and `unique` don't ask the database then.
    static JUDGING: ();
}

fn judging() -> bool {
    JUDGING.try_with(|()| ()).is_ok()
}

/// What [`validate`] stops at, found on a copy of the request without a query. What `exists` and
/// `unique` would find isn't known here, so the app must have both answers. `None`: the rules
/// refuse the input. `ignored` is how many values `unique` rules leave out, each a whole number.
pub async fn judge<T: Input>(request: &mut Request, ignored: usize) -> laravel::Result<Option<Valid>> {
    let rules = &T::RULES;
    let odd = rules.fields.iter().any(|(key, _)| key.starts_with('*') || digits(key));
    crate::http::php_input::before_validate(request, odd).await?;
    let data = request_data(request).await?;
    let ignored = vec!["1".to_owned(); ignored];
    let files = Files::new();
    let found = JUDGING.scope((), check(rules, &data, &files, &ignored)).await?;
    let asks = rules.fields.iter().flat_map(|(_, list)| list.iter()).any(|rule| match rule {
        Rule::Text(text) | Rule::Ignoring { rule: text, .. } => text.starts_with("exists") || text.starts_with("unique"),
        _ => false,
    });
    if (found.is_err() || asks) && !request.expects_json() {
        // cognate: judged
        if !crate::http::php_input::merges_query(request) || data.get("_error_bag").is_some_and(Value::is_string) {
            return Err(crate::http::php_input::not_here(request, "a validation redirect"));
        }
    }
    Ok(found.ok().map(|data| Valid { data, files: BTreeMap::new() }))
}
