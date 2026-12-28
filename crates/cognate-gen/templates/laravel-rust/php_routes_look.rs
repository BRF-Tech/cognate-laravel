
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

/// The value of a header the connector sends once.
fn one<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    let mut values = request.headers().get_all(name).iter();
    let value = values.next()?.to_str().ok()?;
    values.next().is_none().then_some(value)
}

/// Behind the connector: the route it named, when this app looks at its requests and the connector
/// holds this one, so that it can still go to PHP.
fn named(request: Request) -> Request {
    let own = one(&request, HEADER_COGNATE_ROUTE)
        .filter(|_| one(&request, HEADER_COGNATE_REPLAYABLE) == Some("1"))
        .and_then(|claim| ROUTES.iter().find(|r| r.looked_at && route_header(r.id) == claim))
        .map(|r| OwnRoute(r.id));
    let Some(own) = own else {
        return request;
    };
    let mut http = request.into_http();
    http.extensions_mut().insert(own);
    Request::from_http(http)
}

/// The empty `409` whose signed directive has the connector send the request to PHP
/// (docs/connector.md, "Directives").
fn reroute(request: &Request) -> laravel::Result<Response> {
    let app_key = laravel::config().app.key.clone().unwrap_or_default();
    let nonce = one(request, HEADER_COGNATE_NONCE).unwrap_or_default();
    let (directive, signature) = SigningKey::peer(&app_key, AUDIENCE_RUST)
        .and_then(|key| input_reroute_directive(&key, nonce))
        .map_err(|_| laravel::abort_with(500, "the connector's reroute can't be signed"))?;
    let mut response = Response::new(String::new()).with_status(laravel::http::StatusCode::CONFLICT);
    for (name, value) in [
        (HEADER_COGNATE_DIRECTIVE, directive),
        (HEADER_COGNATE_DIRECTIVE_SIGNATURE, signature),
    ] {
        let value = HeaderValue::from_str(&value)
            .map_err(|_| laravel::abort_with(500, "the reroute directive isn't a valid header"))?;
        response.headers_mut().insert(HeaderName::from_static(name), value);
    }
    Ok(response)
}
