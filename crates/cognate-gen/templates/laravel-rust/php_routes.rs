//! The routes left to PHP (Cognate docs/generate.md, "Routes left to PHP"): the ones that aren't
//! translated, or whose code may answer 501 to some request. PHP answers them whole. Of the app's own
//! routes PHP answers the requests whose input only it can judge.
//!
//! This app's router has only its own routes and can't tell which one PHP would take. So the choice
//! is made before it, from PHP's list in PHP's order ([`ROUTES`]):
//!
//! - [`choose`] names the PHP route in the request's extensions when the request is PHP's.
//! - [`forward`] sends such a request there, before any other middleware reads it. It looks at the
//!   input of a request for one of the app's own routes first, on a copy.
//!
//! Without `COGNATE_BRIDGE_URL` neither does anything, and the routes answer here as far as they
//! are translated. Behind the connector, which sends PHP's requests to PHP itself, only the look at
//! the input is left: the connector gets such a request back, signed, and sends it to PHP.

use std::sync::LazyLock;

use cognate::{ForwardRoute, FrontRoute, FrontRoutes};
use laravel::http::{Next, Request, Response, middleware};

use crate::route_check::behind_connector;

static FRONT: LazyLock<FrontRoutes> =
    LazyLock::new(|| FrontRoutes::new(ROUTES).expect("PHP's routes compile"));

fn connected() -> bool {
    !behind_connector()
        && laravel::config().section::<cognate::BridgeConfig>().url.is_some()
}

/// Says whose the request is, once.
#[middleware]
pub async fn choose(request: Request, next: Next) -> laravel::Result<Response> {
    if !connected() {
        return Ok(next.run(request).await);
    }
    let request = FRONT.choose(request).await?;
    Ok(next.run(request).await)
}

/// Has PHP answer the request [`choose`] found to be its.
#[middleware]
pub async fn forward(request: Request, next: Next) -> laravel::Result<Response> {
    let Some(route) = request.extension::<ForwardRoute>().cloned() else {
        return Ok(next.run(request).await);
    };
    let bridge = laravel::container::resolve::<dyn cognate::PhpBridge>().await?;
    let answer =
        cognate::forward::forward_route_to_php(&*bridge, route, request.into_http()).await?;
    Ok(crate::route_check::answered_by_php(Response::from_http(answer)))
}
