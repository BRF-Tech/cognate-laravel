
/// Laravel's `verified` middleware (`EnsureEmailIsVerified`): a guest and a user that hasn't
/// verified its email get a `403` in JSON, or the redirect to `verification.notice`.
#[middleware]
pub async fn verified(request: Request, next: Next) -> laravel::Result<Response> {
    if request.extension::<Verified>().is_some_and(|user| user.0) {
        return Ok(next.run(request).await);
    }
    if crate::errors::expects_json(&request) {
        return Err(crate::errors::Exception::http(
            403,
            "Your email address is not verified.",
        ));
    }
    let Some(notice) = NOTICE else {
        return Err(laravel::Error::new(
            500,
            crate::errors::Exception {
                classes: crate::errors::ROUTE_NOT_FOUND_EXCEPTION,
                message: "Route [verification.notice] not defined.".to_owned(),
                status: None,
                props: Vec::new(),
                errors: serde_json::Value::Null,
            },
        ));
    };
    // `Redirect::guest()`.
    remember_intended(&request, true);
    crate::php::redirect_response(laravel::url::to(notice), 302)
}
