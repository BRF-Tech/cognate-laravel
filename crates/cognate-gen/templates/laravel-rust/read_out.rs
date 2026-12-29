/// Outermost, behind the connector: what the app didn't read of a request's body is read before the
/// answer goes out, or the connector, which may still send it, could lose the answer
/// (`COGNATE_BRIDGE_FORWARD_MAX_BODY` bytes, for `COGNATE_BRIDGE_TIMEOUT`).
#[middleware]
pub async fn read_out(request: Request, next: Next) -> laravel::Result<Response> {
    if !behind_connector() {
        return Ok(next.run(request).await);
    }
    let (request, unread) = cognate::keep_unread(request);
    let response = next.run(request).await;
    let (max, within) = {
        let config = laravel::config();
        let bridge = config.section::<cognate::BridgeConfig>();
        (bridge.forward_max_body, bridge.timeout)
    };
    unread.read_out(max, within).await;
    Ok(response)
}

