
/// What the app stops at in the request's input before the route's code reads any of it, found on a
/// copy of the request (src/php_routes.rs): the source PHP reads, a JSON body that doesn't parse,
/// a query or a form whose bytes aren't UTF-8. The input is read then, as the route's code finds it.
pub async fn judge(request: &mut Request) -> laravel::Result<()> {
    arm(request);
    here(request)?;
    let text = |bytes: &[u8]| std::str::from_utf8(&url_decoded(bytes)).is_ok();
    if !text(request.uri().query().unwrap_or_default().as_bytes()) {
        return Err(not_here(request, "a query whose bytes aren't UTF-8"));
    }
    query_values(request)?;
    if matches!(request.extension::<InputSource>(), Some(InputSource(Source::Json))) {
        let empty = laravel::axum::http::Request::new(laravel::axum::body::Body::empty());
        let taken = std::mem::replace(request, Request::from_http(empty));
        *request = check_json(taken).await?;
    }
    request.load_input().await?;
    if has_form(request) && !request.content().is_none_or(|body| text(body)) {
        return Err(not_here(request, "a form whose bytes aren't UTF-8"));
    }
    Ok(())
}
