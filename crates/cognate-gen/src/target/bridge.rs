//! The bridge wiring of a generated laravel-rust 0.1.4 app (docs/bridge.md): the `cognate`
//! dependency, `src/bridge.rs` (the provider and the forwarded routes), the `.env.example`
//! lines and the PHP side's config keys.

use std::fmt::Write as _;

use crate::asks::Size;
use crate::ir::{App, CognateDep, FieldType};
use crate::names::string_literal as lit;
use crate::report::KnownDifference;
use crate::sifted::{Check, Probe, Source};

use super::laravel_rust::HEADER;

/// The cookie of laravel-rust's own session in the generated app (`SESSION_COOKIE` in
/// `.env.example`): a session of the target's framework, apart from PHP's by design.
pub const RUST_SESSION_COOKIE: &str = "app_rust_session";

/// Whether the app answers its `web` routes with PHP's session and CSRF check (php-session-csrf,
/// `src/php_session.rs`): it has `web` routes, and a visitor's session is PHP's too.
pub fn php_session_used(app: &App) -> bool {
    app.bridge.shares_session() && !app.routes.web.is_empty()
}

/// What decides a request's CSRF check before its token, for `src/php_session.rs` and for the
/// native check in `src/http/php_input.rs`.
pub(super) fn csrf_rules() -> String {
    include_str!("../../templates/laravel-rust/csrf_rules.rs").replace(
        "// cognate: query_string.rs\n",
        include_str!("../../templates/laravel-rust/query_string.rs"),
    )
}

/// The app's CSRF configuration as a constant (`ir::CsrfConfig`), with where it was read.
pub(super) fn csrf_const(app: &App) -> String {
    let mut s = String::new();
    let c = &app.csrf;
    s.push_str("\n/// The `web` group's CSRF middleware, as the PHP app configures it (read from its code):\n");
    let _ = writeln!(s, "/// {}.", c.rules);
    if c.evidence.is_empty() && c.unread.is_empty() {
        s.push_str("/// Laravel's defaults (the app's code changes nothing).\n");
    }
    for e in &c.evidence {
        let _ = writeln!(s, "/// - {e}");
    }
    for u in &c.unread {
        let _ = writeln!(s, "/// - not read: {u}");
    }
    for u in &c.checked_anyway {
        let _ = writeln!(s, "/// - checked anyway: {u}");
    }
    let strings = |list: &[String]| list.iter().map(|x| lit(x)).collect::<Vec<_>>().join(", ");
    let option =
        |v: Option<&str>| v.map_or_else(|| "None".to_owned(), |v| format!("Some({})", lit(v)));
    s.push_str("pub const CSRF: PhpCsrf = PhpCsrf {\n");
    let _ = writeln!(s, "    class: {},", option(c.class.as_deref()));
    let _ = writeln!(s, "    except: &[{}],", strings(&c.except));
    let _ = writeln!(s, "    origin_only: {},", c.origin_only);
    let _ = writeln!(s, "    allow_same_site: {},", c.allow_same_site);
    let _ = writeln!(s, "    origin_check: {},", c.origin_check);
    let _ = writeln!(s, "    add_http_cookie: {},", c.add_http_cookie);
    s.push_str("    excluded: &[");
    for x in &c.excluded_routes {
        let _ = write!(
            s,
            "\n        // {}\n        (&[{}], {}, {}),",
            x.php,
            strings(&x.methods),
            option(x.domain.as_deref()),
            lit(&x.uri)
        );
    }
    if !c.excluded_routes.is_empty() {
        s.push_str("\n    ");
    }
    s.push_str("],\n");
    let unread = (!c.unread.is_empty()).then(|| {
        if c.unread.len() == 1 {
            c.unread[0].clone()
        } else {
            format!("{}; and {} more", c.unread[0], c.unread.len() - 1)
        }
    });
    let _ = writeln!(s, "    unread: {},", option(unread.as_deref()));
    s.push_str("};\n");
    s
}

/// Who is logged in in PHP's session (`src/php_session.rs`): the guard the touch asks about, and
/// what finds the user where a route reads it.
fn session_user(app: &App) -> String {
    let user = app.models.iter().find(|m| m.authenticatable);
    let (Some(ask), Some(user)) = (&app.bridge.session_user, user) else {
        return "\n/// No route reads who is logged in: the touch doesn't ask.\nconst ASKED_GUARD: Option<&str> = None;\n".to_owned();
    };
    let key = user.fields.iter().find(|f| f.name == "id" || f.key);
    let parse = |ty: &str| {
        format!(
            "id\n        .as_i64()\n        .and_then(|id| {ty}::try_from(id).ok())\n        .or_else(|| id.as_str().and_then(|id| id.parse().ok()))"
        )
    };
    let read = match key.map(|f| &f.ty) {
        Some(FieldType::I16) => parse("i16"),
        Some(FieldType::I32) => parse("i32"),
        Some(FieldType::I64) => "id\n        .as_i64()\n        .or_else(|| id.as_str().and_then(|id| id.parse().ok()))".to_owned(),
        _ => "id\n        .as_str()\n        .map(str::to_owned)\n        .or_else(|| id.as_i64().map(|id| id.to_string()))".to_owned(),
    };
    let mut s = include_str!("../../templates/laravel-rust/session_user.rs").to_owned();
    let _ = write!(
        s,
        "\n/// The user of a key in PHP's session, read here.\nasync fn stored_user(id: &serde_json::Value) -> laravel::Result<Option<crate::models::{}>> {{\n    let key = {read};\n    match key {{\n        Some(key) => Ok(crate::models::{}::find(key).await?),\n        None => Ok(None),\n    }}\n}}\n\n/// PHP's default guard.\nconst SESSION_GUARD: &str = {};\n\n/// The guard the touch asks about.\nconst ASKED_GUARD: Option<&str> = Some(SESSION_GUARD);\n\n/// The PHP app's `web` group runs `AuthenticateSession`.\nconst CHECKS_PASSWORD: bool = {};\n",
        user.name,
        user.name,
        lit(&ask.guard),
        ask.checks_password
    );
    let is_verified = match &ask.verified {
        Some(v) if v.must => "user.email_verified_at.is_some()",
        _ => "true",
    };
    let _ = write!(
        s,
        "\n/// `hasVerifiedEmail()`; true for a user model that doesn't implement `MustVerifyEmail`.\npub fn is_verified({}: &crate::models::{}) -> Verified {{\n    Verified({is_verified})\n}}\n",
        if is_verified == "true" { "_" } else { "user" },
        user.name
    );
    if let Some(verified) = &ask.verified {
        let _ = write!(
            s,
            "\n/// The path of the route named `verification.notice`.\nconst NOTICE: Option<&str> = {};\n",
            match &verified.notice {
                Some(path) => format!("Some({})", lit(path)),
                None => "None".to_owned(),
            }
        );
        s.push_str(include_str!(
            "../../templates/laravel-rust/session_verified.rs"
        ));
    }
    s
}

/// `read_query` of an app without `src/http/php_input.rs`.
const READ_QUERY: &str = r"
/// The query as `T`: the framework reads the URI at once, `None` when it doesn't.
fn read_query<T: laravel::http::QueryInput + serde::de::DeserializeOwned + Send>(request: &Request) -> Option<laravel::Result<T>> {
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    let mut probe = std::pin::pin!(request.query::<T>());
    match std::future::Future::poll(probe.as_mut(), &mut cx) {
        std::task::Poll::Ready(query) => Some(query),
        std::task::Poll::Pending => None,
    }
}
";

/// `src/php_session.rs`: the template, then the app's CSRF configuration and its `web` routes'
/// PHP names.
pub fn php_session_module(app: &App) -> String {
    let mut s = format!(
        "{HEADER}\n{}",
        include_str!("../../templates/laravel-rust/php_session.rs")
            .replace("// cognate: csrf_rules.rs\n", &csrf_rules())
    );
    s.push_str(include_str!("../../templates/laravel-rust/csrf_input.rs"));
    s.push_str(if super::laravel_rust::carries_php_input(app) {
        "\nuse crate::http::php_input::read_query;\n"
    } else {
        READ_QUERY
    });
    if app.bridge.leaves_routes {
        for (at, with) in [
            (
                "    // StartSession::saveSession(), after the action and its error page: the one save of a\n",
                "    if crate::php_touched::hands_over().await {\n        // PHP answers the request instead (src/php_routes.rs), with its session as it was.\n        return Ok(response);\n    }\n    // StartSession::saveSession(), after the action and its error page: the one save of a\n",
            ),
            (
                "    *response = laravel::http::IntoResponse::into_response(error);\n",
                "    if error\n        .downcast_ref::<crate::errors::Exception>()\n        .is_some_and(|e| e.classes == crate::errors::NOT_TRANSLATED)\n    {\n        crate::php_touched::stopped();\n    }\n    *response = laravel::http::IntoResponse::into_response(error);\n",
            ),
        ] {
            s = super::marks::swap(&s, at, with);
        }
    }
    s.push_str(&csrf_const(app));
    s.push_str(&session_user(app));
    let strings = |list: &[String]| list.iter().map(|x| lit(x)).collect::<Vec<_>>().join(", ");
    let option =
        |v: Option<&str>| v.map_or_else(|| "None".to_owned(), |v| format!("Some({})", lit(v)));
    // The previous route `storeCurrentUrl` keeps: a GET route's PHP name, by its Laravel Rust URI
    // and domain. A URI whose GET routes have different names (or none) has no entry.
    let mut names: Vec<(&str, Option<&str>, Option<&str>)> = Vec::new();
    let mut ambiguous: Vec<(&str, Option<&str>)> = Vec::new();
    for r in app
        .routes
        .web
        .iter()
        .filter(|r| r.methods.iter().any(|m| m == "GET"))
    {
        let key = (r.uri.as_str(), r.domain.as_deref());
        match names.iter().find(|(u, d, _)| (*u, *d) == key) {
            Some((_, _, name)) if *name != r.name.as_deref() => ambiguous.push(key),
            Some(_) => {}
            None => names.push((key.0, key.1, r.name.as_deref())),
        }
    }
    let entries: Vec<String> = names
        .into_iter()
        .filter(|(uri, domain, _)| !ambiguous.contains(&(*uri, *domain)))
        .filter_map(|(uri, domain, name)| {
            Some(format!(
                "    ({}, {}, {}),\n",
                lit(uri),
                option(domain),
                lit(name?)
            ))
        })
        .collect();
    s.push_str("\n/// The PHP names of the `web` group's GET routes, by Laravel Rust URI and domain: the previous\n/// route `storeCurrentUrl` keeps (StartSession.php:205-211).\nconst ROUTE_NAMES: &[(&str, Option<&str>, &str)] = &[");
    if !entries.is_empty() {
        s.push('\n');
        s.push_str(&entries.concat());
    }
    s.push_str("];\n");
    // php-session-csrf, fail closed: the routes that may show PHP's flash, each with why the generator can't
    // prove it doesn't (cognate-gen `flash.rs`).
    s.push_str("\n/// The `web` routes that may show what PHP flashed for the request: when the touch says PHP's\n/// flash was there, they answer `500` instead of a page without it. Unknown is a reader: each\n/// says why the generator can't prove it doesn't read the flash.\nconst FLASH_READERS: &[(&[&str], &str, Option<&str>)] = &[");
    for r in &app.flash_readers {
        s.push('\n');
        for w in &r.why {
            let _ = writeln!(s, "    // {}", w.replace('\n', " "));
        }
        let _ = write!(
            s,
            "    (&[{}], {}, {}),",
            strings(&r.methods),
            lit(&r.uri),
            option(r.domain.as_deref())
        );
    }
    if !app.flash_readers.is_empty() {
        s.push('\n');
    }
    s.push_str("];\n");
    s.push_str("\n/// The flash keys those of them read whose every read is known: the touch asks PHP for them, and\n/// the page shows them.\nconst FLASH_KEYS: &[(&[&str], &str, Option<&str>, &[&str])] = &[");
    let known = app
        .flash_readers
        .iter()
        .filter_map(|r| Some((r, r.keys.as_ref()?)));
    let mut any = false;
    for (r, keys) in known {
        any = true;
        let _ = write!(
            s,
            "\n    (&[{}], {}, {}, &[{}]),",
            strings(&r.methods),
            lit(&r.uri),
            option(r.domain.as_deref()),
            strings(keys)
        );
    }
    if any {
        s.push('\n');
    }
    s.push_str("];\n");
    for (head, pages) in [
        (
            "\n/// The `web` pages that may write PHP's session: the touch holds it, and it is saved once after\n/// the action. So does every request with another method than `GET`, `HEAD` and `OPTIONS`.\nconst SESSION_WRITERS",
            &app.session_writers,
        ),
        (
            "\n/// The `web` pages that write nothing there, and may stop and leave the request to PHP: the touch\n/// holds the session only for what PHP would miss then.\nconst SESSION_STOPS",
            &app.session_stops,
        ),
    ] {
        let _ = write!(s, "{head}: &[(&[&str], &str, Option<&str>)] = &[");
        for r in pages {
            let _ = write!(
                s,
                "\n    (&[{}], {}, {}),",
                strings(&r.methods),
                lit(&r.uri),
                option(r.domain.as_deref())
            );
        }
        if !pages.is_empty() {
            s.push('\n');
        }
        s.push_str("];\n");
    }
    s.push_str("\n/// The `web` routes that validate the request before anything else: when that refuses it,\n/// nothing has been written yet, and PHP can answer it instead.\nconst VALIDATES_FIRST: &[(&[&str], &str, Option<&str>)] = &[");
    for r in &app.validates_first {
        let _ = write!(
            s,
            "\n    (&[{}], {}, {}),",
            strings(&r.methods),
            lit(&r.uri),
            option(r.domain.as_deref())
        );
    }
    if !app.validates_first.is_empty() {
        s.push('\n');
    }
    s.push_str("];\n");
    s.push_str("\n/// The `web` pages whose first middleware is `auth`: the touch keeps their address for a guest\n/// (`url.intended`).\nconst GUEST_PAGES: &[(&[&str], &str, Option<&str>)] = &[");
    let mut any = false;
    for r in crate::flash::guest_pages(app) {
        any = true;
        let _ = write!(
            s,
            "\n    (&[{}], {}, {}),",
            strings(&r.methods),
            lit(&r.uri),
            option(r.domain.as_deref())
        );
    }
    if any {
        s.push('\n');
    }
    s.push_str("];\n");
    s.push_str("\n/// The `web` routes that run `auth`, `guest` or `verified`: they ask who is logged in.\nconst USER_PAGES: &[(&[&str], &str, Option<&str>)] = &[");
    let mut any = false;
    for r in crate::flash::user_pages(app) {
        any = true;
        let _ = write!(
            s,
            "\n    (&[{}], {}, {}),",
            strings(&r.methods),
            lit(&r.uri),
            option(r.domain.as_deref())
        );
    }
    if any {
        s.push('\n');
    }
    let always = app.bridge.session_user.as_ref();
    let _ = writeln!(
        s,
        "];\n\n/// Every page asks who is logged in: the `web` group runs `AuthenticateSession`.\nconst ALWAYS_ASKS: bool = {};",
        always.is_some_and(|user| user.checks_password)
    );
    let _ = writeln!(
        s,
        "\n/// A handler's redirect may go back, or to the page a guest was sent to the login from.\nconst GOES_BACK: bool = {};\nconst PULLS_INTENDED: bool = {};",
        app.redirect_session, app.pulls_intended
    );
    let history = crate::flash::needs_form_history(app);
    let _ = writeln!(s, "\nconst KEEP_FORM_HISTORY: bool = {history};");
    let never: Vec<String> = crate::ir::DONT_FLASH
        .iter()
        .map(|name| (*name).to_owned())
        .chain(app.http.dont_flash.iter().cloned())
        .collect();
    let _ = writeln!(
        s,
        "\n/// The input a refused form never keeps, Laravel's own and the app's (`dontFlash()`).\nconst DONT_FLASH: &[&str] = &[{}];",
        strings(&never)
    );
    let written: Vec<String> = app
        .bridge
        .session_keys
        .iter()
        .map(|(k, _)| k.clone())
        .collect();
    let _ = writeln!(
        s,
        "\n/// The keys this app may write in PHP's session, put and flashed. A touch that holds the session\n/// names them: PHP refuses one its configuration doesn't list before the action, not after it.\nconst SESSION_KEYS: &[&str] = &[{}];\nconst FLASHED_KEYS: &[&str] = &[{}];",
        strings(&written),
        strings(&app.bridge.session_flash)
    );
    s
}

/// `src/http/rules.rs` with what it tells `src/php_session.rs`, in an app that has it.
pub fn first_refusal(app: &App, rules: &str) -> String {
    let told = |refused: bool| {
        if php_session_used(app) {
            format!(
                "            crate::php_session::FirstRefusal::validated(request, {refused}, &data);\n"
            )
        } else {
            String::new()
        }
    };
    let rules = if php_session_used(app) {
        // PHP's session takes the input and the messages as PHP leaves them.
        rules.replace(
            "if !request.expects_json() && ",
            "if !request.expects_json() && !crate::php_session::holds(request) && ",
        )
    } else {
        rules.to_owned()
    };
    rules
        .replace("            // cognate: passed\n", &told(false))
        .replace("            // cognate: refused\n", &told(true))
}

/// `cognate/cognate-diff.toml` about the app's own session cookie: an `[[ignore]]` when the app sends PHP's
/// session cookie too, else the name it is compared under.
pub fn diff_ignore(app: &App) -> String {
    let cookie = app.own_session_cookie(RUST_SESSION_COOKIE);
    if !php_session_used(app) {
        return if app.routes.web.is_empty() {
            String::new()
        } else {
            format!(
                "# The app's own session cookie, compared as PHP's (SESSION_COOKIE in .env.example).\ncandidate_session_cookie = \"{cookie}\"\n"
            )
        };
    }
    format!(
        "\n# The generated app's own framework session (laravel-rust's StartSession, SESSION_COOKIE in\n# .env.example) is kept apart from PHP's by design, and PHP never sends its cookie. PHP's\n# session cookie and XSRF-TOKEN, which src/php_session.rs sends on every web response, are\n# compared, through the three named cookie rules only (cookie-attr-case, cookie-attr-order,\n# cookie-clock: docs/diff.md). If you change SESSION_COOKIE, change the path below with it.\n[[ignore]]\npaths = [\"cookie/{cookie}\"]\nreason = \"the generated app's own framework session, kept apart from PHP's by design (cognate/report.json known_differences)\"\n"
    )
}

/// The report's known differences: the app's own session cookie, when it is ignored.
pub fn known_differences(app: &App) -> Vec<KnownDifference> {
    if !php_session_used(app) {
        return Vec::new();
    }
    let cookie = app.own_session_cookie(RUST_SESSION_COOKIE);
    vec![
        KnownDifference {
            what: format!("an extra Set-Cookie {cookie} that PHP doesn't send"),
            path: format!("cookie/{cookie}"),
            diff: "ignored".to_owned(),
            why: "the target's own framework session (laravel-rust's StartSession), kept apart from PHP's session by design; PHP's session cookie and XSRF-TOKEN are sent (src/php_session.rs) and compared, through the named cookie rules only".to_owned(),
        },
        KnownDifference {
            what: "every Set-Cookie spells its attribute names and SameSite's value in another case, and orders its attributes another way: `SameSite=Lax; Path=/; Max-Age=7200; Expires=...` where PHP writes `expires=...; Max-Age=7200; path=/; samesite=lax`".to_owned(),
            path: "cookie/*".to_owned(),
            diff: "normalised: cookie-attr-case, cookie-attr-order".to_owned(),
            why: "laravel-rust's EncryptCookies parses each Set-Cookie and writes it again through the cookie crate (laravel-rust-http 0.1.5 src/cookie/mod.rs:115-151: parse_set_cookie at :124, set_value at :141, to_header at :143; laravel-rust-core 0.1.5 src/cookie/mod.rs:49-51; the order is cookie 0.18.3 src/lib.rs:1198-1236). Browsers read both the same (RFC 6265bis 5.6, 5.6.7); `cargo cognate diff` compares them under the named rules cookie-attr-case and cookie-attr-order and prints how many headers each changed".to_owned(),
        },
    ]
}

/// The `cognate` dependency line, when the app reaches PHP through the bridge.
pub fn dependency(app: &App) -> String {
    if !app.bridge.is_used() {
        return String::new();
    }
    let source = match &app.cognate {
        CognateDep::Release => concat!("version = \"=", env!("CARGO_PKG_VERSION"), "\"").to_owned(),
        CognateDep::Path(path) => format!("path = {}", lit(path)),
    };
    // `context_connection` (a tenant's PostgreSQL schema or MySQL database) is behind the feature
    // of its driver.
    let features = match (app.bridge.tenant, app.driver) {
        (false, _) => "\"laravel\"",
        (true, crate::ir::Driver::MySql) => "\"laravel\", \"mysql\"",
        (true, _) => "\"laravel\", \"postgres\"",
    };
    format!(
        "# The bridge to the PHP app (docs/bridge.md): forwarded routes, calls, contexts.\ncognate = {{ {source}, features = [{features}] }}\n"
    )
}

/// `.env.example`, with the bridge's variables when it is used.
pub fn env_example(app: &App) -> String {
    let mut s = include_str!("../../templates/laravel-rust/env.example").to_owned();
    if app.driver == crate::ir::Driver::MySql {
        s.push_str("DB_CONNECTION=mysql\nDB_HOST=127.0.0.1\nDB_PORT=3306\nDB_DATABASE=\nDB_USERNAME=root\nDB_PASSWORD=\n");
    }
    if app.bridge.is_used() {
        let prefixes: Vec<String> = app
            .bridge
            .forward
            .iter()
            .map(crate::bridge_php::written_prefix)
            .collect();
        s.push_str("# The PHP app, for the bridge: a Unix socket (unix:///run/php/app.sock) or loopback HTTP.\n");
        s.push_str("COGNATE_BRIDGE_URL=http://127.0.0.1:8000\n");
        s.push_str("# The routes a package owns (http_forward). src/bridge.rs already forwards these; the PHP\n");
        s.push_str("# app's cognate-bridge.forward.prefixes must list them too (cognate/php/cognate-bridge.php).\n");
        let _ = writeln!(s, "COGNATE_BRIDGE_FORWARD={}", prefixes.join(","));
        if app.bridge.tenant && app.driver == crate::ir::Driver::MySql {
            s.push_str("# tenant_context: a tenant's queries run on the connection the PHP app's tenancy uses as its\n# template (`mysql`), in the tenant's own database. DB_USERNAME needs access to each of them.\n");
        } else if app.bridge.tenant {
            s.push_str("# tenant_context: a tenant's queries run on the connection the PHP app's tenancy uses as its\n# template (`pgsql` for stancl/tenancy's PostgreSQL schemas), with the tenant's schema. Name\n# the Rust app's default connection the same way.\nDB_CONNECTION=pgsql\n");
        }
    }
    s
}

/// The checks of `asks()`, by the name of the function: each stops for a value the route's code
/// would stop at.
const PROBES: &[(&str, &str)] = &[
    (
        "case",
        r#"
/// Text of one of the enum's cases, or null.
fn case<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> laravel::Result<()> {
    match value {
        serde_json::Value::Null => Ok(()),
        serde_json::Value::String(text) => crate::php::enum_from_text::<T>(text).map(|_| ()),
        _ => Err(crate::php::not_translated("a value of another type than the enum's text")),
    }
}
"#,
    ),
    (
        "password",
        r#"
/// A password the code can hash: text of at most 72 bytes, or a whole number.
fn password(value: serde_json::Value) -> laravel::Result<()> {
    if value.is_null() {
        return Err(crate::php::not_translated("a password that isn't text"));
    }
    crate::php::only_stops(crate::php::password_fits(value))
}
"#,
    ),
    (
        "hashed",
        r#"
/// Text for a column with the `hashed` cast, or null.
fn hashed(value: serde_json::Value) -> laravel::Result<()> {
    match value {
        serde_json::Value::Null => Ok(()),
        serde_json::Value::String(text) => crate::php::only_stops(crate::php::hashed_fits(text)),
        _ => Err(crate::php::not_translated("a value of another type than the column's text")),
    }
}
"#,
    ),
    (
        "whole",
        r#"
/// Text that spells a whole number the plain way, or null.
fn whole(value: serde_json::Value) -> laravel::Result<()> {
    match value {
        serde_json::Value::Null => Ok(()),
        serde_json::Value::String(text) => crate::php::int_from_text(text).map(|_| ()),
        _ => Err(crate::php::not_translated("a value of another type than the text the code reads")),
    }
}
"#,
    ),
    (
        "tiny",
        r#"
/// Text compared with SQLite's one-byte integer, or null.
fn tiny(value: serde_json::Value) -> laravel::Result<()> {
    match value {
        serde_json::Value::Null => Ok(()),
        serde_json::Value::String(text) => crate::php::text_int_key(text).map(|_| ()),
        _ => Err(crate::php::not_translated("a value of another type than the text the code reads")),
    }
}
"#,
    ),
    (
        "single",
        r#"
/// A value compared with a text key: no list, of which PHP looks up each.
fn single(value: serde_json::Value) -> laravel::Result<()> {
    if value.is_array() || value.is_object() {
        return Err(crate::php::not_translated("a list where one key is expected"));
    }
    Ok(())
}
"#,
    ),
    (
        "login",
        r#"
/// The email or the password of a login: text, or a whole number.
fn login(value: serde_json::Value) -> laravel::Result<()> {
    if value.is_string() || value.is_i64() {
        return Ok(());
    }
    Err(crate::php::not_translated("a login with an email or a password that isn't text"))
}
"#,
    ),
    (
        "edges",
        r#"
/// Text whose blanks go the same way on every PHP version of the app.
fn edges(value: serde_json::Value) -> laravel::Result<()> {
    match value {
        serde_json::Value::String(text) => crate::php::trim(&text).map(|_| ()),
        _ => Ok(()),
    }
}
"#,
    ),
];

/// A check of the look at a request for the route `id`.
fn probe(id: &str, probe: &Probe) -> String {
    let value = match &probe.of {
        Source::Valid(key) => format!("valid.value({})?", lit(key)),
        Source::Input(key) => format!(
            "crate::http::middleware::input_value(request, {}).await?.unwrap_or_default()",
            lit(key)
        ),
        Source::Query(key) => format!(
            "crate::http::middleware::query_text(request, {})?.map_or(serde_json::Value::Null, serde_json::Value::String)",
            lit(key)
        ),
        Source::Route(name) => format!(
            "FRONT.parameter({}, request, {}).map_or(serde_json::Value::Null, serde_json::Value::String)",
            lit(id),
            lit(name)
        ),
    };
    let call = match &probe.check {
        Check::Case(name) => format!("case::<crate::models::{name}>({value})?"),
        Check::Ids => format!("crate::php::only_stops(crate::php::ids_fit({value}))?"),
        Check::Password => format!("password({value})?"),
        Check::Hashed => format!("hashed({value})?"),
        Check::Whole => format!("whole({value})?"),
        Check::Single => format!("single({value})?"),
        Check::Login => format!("login({value})?"),
        Check::Integer => {
            format!("crate::php::only_stops(crate::php::json_int({value}))?")
        }
        Check::Edges => format!("edges({value})?"),
        Check::Key(8, _) => format!("tiny({value})?"),
        Check::Key(bits, op) => format!(
            "crate::php::only_stops(crate::php::int_key({value}, {bits}, {}.to_owned()))?",
            lit(op)
        ),
    };
    format!("{}{call};\n", " ".repeat(if probe.valid { 16 } else { 12 }))
}

/// `asks()` of `src/php_routes.rs`: the reads of the input each route's code does.
fn asks(app: &App) -> String {
    let mut arms = String::new();
    for (id, asks) in &app.bridge.asks {
        let mut reads = String::new();
        for key in &asks.queries {
            let _ = writeln!(
                reads,
                "            crate::http::middleware::query_text(request, {})?;",
                lit(key)
            );
        }
        for key in &asks.texts {
            let _ = writeln!(
                reads,
                "            crate::http::middleware::input_text(request, {}).await?;",
                lit(key)
            );
        }
        for key in &asks.values {
            let _ = writeln!(
                reads,
                "            crate::http::middleware::input_value(request, {}).await?;",
                lit(key)
            );
        }
        if asks.all {
            reads.push_str("            crate::http::php_input::all(request).await?;\n");
        }
        for (size, query) in &asks.pages {
            let size = match size {
                Size::Fixed(size) => size.to_string(),
                Size::Sent { key, default } => {
                    let _ = writeln!(
                        reads,
                        "            let size = crate::http::middleware::input_value(request, {}).await?;\n            let size = crate::php::input_integer(size, {default})?;",
                        lit(key)
                    );
                    "size".to_owned()
                }
            };
            let _ = writeln!(
                reads,
                "            crate::http::page::state(request, 0, {size}, 0, {query}, String::new(), String::new()).await?;"
            );
        }
        let probes = |valid: bool| -> String {
            asks.probes
                .iter()
                .filter(|p| p.valid == valid)
                .map(|p| probe(id, p))
                .collect()
        };
        reads.push_str(&probes(false));
        if let Some(asked) = &asks.validated {
            let judge = format!(
                "crate::http::rules::judge::<crate::http::inputs::{}::{}>(request, {}).await?",
                asked.module, asked.name, asked.ignored
            );
            let fields: Vec<String> = asked
                .reads
                .iter()
                .filter_map(|r| {
                    let reader = super::laravel_rust::input_reader(&r.ty, r.read)?;
                    let (key, get) = (lit(&r.key), if r.or_null { "value" } else { "index" });
                    Some(format!(
                        "                crate::php::only_stops(valid.{get}({key}).and_then(|v| crate::http::rules::{reader}({key}, v)))?;\n"
                    ))
                })
                .collect();
            let fields = fields.concat() + &probes(true);
            if fields.is_empty() {
                let _ = writeln!(reads, "            {judge};");
            } else {
                let name = if fields.contains("valid.") {
                    "valid"
                } else {
                    "_"
                };
                let _ = writeln!(
                    reads,
                    "            if let Some({name}) = {judge} {{\n{fields}            }}"
                );
            }
        }
        if !reads.is_empty() {
            let _ = writeln!(arms, "        {} => {{\n{reads}        }}", lit(id));
        }
    }
    let mut s = "\n/// Reads of the input what the code of the route `id` reads, and stops where that stops.\n"
        .to_owned();
    if arms.is_empty() {
        s.push_str("async fn asks(_id: &str, request: &mut Request) -> laravel::Result<()> {\n    crate::http::php_input::judge(request).await\n}\n");
    } else {
        let _ = write!(
            s,
            "async fn asks(id: &str, request: &mut Request) -> laravel::Result<()> {{\n    crate::http::php_input::judge(request).await?;\n    match id {{\n{arms}        _ => {{}}\n    }}\n    Ok(())\n}}\n"
        );
    }
    for (name, code) in PROBES {
        if arms.contains(&format!(" {name}(")) || arms.contains(&format!(" {name}::<")) {
            s.push_str(code);
        }
    }
    s
}

/// `src/php_routes.rs`: the routes left to PHP, and the two steps that send their requests there.
pub fn php_routes(app: &App) -> String {
    let list = |items: &[String]| {
        let items: Vec<String> = items.iter().map(|i| lit(i)).collect();
        items.join(", ")
    };
    let maybe = |text: &Option<String>| match text {
        Some(text) => format!("Some({})", lit(text)),
        None => "None".to_owned(),
    };
    let mut s = format!(
        "{HEADER}\n{}",
        include_str!("../../templates/laravel-rust/php_routes.rs")
    );
    if app.bridge.looks() {
        s = s
            .replace(
                "use cognate::{ForwardRoute, FrontRoute, FrontRoutes};",
                "use cognate::protocol::{\n    AUDIENCE_RUST, HEADER_COGNATE_DIRECTIVE, HEADER_COGNATE_DIRECTIVE_SIGNATURE, HEADER_COGNATE_NONCE,\n    HEADER_COGNATE_REPLAYABLE, HEADER_COGNATE_ROUTE, SigningKey, input_reroute_directive, route_header,\n};\nuse cognate::{ForwardRoute, FrontRoute, FrontRoutes, OwnRoute};",
            )
            .replace(
                "use laravel::http::{Next, Request, Response, middleware};",
                "use laravel::axum::http::HeaderName;\nuse laravel::http::{HeaderValue, Next, Request, Response, middleware};",
            )
            .replace(
                "    if !connected() {\n",
                "    if behind_connector() {\n        return Ok(next.run(named(request)).await);\n    }\n    if !connected() {\n",
            )
            .replace(
                "    let bridge = laravel::container::resolve",
                "    if behind_connector() {\n        return reroute(&request).map(crate::route_check::answered_by_php);\n    }\n    let bridge = laravel::container::resolve",
            )
            .replace(
                "    let Some(route) = request.extension::<ForwardRoute>()",
                "    let request = look(request).await?;\n    let Some(route) = request.extension::<ForwardRoute>()",
            );
        s.push_str(include_str!(
            "../../templates/laravel-rust/php_routes_look.rs"
        ));
        s.push_str(&asks(app));
    }
    if app.bridge.leaves_routes && app.bridge.looks() {
        for (at, with) in [
            (
                "    let Some(route) = request.extension::<ForwardRoute>().cloned() else {\n        return Ok(next.run(request).await);\n    };\n",
                "    let request = match answer(request, next).await {\n        ControlFlow::Break(response) => return Ok(response),\n        ControlFlow::Continue(request) => request,\n    };\n    let Some(route) = request.extension::<ForwardRoute>().cloned() else {\n        return Err(laravel::abort(500));\n    };\n    crate::php::answered_by_php();\n",
            ),
            (
                "use std::sync::LazyLock;\n",
                "use std::ops::ControlFlow;\nuse std::sync::LazyLock;\n",
            ),
            (
                "    let copy = match body {\n",
                "    let kept = body.clone().map(|body| Kept(parts.clone(), body));\n    let copy = match body {\n",
            ),
            (
                "        parts.extensions.insert(ForwardRoute::Named(id.to_owned()));\n    }\n",
                "        parts.extensions.insert(ForwardRoute::Named(id.to_owned()));\n    } else if let Some(kept) = kept {\n        parts.extensions.insert(kept);\n    }\n",
            ),
        ] {
            s = super::marks::swap(&s, at, with);
        }
        s.push_str(include_str!(
            "../../templates/laravel-rust/php_routes_again.rs"
        ));
        s.push_str("\n/// The routes whose code looks at no date it reads after an effect (`crate::php_touched::date_untaken`).\nconst DATES_UNTAKEN: &[&str] = &[\n");
        for id in &app.bridge.stored.dates_untaken {
            let _ = writeln!(s, "    {},", lit(id));
        }
        s.push_str("];\n\n/// The routes that read JSON before an effect and may use it after (`crate::php_touched::json_first`),\n/// with its columns.\nconst JSON_FIRST: &[(&str, &[&str])] = &[\n");
        for (id, columns) in &app.bridge.stored.json_first {
            // A row here names its columns, not their tables.
            let names = columns.iter().map(|c| c.rsplit('.').next().unwrap_or(c));
            let names: std::collections::BTreeSet<String> = names.map(lit).collect();
            let names: Vec<String> = names.into_iter().collect();
            let _ = writeln!(s, "    ({}, &[{}]),", lit(id), names.join(", "));
        }
        s.push_str("];\n");
    }
    let versioned: Vec<&str> = app
        .bridge
        .routes
        .iter()
        .filter(|r| r.of_version)
        .map(|r| r.id.as_str())
        .collect();
    if let Some(version) = app.bridge.php.as_deref().filter(|_| !versioned.is_empty()) {
        for (at, with) in [
            ("    if stops {\n", "    if stops || unproven(id).await {\n"),
            (
                "        return Ok(next.run(named(request)).await);\n",
                "        let request = named(request);\n        refuse_unproven(&request).await?;\n        return Ok(next.run(request).await);\n",
            ),
        ] {
            assert_eq!(s.matches(at).count(), 1, "src/php_routes.rs: {at}");
            s = s.replace(at, with);
        }
        s.push_str(include_str!(
            "../../templates/laravel-rust/php_routes_version.rs"
        ));
        let _ = writeln!(
            s,
            "\n/// The PHP version the app was generated for (`--php`).\nstatic PHP: cognate::PhpVersion = cognate::PhpVersion::new({});\n\n/// The routes whose code does what that version does where PHP's versions differ.\nconst OF_VERSION: &[&str] = &[",
            lit(version)
        );
        for id in versioned {
            let _ = writeln!(s, "    {},", lit(id));
        }
        s.push_str("];\n");
    }
    s.push_str("\n/// The IDs of the routes PHP may get requests of: the ones left to it");
    s.push_str(if app.bridge.looks() {
        ",\n/// then the app's own that [`look`] looks at.\n"
    } else {
        ".\n"
    });
    s.push_str("pub const LEFT: &[&str] = &[\n");
    for id in crate::php_routes::listed(&app.bridge.routes).0 {
        let _ = writeln!(s, "    {},", lit(id));
    }
    for r in app.bridge.routes.iter().filter(|r| r.looked_at) {
        let _ = writeln!(s, "    {},", lit(&r.id));
    }
    s.push_str("];\n\n/// Every route of the PHP app, in the order its router tries them.\nconst ROUTES: &[FrontRoute] = &[\n");
    for r in &app.bridge.routes {
        let _ = writeln!(
            s,
            "    FrontRoute {{ id: {}, methods: &[{}], scheme: {}, regex: {}, host_regex: {}, approx: {}, php: {}, looked_at: {} }},",
            lit(&r.id),
            list(&r.methods),
            maybe(&r.scheme),
            lit(&r.regex),
            maybe(&r.host_regex),
            r.approx,
            r.php,
            r.looked_at
        );
    }
    s.push_str("];\n");
    s
}

/// `src/bridge.rs`: the bridge provider and the forwarded routes.
pub fn module(app: &App) -> String {
    let mut s = format!(
        "{HEADER}\n//! The bridge to the PHP app (docs/bridge.md). The packages below have no Rust counterpart:\n//! they keep running in the PHP app, and their routes are forwarded to it whole (`http_forward`).\n\n"
    );
    s.push_str(
        "/// The path prefixes forwarded to PHP, from `route:list`: each holds only package routes.\n",
    );
    s.push_str("pub const FORWARD: &[&str] = &[\n");
    for f in &app.bridge.forward {
        let packages: Vec<String> = f.packages.iter().map(|p| format!("`{p}`")).collect();
        let _ = writeln!(
            s,
            "    // {} route{} of {}",
            f.routes,
            if f.routes == 1 { "" } else { "s" },
            packages.join(", ")
        );
        let _ = writeln!(s, "    {},", lit(&crate::bridge_php::written_prefix(f)));
    }
    s.push_str("];\n\n");
    s.push_str("/// The bridge's service provider (`Inject<dyn PhpBridge>`, `PhpUser`, the boot check of the PHP\n/// side), with the forwarded prefixes allowed on top of `COGNATE_BRIDGE_FORWARD`.\npub fn provider() -> cognate::PhpBridgeServiceProvider {\n    cognate::PhpBridgeServiceProvider::new().forwarding(FORWARD)// cognate: routes\n}\n\n/// [`FORWARD`] as the running app has it: `{livewire}` is Livewire's endpoint prefix for this\n/// app's `APP_KEY` (`cognate::forward_prefix`; the provider's allow list expands it the same way).\npub fn forward() -> Vec<String> {\n    FORWARD.iter().map(|p| cognate::forward_prefix(p)).collect()\n}\n\n");
    let routes = if app.bridge.routes.is_empty() {
        ""
    } else if app.bridge.is_needed() {
        ".forwarding_routes(crate::php_routes::LEFT)"
    } else {
        ".forwarding_routes(crate::php_routes::LEFT).optional()"
    };
    let policy = if app.bridge.forward_policy.is_some() {
        ".forward_policy(include_str!(\"../cognate/forward-guard.json\"))"
    } else {
        ""
    };
    s = s.replace("// cognate: routes", &format!("{policy}{routes}"));
    let api = lit(app.routes.api_prefix.as_deref().unwrap_or("/api"));
    let _ = writeln!(
        s,
        "/// Register before the application's route files. A local fallback at the same prefix\n/// takes priority. Forward outside the web and API middleware groups to keep the original\n/// cookies and request body intact.\npub fn routes(route: &mut laravel::routing::Router) {{\n    cognate::forward::forward_routes_with_api_prefix(route, &forward(), {api});\n}}"
    );
    if app.bridge.tenant {
        s.push_str(TENANT);
    }
    if app.bridge.queue_tenant {
        s.push_str(QUEUE_TENANT);
    }
    if !app.bridge.adapters.is_empty() {
        s.push_str(ADAPTER_CALL);
    }
    if app.bridge.session_writes {
        s.push_str(&session_write(php_session_used(app)));
    }
    if app.bridge.end_tenant {
        s.push_str(END_TENANT);
    }
    if !app.bridge.guards.is_empty() {
        s.push_str(PHP_GUARD);
        s.push_str(GUARD_USER);
        if app.request_context {
            s.push_str(GUARD_USER_IN_FUNCTION);
        }
    }
    s
}

/// [`SESSION_WRITE`]; where the `web` routes keep PHP's session, the request's one save takes them.
fn session_write(web: bool) -> String {
    let mut s = SESSION_WRITE.to_owned();
    for (mark, code) in [
        (
            "    // cognate: closing field\n",
            "    /// Where a `web` request that holds PHP's session takes them.\n    closing: Option<crate::php_session::Closing>,\n",
        ),
        (
            "            // cognate: closing new\n",
            "            closing: request.extension::<crate::php_session::Closing>().cloned(),\n",
        ),
        (
            "        // cognate: closing take\n",
            "        let ops = match &self.closing {\n            Some(closing) => closing.take(ops),\n            None => Some(ops),\n        };\n        let Some(ops) = ops else {\n            // Saved once, after the action (src/php_session.rs).\n            return outcome;\n        };\n",
        ),
        (
            "            // cognate: closing none\n",
            "            closing: None,\n",
        ),
    ] {
        s = s.replace(mark, if web { code } else { "" });
    }
    s
}

/// `session_write` (docs/bridge.md): a handler's writes to the PHP app's session.
const SESSION_WRITE: &str = r#"
/// A handler's writes to the PHP app's session (`session_write`, docs/bridge.md), queued in PHP's
/// order while the handler runs and sent once with its outcome (`POST /_cognate-bridge/session/write`),
/// as PHP's `StartSession` saves the session once after the action, whatever the action returned
/// or threw. The browser's cookies name the session (never an ID of the Rust app's choosing);
/// the PHP side writes only the keys `cognate-bridge.session.keys` lists.
pub struct SessionWrites {
    // cognate: closing field
    cookies: String,
    visitor: Option<cognate::SessionVisitor>,
    ops: std::sync::Mutex<Vec<serde_json::Value>>,
}

impl SessionWrites {
    pub fn new(request: &laravel::http::Request) -> Self {
        let cookies = request
            .headers()
            .get_all(laravel::axum::http::header::COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .collect::<Vec<_>>()
            .join("; ");
        Self {
            // cognate: closing new
            cookies,
            visitor: Some(cognate::SessionVisitor::from_request(request)),
            ops: std::sync::Mutex::new(Vec::new()),
        }
    }

    /// One write (`put`, `forget`, `regenerate`, `migrate`), in PHP's order.
    pub fn push(&self, op: serde_json::Value) {
        self.ops
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(op);
    }

    /// Sends the writes, then gives the handler's outcome. When PHP's session got another ID
    /// (`regenerate()`, `migrate()`, or a new session to hold a `put`), its cookie goes onto the
    /// response, where the `web` group's `EncryptCookies` encrypts it as PHP's would (the same
    /// `APP_KEY`, docs/compat.md). An outcome that is an error can't carry it: the session is
    /// written, and the browser keeps the cookie it had.
    pub async fn finish(
        self,
        outcome: laravel::Result<laravel::http::Response>,
    ) -> laravel::Result<laravel::http::Response> {
        let ops = self
            .ops
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if ops.is_empty() {
            return outcome;
        }
        crate::php::check_json_gap()?;
        // cognate: closing take
        let bridge = laravel::container::resolve::<dyn cognate::PhpBridge>().await?;
        let written = bridge
            .session_write_from(&self.cookies, serde_json::Value::Array(ops), self.visitor)
            .await?;
        let mut response = outcome?;
        if let Some(cookie) = written.cookie {
            response
                .headers_mut()
                .append(laravel::axum::http::header::SET_COOKIE, cookie.header_value()?);
        }
        Ok(response)
    }
}

#[cfg(test)]
#[tokio::test]
async fn a_non_finite_value_stops_deferred_session_writes_even_on_error() {
    let result = crate::php::json_request(async {
        let pending = SessionWrites {
            // cognate: closing none
            cookies: String::new(),
            visitor: None,
            ops: std::sync::Mutex::new(Vec::new()),
        };
        let value = crate::php::json_leaf(f64::INFINITY).unwrap();
        pending.push(serde_json::json!({"op": "put", "value": value}));
        let outcome = Err(laravel::abort_with(500, "other error".to_owned()));
        let Err(error) = pending.finish(outcome).await else {
            panic!("the pending session write was accepted");
        };
        crate::errors::guard_tests::assert_guard("before session_write", &error);
        assert_eq!(
            crate::errors::Exception::caught(&error, &[]).message,
            crate::php::FLOAT_JSON_GAP
        );
    })
    .await;
    crate::errors::guard_tests::assert_guard("session outcome", &result.unwrap_err());
}

/// A handler's body, run before its session writes are sent ([`SessionWrites::finish`]).
pub async fn session_scope<F>(future: F) -> laravel::Result<laravel::http::Response>
where
    F: std::future::Future<Output = laravel::Result<laravel::http::Response>>,
{
    future.await
}
"#;

/// stancl's `tenancy()->end()`.
const END_TENANT: &str = r#"
/// stancl/tenancy's `tenancy()->end()`: stancl returns at once when no tenant is initialized
/// (after its `EndingTenancy` event, which the app doesn't listen to). Inside a tenant, the rest
/// of the request would have to leave the tenant's connection, which the scopes that hold it
/// can't: the request fails closed there (501).
pub fn end_tenant(location: &str) -> laravel::Result<()> {
    if cognate::current_context("tenant").is_some() {
        return Err(crate::php::not_translated(format!(
            "tenancy()->end() inside a tenant isn't translated ({location})"
        )));
    }
    Ok(())
}
"#;

/// `Auth::guard('name')->user()`: the user, with its provider model's class.
const GUARD_USER: &str = r#"
/// A user of one of the PHP app's session guards (`Auth::guard($guard)->user()`): the class of
/// the guard's provider model and what the bridge reports (`POST /_cognate-bridge/auth/user`: the key and
/// the attributes `cognate-bridge.auth.attributes` lists, never the model's `$hidden` ones).
#[derive(Debug, Clone)]
pub struct GuardUser {
    pub class: &'static str,
    pub data: cognate::PhpUserData,
}

impl GuardUser {
    /// `$user->getAttribute($name)`: `null` when the model has no such attribute.
    pub fn attribute(&self, name: &str) -> serde_json::Value {
        self.data
            .attributes
            .get(name)
            .cloned()
            .unwrap_or(serde_json::Value::Null)
    }
}
"#;

/// `Auth::guard('name')->user()` in a translated function: the cookies of the request it runs in.
const GUARD_USER_IN_FUNCTION: &str = r#"
/// `Auth::guard($guard)->user()` in one of the app's translated functions: the browser's cookies
/// come from the request the function runs in (`crate::request_context`); outside a request (a
/// queued job, a command) there are none, and no user, as PHP's console has no session.
pub async fn guard_user(
    guard: &str,
    class: &'static str,
) -> laravel::Result<Option<GuardUser>> {
    let cookies = crate::request_context::cookies();
    if cookies.is_empty() {
        return Ok(None);
    }
    crate::php::check_json_gap()?;
    let bridge = laravel::container::resolve::<dyn cognate::PhpBridge>().await?;
    Ok(bridge
        .user_on_guard(&cookies, guard)
        .await?
        .map(|data| GuardUser { class, data }))
}
"#;

/// `Auth::guard('name')` on a session guard only the PHP app logs users in to.
const PHP_GUARD: &str = r#"
/// `Auth::guard($guard)`'s user, for a session guard only the PHP app logs users in to
/// (laravel-rust has one session guard per app): the bridge asks the PHP app with the browser's
/// cookies, as `cognate::PhpUser` does for the default guard (`POST /_cognate-bridge/auth/user` with the
/// guard, which `cognate-bridge.auth.guards` must list). `None` for a guest; no call is made
/// without a session or remember-me cookie. In a differential-test replay that acts as a user on
/// this guard (`src/replay.rs` put a `cognate::ReplayActAs` on the request), PHP's replay shim
/// answers with that user instead.
pub async fn php_user_on(
    request: &laravel::http::Request,
    guard: &str,
) -> laravel::Result<Option<cognate::PhpUserData>> {
    let cookies = request
        .headers()
        .get_all(laravel::axum::http::header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .collect::<Vec<_>>()
        .join("; ");
    if let Some(replay) = request
        .extension::<cognate::ReplayActAs>()
        .filter(|replay| replay.guard() == guard)
    {
        crate::php::check_json_gap()?;
        let bridge = laravel::container::resolve::<dyn cognate::PhpBridge>().await?;
        return Ok(bridge
            .user_on_guard_replayed(&cookies, guard, replay)
            .await?);
    }
    if cookies.is_empty() {
        return Ok(None);
    }
    crate::php::check_json_gap()?;
    let bridge = laravel::container::resolve::<dyn cognate::PhpBridge>().await?;
    Ok(bridge.user_on_guard(&cookies, guard).await?)
}
"#;

/// `adapter_call` (docs/bridge.md): a package call in a handler goes to a generated adapter.
const ADAPTER_CALL: &str = r#"
/// `adapter_call`: calls `service.method` of an adapter the PHP app exposes, generated from
/// `cognate/bridge-adapters.json` (`cargo cognate bridge adapters`), with named arguments. Inside a
/// tenant (`in_tenant`) the call runs in it. It runs as a guest: the generator wires only calls
/// from handlers whose routes have no session.
pub async fn call(
    service: &str,
    method: &str,
    args: serde_json::Value,
) -> laravel::Result<serde_json::Value> {
    crate::php::check_json_gap()?;
    let bridge = laravel::container::resolve::<dyn cognate::PhpBridge>().await?;
    Ok(bridge.call(service, method, args).await?)
}
"#;

/// `cognate/bridge-adapters.json` (`cognate.bridge-adapters/1`): the package calls the handlers
/// make, for `cargo cognate bridge adapters`.
pub fn adapter_manifest(app: &App) -> Option<String> {
    crate::body::adapters::manifest_text(&app.bridge.adapters)
}

/// `tenant_context` (docs/bridge.md): what `tenancy()->initialize($tenant)` becomes.
const TENANT: &str = r#"
/// `tenancy()->initialize($tenant)` (stancl/tenancy): the PHP app resolves the tenant by its key
/// (`cognate-bridge.contexts.tenant`, the `StanclTenancy` initializer) and says where its data is;
/// the Rust app's own queries for it run on a connection to that schema or database, which
/// `cognate::context_connection` registers once.
///
/// Returns the context (later bridge calls run in it with `bridge.in_context(..)`) and the
/// connection's name.
pub async fn tenant(key: &str) -> laravel::Result<(cognate::PhpContext, String)> {
    crate::php::check_json_gap()?;
    let bridge = laravel::container::resolve::<dyn cognate::PhpBridge>().await?;
    let Some(context) = bridge.resolve_context("tenant", "id", key).await? else {
        return Err(laravel::abort_with(
            500,
            format!("the PHP app doesn't know the tenant `{key}`"),
        ));
    };
    let Some(base) = context.get::<String>("connection") else {
        return Err(laravel::abort_with(
            500,
            "the PHP app's tenant context names no connection",
        ));
    };
    let connection = cognate::context_connection(&context, &base)?;
    Ok((context, connection))
}

/// `$tenant->run(fn)` (stancl/tenancy's `TenantRun::run`): `future` runs in the tenant `key`, its
/// queries on the tenant's connection and later bridge calls in its context, and its value comes
/// back; afterwards the tenant before it (or none) is current again, as `run()` restores it. A
/// tenant the callback initializes ends with it too: `keep_tenant` holds it here, so neither a
/// caller nor a middleware around `$next` goes on in it.
pub fn run_in<T, F>(key: &str, future: F) -> impl std::future::Future<Output = laravel::Result<T>>
where
    F: std::future::Future<Output = laravel::Result<T>>,
{
    run_scope(tenant(key), future)
}

/// Box the callback before the first await. Otherwise every enclosing future, from tenant
/// resolution to the HTTP handler, carries the entire callback across its suspension points.
fn run_scope<T, F>(
    resolve: impl std::future::Future<Output = laravel::Result<(cognate::PhpContext, String)>>,
    future: F,
) -> impl std::future::Future<Output = laravel::Result<T>>
where
    F: std::future::Future<Output = laravel::Result<T>>,
{
    let callback = Box::pin(future);
    async move {
        let (context, connection) = resolve.await?;
        let scoped = cognate::with_context(
            context,
            cognate::using_context_connection(connection, callback),
        );
        let (out, _) = keep_tenant(scoped).await;
        out
    }
}

#[cfg(test)]
mod run_scope_tests {
    #[test]
    fn a_route_can_run_large_tenant_callbacks_on_a_small_stack() {
        async fn action() -> laravel::Result<usize> {
            let buffer = [7u8; 64 * 1024];
            tokio::task::yield_now().await;
            assert_eq!(cognate::current_context("tenant").unwrap().id, "north");
            Ok(buffer.iter().map(|b| usize::from(*b)).sum())
        }

        assert!(std::mem::size_of_val(&action()) >= 64 * 1024);
        let route = async {
            for _ in 0..2 {
                let tenant = cognate::PhpContext {
                    name: "tenant".to_owned(),
                    id: "north".to_owned(),
                    data: Default::default(),
                };
                let connection = laravel::config().database.default.clone();
                let resolved = std::future::ready(Ok((tenant, connection)));
                let result = super::run_scope(resolved, action()).await.unwrap();
                assert_eq!(result, 7 * 64 * 1024);
                assert!(cognate::current_context("tenant").is_none());
            }
        };
        let size = std::mem::size_of_val(&route);
        assert!(size < 4 * 1024, "route holds {size} bytes");
        std::thread::Builder::new()
            .stack_size(1024 * 1024)
            .spawn(move || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap()
                    .block_on(async {
                        let app = laravel::Application::configure()
                            .for_testing(env!("CARGO_MANIFEST_DIR"))
                            .create();
                        app.scope(async || route.await).await
                    })
            })
            .unwrap()
            .join()
            .unwrap();
    }
}

/// `tenancy()->central(fn)` (stancl/tenancy 3 `Tenancy::central`): `future` runs outside the
/// tenant, its queries on the app's default (central) connection and with no tenant context, and
/// its value comes back; the tenant around it (if any) is current again afterwards. PHP doesn't
/// initialize the tenant again when the callback throws; here the scope ends either way.
pub async fn central<T, F>(future: F) -> laravel::Result<T>
where
    F: std::future::Future<Output = laravel::Result<T>>,
{
    let connection = laravel::config().database.default.clone();
    cognate::without_context("tenant", laravel::db::using_connection(connection, future)).await
}

/// Runs the rest of a request in a tenant: every query in `future` (the handler's included) uses
/// its connection unless it names another, and `cognate::current_context("tenant")` is the tenant
/// (stancl's `tenant()`; `tenancy()->initialized` is `is_some()`), which later bridge calls run
/// in too (`cognate::with_context`).
pub fn in_tenant<F>(
    context: cognate::PhpContext,
    connection: String,
    future: F,
) -> impl std::future::Future<Output = laravel::Result<laravel::http::Response>>
where
    F: std::future::Future<Output = laravel::Result<laravel::http::Response>>,
{
    // Pass a pointer through the task-local scopes, even for a large handler body.
    resume_tenant(Some((context, connection)), Box::pin(future))
}

tokio::task_local! {
    /// The tenant the request initialized (`in_tenant`), for the middleware around `$next`.
    static COGNATE_KEPT_TENANT: std::cell::RefCell<Option<(cognate::PhpContext, String)>>;
}

/// A middleware's `$next` (v0.11), or a call of one of the app's functions that may initialize
/// a tenant: runs `future` and gives its output with the tenant it initialized, if any:
/// stancl keeps a tenant initialized for the rest of PHP's request, so the middleware after
/// `$next`, and the caller after the call, go on in it (`resume_tenant`).
pub async fn keep_tenant<T, F>(future: F) -> (T, Option<(cognate::PhpContext, String)>)
where
    F: std::future::Future<Output = T>,
{
    COGNATE_KEPT_TENANT
        .scope(std::cell::RefCell::new(None), async move {
            let out = future.await;
            let kept = COGNATE_KEPT_TENANT
                .try_with(|kept| kept.borrow_mut().take())
                .ok()
                .flatten();
            (out, kept)
        })
        .await
}

/// The rest of a middleware after `$next` (v0.11), or of a caller after the call: in the
/// tenant the request initialized (`keep_tenant`), its queries on the tenant's connection and
/// `tenancy()->initialized` true, or as it is without one. The tenant stays initialized for the
/// rest of the request around this one too (a middleware around `$next`, the caller's caller):
/// it is kept there as `in_tenant` keeps it.
pub async fn resume_tenant<T, F>(
    kept: Option<(cognate::PhpContext, String)>,
    future: F,
) -> laravel::Result<T>
where
    F: std::future::Future<Output = laravel::Result<T>>,
{
    match kept {
        Some((context, connection)) => {
            let _ = COGNATE_KEPT_TENANT.try_with(|outer| {
                *outer.borrow_mut() = Some((context.clone(), connection.clone()));
            });
            cognate::with_context(
                context,
                cognate::using_context_connection(connection, future),
            )
            .await
        }
        None => future.await,
    }
}
"#;

/// stancl/tenancy's `QueueTenancyBootstrapper`: the tenant a dispatched job carries.
const QUEUE_TENANT: &str = r#"
/// The key of the tenant the running code is in (stancl's `tenant()?->getTenantKey()`), `None`
/// outside one: what stancl's `QueueTenancyBootstrapper` puts into a job queued here
/// (`tenant_id`), so the job runs in that tenant (`run_in`), and centrally without one.
pub fn current_tenant() -> Option<String> {
    cognate::current_context("tenant").map(|tenant| tenant.id)
}
"#;
