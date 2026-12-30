//! PHP's session on the `web` routes this app answers (php-session-csrf; docs/bridge.md `session/touch`,
//! docs/generate.md). On every request of the `web` group, Laravel's `StartSession` starts the
//! PHP session the browser's cookie names and sends its cookie back with the response, whatever
//! the response is (`Session/Middleware/StartSession.php:109-131`), and its CSRF middleware checks
//! the request's token against that session's and sends `XSRF-TOKEN` back
//! (`Foundation/Http/Middleware/PreventRequestForgery.php:95-112`). Here:
//!
//! - [`php_session`] has the PHP app do what `StartSession` does to the session
//!   (`POST /_cognate-bridge/session/touch`: start it, run the garbage collection lottery, keep the
//!   previous URL when `storeCurrentUrl` would, save it), makes the request name that session for
//!   the rest of it (the bridge's later calls: session writes, guards), gives this app's own
//!   session PHP's CSRF token (so `csrf_token()` and `@csrf` in the converted views print PHP's,
//!   as PHP's do), and adds PHP's session cookie to every response, an error page included;
//! - [`php_csrf`] checks the request as `PreventRequestForgery::handle` does, with the app's
//!   configuration as the generator read it from the code ([`CSRF`]), answers `419 CSRF token
//!   mismatch.` (or `403 Origin mismatch.`) as PHP's exception handler does, and has
//!   `php_session` add `XSRF-TOKEN` to a response that passed it.
//!
//! Both cookies are built as Symfony's `Cookie` writes them, with the app's clock
//! (`crate::clock::now`: the recorded time in a replay, as PHP's frozen Carbon) for the expiry and
//! the real time for `Max-Age` (Symfony's `time()`); the `web` group's `EncryptCookies` encrypts
//! them on the way out, as PHP's does. laravel-rust's own session (`SESSION_COOKIE`) stays, apart
//! from PHP's by design (cognate/report.json `known_differences`); its `PreventRequestForgery`,
//! which checks that session's token, is taken out of the `web` group (src/app.rs).
//!
//! In a replay copy (src/replay.rs) the check lets every request through, as the PHP app's replay
//! shim does (`VerifyCsrfToken::except(['*'])`): the recorded requests come from tests, where
//! Laravel never checks the token.
//!
//! PHP's flash (fail closed): the touch ages the flash as PHP's own save does
//! (`Store::save`, `Session/Store.php:181-185`), so the request that follows a redirect with a
//! flash consumes it here too, but this app can't show it (the touch returns no session value).
//! On a route that may show it ([`FLASH_READERS`]) the request answers `500 Server Error` when the
//! touch says PHP's flash was there, never a page without it; every other route drops the flash
//! as PHP does on a page that doesn't show it.
//!
//! Behind the connector (docs/connector.md) PHP shows it: for a request the connector holds whole
//! (`X-Cognate-Replayable: 1`) on a route that may show the flash, the touch only peeks. When a
//! flash is pending, the session is left as it was and the answer is an empty `409` with a signed
//! reroute directive ([`reroute`]); the connector sends the same request to PHP, which shows the
//! flash and ages it as it does on its own. Without the connector, or for a body it doesn't hold,
//! the `500` above stays.
//!
//! A request that may write the session holds it ([`writes_session`]): the touch saves nothing, and
//! what the handler wrote and flashed goes to PHP's session with the one save after the action
//! ([`Closing`], [`flashed`]), a refused form's messages and input (`Handler::invalid`) too.
//!
//! A page that writes nothing and may still stop and leave the request to PHP ([`SESSION_STOPS`]) holds
//! it only for what PHP would miss then: a flash, or the page before this one. PHP looks
//! (`hold_for`), and saves a session without them at once, as any other page's: one call.
//!
//! The touch also tells where a redirect goes that PHP's session decides: `back()` and a refused form
//! without a `Referer` ([`previous`]), and `redirect()->intended()` ([`intended`]). The page a guest
//! is sent to the login from is kept there by the touch itself where the generator could tell the
//! page needs a login ([`GUEST_PAGES`]), and by one more save after any other ([`remember_intended`]).
//!
//! A remember-me cookie logs its user in when a request first asks who is logged in, as in PHP: in the
//! touch where the page certainly asks and only reads ([`asks_user`]), and otherwise in the close,
//! once the handler or its view asked ([`Closing::enter`]). A page that never asks logs nobody in.
//!
//! A form refused in a request that doesn't hold the session goes to PHP behind the connector
//! ([`reroute`]), as long as nothing has been written yet ([`VALIDATES_FIRST`]) and the connector holds
//! the body. Everything else answers `501` ([`invalid_form`]).

#![allow(dead_code)]

use laravel::axum::http::HeaderName;
use laravel::axum::http::header::{COOKIE, SET_COOKIE};
use laravel::http::{HeaderValue, Method, Next, Request, Response, middleware};
use cognate::protocol::{
    AUDIENCE_RUST, HEADER_COGNATE_DIRECTIVE, HEADER_COGNATE_DIRECTIVE_SIGNATURE,
    HEADER_COGNATE_NONCE, HEADER_COGNATE_REPLAYABLE, SigningKey, flash_reroute_directive,
};

/// What `php_session` learned, for `php_csrf`.
#[derive(Debug, Clone)]
struct PhpSession {
    /// PHP's CSRF token; `None` without a session driver.
    token: Option<String>,
    /// The CSRF middleware adds `XSRF-TOKEN` (`shouldAddXsrfTokenCookie()`).
    xsrf: bool,
}

/// What the touch said about the session's user, when it asked ([`ASKED_GUARD`]).
#[derive(Debug, Clone)]
struct TouchedUser(Option<cognate::SessionUser>);

/// What the request leaves for the end of it, where [`php_session`] closes PHP's session: the
/// session writes of a handler, in PHP's order, and what PHP did when it ended the session.
#[derive(Debug, Clone, Default)]
pub struct Closing(std::sync::Arc<std::sync::Mutex<Left>>);

#[derive(Debug, Default)]
struct Left {
    /// The touch saved nothing: `session_close` does.
    held: bool,
    ops: Vec<serde_json::Value>,
    /// PHP ended the session, and saved it, and deletes this remember-me cookie.
    ended: bool,
    forget: Option<String>,
    /// The session's ID and token after that; the token is empty, as PHP's own cookie has it then.
    ended_as: Option<(String, String)>,
    /// PHP has a session: `$request->session()` answers.
    started: bool,
    /// The session's previous page, and the one a guest asked for, as the touch told them.
    previous: Option<String>,
    intended: Option<String>,
    /// The touch kept this page for a guest.
    kept: bool,
    /// The remember-me cookie logged its user in: the close does it, first of all.
    entered: bool,
}

impl Closing {
    fn left(&self) -> std::sync::MutexGuard<'_, Left> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Takes a handler's session writes, when the request holds PHP's session; gives them back
    /// otherwise.
    pub fn take(&self, ops: Vec<serde_json::Value>) -> Option<Vec<serde_json::Value>> {
        let mut left = self.left();
        if !left.held {
            return Some(ops);
        }
        left.ops.extend(ops);
        None
    }

    /// The first `auth()->user()` of a remembered visitor's request ([`crate::php::user_asked`]): the
    /// close logs the user in, and the page prints that session's token from here on.
    fn enter(&self, session: Option<&laravel::session::Session>, token: Option<&str>) {
        let mut left = self.left();
        if std::mem::replace(&mut left.entered, true) {
            return;
        }
        drop(left);
        if let (Some(session), Some(token)) = (session, token) {
            session.put("_token", token);
        }
    }

    fn end(&self, forget: Option<String>, id: Option<String>, token: Option<String>) {
        let mut left = self.left();
        left.ended_as = id.map(|id| (id, token.unwrap_or_default()));
        left.ended = true;
        left.forget = forget;
    }
}

/// Whether the request saves PHP's session at its end: a refused form's input and messages go there
/// then, the query's keys and a named error bag too.
pub fn holds(request: &Request) -> bool {
    request.extension::<Closing>().is_some_and(|closing| closing.left().held)
}

fn referer(request: &Request) -> Option<&str> {
    let referer = request.headers().get("referer")?;
    let referer = std::str::from_utf8(referer.as_bytes()).ok()?;
    (!referer.is_empty() && referer != "0").then_some(referer)
}

/// `url()->previous()`: the `Referer`, wherever it leads, else the last page PHP's session saw, else
/// the root.
pub fn previous(request: &Request) -> String {
    if let Some(referer) = referer(request) {
        return laravel::url::to(referer);
    }
    request
        .extension::<Closing>()
        .and_then(|closing| closing.left().previous.clone())
        .filter(|url| !url.is_empty() && url != "0")
        .unwrap_or_else(|| laravel::url::to("/"))
}

/// `redirect()->intended($fallback)`: the page a guest was sent to the login from, once.
pub fn intended(request: &Request, fallback: &str) -> laravel::Result<String> {
    let Some(closing) = request.extension::<Closing>() else {
        return Err(no_session_store());
    };
    let mut left = closing.left();
    if !left.started {
        return Err(no_session_store());
    }
    let Some(url) = left.intended.take() else {
        return Err(crate::php::not_translated(
            "redirect()->intended() in a request that doesn't hold PHP's session (src/php_session.rs SESSION_WRITERS)",
        ));
    };
    left.intended = Some(String::new());
    if url.is_empty() {
        return Ok(laravel::url::to(fallback));
    }
    left.ops.push(serde_json::json!({ "op": "pull_intended" }));
    Ok(laravel::url::to(&url))
}

/// What `redirect()->guest()` keeps for `intended()`: a page's own URL, or for any other request (and
/// one that asked for JSON) the page before it.
pub fn remember_intended(request: &Request, wants_page: bool) {
    let Some(closing) = request.extension::<Closing>() else {
        return;
    };
    let url = if wants_page && *request.method() == Method::GET {
        full_url(request)
    } else {
        previous(request)
    };
    let mut left = closing.left();
    if left.started && !left.ended && !left.kept {
        left.ops.push(serde_json::json!({ "op": "intended", "url": url }));
    }
}

/// The page the touch keeps for a guest.
fn guest_page(request: &Request) -> Option<String> {
    let route = request.current_route()?;
    let replayed = request.extension::<cognate::ReplayActAs>().is_some();
    (*request.method() == Method::GET
        && !replayed
        && !crate::errors::expects_json(request)
        && is_flash_reader(GUEST_PAGES, "GET", route.uri(), route.domain()))
    .then(|| full_url(request))
}

/// Answers the error in place of the response. Not a return: what the request wrote is still to be
/// saved, and what PHP flashed for it is used up, as after any error page.
fn fail(response: &mut Response, error: laravel::Error) {
    let due = response.extensions_mut().remove::<XsrfDue>();
    *response = laravel::http::IntoResponse::into_response(error);
    if let Some(due) = due {
        response.extensions_mut().insert(due);
    }
}

/// `Arr::except()`: a key written with the dots comes before the path.
fn leave_out(input: &mut serde_json::Map<String, serde_json::Value>, name: &str) {
    if input.contains_key(name) {
        input.retain(|key, _| key != name);
    } else if let Some((first, rest)) = name.split_once('.')
        && let Some(value) = input.get_mut(first)
    {
        forget(value, rest);
    }
}

/// What is at the path, taken out. A list without one of its items but the last is a map of the
/// indexes that are left, as in PHP.
fn forget(value: &mut serde_json::Value, path: &str) {
    let (first, rest) = path.split_once('.').map_or((path, None), |(first, rest)| (first, Some(rest)));
    match value {
        serde_json::Value::Object(fields) => match rest {
            None => fields.retain(|key, _| key != first),
            Some(rest) => {
                if let Some(value) = fields.get_mut(first) {
                    forget(value, rest);
                }
            }
        },
        serde_json::Value::Array(list) => {
            let Some(at) = first.parse::<usize>().ok().filter(|at| at.to_string() == first && *at < list.len()) else {
                return;
            };
            if let Some(rest) = rest {
                forget(&mut list[at], rest);
            } else if at + 1 == list.len() {
                list.pop();
            } else {
                let left = std::mem::take(list).into_iter().enumerate().filter(|(i, _)| *i != at);
                *value = serde_json::Value::Object(left.map(|(i, item)| (i.to_string(), item)).collect());
            }
        }
        _ => {}
    }
}

/// The request may write PHP's session: any but one that reads, and a page whose handler does
/// ([`SESSION_WRITERS`]).
fn writes_session(request: &Request) -> bool {
    !matches!(*request.method(), Method::GET | Method::HEAD | Method::OPTIONS)
        || request.current_route().is_some_and(|route| {
            is_flash_reader(
                SESSION_WRITERS,
                request.method().as_str(),
                route.uri(),
                route.domain(),
            )
        })
}

/// A page that writes nothing, and may stop and leave the request to PHP ([`SESSION_STOPS`]).
fn may_stop(request: &Request) -> bool {
    request.current_route().is_some_and(|route| {
        is_flash_reader(
            SESSION_STOPS,
            request.method().as_str(),
            route.uri(),
            route.domain(),
        )
    })
}

/// The request certainly asks who is logged in: its route runs `auth`, `guest` or `verified`
/// ([`USER_PAGES`]), or every page compares the password (`AuthenticateSession`).
fn asks_user(request: &Request) -> bool {
    ALWAYS_ASKS
        || request.current_route().is_some_and(|route| {
            is_flash_reader(
                USER_PAGES,
                request.method().as_str(),
                route.uri(),
                route.domain(),
            )
        })
}

/// When PHP logs in a visitor it remembers: in the touch for a page that only reads and certainly asks,
/// in the close for any other, and for one the connector may still send to PHP, which logs it in itself.
/// A replay acts as a user of its own.
fn remembered_login(request: &Request, held: bool) -> Option<cognate::SessionLogin> {
    if request.extension::<cognate::ReplayActAs>().is_some() {
        return None;
    }
    ASKED_GUARD.map(|_| {
        if !held && asks_user(request) && !(replayable(request) && validates_first(request)) {
            cognate::SessionLogin::Now
        } else {
            cognate::SessionLogin::Later
        }
    })
}

/// The flash keys the request's page reads ([`FLASH_KEYS`]); none where the generator couldn't
/// tell them.
fn flash_keys(request: &Request) -> &'static [&'static str] {
    let Some(route) = request.current_route() else {
        return &[];
    };
    FLASH_KEYS
        .iter()
        .find(|(methods, uri, domain, _)| {
            *uri == route.uri()
                && *domain == route.domain()
                && methods.contains(&request.method().as_str())
        })
        .map_or(&[], |(.., keys)| keys)
}

/// What the handler flashed to this app's session, as writes of PHP's; none of it stays here.
fn flashed(session: &laravel::session::Session) -> Vec<serde_json::Value> {
    let keys: Vec<String> = session.get("_flash.new").unwrap_or_default();
    let mut ops = Vec::new();
    let mut values = serde_json::Map::new();
    for key in keys {
        let Some(value) = session.get::<serde_json::Value>(&key) else {
            continue;
        };
        session.forget(&key);
        match (key.as_str(), value) {
            ("_old_input", value) => ops.push(serde_json::json!({ "op": "input", "values": value })),
            ("errors", serde_json::Value::Object(bags)) => {
                for (bag, fields) in bags {
                    ops.push(serde_json::json!({ "op": "errors", "bag": bag, "values": fields }));
                }
            }
            (_, value) => {
                values.insert(key, value);
            }
        }
    }
    if !values.is_empty() {
        ops.push(serde_json::json!({ "op": "flash", "values": values }));
    }
    ops
}

/// A response that passed the CSRF check: `php_session` adds `XSRF-TOKEN` to it.
#[derive(Debug, Clone, Copy)]
struct XsrfDue;

/// Set only for a new local session whose sole value is the mirror of PHP's CSRF token.
#[derive(Clone, Copy)]
struct PhpOnly;

/// How many of a response's cookies [`php_session`] sent under the name of this app's own.
#[derive(Clone, Copy)]
struct OfPhp(usize);

/// The name of PHP's session cookie, as the last touch gave it.
static PHP_NAME: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);

/// Whether this app may send a session cookie of its own: never before PHP has said how its own is called.
/// It would replace PHP's in the browser if that is the name.
fn apart(name: &str) -> bool {
    let touched = PHP_NAME.read().unwrap_or_else(std::sync::PoisonError::into_inner);
    let php = touched.as_deref().or_else(|| crate::own_stores::php_now());
    php.is_some_and(|php| php != name)
}

/// Keeps PHP's name, and tells whether it is another one than before.
fn php_named(name: &str) -> bool {
    let known = |now: &Option<String>| now.as_deref() == Some(name);
    if known(&PHP_NAME.read().unwrap_or_else(std::sync::PoisonError::into_inner)) {
        return false;
    }
    let mut now = PHP_NAME.write().unwrap_or_else(std::sync::PoisonError::into_inner);
    let new = !known(&now);
    *now = Some(name.to_owned());
    new
}

/// Run outside StartSession: it adds the local cookie on the way out, after php_session.
#[middleware]
pub async fn quiet_session_cookie(request: Request, next: Next) -> laravel::Result<Response> {
    let name = laravel::config().session.cookie.clone();
    let fresh = request.cookie(&name).is_none();
    let mut response = next.run(request).await;
    if fresh && response.extensions_mut().remove::<PhpOnly>().is_some()
        && let Some(session) = response.extensions_mut().get::<laravel::session::Session>()
        && session.all().keys().all(|k| matches!(k.as_str(), "_token" | "_previous" | "_flash"))
        && session.get::<Vec<String>>("_flash.old").is_none_or(|keys| keys.is_empty())
    {
        take_cookie(&mut response, &name);
    }
    let of_php = response.extensions_mut().remove::<OfPhp>().map_or(0, |of| of.0);
    // PHP may have changed the name since this request's touch: what this answer has of PHP's decides first.
    if (of_php > 0 || !apart(&name)) && named(&response, &name) > of_php {
        // StartSession adds it after PHP's.
        take_last_cookie(&mut response, &name);
    }
    Ok(response)
}

fn php_only(values: &serde_json::Map<String, serde_json::Value>, token: &str) -> bool {
    !token.is_empty() && values.len() == 1 && values.get("_token").and_then(|v| v.as_str()) == Some(token)
}

/// PHP's `StartSession` for a request this app answers; appended to the `web` group in
/// `src/app.rs`, before [`php_csrf`].
#[middleware]
pub async fn php_session(mut request: Request, next: Next) -> laravel::Result<Response> {
    crate::php::check_json_gap()?;
    let bridge = laravel::container::resolve::<dyn cognate::PhpBridge>().await?;
    let reader = reads_flash(&request);
    let nonce = connector_nonce(&request);
    let peek = peeks(nonce.as_deref(), replayable(&request), reader);
    let visitor = cognate::SessionVisitor::from_request(&request);
    let cookies = cookie_header(&request);
    let previous = previous_url(&request);
    let closing = Closing::default();
    let writes = writes_session(&request);
    let held = writes || may_stop(&request);
    closing.left().held = held;
    request.extensions_mut().insert(closing.clone());
    let ask = cognate::SessionAsk {
        guard: ASKED_GUARD,
        hold: held,
        hold_for: match (held && !writes, referer(&request)) {
            (false, _) => &[],
            (true, Some(_)) => &["flash"],
            (true, None) => &["flash", "previous"],
        },
        flash: flash_keys(&request),
        writes: if held { SESSION_KEYS } else { &[] },
        flashes: if held { FLASHED_KEYS } else { &[] },
        intended: ASKED_GUARD.filter(|_| !writes).and_then(|_| guest_page(&request)),
        read_previous: referer(&request).is_none()
            && (GOES_BACK || *request.method() != Method::GET || crate::errors::expects_json(&request)),
        read_intended: held && PULLS_INTENDED,
        login: remembered_login(&request, held),
        ..Default::default()
    };
    let touched = bridge
        .session_touch_user(&cookies, previous.clone(), peek, visitor.clone(), ask)
        .await?;
    // The app chooses the name of its own cookie when it starts, and PHP may not have answered then. PHP's is the
    // one the browser gets: this app's own session lasts one request beside it.
    let own_name = laravel::config().session.cookie.clone();
    if let Some(settings) = &touched.config
        && php_named(&settings.cookie)
        && settings.cookie == own_name
    {
        eprintln!(
            "cognate: PHP's session cookie is `{own_name}`, which is this app's name too, so this app sends none of its own. Started while PHP runs it takes another name, unless COGNATE_SESSION_COOKIE names it or COGNATE_BRIDGE_BOOT_CHECK=false."
        );
    }
    // PHP found nothing to hold the session for, and has saved it. An older bridge package never does.
    let held = writes || (held && !touched.released);
    let mut unread = None;
    match after_touch(&touched, peek, reader) {
        Flash::Shown => {}
        // Behind the connector: PHP answers this request, with its flash.
        Flash::Reroute => {
            let app_key = laravel::config().app.key.clone().unwrap_or_default();
            return reroute(&app_key, nonce.as_deref().unwrap_or_default());
        }
        // PHP's flash was there and this page may show it: an explicit 500, as PHP answers when
        // its session can't be read (the exception handler's `Server Error`, a JSON body for a
        // JSON request). The touch has saved the session, under another ID when it logged a remembered
        // visitor in, so its cookie goes out with the error; a held one is as it was.
        Flash::Fail => {
            eprintln!(
                "the php-session-csrf fix: {} {} may show PHP's flash, which this app can't read: answering 500 rather than the page without it (src/php_session.rs FLASH_READERS)",
                request.method(),
                request.uri().path()
            );
            let error = crate::errors::Exception::http(500, "Server Error");
            if held || touched.held || touched.config.is_none() {
                return Err(error);
            }
            unread = Some(error);
        }
    }
    request
        .extensions_mut()
        .insert(TouchedUser(touched.user.clone()));
    // PHP holds the session of a remembered visitor too.
    let held = held || touched.held;
    {
        let mut left = closing.left();
        left.held = held;
        left.started = touched.config.is_some();
        left.previous = touched.previous_url.clone();
        left.intended = touched.intended_url.clone();
        left.kept = touched.intended_kept;
    }
    let Some(settings) = touched.config.clone() else {
        // No session driver: PHP's StartSession does nothing and sends no cookie
        // (StartSession.php:52-54).
        request.extensions_mut().insert(PhpSession {
            token: None,
            xsrf: touched.xsrf,
        });
        return Ok(next.run(request).await);
    };
    let id = touched.id.clone().unwrap_or_default();
    let token = touched.token.clone().unwrap_or_default();
    name_session(&mut request, &settings.cookie, &id)?;
    let local = request.extension::<laravel::session::Session>().cloned().map(|session| {
        session.put("_token", &token);
        for (key, value) in touched.flash.iter().flatten() {
            session.now(key, value);
        }
        (session.id(), session)
    });
    // Symfony's `Response::prepare` turns a cookie's `secure` on for an HTTPS request when the
    // app's `session.secure` is null (Response.php:300-304, Cookie.php `isSecure`).
    let https = request.is_secure();
    request.extensions_mut().insert(PhpSession {
        token: Some(token.clone()),
        xsrf: touched.xsrf,
    });
    let form = Form::of(&mut request, nonce);
    // Remember form origins when validation may redirect here. Reading PHP's
    // flash alone needs no local history.
    let page = KEEP_FORM_HISTORY.then(|| Served::of(&request)).flatten();
    let asked: std::sync::Arc<dyn Fn() + Send + Sync> = if touched.held {
        let closing = closing.clone();
        let session = local.as_ref().map(|(_, session)| session.clone());
        let token = touched.next_token.clone();
        std::sync::Arc::new(move || closing.enter(session.as_ref(), token.as_deref()))
    } else {
        std::sync::Arc::new(|| {})
    };
    let mut response = if let Some(error) = unread {
        let mut response = laravel::http::IntoResponse::into_response(error);
        if touched.xsrf && matches!(*request.method(), Method::GET | Method::HEAD) {
            response.extensions_mut().insert(XsrfDue);
        }
        response
    } else {
        crate::php::on_user_asked(asked, next.run(request)).await
    };
    if let Some(page) = page.filter(|_| response.status().is_success()) {
        page.remember();
    }
    // A refused form of a request that can't save what it leaves. Nothing is saved when PHP answers
    // instead, so it still finds its flash; an error of this app's own is an answer like any other, and
    // the session is saved after it.
    let mut messages = response.extensions_mut().remove::<RefusedForm>();
    if let Err(error) = crate::php::check_json_gap() {
        messages = None;
        fail(&mut response, error);
    }
    let refused = form.first.any() || messages.is_some();
    let first = form.first.clone();
    if !held && response.status().is_redirection() && refused {
        match form.refused() {
            InvalidForm::Own => {}
            InvalidForm::Reroute(nonce) => {
                let app_key = laravel::config().app.key.clone().unwrap_or_default();
                return reroute(&app_key, &nonce);
            }
            InvalidForm::NotHere => {
                messages = None;
                fail(&mut response, crate::php::not_translated(
                    "a refused form whose messages and input belong in PHP's session",
                ));
            }
        }
    }
    let (mut ops, entered) = {
        let mut left = closing.left();
        (std::mem::take(&mut left.ops), left.entered)
    };
    if let Some(kept) = &touched.kept {
        ops.insert(0, serde_json::json!({ "op": "remembered", "kept": kept, "login": entered }));
    }
    if let Some((_, session)) = &local {
        if held {
            if let Some(RefusedForm(messages)) = messages {
                if let Some((input, bag)) = first.old_input() {
                    ops.push(serde_json::json!({ "op": "input", "values": input, "refused": DONT_FLASH }));
                    ops.push(serde_json::json!({ "op": "errors", "bag": bag, "values": messages }));
                } else {
                    fail(&mut response, crate::php::not_translated(
                        "a refused form whose input wasn't validated before (src/php_session.rs)",
                    ));
                }
            }
            ops.extend(flashed(session));
        } else if !refused && session.get::<Vec<String>>("_flash.new").is_some_and(|keys| !keys.is_empty()) {
            fail(&mut response, crate::php::not_translated(
                "a page that flashes to PHP's session without holding it (src/php_session.rs SESSION_WRITERS)",
            ));
        }
        for key in touched.flash.iter().flat_map(|flash| flash.keys()) {
            session.forget(key);
        }
        if held || touched.flash.is_some() {
            session.forget("_flash");
        }
    }
    // StartSession::saveSession(), after the action and its error page: the one save of a
    // request that held the session.
    let (ended, forget, ended_as) = {
        let mut left = closing.left();
        (left.ended, left.forget.take(), left.ended_as.take())
    };
    // The local session still mirrors the token from before the end.
    let mirrored = ended_as.is_some().then(|| token.clone());
    let (id, token) = ended_as.unwrap_or((id, token));
    let (id, token) = if held && !ended {
        // The remember-me cookie goes with it: PHP checks it again.
        let named = format!("{}={id}; {cookies}", settings.cookie);
        let saved = bridge
            .session_close(&named, ops, previous, visitor.clone(), touched.flash_seen.clone())
            .await?;
        (saved.id.unwrap_or(id), saved.token.unwrap_or(token))
    } else if !ended && !ops.is_empty() {
        // The touch saved the session, and its answer sends a guest away: the page asked for is kept
        // in a save of its own, which leaves the flash for the page it was meant for.
        let named = format!("{}={id}", settings.cookie);
        match bridge
            .session_close(&named, ops, None, visitor.clone(), Some(Vec::new()))
            .await
        {
            Ok(saved) => (saved.id.unwrap_or(id), saved.token.unwrap_or(token)),
            // The error names the session the touch saved: it may have another ID by then.
            Err(error) => {
                fail(&mut response, error.into());
                (id, token)
            }
        }
    } else {
        (id, token)
    };
    // A session write that gave the session another ID (`regenerate()`, `migrate()`) sent its
    // cookie with the handler's response: the new ID's token comes from PHP, and this cookie
    // takes its place.
    let (id, token) = match take_cookie(&mut response, &settings.cookie) {
        Some(new_id) if new_id != id => {
            let again = bridge
                .session_touch_from(&format!("{}={new_id}", settings.cookie), None, false, Some(visitor))
                .await?;
            (
                again.id.unwrap_or(new_id),
                again.token.unwrap_or(token),
            )
        }
        _ => (id, token),
    };
    let now = crate::clock::now().as_second();
    let lifetime = settings.lifetime.saturating_mul(60);
    if let Some(name) = forget {
        // CookieJar::forget(): five years ago, never readable by a script.
        let gone = now.saturating_sub(2_628_000 * 60).max(1);
        append(&mut response, &set_cookie(&name, "", gone, &settings, https, true))?;
    }
    // PHP's order: the CSRF middleware adds XSRF-TOKEN as the response passes it, then
    // StartSession adds the session cookie (StartSession.php:124).
    if response.extensions_mut().remove::<XsrfDue>().is_some() {
        // PreventRequestForgery::newCookie (:239-252): `availableAt(60 * lifetime)`, never
        // httponly, never a session cookie.
        let xsrf = set_cookie(
            "XSRF-TOKEN",
            &token,
            now.saturating_add(lifetime),
            &settings,
            https,
            false,
        );
        append(&mut response, &xsrf)?;
    }
    // StartSession::addCookieToResponse (:221-236) and getCookieExpirationDate (:267-273).
    let expires = if settings.expire_on_close {
        0
    } else {
        now.saturating_add(lifetime)
    };
    let session = set_cookie(
        &settings.cookie,
        &id,
        expires,
        &settings,
        https,
        settings.http_only,
    );
    append(&mut response, &session)?;
    let of_php = OfPhp(named(&response, &own_name));
    response.extensions_mut().insert(of_php);
    if let Some((before, store)) = local
        && settings.cookie != own_name
        && store.id() == before
        && php_only(&store.all(), mirrored.as_deref().unwrap_or(&token))
    {
        response.extensions_mut().insert(PhpOnly);
    }
    Ok(response)
}

/// PHP's CSRF middleware, as the app's Laravel major runs it (Laravel 13
/// `PreventRequestForgery::handle`, :95-112; Laravel 12 `VerifyCsrfToken::handle`,
/// `VerifyCsrfToken.php:79-95`), for a request this app answers; appended to the `web` group in
/// `src/app.rs`, after [`php_session`].
#[middleware]
pub async fn php_csrf(mut request: Request, next: Next) -> laravel::Result<Response> {
    let Some(state) = request.extension::<PhpSession>().cloned() else {
        return Err(laravel::abort_with(
            500,
            "php_csrf runs after php_session in the web group (src/app.rs)",
        ));
    };
    if let Some(unread) = CSRF.unread {
        return Err(crate::php::not_translated(format!(
            "the app's CSRF configuration isn't translated ({unread}; cognate/review.json)"
        )));
    }
    if CSRF.class.is_none() || excluded(&CSRF, &request) {
        // No CSRF middleware runs: no check, and no XSRF-TOKEN.
        return Ok(next.run(request).await);
    }
    let reading = matches!(*request.method(), Method::HEAD | Method::GET | Method::OPTIONS);
    let step = if reading || crate::replay::is_replay_copy() || in_except(&CSRF, &request) {
        CsrfStep::Pass
    } else {
        csrf_step(
            request
                .headers()
                .get("sec-fetch-site")
                .map(HeaderValue::as_bytes),
            &CSRF,
        )
    };
    let passes = match step {
        CsrfStep::Pass => true,
        // OriginMismatchException, rendered as a 403 HttpException (`prepareException`).
        CsrfStep::OriginMismatch => {
            return Err(crate::errors::Exception::http(403, "Origin mismatch."));
        }
        CsrfStep::Token => match &state.token {
            Some(token) => tokens_match(&mut request, token).await?,
            None => return Err(no_session_store()),
        },
    };
    if !passes {
        // TokenMismatchException, which the exception handler renders as an HttpException
        // (Foundation/Exceptions/Handler.php `prepareException`).
        return Err(crate::errors::Exception::http(419, "CSRF token mismatch."));
    }
    let mut response = next.run(request).await;
    let adds = match state.token {
        Some(_) => state.xsrf,
        None => CSRF.add_http_cookie && !CSRF.origin_only,
    };
    if adds {
        if state.token.is_none() {
            // newCookie() reads the session's token, and there is no session.
            return Err(no_session_store());
        }
        response.extensions_mut().insert(XsrfDue);
    }
    Ok(response)
}

/// `$request->session()` without a session driver.
fn no_session_store() -> laravel::Error {
    crate::errors::Exception::app(
        &["RuntimeException", "Exception", "Throwable"],
        "Session store not set on request.",
        Vec::new(),
    )
}

/// A PHP value as the token's lookup sees it.
enum Php {
    Null,
    Str(Vec<u8>),
    /// Anything else (a number, a boolean, an array), with its truthiness.
    Other(bool),
}

impl Php {
    fn truthy(&self) -> bool {
        match self {
            Php::Null => false,
            Php::Str(s) => !(s.is_empty() || s == b"0"),
            Php::Other(t) => *t,
        }
    }

    fn of(value: &serde_json::Value) -> Php {
        match value {
            serde_json::Value::Null => Php::Null,
            serde_json::Value::String(s) => Php::Str(s.as_bytes().to_vec()),
            serde_json::Value::Bool(b) => Php::Other(*b),
            serde_json::Value::Number(n) => Php::Other(n.as_f64() != Some(0.0)),
            serde_json::Value::Array(a) => Php::Other(!a.is_empty()),
            serde_json::Value::Object(o) => Php::Other(!o.is_empty()),
        }
    }
}

/// `tokensMatch` (:168-175) with `getTokenFromRequest` (:183-196): `_token` from the input, else
/// `X-CSRF-TOKEN`, else `X-XSRF-TOKEN` decrypted with its first 41 characters (the cookie's key
/// prefix) cut unchecked, as `CookieValuePrefix::remove` does; compared in constant time
/// (`hash_equals`).
async fn tokens_match(request: &mut Request, session_token: &str) -> laravel::Result<bool> {
    let (field, _) = csrf_input(request).await?;
    let mut token = Php::of(&field);
    if !token.truthy() {
        token = match request.headers().get("x-csrf-token") {
            Some(value) => Php::Str(value.as_bytes().to_vec()),
            None => Php::Null,
        };
    }
    if !token.truthy()
        && let Some(header) = request.headers().get("x-xsrf-token")
        && !header.as_bytes().is_empty()
        && header.as_bytes() != b"0"
    {
        let decrypted = std::str::from_utf8(header.as_bytes())
            .ok()
            .and_then(|text| request.encrypter().ok()?.decrypt_string(text).ok());
        token = Php::Str(match decrypted {
            Some(plain) => plain.as_bytes().get(41..).unwrap_or_default().to_vec(),
            None => Vec::new(),
        });
    }
    Ok(match token {
        Php::Str(token) => hash_equals(session_token.as_bytes(), &token),
        _ => false,
    })
}

/// PHP's `hash_equals`: the same length, then every byte, in constant time.
fn hash_equals(known: &[u8], user: &[u8]) -> bool {
    if known.len() != user.len() {
        return false;
    }
    known.iter().zip(user).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
}

// cognate: csrf_rules.rs

/// What `storeCurrentUrl` (StartSession.php:199-213) keeps: a GET on a route, not AJAX, not a
/// prefetch (no request is precognitive here: `HandlePrecognitiveRequests` isn't translated).
fn previous_url(request: &Request) -> Option<cognate::PreviousUrl> {
    if *request.method() != Method::GET || request.ajax() || request.prefetch() {
        return None;
    }
    let route = request.current_route()?;
    Some(cognate::PreviousUrl {
        url: full_url(request),
        route: ROUTE_NAMES
            .iter()
            .find(|(uri, domain, _)| *uri == route.uri() && *domain == route.domain())
            .map(|(_, _, name)| (*name).to_owned()),
    })
}

/// What the touch's answer means for a request: go on (no flash this page may show), have the
/// connector send it to PHP, or fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flash {
    /// No flash this page may show: the page renders.
    Shown,
    /// A pending flash, left in the session by a peek: PHP answers the request.
    Reroute,
    /// A flash this page may show and can't: `500`, never the page without it.
    Fail,
}

/// Whether the touch only peeks: a request the connector sent (its nonce) and holds whole, on a
/// route that may show the flash. Every other request is touched as PHP's StartSession does.
fn peeks(nonce: Option<&str>, replayable: bool, reader: bool) -> bool {
    nonce.is_some() && replayable && reader
}

fn after_touch(touched: &cognate::SessionTouched, peek: bool, reader: bool) -> Flash {
    if touched.flash_pending {
        // A pending flash without a peek can't be: fail closed rather than render.
        return if peek { Flash::Reroute } else { Flash::Fail };
    }
    if touched.flash_consumed && reader && touched.flash.is_none() {
        return Flash::Fail;
    }
    Flash::Shown
}

/// Whether the request's first validation refused it, as `src/http/rules.rs` runs it: a refusal
/// after one that passed isn't, since the app may have written something in between.
#[derive(Debug, Clone, Default)]
pub struct FirstRefusal(
    std::sync::Arc<std::sync::atomic::AtomicU8>,
    std::sync::Arc<std::sync::Mutex<Option<serde_json::Map<String, serde_json::Value>>>>,
);

impl FirstRefusal {
    /// `input`: `$request->input()`, which a refused form leaves for `old()`.
    pub fn validated(request: &Request, refused: bool, input: &serde_json::Map<String, serde_json::Value>) {
        use std::sync::atomic::Ordering::Relaxed;
        if let Some(first) = request.extension::<FirstRefusal>() {
            *first.1.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(input.clone());
            let _ = first.0.compare_exchange(0, if refused { 1 } else { 2 }, Relaxed, Relaxed);
            if refused {
                let _ = first.0.compare_exchange(2, 3, Relaxed, Relaxed);
            }
        }
    }

    fn refused(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Relaxed) == 1
    }

    /// Any validation refused the request, the first or a later one.
    fn any(&self) -> bool {
        matches!(self.0.load(std::sync::atomic::Ordering::Relaxed), 1 | 3)
    }

    /// The input of the last validation, without what the app never flashes ([`DONT_FLASH`]), and
    /// the error bag it names; `None` when nothing was validated.
    fn old_input(&self) -> Option<(serde_json::Map<String, serde_json::Value>, String)> {
        let mut input = self.1.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()?;
        let bag = input.get("_error_bag").and_then(|bag| bag.as_str()).unwrap_or("default").to_owned();
        for name in DONT_FLASH {
            leave_out(&mut input, name);
        }
        Some((input, bag))
    }
}

/// The messages of a refused form (`Handler::invalid`), on the redirect back. Laravel Rust keeps
/// them on the response, and its StartSession, which runs around [`php_session`], would write them
/// to this app's own session.
#[derive(Debug, Clone)]
struct RefusedForm(serde_json::Value);

/// Marks the redirect of a refused form with its messages; registered in `src/app.rs`.
pub fn refused_form(mut response: Response, error: &laravel::Error, request: &Request) -> Response {
    if response.status().is_redirection()
        && let Some(invalid) = error.downcast_ref::<laravel::validation::InvalidInput>()
    {
        let messages = serde_json::to_value(invalid.errors()).unwrap_or_default();
        if holds(request) {
            // Laravel Rust goes back to a page of this site or the one its own session names; PHP to
            // the `Referer`, wherever it leads, or the page PHP's session names.
            if let Ok(back) =
                crate::php::redirect_response(previous(request), response.status().as_u16())
            {
                response = back;
            }
            // The redirect was made for this error just now: its flash is all it carries, in a type
            // Laravel Rust doesn't export.
            response.extensions_mut().clear();
        }
        response.extensions_mut().insert(RefusedForm(messages));
    }
    response
}

/// What `php_session` knows of a request before it runs, for a validation that refuses it.
struct Form {
    /// This app served the browser the page PHP sends it back to.
    own: bool,
    /// The connector's nonce, when PHP can answer the request after its first validation.
    nonce: Option<String>,
    first: FirstRefusal,
}

/// Where a refused form's messages and input go.
#[derive(Debug, Clone, PartialEq, Eq)]
enum InvalidForm {
    /// This app's own session: its page shows them.
    Own,
    /// PHP answers the request, for the connector's nonce.
    Reroute(String),
    NotHere,
}

impl Form {
    fn of(request: &mut Request, nonce: Option<String>) -> Form {
        let first = FirstRefusal::default();
        request.extensions_mut().insert(first.clone());
        let pages: Option<String> = request
            .extension::<laravel::session::Session>()
            .and_then(|session| session.get(Served::KEY));
        let referer = request.headers().get("referer").and_then(|v| v.to_str().ok());
        let held = replayable(request) && validates_first(request);
        Form {
            own: Served::has(pages.as_deref().unwrap_or_default(), referer.unwrap_or_default()),
            nonce: nonce.filter(|_| held),
            first,
        }
    }

    fn refused(self) -> InvalidForm {
        invalid_form(self.own, self.first.refused(), self.nonce)
    }
}

/// `first`: the request's first validation refused it, so nothing ran after one that passed.
fn invalid_form(own: bool, first: bool, nonce: Option<String>) -> InvalidForm {
    match nonce {
        _ if own => InvalidForm::Own,
        Some(nonce) if first => InvalidForm::Reroute(nonce),
        _ => InvalidForm::NotHere,
    }
}

/// A page this app serves the browser. The app's own session keeps the last of them, by a hash of
/// the address the browser sends as the form's `Referer`; one spelled another way counts as another
/// page, and so does one that is no longer kept.
struct Served {
    session: laravel::session::Session,
    address: String,
}

impl Served {
    const KEY: &str = "_cognate_pages";
    const KEPT: usize = 20;

    fn of(request: &Request) -> Option<Served> {
        if *request.method() != Method::GET || request.ajax() || request.prefetch() {
            return None;
        }
        request.current_route()?;
        let query = request.uri().query().map(|q| format!("?{q}")).unwrap_or_default();
        Some(Served {
            session: request.extension::<laravel::session::Session>()?.clone(),
            address: format!("{}{}{query}", request.origin(), request.path()),
        })
    }

    fn remember(self) {
        let pages: String = self.session.get(Self::KEY).unwrap_or_default();
        self.session.put(Self::KEY, Self::with(&pages, &self.address));
    }

    /// `pages` with this one last.
    fn with(pages: &str, address: &str) -> String {
        let page = Self::hash(address);
        let mut kept: Vec<&str> = pages.split_whitespace().filter(|p| *p != page).collect();
        kept.push(&page);
        kept[kept.len().saturating_sub(Self::KEPT)..].join(" ")
    }

    fn has(pages: &str, address: &str) -> bool {
        !address.is_empty() && pages.split_whitespace().any(|p| p == Self::hash(address))
    }

    /// FNV-1a.
    fn hash(address: &str) -> String {
        let hash = address.trim_end_matches('/').bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, b| {
            (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
        format!("{hash:016x}")
    }
}

/// The request's route validates before it writes anything ([`VALIDATES_FIRST`]).
fn validates_first(request: &Request) -> bool {
    request.current_route().is_some_and(|route| {
        is_flash_reader(
            VALIDATES_FIRST,
            request.method().as_str(),
            route.uri(),
            route.domain(),
        )
    })
}

/// The connector's nonce for this request (`X-Cognate-Nonce`, one value), when it sent it.
fn connector_nonce(request: &Request) -> Option<String> {
    let mut values = request.headers().get_all(HEADER_COGNATE_NONCE).iter();
    let value = values.next()?.to_str().ok()?.to_owned();
    values.next().is_none().then_some(value)
}

/// The connector holds the request's whole body and can send it to PHP instead.
fn replayable(request: &Request) -> bool {
    let mut values = request.headers().get_all(HEADER_COGNATE_REPLAYABLE).iter();
    matches!((values.next(), values.next()), (Some(value), None) if value.as_bytes() == b"1")
}

/// The empty `409` whose signed directive tells the connector to send the request to PHP
/// (`flash_pending`; docs/connector.md, signed with this app's peer key `laravel-rust`, bound to
/// the connector's nonce). A key or a nonce that can't sign it is a `500`.
fn reroute(app_key: &str, nonce: &str) -> laravel::Result<Response> {
    let key = SigningKey::peer(app_key, AUDIENCE_RUST)
        .map_err(|_| laravel::abort_with(500, "APP_KEY can't sign the connector's reroute"))?;
    let (directive, signature) = flash_reroute_directive(&key, nonce)
        .map_err(|_| laravel::abort_with(500, "X-Cognate-Nonce isn't the connector's nonce"))?;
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

/// The request's route may show PHP's flash ([`FLASH_READERS`]). A request without a matched
/// route is one too: unknown is a reader.
fn reads_flash(request: &Request) -> bool {
    match request.current_route() {
        Some(route) => is_flash_reader(
            FLASH_READERS,
            request.method().as_str(),
            route.uri(),
            route.domain(),
        ),
        None => true,
    }
}

fn is_flash_reader(
    table: &[(&[&str], &str, Option<&str>)],
    method: &str,
    uri: &str,
    domain: Option<&str>,
) -> bool {
    table
        .iter()
        .any(|(methods, u, d)| *u == uri && *d == domain && methods.contains(&method))
}

/// The browser's cookies, as `EncryptCookies` left them (decrypted).
fn cookie_header(request: &Request) -> String {
    request
        .headers()
        .get_all(COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect::<Vec<_>>()
        .join("; ")
}

/// The request names the touched session from here on (PHP's `$request->session()`): the
/// bridge's later calls for it (session writes, guards) send this cookie.
fn name_session(request: &mut Request, name: &str, id: &str) -> laravel::Result<()> {
    let mut parts: Vec<String> = cookie_header(request)
        .split(';')
        .map(str::trim)
        .filter(|part| {
            !part.is_empty() && part.split_once('=').map_or(*part, |(n, _)| n).trim() != name
        })
        .map(str::to_owned)
        .collect();
    parts.push(format!("{name}={id}"));
    let value = HeaderValue::from_str(&parts.join("; "))
        .map_err(|_| laravel::abort_with(500, "the PHP session cookie isn't a valid header"))?;
    let headers = request.headers_mut();
    headers.remove(COOKIE);
    headers.insert(COOKIE, value);
    Ok(())
}

/// Where the response's `Set-Cookie`s of `name` are among all of them.
fn cookies_named(response: &Response, name: &str) -> Vec<usize> {
    let prefix = format!("{name}=");
    let all = response.headers().get_all(SET_COOKIE).iter().enumerate();
    all.filter(|(_, v)| v.to_str().is_ok_and(|v| v.starts_with(&prefix)))
        .map(|(at, _)| at)
        .collect()
}

fn named(response: &Response, name: &str) -> usize {
    cookies_named(response, name).len()
}

/// Takes the response's first `Set-Cookie` of `name` out, and gives its value.
fn take_cookie(response: &mut Response, name: &str) -> Option<String> {
    let at = *cookies_named(response, name).first()?;
    take_cookie_at(response, name, at)
}

fn take_last_cookie(response: &mut Response, name: &str) -> Option<String> {
    let at = *cookies_named(response, name).last()?;
    take_cookie_at(response, name, at)
}

fn take_cookie_at(response: &mut Response, name: &str, at: usize) -> Option<String> {
    let all: Vec<HeaderValue> = response.headers().get_all(SET_COOKIE).iter().cloned().collect();
    let headers = response.headers_mut();
    headers.remove(SET_COOKIE);
    let mut value = None;
    for (i, v) in all.into_iter().enumerate() {
        if i == at {
            value = v
                .to_str()
                .ok()
                .and_then(|v| v[name.len() + 1..].split(';').next())
                .map(str::to_owned);
        } else {
            headers.append(SET_COOKIE, v);
        }
    }
    value
}

fn append(response: &mut Response, cookie: &str) -> laravel::Result<()> {
    let value = HeaderValue::from_str(cookie)
        .map_err(|_| laravel::abort_with(500, "a PHP cookie isn't a valid header"))?;
    response.headers_mut().append(SET_COOKIE, value);
    Ok(())
}

/// Symfony's `Cookie::__toString` (symfony/http-foundation 7.4 `Cookie.php:318-358`): `expires`
/// and `Max-Age` (the expiry against the real time, at least 0) when `expire` isn't 0, the path
/// (`/` when empty), the domain, `secure` (`session.secure`, else whether the request is HTTPS),
/// `httponly`, the lower-cased `samesite` and `partitioned`.
fn set_cookie(
    name: &str,
    value: &str,
    expire: i64,
    settings: &cognate::SessionSettings,
    https: bool,
    http_only: bool,
) -> String {
    let mut s = format!("{name}={}", raw_url_encode(value.as_bytes()));
    if expire > 0 {
        let real = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        s.push_str(&format!(
            "; expires={}; Max-Age={}",
            gmdate(expire),
            expire.saturating_sub(real).max(0)
        ));
    }
    let path = settings.path.as_deref().filter(|p| !p.is_empty()).unwrap_or("/");
    s.push_str(&format!("; path={path}"));
    if let Some(domain) = settings.domain.as_deref().filter(|d| !d.is_empty()) {
        s.push_str(&format!("; domain={domain}"));
    }
    if settings.secure.unwrap_or(https) {
        s.push_str("; secure");
    }
    if http_only {
        s.push_str("; httponly");
    }
    if let Some(same_site) = settings.same_site.as_deref().filter(|v| !v.is_empty()) {
        s.push_str(&format!("; samesite={}", same_site.to_ascii_lowercase()));
    }
    if settings.partitioned {
        s.push_str("; partitioned");
    }
    s
}

/// `gmdate('D, d M Y H:i:s T', $at)`.
fn gmdate(at: i64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let days = at.div_euclid(86_400);
    let secs = at.rem_euclid(86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{}, {day:02} {} {year:04} {:02}:{:02}:{:02} GMT",
        DAYS[usize::try_from(days.rem_euclid(7)).unwrap_or(0)],
        MONTHS[usize::try_from(month - 1).unwrap_or(0)],
        secs / 3_600,
        secs % 3_600 / 60,
        secs % 60
    )
}

#[cfg(test)]
mod php_session_tests {
    use super::*;

    #[test]
    fn only_the_mirrored_token_needs_no_local_cookie() {
        for (values, quiet) in [
            (serde_json::json!({"_token":"php"}), true),
            (serde_json::json!({"_token":"changed"}), false),
            (serde_json::json!({"_token":"php","_flash":{"new":["notice"]}}), false),
            (serde_json::json!({"_token":"php","user":1}), false),
            (serde_json::json!({"_token":"php","errors":[]}), false),
            (serde_json::json!({"_token":"php","_cognate_pages":"page"}), false),
        ] {
            assert_eq!(php_only(values.as_object().unwrap(), "php"), quiet);
        }
    }

    /// The shared CSRF rules (php/tests/fixtures/csrf-rules.json: PHP's own answers, Laravel 12's
    /// VerifyCsrfToken and Laravel 13's PreventRequestForgery): (configuration, method,
    /// Sec-Fetch-Site, token, Laravel 12, Laravel 13); "" for a header not sent, "-" where
    /// Laravel 12 has no such configuration. The generator's tests check this copy against the
    /// file.
    const CSRF_RULES: &[(&str, &str, &str, &str, &str, &str)] = &[
        ("default", "GET", "", "none", "pass", "pass"),
        ("default", "GET", "same-origin", "none", "pass", "pass"),
        ("default", "GET", "same-site", "none", "pass", "pass"),
        ("default", "GET", "cross-site", "none", "pass", "pass"),
        ("default", "GET", "none", "none", "pass", "pass"),
        ("default", "POST", "", "none", "419", "419"),
        ("default", "POST", "", "valid", "pass", "pass"),
        ("default", "POST", "", "wrong", "419", "419"),
        ("default", "POST", "same-origin", "none", "419", "pass"),
        ("default", "POST", "same-origin", "valid", "pass", "pass"),
        ("default", "POST", "same-origin", "wrong", "419", "pass"),
        ("default", "POST", "same-site", "none", "419", "419"),
        ("default", "POST", "same-site", "valid", "pass", "pass"),
        ("default", "POST", "same-site", "wrong", "419", "419"),
        ("default", "POST", "cross-site", "none", "419", "419"),
        ("default", "POST", "cross-site", "valid", "pass", "pass"),
        ("default", "POST", "cross-site", "wrong", "419", "419"),
        ("default", "POST", "none", "none", "419", "419"),
        ("default", "POST", "none", "valid", "pass", "pass"),
        ("default", "POST", "none", "wrong", "419", "419"),
        ("allow_same_site", "GET", "", "none", "-", "pass"),
        ("allow_same_site", "GET", "same-origin", "none", "-", "pass"),
        ("allow_same_site", "GET", "same-site", "none", "-", "pass"),
        ("allow_same_site", "GET", "cross-site", "none", "-", "pass"),
        ("allow_same_site", "GET", "none", "none", "-", "pass"),
        ("allow_same_site", "POST", "", "none", "-", "419"),
        ("allow_same_site", "POST", "", "valid", "-", "pass"),
        ("allow_same_site", "POST", "", "wrong", "-", "419"),
        ("allow_same_site", "POST", "same-origin", "none", "-", "pass"),
        ("allow_same_site", "POST", "same-origin", "valid", "-", "pass"),
        ("allow_same_site", "POST", "same-origin", "wrong", "-", "pass"),
        ("allow_same_site", "POST", "same-site", "none", "-", "pass"),
        ("allow_same_site", "POST", "same-site", "valid", "-", "pass"),
        ("allow_same_site", "POST", "same-site", "wrong", "-", "pass"),
        ("allow_same_site", "POST", "cross-site", "none", "-", "419"),
        ("allow_same_site", "POST", "cross-site", "valid", "-", "pass"),
        ("allow_same_site", "POST", "cross-site", "wrong", "-", "419"),
        ("allow_same_site", "POST", "none", "none", "-", "419"),
        ("allow_same_site", "POST", "none", "valid", "-", "pass"),
        ("allow_same_site", "POST", "none", "wrong", "-", "419"),
        ("origin_only", "GET", "", "none", "-", "pass"),
        ("origin_only", "GET", "same-origin", "none", "-", "pass"),
        ("origin_only", "GET", "same-site", "none", "-", "pass"),
        ("origin_only", "GET", "cross-site", "none", "-", "pass"),
        ("origin_only", "GET", "none", "none", "-", "pass"),
        ("origin_only", "POST", "", "none", "-", "403"),
        ("origin_only", "POST", "", "valid", "-", "403"),
        ("origin_only", "POST", "", "wrong", "-", "403"),
        ("origin_only", "POST", "same-origin", "none", "-", "pass"),
        ("origin_only", "POST", "same-origin", "valid", "-", "pass"),
        ("origin_only", "POST", "same-origin", "wrong", "-", "pass"),
        ("origin_only", "POST", "same-site", "none", "-", "403"),
        ("origin_only", "POST", "same-site", "valid", "-", "403"),
        ("origin_only", "POST", "same-site", "wrong", "-", "403"),
        ("origin_only", "POST", "cross-site", "none", "-", "403"),
        ("origin_only", "POST", "cross-site", "valid", "-", "403"),
        ("origin_only", "POST", "cross-site", "wrong", "-", "403"),
        ("origin_only", "POST", "none", "none", "-", "403"),
        ("origin_only", "POST", "none", "valid", "-", "403"),
        ("origin_only", "POST", "none", "wrong", "-", "403"),
        ("origin_only_allow_same_site", "GET", "", "none", "-", "pass"),
        ("origin_only_allow_same_site", "GET", "same-origin", "none", "-", "pass"),
        ("origin_only_allow_same_site", "GET", "same-site", "none", "-", "pass"),
        ("origin_only_allow_same_site", "GET", "cross-site", "none", "-", "pass"),
        ("origin_only_allow_same_site", "GET", "none", "none", "-", "pass"),
        ("origin_only_allow_same_site", "POST", "", "none", "-", "403"),
        ("origin_only_allow_same_site", "POST", "", "valid", "-", "403"),
        ("origin_only_allow_same_site", "POST", "", "wrong", "-", "403"),
        ("origin_only_allow_same_site", "POST", "same-origin", "none", "-", "pass"),
        ("origin_only_allow_same_site", "POST", "same-origin", "valid", "-", "pass"),
        ("origin_only_allow_same_site", "POST", "same-origin", "wrong", "-", "pass"),
        ("origin_only_allow_same_site", "POST", "same-site", "none", "-", "pass"),
        ("origin_only_allow_same_site", "POST", "same-site", "valid", "-", "pass"),
        ("origin_only_allow_same_site", "POST", "same-site", "wrong", "-", "pass"),
        ("origin_only_allow_same_site", "POST", "cross-site", "none", "-", "403"),
        ("origin_only_allow_same_site", "POST", "cross-site", "valid", "-", "403"),
        ("origin_only_allow_same_site", "POST", "cross-site", "wrong", "-", "403"),
        ("origin_only_allow_same_site", "POST", "none", "none", "-", "403"),
        ("origin_only_allow_same_site", "POST", "none", "valid", "-", "403"),
        ("origin_only_allow_same_site", "POST", "none", "wrong", "-", "403"),
    ];

    /// The check answers each case of the shared table as the app's own major does: Laravel 13
    /// with the origin step (`origin_check: true`), Laravel 12 with the token only.
    #[test]
    fn the_csrf_check_answers_as_each_laravel_major() {
        for &(config, method, site, token, laravel12, laravel13) in CSRF_RULES {
            for (major, want) in [(12, laravel12), (13, laravel13)] {
                if want == "-" {
                    continue;
                }
                let csrf = PhpCsrf {
                    class: Some("Illuminate\\Foundation\\Http\\Middleware\\PreventRequestForgery"),
                    except: &[],
                    origin_only: config.starts_with("origin_only"),
                    allow_same_site: config.contains("allow_same_site"),
                    origin_check: major == 13,
                    add_http_cookie: true,
                    excluded: &[],
                    unread: None,
                };
                let step = if method == "GET" {
                    CsrfStep::Pass
                } else {
                    csrf_step((!site.is_empty()).then_some(site.as_bytes()), &csrf)
                };
                let got = match step {
                    CsrfStep::Pass => "pass",
                    CsrfStep::OriginMismatch => "403",
                    CsrfStep::Token if token == "valid" => "pass",
                    CsrfStep::Token => "419",
                };
                assert_eq!(got, want, "Laravel {major}: {config} {method} {site:?} token {token}");
            }
        }
    }

    fn touched(consumed: bool, pending: bool) -> cognate::SessionTouched {
        cognate::SessionTouched {
            flash_consumed: consumed,
            flash_pending: pending,
            ..Default::default()
        }
    }

    #[test]
    fn only_a_held_request_on_a_flash_reader_behind_the_connector_peeks() {
        let nonce = Some("0123456789abcdef0123456789abcdef");
        assert!(peeks(nonce, true, true));
        assert!(!peeks(nonce, false, true));
        assert!(!peeks(nonce, true, false));
        assert!(!peeks(None, true, true));
    }

    /// A route that doesn't show the flash renders as before, on either path; a pending or
    /// consumed flash on a route that may show it never renders without it: PHP answers it
    /// (behind the connector, the body held) or the page fails.
    #[test]
    fn a_flash_never_renders_silently() {
        for peek in [false, true] {
            assert_eq!(after_touch(&touched(false, false), peek, true), Flash::Shown);
            assert_eq!(after_touch(&touched(true, false), peek, false), Flash::Shown);
            assert_eq!(after_touch(&touched(false, false), peek, false), Flash::Shown);
            assert_eq!(after_touch(&touched(true, false), peek, true), Flash::Fail);
        }
        assert_eq!(after_touch(&touched(false, true), true, true), Flash::Reroute);
        assert_eq!(after_touch(&touched(false, true), false, true), Flash::Fail);
        assert_eq!(after_touch(&touched(false, true), false, false), Flash::Fail);
    }

    #[test]
    fn a_refused_form_never_loses_its_messages() {
        let nonce = || Some("0123456789abcdef0123456789abcdef".to_owned());
        for first in [false, true] {
            assert_eq!(invalid_form(true, first, nonce()), InvalidForm::Own);
            assert_eq!(invalid_form(true, first, None), InvalidForm::Own);
            assert_eq!(invalid_form(false, first, None), InvalidForm::NotHere);
        }
        assert_eq!(invalid_form(false, false, nonce()), InvalidForm::NotHere);
        assert_eq!(invalid_form(false, true, nonce()), InvalidForm::Reroute(nonce().unwrap()));
    }

    #[test]
    fn a_form_is_this_apps_when_the_app_served_its_page() {
        let (form, other) = ("https://shop.test/orders/new", "https://shop.test/orders");
        let pages = Served::with(&Served::with("", form), other);
        assert!(Served::has(&pages, form) && Served::has(&pages, other));
        assert!(!Served::has(&pages, "https://shop.test/orders/new?a=1"));
        assert!(!Served::has(&pages, ""));
        assert!(!Served::has("", form));
        assert!(Served::has(&Served::with("", "https://shop.test/"), "https://shop.test"));
        // The page again is kept once, and only the last pages are kept.
        assert_eq!(Served::with(&pages, form).split(' ').count(), 2);
        let many = (0..Served::KEPT).fold(pages, |pages, i| Served::with(&pages, &format!("{other}/{i}")));
        assert_eq!(many.split(' ').count(), Served::KEPT);
        assert!(!Served::has(&many, form) && Served::has(&many, "https://shop.test/orders/0"));
    }

    #[test]
    fn a_reroute_is_an_empty_409_signed_for_the_connectors_nonce() {
        let app_key = "base64:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
        let nonce = "00112233445566778899aabbccddeeff";
        let response = reroute(app_key, nonce).unwrap();
        assert_eq!(response.status(), laravel::http::StatusCode::CONFLICT);
        let directive = response.headers()[HEADER_COGNATE_DIRECTIVE].to_str().unwrap();
        let signature = response.headers()[HEADER_COGNATE_DIRECTIVE_SIGNATURE].to_str().unwrap();
        let key = SigningKey::peer(app_key, AUDIENCE_RUST).unwrap();
        assert!(key.verify(
            &cognate::protocol::directive_payload(nonce, 409, directive),
            signature
        ));
        assert!(!SigningKey::from_app_key(app_key).unwrap().verify(
            &cognate::protocol::directive_payload(nonce, 409, directive),
            signature
        ));
        assert!(reroute(app_key, "not-the-connectors").is_err());
        assert!(reroute("", nonce).is_err());
    }

    #[test]
    fn the_input_is_left_out_as_arr_except_leaves_it_out() {
        for (name, input, want) in [
            ("pin", serde_json::json!({"pin": 1, "x": 2}), serde_json::json!({"x": 2})),
            ("a.b", serde_json::json!({"a.b": 1, "a": {"b": 2}}), serde_json::json!({"a": {"b": 2}})),
            ("a.b", serde_json::json!({"a": {"b": 2, "c": 3}}), serde_json::json!({"a": {"c": 3}})),
            ("a.0", serde_json::json!({"a": [1, 2]}), serde_json::json!({"a": {"1": 2}})),
            ("a.1", serde_json::json!({"a": [1, 2]}), serde_json::json!({"a": [1]})),
            ("a.1.b", serde_json::json!({"a": [1, {"b": 2}]}), serde_json::json!({"a": [1, []]})),
            ("a.b", serde_json::json!({"a": "text"}), serde_json::json!({"a": "text"})),
        ] {
            let serde_json::Value::Object(mut left) = input else { panic!("{name}") };
            leave_out(&mut left, name);
            // An empty map is PHP's empty array.
            let text = serde_json::Value::Object(left).to_string().replace("{}", "[]");
            assert_eq!(text, want.to_string(), "{name}");
        }
    }

    #[test]
    fn a_flash_reader_is_its_method_uri_and_domain() {
        let table: &[(&[&str], &str, Option<&str>)] = &[
            (&["GET", "HEAD"], "/", None),
            (&["GET"], "/forms/{form}", Some("shop.test")),
        ];
        assert!(is_flash_reader(table, "GET", "/", None));
        assert!(is_flash_reader(table, "HEAD", "/", None));
        assert!(!is_flash_reader(table, "POST", "/", None));
        assert!(!is_flash_reader(table, "GET", "/charts", None));
        assert!(is_flash_reader(table, "GET", "/forms/{form}", Some("shop.test")));
        assert!(!is_flash_reader(table, "GET", "/forms/{form}", None));
        assert!(!is_flash_reader(&[], "GET", "/", None));
    }

    #[test]
    fn str_is_follows_php() {
        assert!(str_is("*", b"anything/at/all"));
        assert!(str_is("hooks/*", b"hooks/sky/north"));
        assert!(str_is("hooks/*", b"hooks/"));
        assert!(!str_is("hooks/*", b"hook"));
        assert!(str_is("*/sky", b"north/sky"));
        assert!(!str_is("a*c", b"abd"));
        assert!(str_is("a*b*c", b"axxbyyc"));
        assert!(!str_is("hooks/*", &[b'h', b'o', b'o', b'k', b's', b'/', 0xff]));
        assert!(str_is("/", b"/"));
    }

    #[test]
    fn the_query_is_normalized_as_symfony_does() {
        assert_eq!(normalize_query("b=2&a=1"), "a=1&b=2");
        assert_eq!(normalize_query("q=a+b&q=c%20d"), "q=c%20d");
        assert_eq!(normalize_query("flag&x="), "flag=&x=");
        assert_eq!(normalize_query("10=a&9=b&x=c"), "9=b&10=a&x=c");
        assert_eq!(normalize_query("tags[]=1&a=2"), "a=2&tags%5B0%5D=1");
        assert_eq!(normalize_query("a[y]=2&a[x][]=+&a[b=1"), "a%5By%5D=2&a%5Bx%5D%5B0%5D=%20&a%5Bb=1");
        assert_eq!(normalize_query("a.b[c.d%20e=1"), "a.b%5Bc_d_e=1");
        assert_eq!(normalize_query("=x&%20k=v"), "k=v");
        // Names PHP reads as one: sorted before 7.4.28, as they came since.
        for (query, sorted, kept) in [
            ("a_b=1&a.b=2", "a.b=2&a_b=1", "a_b=1&a.b=2"),
            ("z=0&&a%20b=+1&a.b[]=2&=3", "a%20b=%201&a.b%5B0%5D=2&z=0", "z=0&a%20b=%201&a.b%5B%5D=2&=3"),
            ("b=2&a=1&a=3", "a=3&b=2", "a=3&b=2"),
        ] {
            assert_eq!(normalize_query_of(query, false), sorted);
            assert_eq!(normalize_query_of(query, true), kept);
        }
    }

    #[test]
    fn cookies_are_written_as_symfony_writes_them() {
        assert_eq!(gmdate(1_711_800_000), "Sat, 30 Mar 2024 12:00:00 GMT");
        assert_eq!(gmdate(0), "Thu, 01 Jan 1970 00:00:00 GMT");
        let settings = cognate::SessionSettings {
            cookie: "observatory_session".to_owned(),
            lifetime: 120,
            expire_on_close: true,
            path: Some("/".to_owned()),
            domain: None,
            secure: None,
            http_only: true,
            same_site: Some("Lax".to_owned()),
            partitioned: false,
        };
        assert_eq!(
            set_cookie("observatory_session", "abc", 0, &settings, false, true),
            "observatory_session=abc; path=/; httponly; samesite=lax"
        );
        assert_eq!(
            set_cookie("XSRF-TOKEN", "abc", 0, &settings, true, false),
            "XSRF-TOKEN=abc; path=/; secure; samesite=lax"
        );
        let expired = set_cookie("XSRF-TOKEN", "abc", 1_711_800_000, &settings, false, false);
        assert!(expired.starts_with("XSRF-TOKEN=abc; expires=Sat, 30 Mar 2024 12:00:00 GMT; Max-Age=0; path=/"));
    }

    // Exercise the PHP session's actual token reader through the web middleware,
    // with a synthetic session token and no call to a PHP application.
    #[middleware]
    async fn check_token(mut request: Request, next: Next) -> laravel::Result<Response> {
        if !tokens_match(&mut request, "cognate-boot-token").await? {
            return Err(laravel::abort_with(419, "CSRF token mismatch."));
        }
        Ok(next.run(request).await)
    }

    fn token_app() -> laravel::Application {
        laravel::Application::configure()
            .with_routing(|routing, _| {
                routing.web(|route| {
                    route.post("/cognate-boot-csrf", || async { "accepted" });
                });
            })
            .with_middleware(|middleware, _| {
                middleware.web(|web| {
                    web.remove::<laravel::http::middleware::PreventRequestForgery>();
                    web.append(check_token);
                });
            })
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_envs([("SESSION_DRIVER", "memory"), ("CACHE_STORE", "memory"), ("QUEUE_CONNECTION", "sync")])
            .create()
    }

    #[laravel::test(app = token_app)]
    async fn php_session_token_sources(app: laravel::Application) {
        check_csrf_sources(&app).await;
    }

    #[test]
    fn tokens_compare_as_hash_equals() {
        assert!(hash_equals(b"abc", b"abc"));
        assert!(!hash_equals(b"abc", b"abd"));
        assert!(!hash_equals(b"abc", b"ab"));
        assert!(!Php::Str(b"0".to_vec()).truthy());
        assert!(Php::Str(b"00".to_vec()).truthy());
        assert!(!Php::of(&serde_json::json!(0)).truthy());
        assert!(Php::of(&serde_json::json!([1])).truthy());
    }
}
