
/// Whether PHP hasn't said yet that it runs the version the code of the route `id` was written for
/// (`cargo cognate generate --php`): PHP answers such a route until it does.
async fn unproven(id: &str) -> bool {
    if !OF_VERSION.contains(&id) {
        return false;
    }
    match laravel::container::resolve::<dyn cognate::PhpBridge>().await {
        Ok(bridge) => !PHP.confirmed(&*bridge).await,
        Err(_) => true,
    }
}

/// Behind the connector: refuses a request for such a route that the connector can't take back,
/// as its body is too large to hold.
async fn refuse_unproven(request: &Request) -> laravel::Result<()> {
    let claim = one(request, HEADER_COGNATE_ROUTE).unwrap_or_default();
    let route = OF_VERSION.iter().find(|id| route_header(id) == claim);
    if let Some(id) = route
        && request.extension::<OwnRoute>().is_none()
        && unproven(id).await
    {
        return Err(laravel::abort_with(
            503,
            "PHP hasn't said that it runs the version this route was generated for",
        ));
    }
    Ok(())
}
