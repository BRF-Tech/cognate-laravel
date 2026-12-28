
/// Looks at a request that takes a route of the app's, before any code of the app runs. One whose
/// input the route's code would stop at goes to PHP's route of that name, as it came. So does a
/// multipart form, and a body over 1 MiB, which isn't read here.
async fn look(request: Request) -> laravel::Result<Request> {
    let Some(OwnRoute(id)) = request.extension::<OwnRoute>().copied() else {
        return Ok(request);
    };
    let (request, body) = cognate::look_at_body(request).await?;
    let (mut parts, whole) = request.into_http().into_parts();
    let copy = match body {
        Some(body) => {
            let copy = laravel::axum::http::Request::from_parts(parts.clone(), body.into());
            Some(Request::from_http(copy)).filter(|copy| !crate::http::php_input::multipart(copy))
        }
        None => None,
    };
    let stops = match copy {
        Some(mut copy) => crate::php::only_stops(asks(id, &mut copy).await).is_err(),
        None => true,
    };
    if stops {
        parts.extensions.insert(ForwardRoute::Named(id.to_owned()));
    }
    Ok(Request::from_http(laravel::axum::http::Request::from_parts(parts, whole)))
}
