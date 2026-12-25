
/// Whether the request's user has verified its email ([`is_verified`]); a guest has none.
#[derive(Debug, Clone, Copy)]
pub struct Verified(pub bool);

/// The request's user is the one PHP's session names: `auth`, `guest`, `verified` and the handlers
/// find it in this app's guard. Appended to the `web` group after [`php_csrf`], where PHP's own
/// `AuthenticateSession` runs.
///
/// The touch gives the user's key and this app reads the row. Nothing is taken for a guest unless
/// the session says so: what it doesn't settle (a remember-me cookie, a row that isn't here, a
/// guard that isn't Laravel's own) `auth/user` answers, and a user PHP names whose row isn't here
/// is a `500`.
#[middleware]
pub async fn session_user(mut request: Request, next: Next) -> laravel::Result<Response> {
    if request.extension::<Verified>().is_some() {
        // A replay acts as a user of its own (src/replay.rs).
        return Ok(next.run(request).await);
    }
    let replayed = request.extension::<cognate::ReplayActAs>().is_some();
    let starts = request
        .extension::<PhpSession>()
        .is_some_and(|session| session.token.is_some());
    let touched = request
        .extension::<TouchedUser>()
        .and_then(|touched| touched.0.clone());
    if CHECKS_PASSWORD && starts && !replayed && touched.is_none() {
        // `auth/user` would let in a session from before a password change on some of its versions.
        return Err(cognate::BridgeError::InvalidResponse(
            "session/touch didn't answer for the user: update brf-tech/cognate-laravel in the PHP app"
                .to_owned(),
        )
        .into());
    }
    let mut found = None;
    if let Some(touched) = touched.filter(|touched| !touched.ask && !replayed) {
        let Some(id) = &touched.id else {
            return Ok(next.run(request).await);
        };
        found = stored_user(id).await?;
        if let (Some(user), Some(password)) = (&found, &touched.password) {
            let app_key = laravel::config().app.key.clone().unwrap_or_default();
            if !password.matches(&app_key, user.password.as_str()) {
                if session_ended(&request).await? {
                    // `AuthenticateSession::logout()` throws it on every page, a public one too.
                    return Err(laravel::Error::new(
                        401,
                        crate::errors::Exception {
                            classes: crate::errors::AUTHENTICATION_EXCEPTION,
                            message: "Unauthenticated.".to_owned(),
                            status: None,
                            props: Vec::new(),
                            errors: serde_json::Value::Null,
                        },
                    ));
                }
                found = None;
            }
        }
    }
    if found.is_none()
        && let Some(named) = crate::bridge::php_user_on(&request, SESSION_GUARD).await?
    {
        found = stored_user(&named.id).await?;
        if found.is_none() {
            return Err(crate::errors::Exception::http(500, "Server Error"));
        }
    }
    if let Some(user) = found {
        request.extensions_mut().insert(is_verified(&user));
        laravel_http::auth::RequestUser::acting_as(request.extensions_mut(), user);
    }
    Ok(next.run(request).await)
}

/// Whether PHP, asked to compare the password itself, ended the session as `AuthenticateSession`
/// does. PHP keeps the page the visitor asked for (`redirect()->guest()`), and [`php_session`]
/// deletes the remember-me cookie.
async fn session_ended(request: &Request) -> laravel::Result<bool> {
    let bridge = laravel::container::resolve::<dyn cognate::PhpBridge>().await?;
    let ask = cognate::SessionAsk {
        guard: Some(SESSION_GUARD),
        end: true,
        intended: (!request.expects_json()).then(|| intended_url(request)),
        ..Default::default()
    };
    let visitor = cognate::SessionVisitor::from_request(request);
    let touched = bridge
        .session_touch_user(&cookie_header(request), previous_url(request), false, visitor, ask)
        .await?;
    let Some(user) = touched.user.filter(|user| user.ended) else {
        return Ok(false);
    };
    if let Some(closing) = request.extension::<Closing>() {
        closing.end(user.forget);
    }
    Ok(true)
}

/// `redirect()->guest()`: a page's own URL; for another request the one before it, which only the
/// `Referer` still names in a session PHP emptied.
fn intended_url(request: &Request) -> String {
    if *request.method() == Method::GET {
        return full_url(request);
    }
    let referer = request.headers().get("referer").and_then(|v| v.to_str().ok());
    match referer.filter(|v| !v.is_empty() && *v != "0") {
        Some(referer) => laravel::url::to(referer),
        None => laravel::url::to("/"),
    }
}
