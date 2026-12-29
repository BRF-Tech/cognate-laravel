
/// A request for a route of the app's as it came, for PHP to answer after all.
#[derive(Clone)]
struct Kept(laravel::axum::http::request::Parts, laravel::axum::body::Bytes);

/// Runs a request that is this app's. One whose code stops where only PHP knows the answer goes to
/// PHP as it came, once, when this app did nothing for it before (`crate::php_touched`): what it was
/// about to answer is dropped, its cookies too.
async fn answer(mut request: Request, next: Next) -> ControlFlow<Response, Request> {
    if request.extension::<ForwardRoute>().is_some() {
        return ControlFlow::Continue(request);
    }
    let own = request.extension::<OwnRoute>().map(|OwnRoute(id)| (*id).to_owned());
    let kept = request.extensions_mut().remove::<Kept>();
    let (Some(id), Some(Kept(mut parts, body))) = (own, kept) else {
        return ControlFlow::Break(next.run(request).await);
    };
    let json = JSON_FIRST.iter().find(|(route, _)| *route == id.as_str());
    let reads = crate::php_touched::Reads {
        dates_untaken: DATES_UNTAKEN.contains(&id.as_str()),
        json_first: json.map_or(&[][..], |(_, columns)| *columns),
    };
    let (response, hands_over) = crate::php_touched::watched(reads, async {
        let response = next.run(request).await;
        let hands_over = crate::php_touched::hands_over().await;
        (response, hands_over)
    })
    .await;
    if !hands_over {
        return ControlFlow::Break(response);
    }
    parts.extensions.insert(ForwardRoute::Named(id));
    let again = laravel::axum::http::Request::from_parts(parts, body.into());
    ControlFlow::Continue(Request::from_http(again))
}
