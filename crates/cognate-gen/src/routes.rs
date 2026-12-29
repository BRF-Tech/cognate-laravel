//! Routes: every route in `route:list` becomes a Laravel Rust route (method, URI, domain,
//! group, middleware), its handler body is translated when the rules cover it, and its inline
//! validation becomes an input struct. A route is left out of the router only when Laravel Rust
//! can't express it, and the report says why.

use std::collections::{BTreeMap, BTreeSet};

use crate::body::{self, Body, Counts};
use crate::facts::{Facts, PhpRoute};
use crate::form_request;
use crate::hooks;
use crate::inputs;
use crate::ir::{self, Authorization, MiddlewareRef, RouteTarget};
use crate::names;
use crate::php::{self, Expr};
use crate::report::{
    Bridge, Coverage, Decision, Gap, GapClass, Kind, RouteGap, RouteSummary, Status, Unit,
};
use crate::uri::{PhpUri, RustUri};

pub struct Output {
    pub routes: ir::Routes,
    /// The `web` routes that may show PHP's flash (php-session-csrf, `flash.rs`).
    pub flash_readers: Vec<ir::FlashReader>,
    pub session_writers: Vec<ir::SessionWriter>,
    pub validates_first: Vec<ir::ValidatesFirst>,
    pub dispatchers: Vec<ir::Dispatcher>,
    /// The Laravel Rust target's registration in PHP's order across patterns.
    pub rust_order: ir::RustOrder,
    pub health: Option<ir::Health>,
    /// Converted views: (crate path, template).
    pub views: Vec<(String, String)>,
    pub middleware: Vec<ir::MiddlewareStub>,
    pub handlers: Vec<ir::HandlerModule>,
    pub inputs: Vec<ir::InputModule>,
    pub units: Vec<Unit>,
    pub decisions: Vec<Decision>,
    /// Inputs whose authorization comes from a human decision.
    pub decided: Vec<crate::report::Decided>,
    /// Inputs whose authorization the generator proved from the app's middleware.
    pub derived: Vec<crate::report::Derived>,
    /// What a human (or the code owner) must look at: every `needs_decision` with its evidence.
    pub review: Vec<crate::report::Review>,
    /// A handler or one of the app's functions runs in a tenant (bridge `tenant_context`).
    pub tenant_bodies: bool,
    /// A handler's redirect reads or writes the session (`body_redirect.rs`).
    pub redirect_session: bool,
    /// A handler calls `redirect()->intended()`.
    pub pulls_intended: bool,
    /// A view reads `session('key')`.
    pub views_read_session: bool,
    /// The app's own methods handlers call, translated (`src/app_code.rs`).
    pub app_fns: Vec<body::AppFn>,
    /// Guarded models used solely as table descriptors by scalar queries.
    pub(crate) aggregate_tables: BTreeSet<String>,
    /// `config()` keys translated bodies read.
    pub config_keys: BTreeSet<String>,
    /// The app's queue connections, when a translated body dispatches a job.
    pub queue: Option<ir::QueueConfig>,
    pub summary: RouteSummary,
    pub coverage: Coverage,
    /// `http_forward` prefixes, for the bridge wiring.
    pub forward: Vec<ir::ForwardPrefix>,
    /// Laravel's served local disks (`storage/{path}`).
    pub disks: Vec<ir::ServedDisk>,
    /// `Route::redirect()` routes, answered as PHP's `RedirectController` answers them.
    pub redirects: Vec<ir::RedirectRoute>,
    /// Package calls the translated handlers make through the bridge (`adapter_call`).
    pub adapters: Vec<body::adapters::AdapterUse>,
    /// PHP session guards translated bodies ask about through the bridge (`Auth::guard('x')`).
    pub php_guards: Vec<String>,
    /// A translated handler reads the user of the app's own guard, or logs in or out.
    pub own_login: bool,
    /// The generated app issues or reads the app's API tokens.
    pub own_tokens: bool,
    /// Attributes translated bodies read on those guards' users.
    pub guard_attributes: Vec<String>,
    /// A translated function reads the request it runs in (`src/request_context.rs`).
    pub request_context: bool,
    /// A translated body answers with a paginator (`src/http/page.rs`).
    pub likes: bool,
    /// The keys `$request->key` reads.
    pub request_properties: Vec<String>,
    pub pages: bool,
    /// The bodies write a many-to-many relation's join table; a JSON answer shows a `pivot`.
    pub pivot_writes: bool,
    pub pivots: bool,
    /// The app's value classes that hold models (`src/app_code.rs` structs).
    pub records: Vec<body::app::RecordDef>,
    /// The jobs, commands and policies, translated with the same app-level rules.
    pub classes: crate::classes::Output,
    /// The jobs translated bodies send whose own body isn't generated, by PHP class, each with
    /// its first gap: the caller analyzes again with them ([`body::app::AppCtx::failing_jobs`]).
    pub failing_jobs: BTreeMap<String, Gap>,
    /// A translated body sends a request with Laravel's `Http` client (`src/http_client.rs`).
    pub http_client: bool,
    /// A translated body uses the PHP app's cache store (`src/php_cache.rs`): its config.
    pub php_cache: Option<crate::cache_store::Config>,
    /// Writes to the PHP app's session the translated handlers make through the bridge
    /// (`session_write`): the handler unit and the write.
    pub session_writes: Vec<(String, body::session::SessionWrite)>,
    /// A translated handler or function calls `tenancy()->end()` (`crate::bridge::end_tenant`).
    pub ends_tenant: bool,
    /// The `web` routes read the user PHP's session names.
    pub session_user: Option<ir::SessionUser>,
}

impl Output {
    /// What the generated app needs of the bridge.
    pub fn wiring(&self, facts: &Facts) -> ir::BridgeWiring {
        // The PHP side's allow list: each key with where it is written.
        let mut session_keys: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (_, w) in &self.session_writes {
            for (key, _) in &w.keys {
                let at = session_keys.entry(key.clone()).or_default();
                if !at.contains(&w.location) {
                    at.push(w.location.clone());
                }
            }
        }
        // stancl's `QueueTenancyBootstrapper`: jobs run in the tenant they were dispatched in, so the
        // crate needs the bridge's tenant functions even when no translated middleware starts one.
        let queue_tenant = body::tx::queue_tenancy(facts).is_some();
        let mut guards = self.php_guards.clone();
        if let Some(user) = &self.session_user
            && !guards.contains(&user.guard)
        {
            guards.push(user.guard.clone());
            guards.sort();
        }
        ir::BridgeWiring {
            forward: self.forward.clone(),
            tenant: self.tenant_bodies
                || self.middleware.iter().any(|m| m.uses.tenant)
                || queue_tenant,
            queue_tenant,
            adapters: self.adapters.clone(),
            guards,
            guard_attributes: self.guard_attributes.clone(),
            session_keys: session_keys.into_iter().collect(),
            session_writes: !self.session_writes.is_empty(),
            session_flash: self
                .flash_readers
                .iter()
                .flat_map(|r| r.keys.iter().flatten().cloned())
                .chain(crate::flash::written(&self.handlers))
                .filter(|k| k != crate::flash::INPUT && k != crate::flash::ERRORS)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
            end_tenant: self.ends_tenant,
            php_session: false,
            session_user: self.session_user.clone(),
            routes: Vec::new(),
            start_connections: Vec::new(),
            leaves_routes: false,
            untraced: Default::default(),
            dates_untaken: Default::default(),
            php: None,
            asks: BTreeMap::new(),
            forward_policy: None,
        }
    }
}

/// Translates the jobs, commands and policies with the handlers' app-level rules.
pub type ClassesFn<'f> =
    dyn Fn(&body::AppCtx<'_>, &Fields, &Relations) -> crate::classes::Output + 'f;

/// Middleware the `web` group already runs in Laravel Rust.
const WEB_MEMBERS: &[&str] = &[
    "Illuminate\\Cookie\\Middleware\\EncryptCookies",
    "Illuminate\\Cookie\\Middleware\\AddQueuedCookiesToResponse",
    "Illuminate\\Session\\Middleware\\StartSession",
    "Illuminate\\View\\Middleware\\ShareErrorsFromSession",
    "Illuminate\\Foundation\\Http\\Middleware\\VerifyCsrfToken",
    "Illuminate\\Foundation\\Http\\Middleware\\ValidateCsrfToken",
    "Illuminate\\Foundation\\Http\\Middleware\\PreventRequestForgery",
];

/// Whether a route's middleware is the `web` group (or one of its members, such as
/// `StartSession`): the route starts PHP's session, and the Rust app registers it in `web`.
pub fn is_web(middleware: &[String]) -> bool {
    middleware
        .iter()
        .any(|m| m == "web" || WEB_MEMBERS.contains(&m.as_str()))
}

/// What Laravel's `verified` asks of the user model, or why the generated app can't answer it.
fn verified(facts: &Facts, models: &[ir::Model]) -> Result<ir::Verified, String> {
    const CONTRACT: &str = "Illuminate\\Contracts\\Auth\\MustVerifyEmail";
    let notice = crate::http_settings::named(facts, "verification.notice").transpose()?;
    let user = models.iter().find(|m| m.authenticatable);
    // The model, its parents and their traits. The framework's own have Laravel's method.
    let mut sources: Vec<String> = Vec::new();
    if let Some(user) = user {
        sources.push(user.class.clone());
        sources.extend(facts.ancestors(&user.class));
    }
    let must = sources
        .iter()
        .any(|c| crate::body::implements(facts, c, CONTRACT, 0));
    let unread = sources
        .last()
        .filter(|c| !must && facts.class(c).is_none() && !c.starts_with("Illuminate\\"));
    if let Some(parent) = unread {
        return Err(format!(
            "whether `{parent}` implements `MustVerifyEmail` isn't known: its source isn't the app's"
        ));
    }
    let Some(user) = user.filter(|_| must) else {
        return Ok(ir::Verified {
            must: false,
            notice,
        });
    };
    let mut at = 0;
    while at < sources.len() {
        if let Some((_, file)) = facts.class(&sources[at])
            && let Some(c) = file.class(&sources[at])
        {
            for name in &c.traits {
                let name = name.trim_start_matches('\\').to_owned();
                if !sources.contains(&name) {
                    sources.push(name);
                }
            }
        }
        at += 1;
    }
    sources.retain(|c| !c.starts_with("Illuminate\\"));
    let own = sources.iter().find(|c| {
        facts.class(c).is_some_and(|(_, file)| {
            file.class(c)
                .is_some_and(|c| c.method("hasVerifiedEmail").is_some())
        })
    });
    if let Some(own) = own {
        return Err(format!(
            "`{own}` has a `hasVerifiedEmail()` of its own, which isn't translated yet"
        ));
    }
    let column = user.fields.iter().find(|f| f.name == "email_verified_at");
    if !column.is_some_and(|f| f.nullable) {
        return Err(format!(
            "`{}` has no nullable `email_verified_at` field, which `hasVerifiedEmail()` reads",
            user.class
        ));
    }
    Ok(ir::Verified { must: true, notice })
}

fn is_authenticate_session(m: &str) -> bool {
    m == "auth.session" || m == crate::http_middleware::AUTHENTICATE_SESSION
}

/// Whose session the `web` routes keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PhpSession {
    /// The generated app's own.
    Own,
    /// PHP's, through the bridge.
    Php,
    /// PHP's, in an app with tenants: a tenant may keep its users, and the session's user is found
    /// before the tenant is known.
    PhpWithTenants,
}

/// Whether PHP starts a session for a route, Sanctum's for a page of the app's own included. Without the resolved middleware (`middleware_expanded`)
/// a group or an alias this doesn't know may hold `StartSession`: it counts as one that does.
pub fn starts_session(r: &PhpRoute) -> bool {
    match &r.middleware_expanded {
        Some(expanded) => expanded.iter().any(|m| {
            let class = m.split_once(':').map_or(m.as_str(), |(class, _)| class);
            m == "web"
                || matches!(
                    class.rsplit('\\').next(),
                    Some("StartSession" | "EnsureFrontendRequestsAreStateful")
                )
        }),
        None => {
            is_web(&r.middleware)
                || r.middleware
                    .iter()
                    .any(|m| !m.contains('\\') && m != "api" && m != "Closure")
        }
    }
}

/// Middleware both groups run (route model binding happens in the handler in Laravel Rust).
const GROUP_NEUTRAL: &[&str] = &[
    "Illuminate\\Routing\\Middleware\\SubstituteBindings",
    "bindings",
];

#[derive(Default)]
struct Builder {
    stubs: BTreeMap<String, ir::MiddlewareStub>,
    /// The gap class of each stub (a middleware that isn't translated).
    stub_classes: BTreeMap<String, GapClass>,
    stub_names: BTreeSet<String>,
    handlers: BTreeMap<String, ir::HandlerModule>,
    module_of_class: BTreeMap<String, String>,
    module_names: BTreeSet<String>,
    function_names: BTreeMap<String, BTreeSet<String>>,
    inputs: BTreeMap<String, ir::InputModule>,
    input_names: BTreeSet<String>,
    units: Vec<Unit>,
    decisions: Vec<Decision>,
    /// Inputs proved from the app's middleware (`derive.rs`).
    derived: Vec<crate::report::Derived>,
    /// The review list (`review.rs`).
    review: Vec<crate::report::Review>,
    summary: RouteSummary,
    coverage: Coverage,
    /// `Class@method` -> (module, function, body translated)
    done: BTreeMap<String, (String, String, bool)>,
    /// The translated services, for handler bodies that call them.
    services: Option<crate::services::Catalog>,
    /// The user model of the app's session guard and its key.
    user_model: Option<(String, String)>,
    /// Why a handler can't ask that guard, or log in and out of it.
    no_login: Option<String>,
    /// Why the app's API tokens aren't issued or read here (`body::login::tokens`).
    no_tokens: Option<String>,
    /// Why the framework's login can't answer as PHP's does (`body::login::unlike_php`).
    login_refused: Option<String>,
    /// The handlers' writes to the PHP session (`session_write`), by handler unit.
    session_writes: Vec<(String, body::session::SessionWrite)>,
    /// A translated handler calls `tenancy()->end()`.
    ends_tenant: bool,
}

pub type Fields = BTreeMap<String, Vec<(String, ir::FieldType, bool)>>;
pub type Relations = BTreeMap<String, BTreeMap<String, String>>;

#[allow(clippy::too_many_arguments)]
pub fn analyze(
    facts: &Facts,
    structs: &BTreeMap<String, String>,
    kept: &BTreeMap<String, String>,
    fields: Fields,
    relations: Relations,
    services: Option<&crate::services::Catalog>,
    answers: &[crate::decisions::Decision],
    models: &[ir::Model],
    classes: &ClassesFn<'_>,
) -> Output {
    analyze_with_tables(
        facts,
        structs,
        kept,
        fields,
        relations,
        services,
        answers,
        models,
        &[],
        None,
        false,
        PhpSession::Own,
        &Err("the database's tables aren't known here".to_owned()),
        &BTreeMap::new(),
        classes,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn analyze_with_tables(
    facts: &Facts,
    structs: &BTreeMap<String, String>,
    kept: &BTreeMap<String, String>,
    fields: Fields,
    relations: Relations,
    services: Option<&crate::services::Catalog>,
    answers: &[crate::decisions::Decision],
    models: &[ir::Model],
    query_only: &[ir::Model],
    driver: Option<ir::Driver>,
    sqlite_date_json: bool,
    session: PhpSession,
    tokens: &Result<body::login::Tokens, String>,
    failing_jobs: &BTreeMap<String, Gap>,
    classes: &ClassesFn<'_>,
) -> Output {
    let php_session = session != PhpSession::Own;
    let mut b = Builder {
        services: services.cloned(),
        ..Builder::default()
    };
    let mut routes = ir::Routes::default();
    let route_names: BTreeMap<String, String> = facts
        .routes
        .iter()
        .filter_map(|r| {
            r.name
                .clone()
                .map(|n| (n, format!("/{}", r.uri.trim_start_matches('/'))))
        })
        .collect();
    let redirects = redirect_sources(facts);
    // Laravel Rust's session guard needs a user model that derives `Authenticatable`
    // (`models::analyze`): without one, `auth`, `guest` and `verified` can't answer as PHP's do,
    // and each route that runs one answers 501 (`Builder::guardless_stub`).
    // The same where PHP's default guard isn't the session's.
    let no_user = (!models.iter().any(|m| m.authenticatable)).then(|| {
        let user = crate::models::auth_model(facts);
        match kept.get(&user) {
            Some(why) => format!(
                "the app has no session guard: PHP keeps its user model `{user}` ({why})"
            ),
            None if models.iter().any(|m| m.class == user && m.pinned) => format!(
                "the app has no session guard: PHP reads its user model `{user}` on a connection of the model's own"
            ),
            None if models.iter().any(|m| m.class == user) => format!(
                "the app has no session guard: its user model `{user}` doesn't derive `Authenticatable` (that needs a non-null hashed `password` and a text `remember_token`, both kept)"
            ),
            None => format!("the app has no session guard: its user model `{user}` isn't generated"),
        }
    });
    let no_guard: Option<String> = body::adapters::no_session_by_default(facts).or(no_user);
    b.user_model = models.iter().find(|m| m.authenticatable).map(|m| {
        let key = m.fields.iter().find(|f| f.key);
        (
            m.name.clone(),
            key.map_or_else(
                || "id".to_owned(),
                |f| f.column.clone().unwrap_or_else(|| f.name.clone()),
            ),
        )
    });
    let second_login = php_session.then(|| {
        "the generated app still needs the PHP app and shares its session (cognate/report.json, `needs_php`): its own login would be a second one".to_owned()
    });
    // The target framework's guard reads the login from its own session. Where the pages use PHP's,
    // PHP logs the visitors in, and every one of them would be a guest here. A route
    // of the `web` group gets PHP's user with the session (`session/touch`).
    let user_key = models.iter().find(|m| m.authenticatable).and_then(|m| {
        let mut keys = m.fields.iter().filter(|f| f.key || f.name == "id");
        keys.next().filter(|_| keys.next().is_none())
    });
    let finds_user = user_key.is_some_and(|f| {
        !f.nullable
            && matches!(
                f.ty,
                ir::FieldType::I16 | ir::FieldType::I32 | ir::FieldType::I64 | ir::FieldType::Text
            )
    });
    let reads_user = session == PhpSession::Php && no_guard.is_none() && finds_user;
    let shared_login = php_session.then(|| {
        if reads_user {
            "the generated app uses the PHP app and shares its session (cognate/report.json, `session`), which holds the login: only a route of the `web` group reads it there".to_owned()
        } else {
            "the app's pages use PHP's session (cognate/report.json, `session`), which holds the login: the app's own guard would take a logged-in visitor for a guest".to_owned()
        }
    });
    if reads_user {
        b.no_login = None;
        b.login_refused = second_login;
    } else {
        b.no_login = no_guard.clone().or(second_login);
        b.login_refused = body::login::unlike_php(facts);
    }
    let authenticates_sessions = facts
        .http_middleware
        .as_ref()
        .is_some_and(crate::http_middleware::HttpMiddleware::web_authenticates_sessions);
    let mut ends_sessions = false;
    let verified = verified(facts, models);
    b.no_tokens = tokens.as_ref().err().cloned();
    let mut redirect_routes: Vec<ir::RedirectRoute> = Vec::new();
    let mut redirect_names: BTreeSet<String> = BTreeSet::new();

    // Which routes reach each controller method (for the input's authorization).
    let mut reach: BTreeMap<String, Vec<(String, Vec<String>)>> = BTreeMap::new();
    for r in &facts.routes {
        reach
            .entry(r.action.clone())
            .or_default()
            .push((r.label(), r.middleware.clone()));
    }

    // The API prefix: Laravel's default `api` unless every api-group route says otherwise.
    let api_uris: Vec<&str> = facts
        .routes
        .iter()
        .filter(|r| r.middleware.iter().any(|m| m == "api"))
        .map(|r| r.uri.as_str())
        .collect();
    let api_prefix = if api_uris.is_empty()
        || api_uris
            .iter()
            .all(|u| u.starts_with("api/") || *u == "api")
    {
        "api".to_owned()
    } else {
        let first: BTreeSet<&str> = api_uris
            .iter()
            .map(|u| u.split('/').next().unwrap_or(""))
            .collect();
        if first.len() == 1 {
            first.into_iter().next().unwrap_or("").to_owned()
        } else {
            String::new()
        }
    };
    if api_prefix != "api" {
        routes.api_prefix = Some(format!("/{api_prefix}").trim_end_matches('/').to_owned());
    }

    let ctx_fields = fields;
    // The app-level rules: the app's own methods a handler calls, its models, and the request
    // attributes its translated middleware set (every app middleware is translated first, so a
    // handler reached by several routes knows them all).
    let mut app = body::AppCtx::new(facts, structs, models, &route_names, services);
    app.failing_jobs.clone_from(failing_jobs);
    app.kept_models = kept.clone();
    app.query_only = query_only;
    app.driver = driver;
    app.sqlite_date_json = sqlite_date_json;
    app.php_session = php_session;
    *app.resolve_answers.borrow_mut() = answers
        .iter()
        .filter(|d| d.unit.starts_with("resolve:") || d.unit.starts_with("cache:"))
        .cloned()
        .collect();
    // The app's global middleware, whoever added it: run before every route of the Rust app, in
    // PHP's order; one that isn't translated fails closed.
    let globals: Vec<String> = global_middleware(facts);
    let mut global_refs: Vec<MiddlewareRef> = Vec::new();
    let mut global_stubbed: Vec<(String, String, GapClass)> = Vec::new();
    for g in &globals {
        let (module_fn, reason, class, translated) = b.stub(
            g,
            facts,
            &MiddlewareCtx {
                structs,
                fields: &ctx_fields,
                relations: &relations,
                route_names: &route_names,
                services,
                app: Some(&app),
                global: &globals,
            },
        );
        global_refs.push(MiddlewareRef::Stub(module_fn));
        if !translated {
            global_stubbed.push((g.clone(), reason, class));
        }
        // The generated app reads the input trimmed, wherever it reads it.
        let reads = b
            .stubs
            .get(g.split(':').next().unwrap_or(g))
            .is_some_and(|s| s.uses.input || s.uses.query);
        if reads
            && facts
                .http_middleware
                .as_ref()
                .is_some_and(|http| http.before_trim(g))
        {
            let name = format!("{} before TrimStrings", names::basename(g));
            let why = "PHP runs this global middleware before it trims the request's input, and the generated app reads the input trimmed: append it instead (`$middleware->append()`)".to_owned();
            let module_fn = b.refused_stub(&name, &names::ident(&name), &why);
            global_refs.push(MiddlewareRef::Stub(module_fn));
            global_stubbed.push((name, why, GapClass::NotYet));
        }
    }
    for (m, what) in facts
        .http_middleware
        .iter()
        .flat_map(|http| http.global_skipped())
    {
        b.units.push(
            Unit::new(Kind::Middleware, format!("middleware:{m}"), Status::KeptInPhp).reason(
                format!(
                    "skipped: {what} and never changes an answer; what the generated app answers isn't monitored"
                ),
            ),
        );
    }
    for s in facts.http_middleware.iter().flat_map(|http| &http.read) {
        let id = format!("middleware:{}", s.class);
        let (status, how) = if s.applied {
            (Status::Generated, "applied")
        } else {
            (Status::KeptInPhp, "skipped")
        };
        let unit = Unit::new(Kind::Middleware, id, status);
        b.units.push(unit.reason(format!("{how}: {}", s.what)));
    }
    // The CSRF middleware of the `web` group as `csrf.rs` read it, when the booted app agrees.
    let csrf_class = crate::csrf::analyze(facts).config.class;
    let csrf_agrees = facts
        .http_middleware
        .as_ref()
        .is_none_or(|http| http.web_runs_csrf(csrf_class.as_deref()));
    // An app middleware that only package routes run (a panel's tenancy or locale middleware)
    // runs in the PHP app with them: those routes are forwarded whole (`http_forward`), so it
    // needs no Rust counterpart. One that a route of the Rust app's own runs is translated.
    let app_middleware = |m: &str| {
        !(m == "web"
            || m == "api"
            || WEB_MEMBERS.contains(&m)
            || GROUP_NEUTRAL.contains(&m)
            || csrf_class.as_deref() == Some(m)
            || map_middleware(m).is_some()
            || !(m.starts_with("App\\") || m.starts_with("Modules\\")))
    };
    let mut package_only_mw: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut own_mw: BTreeSet<String> = BTreeSet::new();
    for r in &facts.routes {
        let owned = forwarded_package(facts, r).is_some();
        for m in r.middleware.iter().filter(|m| app_middleware(m)) {
            if owned && !globals.contains(m) {
                package_only_mw
                    .entry(m.clone())
                    .or_default()
                    .push(r.label());
            } else {
                own_mw.insert(m.clone());
            }
        }
    }
    package_only_mw.retain(|m, _| !own_mw.contains(m));
    for (m, labels) in &package_only_mw {
        let source = facts.class_file(m.split(':').next().unwrap_or(m));
        b.units.push(
            Unit::new(Kind::Middleware, format!("middleware:{m}"), Status::KeptInPhp)
                .source(source.clone())
                .reason(format!(
                    "only package routes run it ({} routes, e.g. `{}`): it runs in the PHP app with them",
                    labels.len(),
                    labels[0]
                ))
                .bridged(
                    Bridge::HttpForward,
                    format!("middleware {}", names::basename(m)),
                    source,
                    "The generator forwards every affected route to PHP, where this middleware runs.".to_owned(),
                ),
        );
    }
    for r in &facts.routes {
        for m in &r.middleware {
            if !app_middleware(m) || package_only_mw.contains_key(m) {
                continue;
            }
            b.stub(
                m,
                facts,
                &MiddlewareCtx {
                    structs,
                    fields: &ctx_fields,
                    relations: &relations,
                    route_names: &route_names,
                    services,
                    app: Some(&app),
                    global: &globals,
                },
            );
        }
    }
    for s in b.stubs.values() {
        if let Some(body) = &s.body {
            app.record_attributes(body);
        }
    }
    // A file that doesn't parse may change any answer (`unparsed.rs`): every route is a 501.
    let refused = facts.unparsed().refuses_app().is_some();
    let served = if refused {
        crate::disks::Served::default()
    } else {
        crate::disks::analyze(facts)
    };
    let mut pending: Vec<Pending> = Vec::new();
    let mut blockers: Vec<Blocker> = Vec::new();
    let mut health: Option<ir::Health> = None;
    let mut views = crate::view_files::Views::new(facts);
    if php_session {
        views = views.with_php_session();
    }
    let mut sorted: Vec<&PhpRoute> = facts.routes.iter().collect();
    sorted.sort_by(|a, b| (&a.domain, &a.uri, &a.methods).cmp(&(&b.domain, &b.uri, &b.methods)));
    b.summary.total = sorted.len();

    // Routes a package owns go to PHP whole (bridge `http_forward`), under prefixes that no
    // route of the Rust app's own falls under.
    let owners: BTreeMap<String, (String, String)> = sorted
        .iter()
        .filter_map(|r| forwarded_package(facts, r).map(|p| (r.label(), p)))
        .collect();
    let own_uris: Vec<String> = sorted
        .iter()
        .filter(|r| !owners.contains_key(&r.label()))
        .map(|r| format!("/{}", r.uri.trim_matches('/')))
        .collect();
    // What PHP runs on the `web` routes before the group's own middleware. The target's group can
    // start with what they all start with; the rest is a 501 on its route.
    let around_web = |r: &PhpRoute| match &facts.http_middleware {
        Some(http) if is_web(&r.middleware) => http.around_web(r, csrf_class.as_deref()),
        _ => Default::default(),
    };
    let mut web_first: Option<Vec<String>> = None;
    for r in &sorted {
        if owners.contains_key(&r.label()) || !is_web(&r.middleware) {
            continue;
        }
        let mut before = around_web(r).0;
        let shared = match &web_first {
            Some(first) => first
                .iter()
                .zip(&before)
                .take_while(|(a, b)| a == b)
                .count(),
            // Laravel's own (`auth`) needs the session the target starts after it.
            None => before
                .iter()
                .take_while(|m| map_middleware(m).is_none())
                .count(),
        };
        before.truncate(shared);
        web_first = Some(before);
    }
    let web_first = web_first.unwrap_or_default();
    routes.web_first = global_refs.clone();
    for m in &web_first {
        let ctx = MiddlewareCtx {
            structs,
            fields: &ctx_fields,
            relations: &relations,
            route_names: &route_names,
            services,
            app: Some(&app),
            global: &globals,
        };
        let (module_fn, ..) = b.stub(m, facts, &ctx);
        routes.web_first.push(MiddlewareRef::Stub(module_fn));
    }
    let (mut forward, prefix_of) = forward_prefixes(&sorted, &owners, &own_uris);
    let mut exact_forward: Vec<ir::ForwardPrefix> = Vec::new();

    for r in sorted {
        let label = r.label();
        let mut unit_gaps: Vec<Gap> = Vec::new();

        if let Some((package, evidence)) = owners.get(&label) {
            let mut unit = Unit::new(Kind::Route, format!("route:{label}"), Status::Forwarded)
                .source(r.path.clone())
                .detail("diff_key", r.diff_key())
                .detail("php", &r.action);
            match prefix_of.get(&label) {
                Some(prefix) => {
                    b.summary.registered += 1;
                    b.summary.forwarded += 1;
                    unit = unit
                        .file("src/bridge.rs")
                        .detail("body", "forwarded")
                        .reason(evidence.clone())
                        .bridged(
                            Bridge::HttpForward,
                            package.clone(),
                            r.path.clone(),
                            format!(
                                "The generated app forwards requests under `{prefix}` to the PHP app."
                            ),
                        );
                }
                None => {
                    unit.status = Status::Partial;
                    unit.gaps.push(Gap {
                        class: GapClass::ThirdParty,
                        construct: package.clone(),
                        location: r.path.clone(),
                        evidence: format!(
                            "{evidence}. Every matching prefix also covers a route handled locally, so the generator cannot forward the prefix."
                        ),
                        bridge: Some(Bridge::HttpForward),
                    });
                }
            }
            b.units.push(unit);
            continue;
        }

        // Laravel's health route: the page PHP renders, from the app's own template. It runs the
        // global middleware as any route does; one without its page can't.
        if !refused
            && r.unapplied.is_empty()
            && global_stubbed.is_empty()
            && (global_refs.is_empty() || crate::health::page(facts, false).is_ok())
            && r.middleware.is_empty()
            && r.methods.iter().any(|m| m == "GET")
            && is_health_route(facts, r)
        {
            let uri = format!("/{}", r.uri.trim_matches('/'));
            b.summary.registered += 1;
            match crate::health::page(facts, r.action == HEALTH_CHECK) {
                Ok(page) => {
                    b.summary.complete += 1;
                    routes.plain.push(ir::Route {
                        methods: r.methods.clone(),
                        uri: uri.clone(),
                        php_uri: r.uri.clone(),
                        domain: r.domain.clone(),
                        name: r.name.clone(),
                        middleware: global_refs.clone(),
                        target: RouteTarget::Handler {
                            module: "health".to_owned(),
                            function: page.function.clone(),
                        },
                        php_action: if r.action == HEALTH_CHECK {
                            r.action.clone()
                        } else {
                            format!("Closure ({})", r.path.clone().unwrap_or_default())
                        },
                        order: r.order,
                    });
                    b.units.push(
                        Unit::new(Kind::Route, format!("route:{label}"), Status::Generated)
                            .file("src/http/handlers/health.rs")
                            .reason(format!(
                                "Laravel's health route: the page PHP renders, from {}",
                                crate::health::source(facts)
                            ))
                            .detail("diff_key", r.diff_key())
                            .detail("body", "translated"),
                    );
                    health = Some(page);
                }
                Err(why) => {
                    routes.health = Some(uri);
                    b.summary.complete += 1;
                    let mut unit =
                        Unit::new(Kind::Route, format!("route:{label}"), Status::Partial)
                            .file("src/app.rs")
                            .reason("The generated health route cannot reproduce the PHP application's health page.")
                            .detail("diff_key", r.diff_key());
                    unit.gaps.push(Gap {
                        class: GapClass::NotYet,
                        construct: "health page template".to_owned(),
                        location: Some(crate::health::TEMPLATE.to_owned()),
                        evidence: why,
                        bridge: None,
                    });
                    b.units.push(unit);
                }
            }
            continue;
        }

        // Group and middleware.
        let is_web = is_web(&r.middleware);
        let is_api = !is_web && r.middleware.iter().any(|m| m == "api");
        let mut middleware = if is_web {
            routes.web_first.clone()
        } else {
            global_refs.clone()
        };
        let mut stubbed = Vec::new();
        let csrf = (is_web && !csrf_agrees).then(csrf_unread);
        let (before, inside) = around_web(r);
        let misplaced: Vec<_> = before
            .iter()
            .skip(web_first.len())
            .chain(&inside)
            .map(|m| misplaced_in_web(m))
            .collect();
        for u in r.unapplied.iter().chain(&csrf).chain(&misplaced) {
            let module_fn = b.refused_stub(&u.name, &names::ident(&u.name), &u.why);
            stubbed.push((u.name.clone(), u.why.clone(), GapClass::NotYet));
            middleware.push(MiddlewareRef::Stub(module_fn));
        }
        // The `web` group's AuthenticateSession runs with the session's user, before anything of the
        // app's own. A route that names it alone, or leaves the group's out, stays PHP's.
        let checked = reads_user && is_web && authenticates_sessions;
        if checked && !r.middleware.iter().any(|m| is_authenticate_session(m)) {
            const NAME: &str = "web without AuthenticateSession";
            let why = "the PHP app doesn't run it on this route, and the generated app's `web` group can't leave it out";
            let module_fn = b.refused_stub(NAME, &names::ident(NAME), why);
            stubbed.push((NAME.to_owned(), why.to_owned(), GapClass::NotYet));
            middleware.push(MiddlewareRef::Stub(module_fn));
        }
        let framework = |m: &String| {
            m == "web"
                || WEB_MEMBERS.contains(&m.as_str())
                || GROUP_NEUTRAL.contains(&m.as_str())
                || csrf_class.as_ref() == Some(m)
                || web_first.contains(m)
                || matches!(map_middleware(m), Some(MiddlewareRef::Authenticate))
        };
        let checked = checked
            && r.middleware
                .iter()
                .take_while(|m| !is_authenticate_session(m))
                .all(framework);
        // PHP looks the route's models up before these, the handler after them.
        let after_bindings = match &facts.http_middleware {
            Some(http) => http.after_bindings(r),
            None => Vec::new(),
        };
        let mut bind_at = None;
        let mut around: Vec<&String> = globals.iter().collect();
        for m in &r.middleware {
            if m == "web"
                || m == "api"
                || WEB_MEMBERS.contains(&m.as_str())
                || GROUP_NEUTRAL.contains(&m.as_str())
                || csrf_class.as_ref() == Some(m)
            {
                continue;
            }
            if after_bindings.contains(&m) {
                bind_at.get_or_insert(middleware.len());
            }
            if checked && is_authenticate_session(m) {
                ends_sessions = true;
                continue;
            }
            let mapped = map_middleware(m);
            if matches!(mapped, Some(MiddlewareRef::ValidateSignature))
                && facts.macros().before(SIGNATURE)
            {
                let why = format!(
                    "it asks the request's {SIGNATURE}(), where the app may have a macro of this name"
                );
                let module_fn = b.refused_stub(m, "signed_by_a_macro", &why);
                stubbed.push((m.clone(), why, GapClass::NotYet));
                middleware.push(MiddlewareRef::Stub(module_fn));
                continue;
            }
            // Sanctum's guard asks the session's first, so only a route without one is only the
            // token's.
            if mapped.is_none() && is_sanctum(m) {
                let why = match &b.no_tokens {
                    _ if is_web => {
                        Some("a route with a session, whose user comes first".to_owned())
                    }
                    why => why.clone(),
                };
                middleware.push(match why {
                    None => {
                        app.own_tokens.set(true);
                        MiddlewareRef::AuthenticateToken
                    }
                    Some(why) => {
                        let why = format!("authentication on the `sanctum` guard: {why}");
                        let module_fn = b.guardless_stub(m, &why);
                        stubbed.push((m.clone(), why, GapClass::NotYet));
                        MiddlewareRef::Stub(module_fn)
                    }
                });
                continue;
            }
            // A guard middleware without a session guard to run it on, or whose login is in PHP's
            // session: a 501 stub. Without a session PHP's guard finds nobody either.
            let no_guard = no_guard.as_ref().or_else(|| {
                let reads = reads_user && is_web;
                shared_login
                    .as_ref()
                    .filter(|_| starts_session(r) && !reads)
            });
            // `verified` reads the user model: whether it must verify its email, and where PHP
            // sends one that hasn't.
            let unread = match (&mapped, &verified) {
                _ if no_guard.is_some() => None,
                (Some(MiddlewareRef::RequireVerifiedEmail), Err(why)) => Some(why.clone()),
                (Some(MiddlewareRef::RequireVerifiedEmail), Ok(v)) if v.must && !(reads_user && is_web) => {
                    Some("the user model implements `MustVerifyEmail`, which the generated app's own guard doesn't check yet".to_owned())
                }
                _ => None,
            };
            if let Some(why) = unread {
                let module_fn = b.guardless_stub(m, &why);
                stubbed.push((m.clone(), why, GapClass::NotYet));
                middleware.push(MiddlewareRef::Stub(module_fn));
                continue;
            }
            let mapped = match mapped {
                Some(MiddlewareRef::RequireVerifiedEmail)
                    if reads_user && is_web && no_guard.is_none() =>
                {
                    Some(MiddlewareRef::RequireVerifiedUser)
                }
                mapped => mapped,
            };
            if let (
                Some(
                    MiddlewareRef::Authenticate
                    | MiddlewareRef::RedirectIfAuthenticated
                    | MiddlewareRef::RequireVerifiedEmail,
                ),
                Some(why),
            ) = (&mapped, no_guard)
            {
                let module_fn = b.guardless_stub(m, why);
                stubbed.push((m.clone(), why.clone(), GapClass::NotYet));
                middleware.push(MiddlewareRef::Stub(module_fn));
                continue;
            }
            match mapped {
                Some(mapped) => middleware.push(mapped),
                None => {
                    let (module_fn, reason, class, translated) = b.stub(
                        m,
                        facts,
                        &MiddlewareCtx {
                            structs,
                            fields: &ctx_fields,
                            relations: &relations,
                            route_names: &route_names,
                            services,
                            app: Some(&app),
                            global: &globals,
                        },
                    );
                    around.push(m);
                    if !translated {
                        stubbed.push((m.clone(), reason.clone(), class));
                    }
                    if !(is_web && web_first.contains(m)) {
                        middleware.push(MiddlewareRef::Stub(module_fn));
                    }
                }
            }
        }
        for (m, reason, class) in &stubbed {
            b.summary.route_gaps.push(RouteGap {
                route: label.clone(),
                gap: format!("middleware `{m}` is a stub that answers 501: {reason}"),
                class: *class,
            });
        }

        // The URI: PHP's, as Laravel Rust can register it (see `uri`).
        let stripped = if is_api && api_prefix == "api" {
            r.uri
                .strip_prefix("api/")
                .or_else(|| (r.uri == "api").then_some(""))
                .unwrap_or(&r.uri)
                .to_owned()
        } else if is_api && !api_prefix.is_empty() {
            r.uri
                .strip_prefix(&format!("{api_prefix}/"))
                .unwrap_or(&r.uri)
                .to_owned()
        } else {
            r.uri.clone()
        };
        let php_uri = PhpUri::parse(&stripped);
        let uri_params: Vec<String> = php_uri.params_marked();
        let rust_uri: Result<RustUri, String> = served.rust_uri(r, &php_uri);
        let uri = match &rust_uri {
            Ok(u) => u.uri.clone(),
            Err(_) => format!("/{}", stripped.trim_start_matches('/')),
        };
        let bad_where = r
            .wheres
            .iter()
            .find(|(_, w)| !crate::uri::compiles(&format!("(?s)^(?:{w})$")))
            .map(|(p, w)| (p.clone(), w.clone()));

        // The target.
        let action_label = match (&r.action, &r.path) {
            (a, Some(p)) if a == "Closure" => format!("Closure ({p})"),
            (a, _) => a.clone(),
        };
        let target = if refused {
            None
        } else if r.action == "Illuminate\\Routing\\RedirectController" {
            match redirect_of(&redirects, r).map(|s| (s.status, s)) {
                Some((Some(status), source)) => {
                    // PHP's `RedirectController`, written out: laravel-rust's `route.redirect`
                    // answers with another `Location` and no body.
                    let function = names::unique(
                        names::ident(&format!("redirect_{}", names::snake(&r.uri))),
                        &mut redirect_names,
                    );
                    redirect_routes.push(ir::RedirectRoute {
                        function: function.clone(),
                        route: label.clone(),
                        destination: source.to.clone(),
                        status,
                        source: source.at.clone(),
                    });
                    Some(RouteTarget::Handler {
                        module: REDIRECTS_MODULE.to_owned(),
                        function,
                    })
                }
                Some((None, source)) => {
                    unit_gaps.push(Gap {
                        class: GapClass::NotYet,
                        construct: "Route::redirect() with a computed status".to_owned(),
                        location: source.at,
                        evidence: String::new(),
                        bridge: None,
                    });
                    None
                }
                None => {
                    unit_gaps.push(Gap {
                        class: GapClass::NotYet,
                        construct: "redirect route whose source wasn't found".to_owned(),
                        location: None,
                        evidence: "Route::redirect() not found in the app's route files".to_owned(),
                        bridge: None,
                    });
                    None
                }
            }
        } else {
            served.target(&label)
        };
        let (target, body_ok) = match target {
            Some(t) => (t, true),
            None => {
                let (module, function, ok) = b.handler(
                    facts,
                    structs,
                    &ctx_fields,
                    &relations,
                    &route_names,
                    r,
                    &uri_params,
                    &reach,
                    &views,
                    &app,
                );
                (RouteTarget::Handler { module, function }, ok)
            }
        };
        let mut order_facts = crate::route_order::Facts::of(r);
        if let Some(at) = bind_at
            && let RouteTarget::Handler { module, function } = &target
            && let Some(bound) = b.binds_first(facts, module, function, &after_bindings, &rust_uri)
        {
            let module_fn = match bound {
                Ok(module_fn) => module_fn,
                Err(why) => {
                    let name = format!("SubstituteBindings of {label}");
                    let module_fn = b.refused_stub(&name, "substitute_bindings", &why);
                    b.summary.route_gaps.push(RouteGap {
                        route: label.clone(),
                        gap: format!("middleware `{name}` is a stub that answers 501: {why}"),
                        class: GapClass::NotYet,
                    });
                    stubbed.push((name, why, GapClass::NotYet));
                    module_fn
                }
            };
            order_facts.runs(&module_fn);
            middleware.insert(at, MiddlewareRef::Stub(module_fn));
        }
        if let Some((m, what)) = b.sees_an_error_leave_the_tenant(&app, &around, &target) {
            let name =
                format!("{} after an error of {label}", names::basename(&m)).replace(':', "=");
            let why = body::thrown::evidence(&what);
            let module_fn = b.refused_stub(&name, "tenant_after_an_error", &why);
            b.summary.route_gaps.push(RouteGap {
                route: label.clone(),
                gap: format!("middleware `{name}` is a stub that answers 501: {why}"),
                class: GapClass::NotYet,
            });
            stubbed.push((name, why, GapClass::NotYet));
            middleware.insert(0, MiddlewareRef::Stub(module_fn));
        }

        // A body that only calls packages which read the browser's request (its user, its
        // host): an adapter call runs without that request (docs/bridge.md, Limitations), so
        // the route goes to PHP whole, on its exact path.
        let exact = format!("/{}", r.uri.trim_matches('/'));
        if !body_ok
            && stubbed.is_empty()
            && r.domain.is_none()
            && !exact.contains('{')
            && own_uris.iter().filter(|o| **o == exact).count() == 1
            && let RouteTarget::Handler { module, function } = &target
            && let Some(gaps) = b.package_only(module, function)
        {
            let prefix = format!("{exact}$");
            let packages: BTreeSet<String> = gaps.iter().map(package_of_gap).collect();
            b.summary.registered += 1;
            b.summary.forwarded += 1;
            let mut unit = Unit::new(Kind::Route, format!("route:{label}"), Status::Forwarded)
                .file("src/bridge.rs")
                .source(r.path.clone())
                .detail("diff_key", r.diff_key())
                .detail("body", "forwarded")
                .detail("php", &action_label)
                .reason(format!(
                    "the body only calls package APIs that read the browser's request ({}); an adapter call runs without that request, so the route goes to PHP whole on its exact path",
                    gaps.iter().map(|g| format!("`{}`", g.construct)).collect::<Vec<_>>().join(", ")
                ));
            for g in &gaps {
                unit = unit.bridged(
                    Bridge::HttpForward,
                    g.construct.clone(),
                    g.location.clone(),
                    format!(
                        "the route is forwarded to the PHP app on `{prefix}` (exact path): {}",
                        g.evidence
                    ),
                );
            }
            b.units.push(unit);
            exact_forward.push(ir::ForwardPrefix {
                prefix,
                packages: packages.into_iter().collect(),
                routes: 1,
                session: starts_session(r),
            });
            continue;
        }

        // Laravel 13's `any` (and a redirect route, which uses it) takes `QUERY` too;
        // laravel-rust 0.1.5's router has no such method.
        let methods: Vec<String> = r
            .methods
            .iter()
            .filter(|m| m.as_str() != "QUERY")
            .cloned()
            .collect();
        if methods.len() != r.methods.len() && !methods.is_empty() {
            unit_gaps.push(Gap {
                class: GapClass::NoEquivalent,
                construct: "the QUERY method".to_owned(),
                location: r.path.clone(),
                evidence: "The generator omits `QUERY` when registering this route, so the route cannot handle PHP's `QUERY` requests.".to_owned(),
                bridge: None,
            });
        }
        let route = ir::Route {
            methods: methods.clone(),
            uri: uri.clone(),
            php_uri: r.uri.clone(),
            domain: r.domain.clone(),
            name: r.name.clone(),
            middleware,
            target: target.clone(),
            php_action: action_label.clone(),
            order: r.order,
        };

        // Can Laravel Rust register it?
        let why = match (&rust_uri, &bad_where) {
            (Err(why), _) => Some(why.clone()),
            (_, Some((p, w))) => Some(format!(
                "The generator cannot parse the `where('{p}', '{w}')` constraint. It rejects PCRE features such as look-around."
            )),
            _ if methods.is_empty() => Some(
                "The route accepts only `QUERY`, which the generator omits from the registered method list.".to_owned(),
            ),
            _ => None,
        };
        if let Some(why) = why {
            b.summary.route_gaps.push(RouteGap {
                route: label.clone(),
                gap: why.clone(),
                class: GapClass::NoEquivalent,
            });
            let mut unit = Unit::new(Kind::Route, format!("route:{label}"), Status::KeptInPhp)
                .reason(
                    "The generator cannot register this route with its PHP pattern and methods.",
                )
                .detail("diff_key", r.diff_key());
            unit.gaps.push(Gap {
                class: GapClass::NoEquivalent,
                construct: "route pattern or method the generator cannot register".to_owned(),
                location: r.path.clone(),
                evidence: why.clone(),
                bridge: None,
            });
            blockers.push(Blocker {
                order: r.order,
                label: label.clone(),
                methods: route.methods.clone(),
                rust: php_uri.to_rust(&r.wheres).ok(),
                facts: crate::route_order::Facts::of(r),
            });
            routes.unregistered.push((route, why));
            b.units.push(unit);
            continue;
        }
        let Ok(rust_uri) = rust_uri else {
            continue;
        };
        b.summary.registered += 1;
        // A SQLite cell guard can reject a particular row. The rest of the handler
        // runs normally, including when another route shares the same translation.
        let body_ok = if !body_ok
            && let RouteTarget::Handler { module, function } = &target
            && let Some(m) = b.handlers.get(module)
            && let Some(h) = m.handlers.iter().find(|h| &h.function == function)
            && let Body::Translated(t) = &h.body
            && t.cut.is_none()
            && t.runtime_gaps.iter().any(|g| {
                matches!(
                    g.construct.as_str(),
                    body::SQLITE_TINY_GAP | body::SQLITE_DATE_GAP
                )
            }) {
            unit_gaps.extend(t.runtime_gaps.iter().cloned());
            true
        } else {
            body_ok
        };
        for (m, reason, class) in &global_stubbed {
            b.summary.route_gaps.push(RouteGap {
                route: label.clone(),
                gap: format!("global middleware `{m}` is a stub that answers 501: {reason}"),
                class: *class,
            });
        }
        stubbed.extend(global_stubbed.iter().cloned());
        let status = if body_ok && stubbed.is_empty() && unit_gaps.is_empty() {
            b.summary.complete += 1;
            Status::Generated
        } else {
            if body_ok && !stubbed.is_empty() {
                b.summary.body_only += 1;
            }
            Status::Partial
        };
        let file = match (is_web, is_api) {
            (true, _) => "src/routes/web.rs",
            (_, true) => "src/routes/api.rs",
            _ => "src/routes/plain.rs",
        };
        let mut unit = Unit::new(Kind::Route, format!("route:{label}"), status)
            .file(file)
            .source(r.path.clone())
            .detail("diff_key", r.diff_key())
            .detail("body", if body_ok { "translated" } else { "stub" })
            .detail("php", &action_label);
        if !stubbed.is_empty() {
            unit = unit.reason(format!(
                "{} {}: {}",
                stubbed.len(),
                crate::report::MIDDLEWARE_STUBBED,
                stubbed
                    .iter()
                    .map(|(m, _, _)| m.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if !body_ok {
            // The target may guard one path or reject the whole handler.
            if let RouteTarget::Handler { module, function } = &target
                && let Some(m) = b.handlers.get(module)
                && let Some(h) = m.handlers.iter().find(|h| &h.function == function)
                && let Body::Translated(t) = &h.body
                && t.cut.is_none()
                && !t.runtime_gaps.is_empty()
            {
                unit = unit.reason(format!(
                    "See `handler:{}` for the scope of the 501 response.",
                    h.php
                ));
            } else {
                unit = unit.reason("handler body is a 501 stub (see its handler unit)");
            }
        }
        if !rust_uri.checks.is_empty() {
            unit = unit.detail(
                "dispatch",
                "matched against PHP's regex in a generated dispatcher",
            );
        }
        unit.gaps = unit_gaps;
        b.units.push(unit);
        let group = match (is_web, is_api) {
            (true, _) => 0,
            (_, true) => 1,
            _ => 2,
        };
        pending.push(Pending {
            group,
            route,
            rust: rust_uri,
            order: r.order,
            unit: format!("route:{label}"),
            label,
            facts: order_facts,
        });
    }

    // Register: one Laravel Rust route per pattern and method. PHP routes that share one, or
    // that need PHP's regex checked, go through a generated dispatcher that tries them in PHP's
    // order and answers 404, as the router does, when none matches.
    let (registered, dispatchers, gaps, _) =
        dispatch(pending.clone(), &blockers, false, &api_prefix);
    // The Laravel Rust target's own registration, in PHP's order across patterns.
    let (order_registered, order_dispatchers, _, not_here) =
        dispatch(pending, &blockers, true, &api_prefix);
    // The routes registered before the analysis (Laravel's health page) come first in both.
    let mut rust_order = ir::RustOrder {
        web: routes.web.clone(),
        api: routes.api.clone(),
        plain: routes.plain.clone(),
        dispatchers: order_dispatchers,
        not_here,
        ..Default::default()
    };
    for (group, route) in order_registered {
        match group {
            0 => rust_order.web.push(route),
            1 => rust_order.api.push(route),
            _ => rust_order.plain.push(route),
        }
    }
    for (unit_id, gap) in gaps {
        if let Some(u) = b.units.iter_mut().find(|u| u.id == unit_id) {
            u.gaps.push(gap);
            if u.status == Status::Forwarded {
                b.summary.forwarded = b.summary.forwarded.saturating_sub(1);
            }
            let was = u.status;
            u.status = was.with_gap();
            if was == Status::Generated {
                b.summary.complete = b.summary.complete.saturating_sub(1);
            }
        }
    }
    for (group, route) in registered {
        match group {
            0 => routes.web.push(route),
            1 => routes.api.push(route),
            _ => routes.plain.push(route),
        }
    }
    if routes.web.is_empty() && rust_order.web.is_empty() {
        routes.web_first.clear();
    }

    // Jobs and commands call the app's functions and services as handlers do: those are
    // translated into the same `src/app_code.rs`.
    let classes = classes(&app, &ctx_fields, &relations);
    let sent = app.sent_jobs.borrow();
    let failing_jobs = (classes.jobs.iter())
        .filter(|j| j.body.is_none() && sent.contains(&j.php_class))
        .filter_map(|j| Some((j.php_class.clone(), j.gaps.first()?.clone())))
        .collect();
    drop(sent);
    let mut decided = b.apply_decisions(facts, answers);
    decided.extend(app.resolve_decided.borrow().iter().cloned());
    b.review.extend(app.reviews.borrow().iter().cloned());
    b.review.sort_by(|a, c| a.unit.cmp(&c.unit));
    b.decisions.extend(app.questions.borrow().iter().cloned());
    let app_fns = app.functions();
    let app_fns_end_tenant = app_fns
        .iter()
        .any(|f| matches!(&f.body, Ok(stmts) if body::session::ends_tenant(stmts)));
    let config_keys = app.config_keys.borrow().clone();
    let queue = app.queue.borrow().clone();

    forward.extend(exact_forward);
    forward.sort_by(|a, b| a.prefix.cmp(&b.prefix));
    let middleware: Vec<ir::MiddlewareStub> = b.stubs.into_values().collect();
    let handlers: Vec<ir::HandlerModule> = b.handlers.into_values().collect();
    // php-session-csrf (fail closed): the `web` routes that may show PHP's flash.
    let own_namespaces: BTreeSet<String> = views.namespace_names().into_iter().collect();
    let composers = crate::flash::view_composers(facts, &own_namespaces);
    let flash_inputs = crate::flash::Inputs {
        routes: &routes,
        dispatchers: &dispatchers,
        handlers: &handlers,
        middleware: &middleware,
        app_fns: &app_fns,
        composers: &composers,
    };
    let flash_readers = crate::flash::readers(&flash_inputs, &views);
    let session_writers = crate::flash::writers(&flash_inputs);
    // The same for the Laravel Rust target's own registration.
    let order_routes = ir::Routes {
        web: rust_order.web.clone(),
        api: rust_order.api.clone(),
        plain: rust_order.plain.clone(),
        ..routes.clone()
    };
    let flash_inputs = crate::flash::Inputs {
        routes: &order_routes,
        dispatchers: &rust_order.dispatchers,
        handlers: &handlers,
        middleware: &middleware,
        app_fns: &app_fns,
        composers: &composers,
    };
    let order_readers = crate::flash::readers(&flash_inputs, &views);
    let order_writers = crate::flash::writers(&flash_inputs);
    rust_order.flash_readers = order_readers;
    rust_order.session_writers = order_writers;
    let validates_first = crate::flash::validates_first(facts, &routes, &handlers, &middleware);
    rust_order.validates_first =
        crate::flash::validates_first(facts, &order_routes, &handlers, &middleware);
    let view_files = views.files();
    let session_user = (reads_user
        && (ends_sessions || app.own_login.get() || routes.web.iter().any(asks_login)))
    .then(|| ir::SessionUser {
        guard: body::adapters::default_guard(facts),
        checks_password: authenticates_sessions,
        verified: verified.ok().filter(|_| {
            let mut web = routes.web.iter().flat_map(|r| &r.middleware);
            web.any(|m| *m == MiddlewareRef::RequireVerifiedUser)
        }),
    });
    Output {
        routes,
        dispatchers,
        rust_order,
        health,
        views: view_files,
        middleware,
        handlers,
        flash_readers,
        session_writers,
        validates_first,
        inputs: b
            .inputs
            .into_values()
            .filter(|m| !m.inputs.is_empty())
            .collect(),
        units: b.units.into_iter().chain(served.units).collect(),
        decisions: b.decisions,
        decided,
        derived: b.derived,
        review: b.review,
        app_fns,
        aggregate_tables: app.aggregate_tables.borrow().clone(),
        config_keys,
        queue,
        summary: b.summary,
        coverage: b.coverage,
        forward,
        disks: served.disks,
        redirects: redirect_routes,
        adapters: app.adapters.uses.borrow().clone(),
        php_guards: app.php_guards.borrow().iter().cloned().collect(),
        session_user,
        own_login: app.own_login.get(),
        own_tokens: app.own_tokens.get(),
        guard_attributes: app.guard_attributes.borrow().iter().cloned().collect(),
        request_context: app.request_context.get(),
        likes: app.likes.get(),
        request_properties: app.request_properties.borrow().iter().cloned().collect(),
        pages: app.pages.get(),
        pivot_writes: app.pivot_writes.get(),
        pivots: app.pivots.get(),
        redirect_session: app.redirect_session.get(),
        pulls_intended: app.pulls_intended.get(),
        views_read_session: views.read_session(),
        records: app.records.borrow().values().cloned().collect(),
        tenant_bodies: app.tenant_used.get(),
        classes,
        failing_jobs,
        http_client: app.http_client.get(),
        php_cache: if app.cache_used.get() {
            app.cache.config.clone()
        } else {
            None
        },
        session_writes: b.session_writes,
        ends_tenant: b.ends_tenant || app_fns_end_tenant,
    }
}

const SUBSTITUTE_BINDINGS: &str = "Illuminate\\Routing\\Middleware\\SubstituteBindings";

/// The gap of a route whose action is in a file that doesn't parse, or any route when such a file
/// reaches the whole app.
fn unparsed_gap(facts: &Facts, class: &str, path: Option<&str>) -> Option<Gap> {
    let file = if class == "Closure" {
        path.and_then(|p| p.rsplit_once(':'))
            .map(|(f, _)| f.to_owned())
    } else {
        facts.class_file(class)
    };
    facts.unparsed().gap(file.as_deref())
}

/// How PHP binds the route's handler parameters, from php-facts' `bindings` (the router's
/// `bindingFieldFor()`, the model's `getRouteKeyName()`): the column each implicit binding
/// queries, or why it isn't translated. It fails closed: php-facts without the route's bindings,
/// or without its middleware (`middleware_expanded`), translate none.
fn route_binds(facts: &Facts, r: &PhpRoute) -> body::RouteBinds {
    let describe = |construct: &str, evidence: String| (construct.to_owned(), evidence);
    let implicit = match (&r.bindings, &r.middleware_expanded) {
        (None, _) => body::RouteBinds::default().implicit,
        (Some(_), None) => Err(describe(
            "route model binding php-facts don't describe",
            format!(
                "`{}`: php-facts carry no `middleware_expanded`, so whether `SubstituteBindings` runs isn't known: run php-facts again",
                r.label()
            ),
        )),
        (Some(_), Some(m)) if !m.iter().any(|c| c == SUBSTITUTE_BINDINGS) => Err(describe(
            "route model binding on a route without `SubstituteBindings`",
            format!(
                "`{}` doesn't run `SubstituteBindings`: PHP's handler gets no bound model",
                r.label()
            ),
        )),
        (Some(bindings), Some(_)) => Ok(bindings
            .iter()
            .map(|b| (b.variable.clone(), binding_column(facts, b)))
            .collect()),
    };
    body::RouteBinds {
        explicit: r.explicit_bindings.clone(),
        implicit,
    }
}

/// The column one implicit binding queries (`binding_column`), or why it isn't translated.
fn binding_column(
    facts: &Facts,
    b: &crate::facts::RouteBinding,
) -> Result<String, (String, String)> {
    let at = |what: &str| format!("`{{{}}}` ({}): {what}", b.parameter, b.class);
    if let Some(e) = &b.error {
        return Err((
            "route model binding php-facts couldn't read".to_owned(),
            at(e),
        ));
    }
    if b.eloquent != Some(true) {
        return Err((
            "route binding of a class that isn't an Eloquent model".to_owned(),
            at("a `UrlRoutable` PHP resolves with its own code"),
        ));
    }
    if !b.resolver_by.is_empty() {
        let by: Vec<String> = b
            .resolver_by
            .iter()
            .map(|(method, file)| format!("{method}() at {file}"))
            .collect();
        return Err((
            "route model binding a model resolves itself".to_owned(),
            at(&by.join(", ")),
        ));
    }
    if crate::models::pinned(facts, &b.class) {
        return Err((
            "route model binding of a model with a connection of its own".to_owned(),
            at("PHP reads it on that connection"),
        ));
    }
    if b.scoped {
        return Err((
            "scoped route model binding".to_owned(),
            at("PHP resolves it through the parent model's relation"),
        ));
    }
    if b.trashed {
        return Err((
            "route model binding with soft-deleted models".to_owned(),
            at("`withTrashed()`"),
        ));
    }
    let Some(field) = b.field.clone().filter(|f| !f.is_empty()) else {
        return Err((
            "route model binding php-facts couldn't read".to_owned(),
            at("no column"),
        ));
    };
    match b.field_from.as_str() {
        // `{post:slug}`: the route names the column.
        "route" => Ok(field),
        // Eloquent's own getRouteKeyName(): the model's key name.
        "model" if b.route_key_by.as_deref() == Some("Illuminate\\Database\\Eloquent\\Model") => {
            Ok(field)
        }
        // The app's getRouteKeyName(): the column it returns, read from its code, when it is a
        // literal; the value php-facts saw at collection may come from config or state.
        "model" => match b
            .route_key_at
            .as_deref()
            .and_then(|a| literal_route_key(facts, a))
        {
            Some(c) if c == field => Ok(field),
            _ => Err((
                "getRouteKeyName() that doesn't return a literal column".to_owned(),
                at(&format!(
                    "{} at {}",
                    b.route_key_by.as_deref().unwrap_or("?"),
                    b.route_key_at.as_deref().unwrap_or("?")
                )),
            )),
        },
        other => Err((
            "route model binding php-facts couldn't read".to_owned(),
            at(&format!("column from `{other}`")),
        )),
    }
}

/// The column a `getRouteKeyName()` at `file:line` returns, when its body is `return '<column>';`.
fn literal_route_key(facts: &Facts, at: &str) -> Option<String> {
    let (file, line) = at.rsplit_once(':')?;
    let line: u32 = line.parse().ok()?;
    let parsed = facts.parse(file)?;
    let method = parsed
        .classes
        .iter()
        .flat_map(|c| c.methods.iter())
        .find(|m| m.name == "getRouteKeyName" && m.line <= line && line <= m.end_line)?;
    match method.body.as_slice() {
        [php::Stmt::Return(_, Some(Expr::Str(column)))] => Some(column.clone()),
        _ => None,
    }
}

/// The controller of Laravel 13's health route (`withRouting(health: '/up')`). Earlier versions
/// register a closure of `ApplicationBuilder`.
const HEALTH_CHECK: &str = "Illuminate\\Foundation\\Http\\HealthCheck";

/// Sanctum's `GET /sanctum/csrf-cookie`: an empty 204, whose `XSRF-TOKEN` cookie the `web` group
/// sets as on any other route. The route's URI and middleware come from php-facts, so the
/// `sanctum.prefix` setting is already in them.
const CSRF_COOKIE: &str = "Laravel\\Sanctum\\Http\\Controllers\\CsrfCookieController@show";

/// The controller of `Route::view()`.
const VIEW_CONTROLLER: &str = "Illuminate\\Routing\\ViewController";

/// Whether this is Laravel's health route, and the generated page can stand for it. A
/// `DiagnosingHealth` listener decides what the `HealthCheck` controller answers, so PHP keeps
/// that route.
fn is_health_route(facts: &Facts, r: &PhpRoute) -> bool {
    if r.action == HEALTH_CHECK {
        return !r.uri.contains('{') && crate::health::page(facts, true).is_ok();
    }
    r.action == "Closure"
        && r.path
            .as_deref()
            .is_none_or(|p| p.contains("Illuminate/Foundation/Configuration"))
        && r.uri.trim_matches('/') == "up"
}

/// A framework or package controller whose whole answer is known, written as the PHP closure
/// that gives it: the body rules translate it as they do the app's own. With the file (and
/// line) it stands for.
fn known_controller(facts: &Facts, r: &PhpRoute) -> Option<(String, php::FunctionLike)> {
    let (at, code) = if r.action == CSRF_COOKIE {
        (
            "vendor/laravel/sanctum/src/Http/Controllers/CsrfCookieController.php".to_owned(),
            "function () { return response()->noContent(); }".to_owned(),
        )
    } else if r.action == VIEW_CONTROLLER && !r.uri.contains('{') && r.domain.is_none() {
        let (at, name) = view_source(facts, r)?;
        (at, format!("function () {{ return view('{name}'); }}"))
    } else {
        return None;
    };
    let file = php::parse(format!("<?php\n$f = {code};\n").as_bytes());
    let closure = file.closures().first().map(|c| (*c).clone())?;
    Some((at, closure))
}

/// Where the one `Route::view()` call behind the route is, and its view, when the call gives the
/// view no data, status or headers. php-facts record a route's `data` only as "an array", so
/// what it holds is read here. A call this doesn't find leaves the route as it was.
fn view_source(facts: &Facts, r: &PhpRoute) -> Option<(String, String)> {
    let default = |key: &str| {
        let list = r.defaults.as_deref()?;
        list.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    };
    let name = default("view")?.as_str()?;
    if default("status")?.as_u64() != Some(200)
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-/:".contains(c))
    {
        return None;
    }
    let uri = r.uri.trim_matches('/');
    let mut calls = 0;
    let mut found = Vec::new();
    for f in route_files(facts) {
        // A file that can't be read may hold the call, with its data.
        let file = facts.parse(&f)?;
        for s in &file.statements {
            php::visit_stmt(s, &mut |e| {
                let (Expr::StaticCall { method, args, .. } | Expr::MethodCall { method, args, .. }) =
                    e
                else {
                    return;
                };
                // `->defaults('data', [..])` after the call changes what the view gets.
                if method == "defaults" {
                    calls += 2;
                }
                if method != "view"
                    || !matches!(Expr::positional(args, 1), Some(Expr::Str(v)) if v == name)
                {
                    return;
                }
                calls += 1;
                if args.len() == 2
                    && let Some(Expr::Str(from)) = Expr::positional(args, 0)
                    && (uri == from.trim_matches('/')
                        || uri.ends_with(&format!("/{}", from.trim_matches('/'))))
                {
                    found.push(format!("{f}:{}", s.line()));
                }
            });
        }
    }
    match found.as_slice() {
        [at] if calls == 1 => Some((at.clone(), name.to_owned())),
        _ => None,
    }
}

/// The package that owns a route, when the route is the package's own code (a controller, a
/// Filament page, a Livewire component, a closure in `vendor/`), with the evidence. Laravel's
/// own routes (`laravel/framework`) aren't a package: they have Laravel Rust counterparts.
fn forwarded_package(facts: &Facts, r: &PhpRoute) -> Option<(String, String)> {
    if r.action == CSRF_COOKIE && !r.uri.contains('{') {
        return None;
    }
    if r.action == "Closure" {
        let path = r.path.as_deref()?;
        let file = path.rsplit_once(':').map_or(path, |(f, _)| f);
        let rest = file.strip_prefix("vendor/")?;
        let package = rest.split('/').take(2).collect::<Vec<_>>().join("/");
        if package == "laravel/framework" {
            return None;
        }
        return Some((
            package.clone(),
            format!(
                "`{}` is registered by `{package}` ({file}). The package requires the entire request in PHP",
                r.uri
            ),
        ));
    }
    let class = r
        .action
        .split_once('@')
        .map_or(r.action.as_str(), |(c, _)| c);
    if class.starts_with("Illuminate\\") {
        return None;
    }
    let (construct, why) = package_of(facts, class)?;
    let package = match construct.as_str() {
        "Filament page or resource" => "filament/filament".to_owned(),
        "Livewire component" => "livewire/livewire".to_owned(),
        other => other.trim_end_matches(" route").to_owned(),
    };
    Some((
        package,
        format!("{why}. PHP must handle the entire request"),
    ))
}

/// The package a (b) gap names: its construct's class or function, or its evidence.
fn package_of_gap(g: &Gap) -> String {
    let text = format!("{} {}", g.construct, g.evidence);
    for (needle, package) in [
        ("Filament", "filament/filament"),
        ("Livewire", "livewire/livewire"),
        ("tenancy", "stancl/tenancy"),
        ("Stancl", "stancl/tenancy"),
    ] {
        if text.contains(needle) {
            return package.to_owned();
        }
    }
    g.construct.clone()
}

/// Whether `uri` is `prefix` or below it, by whole segments.
fn under(uri: &str, prefix: &str) -> bool {
    uri == prefix
        || uri
            .strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Whether a segment of a path is computed from `APP_KEY`, so no literal prefix has it. Livewire's own
/// first segment is one the bridge can write (`{livewire}`).
fn keyed(at: usize, segment: &str) -> bool {
    let livewire =
        at == 0 && segment.strip_prefix("livewire-") == Some(crate::connector::LIVEWIRE_KEY);
    !livewire
        && [crate::connector::LIVEWIRE_KEY, crate::connector::APP_KEY]
            .iter()
            .any(|token| segment.contains(token))
}

/// The `http_forward` prefixes: for each package route, the shortest run of its leading
/// literal segments that holds no route of the Rust app's own; prefixes under a shorter one
/// are merged into it. Returns the prefixes and each forwarded route's prefix (by label). A
/// route whose path starts with a parameter, or whose every literal prefix also holds an own
/// route, gets none.
fn forward_prefixes(
    routes: &[&PhpRoute],
    owners: &BTreeMap<String, (String, String)>,
    own: &[String],
) -> (Vec<ir::ForwardPrefix>, BTreeMap<String, String>) {
    let mut chosen: BTreeMap<String, String> = BTreeMap::new();
    for r in routes {
        if !owners.contains_key(&r.label()) {
            continue;
        }
        let literal: Vec<&str> = r
            .uri
            .trim_matches('/')
            .split('/')
            .enumerate()
            .take_while(|(i, s)| !s.contains('{') && !s.is_empty() && !keyed(*i, s))
            .map(|(_, s)| s)
            .collect();
        for k in 1..=literal.len() {
            let candidate = format!("/{}", literal[..k].join("/"));
            if !own.iter().any(|o| under(o, &candidate)) {
                chosen.insert(r.label(), candidate);
                break;
            }
        }
    }
    let mut prefixes: Vec<String> = chosen.values().cloned().collect();
    prefixes.sort();
    prefixes.dedup();
    let kept: Vec<String> = prefixes
        .iter()
        .filter(|p| !prefixes.iter().any(|q| q != *p && under(p, q)))
        .cloned()
        .collect();
    let mut out: Vec<ir::ForwardPrefix> = Vec::new();
    let mut prefix_of = BTreeMap::new();
    for (label, p) in &chosen {
        let Some(top) = kept.iter().find(|k| under(p, k)) else {
            continue;
        };
        prefix_of.insert(label.clone(), top.clone());
        let session = routes
            .iter()
            .any(|r| r.label() == *label && starts_session(r));
        let package = owners
            .get(label)
            .map(|(p, _)| p.clone())
            .unwrap_or_default();
        match out.iter_mut().find(|f| &f.prefix == top) {
            Some(f) => {
                f.routes += 1;
                f.session |= session;
                if !f.packages.contains(&package) {
                    f.packages.push(package);
                    f.packages.sort();
                }
            }
            None => out.push(ir::ForwardPrefix {
                prefix: top.clone(),
                packages: vec![package],
                routes: 1,
                session,
            }),
        }
    }
    out.sort_by(|a, b| a.prefix.cmp(&b.prefix));
    (out, prefix_of)
}

/// A route ready to register, before the routes that share its pattern are known.
#[derive(Clone)]
struct Pending {
    /// 0 web, 1 api, 2 neither.
    group: u8,
    route: ir::Route,
    rust: RustUri,
    order: Option<usize>,
    unit: String,
    label: String,
    /// What PHP's order against laravel-rust's router depends on (route_order.rs).
    facts: crate::route_order::Facts,
}

/// A PHP route the generated app doesn't register (Laravel Rust can't express it): an earlier
/// route that PHP would try before a later one the app does register.
struct Blocker {
    order: Option<usize>,
    label: String,
    methods: Vec<String>,
    rust: Option<RustUri>,
    facts: crate::route_order::Facts,
}

/// Where a dispatcher's candidate comes from: one of the app's routes, or a route it doesn't
/// register (which answers 501 there), which PHP tries before the routes of the pattern or after
/// them (where PHP passes over them).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    Route(usize),
    Blocked(usize),
    BlockedAfter(usize),
}

type Registered = Vec<(u8, ir::Route)>;

/// What [`dispatch`] gives: the routes to register, the dispatchers, the gaps by unit, and the
/// route units the Rust target answers with 501 (unit, reason).
type Dispatched = (
    Registered,
    Vec<ir::Dispatcher>,
    Vec<(String, Gap)>,
    Vec<(String, String)>,
);

/// (group, domain, path shape).
type PathKey = (u8, Option<String>, String);

/// Groups the routes by Laravel Rust pattern: a route whose pattern and methods no other route
/// shares, and that needs no regex check, is registered as it is; the others go through a
/// dispatcher, one per pattern and overlapping methods, which tries them in PHP's order.
///
/// PHP's order across patterns (route_order.rs): where PHP tries a route `x` before a later route
/// `y` that matchit would take first on a path both match, the paths both match get a pattern of
/// their own, the two routes' intersection (or `y`'s pattern, when `x` covers all of it), whose
/// dispatcher tries `x` and `y` in PHP's order. matchit takes that pattern before `y`'s and `x`'s,
/// being more specific than both. Where a dispatcher can't express the pair, both routes answer
/// 501 (not translated here); the last value lists them with the reason.
fn dispatch(
    pending: Vec<Pending>,
    blockers: &[Blocker],
    in_php_order: bool,
    api_prefix: &str,
) -> Dispatched {
    let (injected, pair_not_here) = if in_php_order {
        order_pairs(&pending, blockers)
    } else {
        (Vec::new(), BTreeMap::new())
    };
    // A route with a constraint a check of its value can't decide answers 501 on its pattern
    // (its check takes any value), whatever the order.
    let mut not_here: BTreeMap<usize, String> = pending
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            p.facts.unchecked.as_ref().map(|why| {
                (
                    i,
                    format!(
                        "a check of the parameter's value can't decide what PHP matches: {why}"
                    ),
                )
            })
        })
        .collect();
    for (i, why) in pair_not_here {
        not_here.entry(i).or_insert(why);
    }
    let keys_of: Vec<PathKey> = pending
        .iter()
        .map(|p| (p.group, p.route.domain.clone(), path_shape(&p.rust.uri)))
        .collect();
    // Foreign candidates by pattern, and the patterns the intersections add.
    let mut foreign: BTreeMap<PathKey, Vec<Source>> = BTreeMap::new();
    let mut added: Vec<(PathKey, String, usize)> = Vec::new();
    for (y, source, uri) in &injected {
        let key = (
            pending[*y].group,
            pending[*y].route.domain.clone(),
            path_shape(uri),
        );
        let list = foreign.entry(key.clone()).or_default();
        if !list.contains(source) {
            list.push(*source);
        }
        if key != keys_of[*y] {
            if !list.contains(&Source::Route(*y)) {
                list.push(Source::Route(*y));
            }
            if !keys_of.contains(&key) && !added.iter().any(|(k, _, _)| *k == key) {
                added.push((key, uri.clone(), *y));
            }
        }
    }
    let not_here_of = |i: usize| not_here.get(&i).cloned();
    let not_here_units: Vec<(String, String)> = not_here
        .iter()
        .map(|(i, why)| (pending[*i].unit.clone(), why.clone()))
        .collect();

    let mut keys: Vec<PathKey> = Vec::new();
    let mut by: BTreeMap<PathKey, Vec<(usize, Pending)>> = BTreeMap::new();
    let originals: Vec<Pending> = pending.clone();
    for (i, p) in pending.into_iter().enumerate() {
        // Laravel Rust's router (matchit) rejects two routes whose parameters sit at the same
        // place under different names, or a parameter where another has a wildcard, whatever
        // their methods: they are one path.
        let key = keys_of[i].clone();
        if !by.contains_key(&key) {
            keys.push(key.clone());
        }
        by.entry(key).or_default().push((i, p));
    }
    for (key, _, _) in &added {
        keys.push(key.clone());
    }
    let mut registered = Vec::new();
    let mut dispatchers = Vec::new();
    let mut gaps = Vec::new();
    let mut names = BTreeSet::new();
    for key in keys {
        let list = by.remove(&key).unwrap_or_default();
        let sources = foreign.remove(&key).unwrap_or_default();
        let own_not_here = list.iter().any(|(i, _)| not_here.contains_key(i));
        if !list.is_empty() && sources.is_empty() && !own_not_here {
            let same_uri = list.iter().all(|(_, p)| p.rust.uri == list[0].1.rust.uri);
            let plain = list
                .iter()
                .all(|(_, p)| p.rust.checks.is_empty() && p.rust.bare.is_none());
            let disjoint = list.iter().enumerate().all(|(i, (_, a))| {
                list[i + 1..].iter().all(|(_, b)| {
                    method_set(&a.route.methods).is_disjoint(&method_set(&b.route.methods))
                })
            });
            if same_uri && plain && disjoint {
                for (_, p) in list {
                    registered.push((p.group, p.route));
                }
                continue;
            }
        }
        // The pattern: the own routes' canonical URI, or the intersection's.
        let component = if list.is_empty() {
            Vec::new()
        } else {
            canonical(list)
        };
        let (uri, group, domain, php_first, first_order, first_label, middleware, bare_uri) =
            match component.first() {
                Some((_, first)) => (
                    first.rust.uri.clone(),
                    first.group,
                    first.route.domain.clone(),
                    first.route.php_uri.clone(),
                    first.order,
                    first.label.clone(),
                    first.route.middleware.clone(),
                    first.rust.bare.clone(),
                ),
                None => {
                    let (_, uri, y) = added
                        .iter()
                        .find(|(k, _, _)| *k == key)
                        .cloned()
                        .unwrap_or_default();
                    let o = &originals[y];
                    (
                        uri,
                        key.0,
                        key.1.clone(),
                        o.route.php_uri.clone(),
                        o.order,
                        o.label.clone(),
                        o.route.middleware.clone(),
                        None,
                    )
                }
            };
        // Every candidate, in PHP's order: (order, own route's index, candidate, own and plain).
        let mut candidates: Vec<(Option<usize>, usize, ir::DispatchCandidate, Option<usize>)> =
            Vec::new();
        for (i, p) in &component {
            if p.route.middleware != middleware {
                gaps.push((
                    p.unit.clone(),
                    Gap {
                        class: GapClass::NotYet,
                        construct: "routes on one pattern with different middleware".to_owned(),
                        location: None,
                        evidence: format!(
                            "`{}` shares the generated pattern `{}` with `{}`. Their middleware differs, and the dispatcher cannot preserve both stacks.",
                            p.label, uri, first_label
                        ),
                        bridge: None,
                    },
                ));
            }
            let candidate = match (&p.route.target, not_here_of(*i)) {
                (_, Some(why)) => {
                    Some(not_here_candidate(&p.label, &p.route.methods, &p.rust, why))
                }
                (RouteTarget::Handler { module, function }, None) if module != REDIRECTS_MODULE => {
                    Some(ir::DispatchCandidate {
                        php_route: p.label.clone(),
                        methods: p.route.methods.clone(),
                        checks: p.rust.checks.clone(),
                        params: p.rust.params.clone(),
                        module: module.clone(),
                        function: function.clone(),
                        constants: Vec::new(),
                        not_here: None,
                    })
                }
                _ => {
                    gaps.push((
                        p.unit.clone(),
                        Gap {
                            class: GapClass::NotYet,
                            construct: "redirect route behind a dispatcher".to_owned(),
                            location: None,
                            evidence: format!("`{}` needs PHP's regex checked", p.label),
                            bridge: None,
                        },
                    ));
                    None
                }
            };
            if let Some(c) = candidate {
                let plain_own =
                    (p.rust.checks.is_empty() && not_here_of(*i).is_none()).then_some(*i);
                candidates.push((p.order, *i, c, plain_own));
            }
        }
        for source in &sources {
            let (order, index, candidate) = match source {
                Source::Route(x) => {
                    if component.iter().any(|(i, _)| i == x) {
                        continue;
                    }
                    let o = &originals[*x];
                    let why = not_here_of(*x).or_else(|| match &o.route.target {
                        RouteTarget::Handler { module, .. } if module != REDIRECTS_MODULE => None,
                        _ => Some(format!(
                            "`{}` is a redirect route, which a dispatcher can't run",
                            o.label
                        )),
                    });
                    let (module, function) = match &o.route.target {
                        RouteTarget::Handler { module, function } => {
                            (module.clone(), function.clone())
                        }
                        RouteTarget::Dispatch { function } => (String::new(), function.clone()),
                    };
                    (
                        o.order,
                        *x,
                        joined_candidate(
                            &o.label,
                            &o.route.methods,
                            Some(&o.rust),
                            &module,
                            &function,
                            &uri,
                            why,
                        ),
                    )
                }
                Source::Blocked(b) | Source::BlockedAfter(b) => {
                    let blocker = &blockers[*b];
                    let why = if matches!(source, Source::Blocked(_)) {
                        format!(
                            "PHP tries `{}` first on these paths, and the generated app doesn't register it",
                            blocker.label
                        )
                    } else {
                        format!(
                            "PHP passes over the routes before `{}` to it on these paths (another method, or a constraint that fails), and the generated app doesn't register it",
                            blocker.label
                        )
                    };
                    let candidate = if matches!(source, Source::Blocked(_)) {
                        blocker.rust.as_ref().and_then(|rust| {
                            foreign_candidate(
                                &blocker.label,
                                &blocker.methods,
                                rust,
                                "",
                                "",
                                &uri,
                                Some(why),
                            )
                            .ok()
                        })
                    } else {
                        joined_candidate(
                            &blocker.label,
                            &blocker.methods,
                            blocker.rust.as_ref(),
                            "",
                            "",
                            &uri,
                            Some(why),
                        )
                    };
                    (blocker.order, usize::MAX, candidate)
                }
            };
            if let Some(c) = candidate {
                candidates.push((order, index, c, None));
            }
        }
        if candidates.is_empty() {
            continue;
        }
        candidates.sort_by_key(|(order, i, _, _)| (order.unwrap_or(usize::MAX), *i));

        // Per method: a method only one plain own route takes on this pattern is registered on
        // that route itself (it keeps every extractor its handler reads); the dispatcher takes
        // the methods several candidates share, or that a foreign or 501 candidate takes.
        let mut units: Vec<Vec<String>> = Vec::new();
        for (_, _, c, _) in &candidates {
            for m in &c.methods {
                let unit = method_unit(m);
                if !units.contains(&unit) {
                    units.push(unit);
                }
            }
        }
        let mut direct: BTreeMap<usize, Vec<String>> = BTreeMap::new();
        let mut shared: Vec<String> = Vec::new();
        for unit in &units {
            let takers: Vec<&(Option<usize>, usize, ir::DispatchCandidate, Option<usize>)> =
                candidates
                    .iter()
                    .filter(|(_, _, c, _)| c.methods.iter().any(|m| unit.contains(m)))
                    .collect();
            let own_direct = match takers.as_slice() {
                [(_, _, _, Some(i))] => component
                    .iter()
                    .find(|(j, _)| j == i)
                    .filter(|(_, p)| {
                        p.rust.uri == uri
                            && p.rust.bare.is_none()
                            && p.route.middleware == middleware
                    })
                    .map(|_| *i),
                _ => None,
            };
            match own_direct.filter(|_| !sources.is_empty() || own_not_here) {
                Some(i) => direct.entry(i).or_default().extend(unit.iter().cloned()),
                None => shared.extend(unit.iter().cloned()),
            }
        }
        for (i, p) in &component {
            if let Some(methods) = direct.get(i) {
                let mut route = p.route.clone();
                route.uri = uri.clone();
                route.methods = p
                    .route
                    .methods
                    .iter()
                    .filter(|m| methods.contains(m))
                    .cloned()
                    .collect();
                registered.push((group, route));
            }
        }
        if shared.is_empty() {
            continue;
        }
        let candidates: Vec<ir::DispatchCandidate> = candidates
            .into_iter()
            .filter(|(_, _, c, _)| c.methods.iter().any(|m| shared.contains(m)))
            .map(|(_, _, c, _)| c)
            .collect();
        let function = names::unique(
            names::ident(&format!("dispatch_{}", names::snake(&uri))),
            &mut names,
        );
        let mut method_list: BTreeSet<String> = BTreeSet::new();
        for c in &candidates {
            for m in &c.methods {
                if shared.contains(m) {
                    method_list.insert(m.clone());
                }
            }
        }
        let methods: Vec<String> = method_list.into_iter().collect();
        let check_method = candidates
            .iter()
            .any(|c| method_set(&c.methods) != method_set(&candidates[0].methods))
            || candidates
                .iter()
                .any(|c| c.methods.iter().any(|m| !shared.contains(m)));
        let mut php_uris: Vec<String> = candidates
            .iter()
            .map(|c| {
                c.php_route
                    .split_once(' ')
                    .map_or(c.php_route.as_str(), |(_, u)| u)
                    .to_owned()
            })
            .collect();
        php_uris.dedup();
        let _ = php_first;
        if let Some(bare) = &bare_uri {
            registered.push((
                group,
                ir::Route {
                    methods: methods.clone(),
                    uri: bare.clone(),
                    php_uri: php_uris.first().cloned().unwrap_or_default(),
                    domain: domain.clone(),
                    name: None,
                    middleware: middleware.clone(),
                    target: RouteTarget::Dispatch {
                        function: format!("{function}_bare"),
                    },
                    php_action: "dispatcher (without the optional parameter)".to_owned(),
                    order: first_order,
                },
            ));
        }
        registered.push((
            group,
            ir::Route {
                methods,
                uri: uri.clone(),
                php_uri: php_uris.join(", "),
                domain,
                name: None,
                middleware,
                target: RouteTarget::Dispatch {
                    function: function.clone(),
                },
                php_action: "dispatcher".to_owned(),
                order: first_order,
            },
        ));
        dispatchers.push(ir::Dispatcher {
            function,
            uri,
            candidates,
            check_method,
            bare_uri,
            elsewhere: Vec::new(),
        });
    }
    if in_php_order {
        add_miss_routes(&mut registered, &mut dispatchers, api_prefix);
    }
    (registered, dispatchers, gaps, not_here_units)
}

/// Where a dispatcher has a candidate with a check (a constraint), PHP answers a request on its
/// path that no route takes with the methods of the routes whose regex matches the path (a `405`,
/// or an `OPTIONS` request's `200`), or a `404` when none does: the checks decide. Laravel Rust's
/// router would answer every method the path lacks with its own `405`, whatever the checks say.
/// So the dispatcher is also registered for every method no route takes on its path, outside any
/// middleware group (PHP runs no middleware for a request no route takes), and checks the method;
/// the methods the path's other routes take count in its `Allow` ([`ir::Dispatcher::elsewhere`]).
fn add_miss_routes(
    registered: &mut Registered,
    dispatchers: &mut [ir::Dispatcher],
    api_prefix: &str,
) {
    // The path Laravel Rust registers a route of the group on (the `api` group's prefix).
    let full = |group: u8, uri: &str| -> String {
        let prefix = api_prefix.trim_matches('/');
        if group == 1 && !prefix.is_empty() {
            format!("/{prefix}{}", if uri == "/" { "" } else { uri })
        } else {
            uri.to_owned()
        }
    };
    let mut added: Registered = Vec::new();
    for d in dispatchers.iter_mut() {
        if d.candidates.iter().all(|c| c.checks.is_empty()) {
            continue;
        }
        let is_own = |r: &ir::Route| matches!(&r.target, RouteTarget::Dispatch { function } if *function == d.function);
        let Some((group, own)) = registered.iter().find(|(_, r)| is_own(r)) else {
            continue;
        };
        let shape = path_shape(&full(*group, &own.uri));
        let mut elsewhere: BTreeSet<String> = BTreeSet::new();
        for (g, r) in registered.iter() {
            if !is_own(r) && r.domain == own.domain && path_shape(&full(*g, &r.uri)) == shape {
                elsewhere.extend(method_set(&r.methods));
            }
        }
        let mut taken = method_set(&own.methods);
        taken.extend(elsewhere.iter().cloned());
        let methods: Vec<String> = ["DELETE", "GET", "HEAD", "OPTIONS", "PATCH", "POST", "PUT"]
            .into_iter()
            .filter(|m| !taken.contains(*m))
            .map(str::to_owned)
            .collect();
        if methods.is_empty() {
            continue;
        }
        d.check_method = true;
        d.elsewhere = elsewhere.into_iter().collect();
        added.push((
            2,
            ir::Route {
                methods,
                uri: full(*group, &own.uri),
                php_uri: own.php_uri.clone(),
                domain: own.domain.clone(),
                name: None,
                middleware: Vec::new(),
                target: RouteTarget::Dispatch {
                    function: d.function.clone(),
                },
                php_action: "dispatcher (the methods no route takes on its path)".to_owned(),
                order: own.order,
            },
        ));
    }
    registered.extend(added);
}

/// The methods Laravel Rust registers together: `GET` with `HEAD`, any other alone.
fn method_unit(m: &str) -> Vec<String> {
    match m {
        "GET" | "HEAD" => vec!["GET".to_owned(), "HEAD".to_owned()],
        other => vec![other.to_owned()],
    }
}

/// The pairs of routes PHP orders differently from matchit (route_order.rs), `x` registered
/// before `y`: the route matchit doesn't take on the paths both match joins the dispatcher of
/// those paths (the route matchit takes there, the other one, and that pattern: their
/// intersection), `x` where matchit takes the later `y` first, `y` where PHP passes over `x`
/// (for a method no route on `x`'s pattern takes, or where a constraint of `x`'s fails). Where a
/// dispatcher can't keep PHP's order, the routes the connector keeps on PHP answer 501, with the
/// reason: both where matchit takes `y` first, `y` where PHP passes over `x` (`x` answers the
/// paths PHP gives it as PHP does); the joined one is a 501 candidate on the host's paths where
/// it takes a method the host doesn't. An earlier route the app doesn't register joins as a 501
/// candidate (matchit can't take it, so only the first case applies; a later one where PHP passes
/// over a route to it).
#[allow(clippy::type_complexity)]
fn order_pairs(
    pending: &[Pending],
    blockers: &[Blocker],
) -> (Vec<(usize, Source, String)>, BTreeMap<usize, String>) {
    use crate::route_order::{
        OrderDiffers, order_differs, order_disagrees, order_resolution, pass_resolution, taken,
        takes_every_method_of,
    };
    let mut injected = Vec::new();
    let mut not_here: BTreeMap<usize, String> = BTreeMap::new();
    let before = |a: Option<usize>, b: Option<usize>| matches!((a, b), (Some(a), Some(b)) if a < b);
    // The methods PHP finds a route for on every path of `x`'s, from the routes before `until`
    // (the connector's table compiler counts every route, the app's or not: so does this).
    let taken_before = |x: usize, until: Option<usize>| {
        taken(
            &pending[x].facts,
            pending
                .iter()
                .enumerate()
                .filter(|(s, p)| *s != x && before(p.order, until))
                .map(|(_, p)| &p.facts)
                .chain(
                    blockers
                        .iter()
                        .filter(|b| before(b.order, until))
                        .map(|b| &b.facts),
                ),
        )
    };
    // The host's paths the joined route may share: their intersection, or the host's whole
    // pattern where none can be computed (a wildcard, an optional parameter).
    let shared = |host: &RustUri, joined: Option<&RustUri>| {
        joined
            .and_then(|j| intersection(&host.uri, &j.uri))
            .unwrap_or_else(|| host.uri.clone())
    };
    for (x, px) in pending.iter().enumerate() {
        for (y, py) in pending.iter().enumerate() {
            if !before(px.order, py.order) {
                continue;
            }
            let Some(how) = order_differs(&px.facts, &py.facts, &taken_before(x, py.order)) else {
                continue;
            };
            let (host, joined) = match how {
                OrderDiffers::LaterFirst => (y, x),
                OrderDiffers::PassedOver => (x, y),
            };
            let resolved = match how {
                OrderDiffers::LaterFirst => order_resolution(&px.facts, &py.facts),
                OrderDiffers::PassedOver => pass_resolution(&px.facts, &py.facts),
            };
            // The host's dispatcher tries the joined route in PHP's order: the later route's
            // tries the earlier one first, the earlier route's passes on to the later one, on the
            // pattern Laravel Rust's router takes for the paths both match.
            let Err(cause) = resolved else {
                if let Some(uri) = intersection(&px.rust.uri, &py.rust.uri) {
                    injected.push((host, Source::Route(joined), uri));
                }
                continue;
            };
            match how {
                OrderDiffers::LaterFirst => {
                    let why = format!(
                        "PHP tries `{}` before `{}`, which the generated app's router takes first on a path both match, and a dispatcher can't keep PHP's order there: {cause}",
                        px.label, py.label
                    );
                    not_here.entry(x).or_insert_with(|| why.clone());
                    not_here.entry(y).or_insert(why);
                }
                OrderDiffers::PassedOver => {
                    not_here.entry(y).or_insert_with(|| format!(
                        "PHP passes over `{}` to `{}` on a path both match (another method, or a constraint that fails), where the generated app's router takes the first, and a dispatcher can't run the second there: {cause}",
                        px.label, py.label
                    ));
                }
            }
            // Where the joined route takes a method the host doesn't, it is a 501 candidate on
            // the host's paths: never the router's 405 where PHP's answer is the joined route's.
            if !takes_every_method_of(&pending[host].facts, &pending[joined].facts)
                || matches!(how, OrderDiffers::PassedOver)
            {
                let uri = shared(&pending[host].rust, Some(&pending[joined].rust));
                injected.push((host, Source::Route(joined), uri));
            }
        }
    }
    for (b, blocker) in blockers.iter().enumerate() {
        for (y, py) in pending.iter().enumerate() {
            if !before(blocker.order, py.order)
                || !order_disagrees(&blocker.facts.shape, &py.facts.shape)
            {
                continue;
            }
            let uri = match (order_resolution(&blocker.facts, &py.facts), &blocker.rust) {
                (Ok(()), Some(rust)) => intersection(&rust.uri, &py.rust.uri),
                _ => None,
            };
            match uri {
                Some(uri) => injected.push((y, Source::Blocked(b), uri)),
                None => {
                    not_here.entry(y).or_insert_with(|| format!(
                        "PHP tries `{}` before `{}`, which the generated app's router takes first on a path both match, and the generated app doesn't register `{}`",
                        blocker.label, py.label, blocker.label
                    ));
                }
            }
        }
    }
    // A later route the app doesn't register answers 501 on the paths PHP passes over `x` to it;
    // `x` answers the paths PHP gives it as PHP does.
    for (x, px) in pending.iter().enumerate() {
        for (b, blocker) in blockers.iter().enumerate() {
            if !before(px.order, blocker.order)
                || order_differs(&px.facts, &blocker.facts, &taken_before(x, blocker.order))
                    != Some(OrderDiffers::PassedOver)
            {
                continue;
            }
            let uri = shared(&px.rust, blocker.rust.as_ref());
            injected.push((x, Source::BlockedAfter(b), uri));
        }
    }
    (injected, not_here)
}

/// A Laravel Rust pattern's segment, for the intersections and the foreign candidates: text, a
/// parameter with the text before it, or a wildcard.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PatSeg {
    Text(String),
    Param { prefix: String, name: String },
    Rest(String),
}

fn pattern_segments(uri: &str) -> Vec<PatSeg> {
    uri.trim_start_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|s| match s.find('{') {
            None => PatSeg::Text(s.to_owned()),
            Some(i) => {
                let inner = s[i + 1..].trim_end_matches('}').trim_end_matches('?');
                match inner.strip_prefix('*') {
                    Some(name) => PatSeg::Rest(name.to_owned()),
                    None => PatSeg::Param {
                        prefix: s[..i].to_owned(),
                        name: inner.to_owned(),
                    },
                }
            }
        })
        .collect()
}

/// The pattern of the paths two plain patterns both match: per segment the more specific (text
/// over a parameter; `y`'s parameter where both have one), or `None` when no path matches both.
fn intersection(x: &str, y: &str) -> Option<String> {
    let (xs, ys) = (pattern_segments(x), pattern_segments(y));
    if xs.len() != ys.len() {
        return None;
    }
    let mut out = String::new();
    for (a, b) in xs.iter().zip(&ys) {
        out.push('/');
        match (a, b) {
            (PatSeg::Text(t), PatSeg::Text(u)) if t == u => out.push_str(t),
            (PatSeg::Text(_), PatSeg::Text(_)) => return None,
            (PatSeg::Text(t), PatSeg::Param { prefix, .. })
            | (PatSeg::Param { prefix, .. }, PatSeg::Text(t)) => {
                if !t.starts_with(prefix.as_str()) || t.len() == prefix.len() {
                    return None;
                }
                out.push_str(t);
            }
            (PatSeg::Param { prefix: p, .. }, PatSeg::Param { prefix: q, name }) if p == q => {
                out.push_str(&format!("{q}{{{name}}}"));
            }
            _ => return None,
        }
    }
    if out.is_empty() {
        out.push('/');
    }
    Some(out)
}

/// A candidate that answers 501 (not translated here) on the paths its route matches: the
/// route's own checks, its PHP route for the route check.
fn not_here_candidate(
    label: &str,
    methods: &[String],
    rust: &RustUri,
    why: String,
) -> ir::DispatchCandidate {
    ir::DispatchCandidate {
        php_route: label.to_owned(),
        methods: methods.to_vec(),
        checks: rust.checks.clone(),
        params: rust.params.clone(),
        module: String::new(),
        function: String::new(),
        constants: Vec::new(),
        not_here: Some(why),
    }
}

/// Why [`foreign_candidate`] gives no candidate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Miss {
    /// No path matches both.
    NoPath,
    /// The route's segments don't lay over the pattern's (a wildcard, an optional parameter
    /// matching no segment, parameters with different text before them).
    CantMap,
}

/// Another pattern's route as a candidate on `uri`, or, when it can't be laid over the pattern
/// and `why` is given, a 501 candidate on every path of the pattern (`why`: the candidate answers
/// 501 with it).
fn joined_candidate(
    label: &str,
    methods: &[String],
    rust: Option<&RustUri>,
    module: &str,
    function: &str,
    uri: &str,
    why: Option<String>,
) -> Option<ir::DispatchCandidate> {
    let found = match rust {
        Some(rust) => foreign_candidate(label, methods, rust, module, function, uri, why.clone()),
        None => Err(Miss::CantMap),
    };
    match (found, why) {
        (Ok(c), _) => Some(c),
        (Err(Miss::CantMap), Some(why)) => Some(ir::DispatchCandidate {
            php_route: label.to_owned(),
            methods: methods.to_vec(),
            checks: Vec::new(),
            params: Vec::new(),
            module: String::new(),
            function: String::new(),
            constants: Vec::new(),
            not_here: Some(why),
        }),
        _ => None,
    }
}

/// Another pattern's route as a candidate on `uri`: its segments laid over the pattern's. Where
/// the pattern has text and the route a parameter, the parameter's value is that text (checked
/// against the route's constraint here: no match, no candidate); where the pattern has a
/// parameter and the route text, a check that the value is that text; where both have a
/// parameter, the route's own check on the pattern's parameter. `why`: the candidate answers 501
/// with it.
fn foreign_candidate(
    label: &str,
    methods: &[String],
    rust: &RustUri,
    module: &str,
    function: &str,
    uri: &str,
    why: Option<String>,
) -> Result<ir::DispatchCandidate, Miss> {
    use Miss::{CantMap, NoPath};
    let (xs, cs) = (pattern_segments(&rust.uri), pattern_segments(uri));
    if xs.len() != cs.len() || rust.bare.is_some() {
        return Err(CantMap);
    }
    let check_of = |name: &str| {
        rust.checks
            .iter()
            .find(|(p, _)| p == name)
            .map(|(_, r)| r.clone())
    };
    let mut checks: Vec<(String, String)> = Vec::new();
    // The route's Laravel Rust parameter -> the pattern's parameter, or a constant value.
    let mut mapped: BTreeMap<String, Result<String, String>> = BTreeMap::new();
    for (x, c) in xs.iter().zip(&cs) {
        match (x, c) {
            (PatSeg::Text(t), PatSeg::Text(u)) => {
                if t != u {
                    return Err(NoPath);
                }
            }
            (PatSeg::Text(t), PatSeg::Param { prefix, name }) => {
                let rest = t.strip_prefix(prefix.as_str()).ok_or(NoPath)?;
                checks.push((name.clone(), format!("(?s)^{}$", regex::escape(rest))));
            }
            (PatSeg::Text(t), PatSeg::Rest(name)) => {
                checks.push((name.clone(), format!("(?s)^{}$", regex::escape(t))));
            }
            (PatSeg::Param { prefix, name }, PatSeg::Text(u)) => {
                let value = u
                    .strip_prefix(prefix.as_str())
                    .filter(|v| !v.is_empty())
                    .ok_or(NoPath)?;
                if let Some(re) = check_of(name)
                    && !regex::Regex::new(&re).map_err(|_| CantMap)?.is_match(value)
                {
                    return Err(NoPath);
                }
                mapped.insert(name.clone(), Err(value.to_owned()));
            }
            (
                PatSeg::Param { prefix: p, name },
                PatSeg::Param {
                    prefix: q,
                    name: cn,
                },
            ) => {
                if p != q {
                    return Err(CantMap);
                }
                if let Some(re) = check_of(name) {
                    checks.push((cn.clone(), re));
                }
                mapped.insert(name.clone(), Ok(cn.clone()));
            }
            (PatSeg::Param { prefix, name }, PatSeg::Rest(cn)) => {
                if !prefix.is_empty() {
                    return Err(CantMap);
                }
                checks.push((
                    cn.clone(),
                    check_of(name).unwrap_or_else(|| "(?s)^[^/]+$".to_owned()),
                ));
                mapped.insert(name.clone(), Ok(cn.clone()));
            }
            (PatSeg::Rest(_), _) => return Err(CantMap),
        }
    }
    let mut params = Vec::new();
    let mut constants = Vec::new();
    for (php, lr, capture) in &rust.params {
        match mapped.get(lr) {
            Some(Ok(cn)) => params.push((php.clone(), cn.clone(), *capture)),
            Some(Err(value)) => {
                constants.push((php.clone(), value.clone()));
                params.push((php.clone(), String::new(), false));
            }
            None => return Err(CantMap),
        }
    }
    Ok(ir::DispatchCandidate {
        php_route: label.to_owned(),
        methods: methods.to_vec(),
        checks,
        params,
        module: module.to_owned(),
        function: function.to_owned(),
        constants,
        not_here: why,
    })
}

/// A Laravel Rust URI with its parameters unnamed: `/a/{}/b`.
fn path_shape(uri: &str) -> String {
    uri.split('/')
        .map(|seg| match seg.find('{') {
            Some(i) => format!("{}{{}}", &seg[..i]),
            None => seg.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Gives the routes of one path shape one URI: the first route's parameter names, and a
/// wildcard where any route has one; a route with a plain parameter there gets PHP's check that
/// the value is one segment. A parameter every route has optional (a trailing segment, uri.rs)
/// stays optional: PHP's routes all match the path without it.
fn canonical(mut list: Vec<(usize, Pending)>) -> Vec<(usize, Pending)> {
    list.sort_by_key(|(i, p)| (p.order.unwrap_or(usize::MAX), *i));
    let params = |uri: &str| -> Vec<(usize, String, bool)> {
        uri.split('/')
            .enumerate()
            .filter_map(|(i, seg)| {
                let open = seg.find('{')?;
                let inner = seg[open + 1..].trim_end_matches('}').trim_end_matches('?');
                let wildcard = inner.starts_with('*');
                Some((i, inner.trim_start_matches('*').to_owned(), wildcard))
            })
            .collect()
    };
    let first = params(&list[0].1.rust.uri);
    let wild: Vec<bool> = first
        .iter()
        .map(|(pos, _, _)| {
            list.iter()
                .any(|(_, p)| params(&p.rust.uri).iter().any(|(q, _, w)| q == pos && *w))
        })
        .collect();
    let optional: Vec<bool> = first
        .iter()
        .map(|(pos, _, _)| {
            list.iter().all(|(_, p)| {
                p.rust
                    .uri
                    .split('/')
                    .nth(*pos)
                    .is_some_and(|seg| seg.ends_with("?}"))
            })
        })
        .collect();
    let mut segments: Vec<String> = list[0].1.rust.uri.split('/').map(str::to_owned).collect();
    for (((pos, name, _), w), o) in first.iter().zip(&wild).zip(&optional) {
        let seg = &segments[*pos];
        let open = seg.find('{').unwrap_or(0);
        segments[*pos] = format!(
            "{}{{{}{name}{}}}",
            &seg[..open],
            if *w { "*" } else { "" },
            if *o && !*w { "?" } else { "" }
        );
    }
    let uri = segments.join("/");
    for (_, p) in &mut list {
        let own = params(&p.rust.uri);
        for ((pos, own_name, own_wild), (fpos, canon, _)) in own.iter().zip(&first) {
            if pos != fpos {
                continue;
            }
            for c in &mut p.rust.checks {
                if &c.0 == own_name {
                    c.0 = canon.clone();
                }
            }
            for prm in &mut p.rust.params {
                if &prm.1 == own_name {
                    prm.1 = canon.clone();
                }
            }
            let at_wild = wild[first.iter().position(|(q, _, _)| q == pos).unwrap_or(0)];
            if at_wild && !own_wild && !p.rust.checks.iter().any(|(c, _)| c == canon) {
                p.rust
                    .checks
                    .push((canon.clone(), "(?s)^[^/]+$".to_owned()));
            }
        }
        p.rust.uri = uri.clone();
    }
    list
}

/// The methods a route answers, as Laravel Rust registers them (`HEAD` comes with `GET`).
fn method_set(methods: &[String]) -> BTreeSet<String> {
    let mut set: BTreeSet<String> = methods.iter().cloned().collect();
    if set.contains("GET") {
        set.insert("HEAD".to_owned());
    }
    set
}

/// `auth:sanctum`.
fn is_sanctum(m: &str) -> bool {
    matches!(
        m,
        "auth:sanctum" | "Illuminate\\Auth\\Middleware\\Authenticate:sanctum"
    )
}

/// The macro of a request `ValidateSignature` asks.
const SIGNATURE: &str = "hasValidSignatureWhileIgnoring";

/// Laravel middleware with a Laravel Rust counterpart.
fn map_middleware(m: &str) -> Option<MiddlewareRef> {
    let (name, params) = m.split_once(':').unwrap_or((m, ""));
    match name {
        "auth" | "Illuminate\\Auth\\Middleware\\Authenticate"
            if params.is_empty() || params == "web" =>
        {
            Some(MiddlewareRef::Authenticate)
        }
        "guest" | "Illuminate\\Auth\\Middleware\\RedirectIfAuthenticated" if params.is_empty() => {
            Some(MiddlewareRef::RedirectIfAuthenticated)
        }
        "verified" | "Illuminate\\Auth\\Middleware\\EnsureEmailIsVerified" if params.is_empty() => {
            Some(MiddlewareRef::RequireVerifiedEmail)
        }
        "signed" | "Illuminate\\Routing\\Middleware\\ValidateSignature" if params.is_empty() => {
            Some(MiddlewareRef::ValidateSignature)
        }
        _ => None,
    }
}

/// Whether a route's middleware asks the session guard who is logged in.
pub(crate) fn asks_login(r: &ir::Route) -> bool {
    r.middleware.iter().any(|m| {
        matches!(
            m,
            MiddlewareRef::Authenticate
                | MiddlewareRef::RedirectIfAuthenticated
                | MiddlewareRef::RequireVerifiedEmail
                | MiddlewareRef::RequireVerifiedUser
        )
    })
}

/// Whether a middleware is Laravel's rate limiter: `throttle:60,1`, `throttle:api`, or the
/// `ThrottleRequests` / `ThrottleRequestsWithRedis` class, with or without parameters.
pub(crate) fn is_throttle(m: &str) -> bool {
    matches!(
        m.split(':').next().unwrap_or(m).trim_start_matches('\\'),
        "throttle"
            | "Illuminate\\Routing\\Middleware\\ThrottleRequests"
            | "Illuminate\\Routing\\Middleware\\ThrottleRequestsWithRedis"
    )
}

/// Where an app middleware starts stancl/tenancy (`tenancy()->initialize(..)`,
/// `tenancy()->end()`, `$tenant->run(..)`), as `file:line`.
/// What a middleware body is translated with.
struct MiddlewareCtx<'a> {
    structs: &'a BTreeMap<String, String>,
    fields: &'a Fields,
    relations: &'a Relations,
    route_names: &'a BTreeMap<String, String>,
    services: Option<&'a crate::services::Catalog>,
    /// The app-level rules (the request's query, values known at translation time).
    app: Option<&'a body::AppCtx<'a>>,
    /// The app's global middleware classes.
    global: &'a [String],
}

/// The global middleware the PHP app runs on every request, in PHP's order, without what the
/// generated app needs nothing for (`http_middleware::GLOBAL_KNOWN`, `GLOBAL_SKIPPED` and
/// `GLOBAL_READ`). Empty with php-facts that don't record it: every route then answers 501
/// (`PhpRoute::unapplied`).
fn global_middleware(facts: &Facts) -> Vec<String> {
    facts
        .http_middleware
        .as_ref()
        .map(crate::http_middleware::HttpMiddleware::global_own)
        .unwrap_or_default()
}

/// The `web` group's CSRF middleware isn't what the app's code says (`csrf.rs`).
fn csrf_unread() -> crate::http_middleware::Unapplied {
    crate::http_middleware::Unapplied {
        name: "web CSRF middleware".to_owned(),
        why: "the booted PHP app's `web` group runs another CSRF middleware than bootstrap/app.php configures, or none: a service provider, a package or app/Http/Kernel.php changed it".to_owned(),
    }
}

/// The route's middleware `m`, which PHP runs before the `web` group's cookies, session and CSRF
/// check or between them, where the target's group can't run it.
fn misplaced_in_web(m: &str) -> crate::http_middleware::Unapplied {
    crate::http_middleware::Unapplied {
        name: format!(
            "{} before the web group",
            names::basename(m.split(':').next().unwrap_or(m))
        ),
        why: format!(
            "PHP runs `{m}` before or between the `web` group's cookies, session and CSRF check, and the generated app can only start its `web` group with what every `web` route starts with: it would run after them"
        ),
    }
}

/// Whether PHP may run a `terminate()` of the middleware `class` after the answer is sent
/// (`Kernel::terminateMiddleware`): (where it is, the evidence). The method is the class's own,
/// one of its traits' (under its own name or an alias) or an ancestor's, the nearest first. A
/// parent or trait whose source the app hasn't got may have one.
fn terminates(facts: &Facts, class: &str) -> Option<(Option<String>, String)> {
    let terminate = hooks::Member::Method("terminate");
    let found = hooks::find(facts, class, terminate, hooks::TERMINATE);
    if let hooks::Found::Unknown(name) = &found {
        return Some((
            None,
            format!("`{name}` isn't in the app's source and may have a `terminate()`"),
        ));
    }
    let place = found.places().iter().find(|p| !p.inert)?;
    let name = &place.class;
    let evidence = if place.alias {
        format!(
            "`{name}` names a trait's method `terminate()`, which runs after the answer is sent"
        )
    } else {
        format!("`{name}::terminate()` runs after the answer is sent")
    };
    Some((Some(place.at.clone()), evidence))
}

/// The app's middleware `class`: `handle()` translated, or the gaps that stopped it. `None` for a
/// class that isn't the app's or has no `handle()`.
#[allow(clippy::type_complexity)]
fn translate_middleware(
    facts: &Facts,
    class: &str,
    mctx: &MiddlewareCtx<'_>,
) -> Option<(
    String,
    Result<Vec<body::S>, Vec<Gap>>,
    body::Counts,
    body::MiddlewareUses,
)> {
    if !(class.starts_with("App\\") || class.starts_with("Modules\\")) {
        return None;
    }
    let (file, parsed) = facts.class(class)?;
    let php_class = parsed.class(class)?;
    let handle = php_class.method("handle")?;
    let ctx = body::Ctx {
        structs: mctx.structs,
        fields: mctx.fields.clone(),
        relations: mctx.relations.clone(),
        route_names: mctx.route_names,
        views: None,
        mode: body::Mode::Middleware,
        this_props: BTreeMap::new(),
        file: file.clone(),
        lang: Some(&facts.lang().lang),
        services: mctx.services,
        injected: body::injected(php_class),
        app: mctx.app,
        class: Some(class.to_owned()),
        returns: None,
        global: mctx
            .global
            .iter()
            .any(|g| g.split(':').next() == Some(class)),
        tenant_routes: true,
        host_params: Vec::new(),
    };
    let (mut result, counts, uses) = body::translate_middleware(&ctx, handle);
    let mut stopped = Vec::new();
    if let Some((location, evidence)) = terminates(facts, class) {
        stopped.push(Gap {
            class: GapClass::NotYet,
            construct: "middleware with a `terminate()` method".to_owned(),
            location: Some(location.unwrap_or_else(|| format!("{file}:{}", handle.line))),
            evidence,
            bridge: None,
        });
    }
    if !stopped.is_empty() {
        if let Err(g) = result {
            stopped.extend(g);
        }
        result = Err(stopped);
    }
    // Default-deny (`attributes::unread_in_chain`): an attribute the generator doesn't read on
    // the middleware's class stops it, as a gap in its `handle()` does.
    let unread = crate::attributes::unread_in_chain(facts, class, crate::attributes::ALLOWED);
    if !unread.is_empty() {
        let mut gaps = crate::attributes::gaps(&unread, &format!("{file}:{}", php_class.line));
        if let Err(g) = result {
            gaps.extend(g);
        }
        result = Err(gaps);
    }
    Some((format!("{file}:{}", handle.line), result, counts, uses))
}

/// How a route names a generated middleware: `module::function`, or for a translated one with
/// parameters `module::Struct(&["a", "b"])`, built from the route's `Class:a,b` text (PHP's
/// pipeline `explode(',', ..)`s it; no text gives no arguments).
fn middleware_path(s: &ir::MiddlewareStub, class: &str) -> String {
    if s.body.is_none() || s.params.is_empty() {
        return format!("{}::{}", s.module, s.function);
    }
    let args: Vec<String> = class
        .split_once(':')
        .map(|(_, p)| p.split(',').map(names::string_literal).collect())
        .unwrap_or_default();
    format!(
        "{}::{}(&[{}])",
        s.module,
        names::type_name(names::basename(&s.php_class)),
        args.join(", ")
    )
}

/// Whether a route of the action `action` (a closure: the route at `path`) runs a middleware
/// that may start a stancl/tenancy tenant before the handler: one of the app's that calls
/// `tenancy()` (`tenancy_point`), or one of stancl's own (a class or an alias).
fn may_run_in_tenant(facts: &Facts, action: &str, path: &Option<String>) -> bool {
    let globals = global_middleware(facts);
    facts
        .routes
        .iter()
        .filter(|x| x.action == action && (action != "Closure" || x.path == *path))
        .any(|x| {
            x.middleware.iter().chain(globals.iter()).any(|m| {
                let name = m.split(':').next().unwrap_or(m);
                tenancy_point(facts, name).is_some()
                    || name.starts_with("Stancl\\")
                    || name.starts_with("tenancy.")
                    || name.starts_with("universal")
            })
        })
}

fn tenancy_point(facts: &Facts, class: &str) -> Option<String> {
    let name = class.split(':').next().unwrap_or(class);
    if !(name.starts_with("App\\") || name.starts_with("Modules\\")) {
        return None;
    }
    let (file, parsed) = facts.class(name)?;
    let handle = parsed.class(name)?.method("handle")?;
    let mut found: Option<u32> = None;
    for st in &handle.body {
        let line = st.line();
        php::visit_stmt(st, &mut |e| {
            if found.is_some() {
                return;
            }
            let hit = match e {
                Expr::MethodCall { object, method, .. } => {
                    matches!(&**object, Expr::Call(n, _) if n == "tenancy")
                        && matches!(method.as_str(), "initialize" | "end")
                }
                Expr::StaticCall { class, .. } => class.starts_with("Stancl\\"),
                _ => false,
            };
            if hit {
                found = Some(line);
            }
        });
        if found.is_some() {
            break;
        }
    }
    found.map(|l| format!("{file}:{l}"))
}

/// Why a PHP middleware has no mapping: the reason and its class.
fn stub_reason(class: &str) -> (String, GapClass) {
    let name = class.split(':').next().unwrap_or(class);
    for (prefix, package) in [
        ("Filament\\", "filament/filament"),
        ("Livewire\\", "livewire/livewire"),
        ("Stancl\\", "stancl/tenancy"),
        ("Dedoc\\Scramble\\", "dedoc/scramble"),
        ("Laravel\\Horizon\\", "laravel/horizon"),
        ("Laravel\\Sanctum\\", "laravel/sanctum"),
        ("Laravel\\Pulse\\", "laravel/pulse"),
        ("Laravel\\Telescope\\", "laravel/telescope"),
    ] {
        if name.starts_with(prefix) {
            return (
                format!(
                    "The generated app forwards the entire request to PHP for `{package}` (bridge `http_forward`)."
                ),
                GapClass::ThirdParty,
            );
        }
    }
    // Middleware aliases the packages register (`Route::aliasMiddleware`).
    let alias_package = match name {
        n if n.starts_with("filament.") => Some("filament/filament"),
        n if n.starts_with("livewire") => Some("livewire/livewire"),
        "horizon" | "horizon.auth" => Some("laravel/horizon"),
        n if n.starts_with("tenancy.") || n.starts_with("universal") => Some("stancl/tenancy"),
        _ => None,
    };
    if let Some(package) = alias_package {
        return (
            format!(
                "`{package}` registers the middleware alias `{name}`. The generated app forwards the entire request to PHP (bridge `http_forward`)."
            ),
            GapClass::ThirdParty,
        );
    }
    match name {
        "Illuminate\\Session\\Middleware\\AuthenticateSession" | "auth.session" => (
            "The generator has no equivalent for the session invalidation performed by `AuthenticateSession`.".to_owned(),
            GapClass::NoEquivalent,
        ),
        "can" | "Illuminate\\Auth\\Middleware\\Authorize" => (
            "the `can:` middleware isn't wired to the generated policies yet, so the ability check denies until it is".to_owned(),
            GapClass::NotYet,
        ),
        "auth" | "Illuminate\\Auth\\Middleware\\Authenticate" => (
            format!("authentication on the `{}` guard: only the default guard is mapped so far", class.split(':').nth(1).unwrap_or("?")),
            GapClass::NotYet,
        ),
        _ if is_throttle(name) => (
            "PHP's rate limiter counts in a fixed window and refuses every request over the limit until the window ends (`Illuminate\\Cache\\RateLimiter`). The target framework's limiter is a token bucket, which gives requests back one at a time within the window: a client would get its 429 answers at other times, with another `Retry-After`".to_owned(),
            GapClass::NoEquivalent,
        ),
        _ if name.starts_with("App\\") || name.starts_with("Modules\\") => (
            "the app's own middleware: middleware bodies aren't translated yet".to_owned(),
            GapClass::NotYet,
        ),
        _ => ("no mapping yet".to_owned(), GapClass::NotYet),
    }
}

/// What the app's middleware `m`, which PHP runs between a route's model bindings (of the
/// parameters `bound`) and its handler, does that the handler's own lookup after it shows.
fn seen_after_bindings(facts: &Facts, m: &str, bound: &[String]) -> Option<&'static str> {
    if tenancy_point(facts, m).is_some() {
        return Some("starts or ends a tenant");
    }
    let class = m.split(':').next().unwrap_or(m);
    let (_, parsed) = facts.class(class)?;
    let class = parsed.class(class)?;
    let injected = body::injected(class);
    for st in &class.method("handle")?.body {
        if body::php_writes(st, &injected) {
            return Some("may write");
        }
        let (mut reads, mut next) = (false, false);
        php::visit_stmt(st, &mut |e| match e {
            Expr::VarCall(..) => next = true,
            // Text in the generated app, the model in PHP.
            Expr::MethodCall { method, args, .. } if method == "route" => {
                reads |= match Expr::positional(args, 0) {
                    Some(Expr::Str(name)) => bound.contains(name),
                    _ => true,
                };
            }
            _ => {}
        });
        if reads {
            return Some("reads the bound route parameter");
        }
        if next {
            break;
        }
    }
    None
}

impl Builder {
    /// PHP's `SubstituteBindings` for a route that runs `after` between it and the handler: a
    /// middleware that looks the handler's models up as the handler does and answers `404` for a
    /// missing one. The handler looks them up again. `None`: the handler binds none, or isn't
    /// translated. `Err`: the second lookup could differ from PHP's only one.
    fn binds_first(
        &mut self,
        facts: &Facts,
        module: &str,
        function: &str,
        after: &[&String],
        uri: &Result<RustUri, String>,
    ) -> Option<Result<String, String>> {
        let handlers = &self.handlers.get(module)?.handlers;
        let Body::Translated(t) = &handlers.iter().find(|h| h.function == function)?.body else {
            return None;
        };
        let (mut stmts, mut names, mut what) = (Vec::new(), Vec::new(), Vec::new());
        for st in &t.stmts {
            let body::S::Let {
                name,
                value:
                    bind @ body::E::Bind {
                        class, key, column, ..
                    },
                ..
            } = st
            else {
                break;
            };
            if uri.as_ref().is_ok_and(|u| !u.checks.is_empty()) {
                return Some(Err("the route has a constraint on a parameter (`where()`), and the generated app checks it after the route's middleware: PHP's `404` for a missing model comes before them".to_owned()));
            }
            let body::E::Var(var, ty) = &**key else {
                return Some(Err(format!(
                    "the key of `${name}` isn't the route's parameter"
                )));
            };
            let own = uri.as_ref().ok()?.params.iter().find(|p| p.0 == *name);
            if !matches!((own, ty), (Some((_, _, false)), body::Ty::Str)) {
                return Some(Err(format!("`{{{name}}}` isn't a whole segment of text")));
            }
            let own = own.map(|p| p.1.clone()).unwrap_or_default();
            let by = column
                .as_ref()
                .map(|c| format!(" by {c}"))
                .unwrap_or_default();
            what.push(format!("{{{own}}}: {class}{by}"));
            let read = body::AppE::RouteKey(own);
            for (name, value) in [
                (var.clone(), body::E::App(Box::new(read))),
                (format!("_{name}"), bind.clone()),
            ] {
                stmts.push(body::S::Let {
                    name,
                    value,
                    mutable: false,
                });
            }
            names.push(name.clone());
        }
        if names.is_empty() {
            return None;
        }
        for m in after {
            if let Some(does) = seen_after_bindings(facts, m, &names) {
                return Some(Err(format!(
                    "PHP looks the route's model up before `{m}`, which {does}, and the generated app's handler looks it up after it"
                )));
            }
        }
        stmts.push(body::S::Next);
        let key = format!("{SUBSTITUTE_BINDINGS} ({})", what.join(", "));
        if !self.stubs.contains_key(&key) {
            let function = names::unique(
                names::ident(&format!("bind_{}", names::snake(&names.join("_")))),
                &mut self.stub_names,
            );
            self.units.push(
                Unit::new(Kind::Middleware, format!("middleware:{key}"), Status::Generated)
                    .file(format!("src/http/middleware/{function}.rs"))
                    .reason("PHP answers 404 for a missing model before the route's other middleware; the handler looks it up again"),
            );
            self.stubs.insert(
                key.clone(),
                ir::MiddlewareStub {
                    module: function.clone(),
                    function,
                    php_class: key.clone(),
                    parameters: Vec::new(),
                    reason: String::new(),
                    body: Some(stmts),
                    source: None,
                    uses: crate::body::MiddlewareUses::default(),
                    params: Vec::new(),
                },
            );
        }
        Some(Ok(middleware_path(&self.stubs[&key], "")))
    }

    /// The first of a route's middleware `around` (the outer ones first) that reads the tenant
    /// after `$next`, where an error of what runs inside it may have left the tenant
    /// (`body::thrown`), and what it reads.
    fn sees_an_error_leave_the_tenant(
        &self,
        app: &body::AppCtx<'_>,
        around: &[&String],
        target: &RouteTarget,
    ) -> Option<(String, String)> {
        let body = |class: &str| self.stubs.get(class)?.body.as_deref();
        let classes: Vec<&str> = around
            .iter()
            .map(|m| m.split(':').next().unwrap_or(m))
            .collect();
        let handler = match target {
            RouteTarget::Handler { module, function } => self
                .handlers
                .get(module)
                .and_then(|m| m.handlers.iter().find(|h| &h.function == function))
                .and_then(|h| match &h.body {
                    Body::Translated(t) => Some(t.stmts.as_slice()),
                    _ => None,
                }),
            _ => None,
        };
        classes.iter().enumerate().find_map(|(n, class)| {
            let what = body::thrown::after_next(app, body(class)?)?;
            let inside = classes[n + 1..].iter().filter_map(|c| body(c));
            let left = inside
                .chain(handler)
                .any(|stmts| body::thrown::throws(app, stmts));
            left.then(|| ((*class).to_owned(), what))
        })
    }

    /// Takes back a handler whose body is a stub only because of (b) package calls, and that
    /// serves one route: its route goes to PHP whole instead. Returns the gaps.
    fn package_only(&mut self, module: &str, function: &str) -> Option<Vec<Gap>> {
        let m = self.handlers.get_mut(module)?;
        let i = m.handlers.iter().position(|h| h.function == function)?;
        let h = &m.handlers[i];
        let Body::Stub(stub) = &h.body else {
            return None;
        };
        if h.routes.len() != 1
            || stub.gaps.is_empty()
            || stub.gaps.iter().any(|g| g.class != GapClass::ThirdParty)
        {
            return None;
        }
        let gaps = stub.gaps.clone();
        let category = short_category(&stub.category);
        let unit_id = format!("handler:{}", h.php);
        m.handlers.remove(i);
        self.done
            .retain(|_, (dm, df, _)| !(dm == module && df == function));
        if m.handlers.is_empty() && m.helpers.is_empty() {
            self.handlers.remove(module);
            self.module_of_class.retain(|_, v| v != module);
            self.module_names.remove(module);
            self.function_names.remove(module);
        }
        if let Some(n) = self.summary.stub_categories.get_mut(&category) {
            *n -= 1;
            if *n == 0 {
                self.summary.stub_categories.remove(&category);
            }
        }
        if let Some(pos) = self.units.iter().position(|u| u.id == unit_id) {
            let unit = self.units.remove(pos);
            let expressions = unit
                .details
                .get("expressions")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as usize;
            self.coverage.methods_total -= 1;
            self.coverage.expressions_total -= expressions;
        }
        Some(gaps)
    }

    /// The app's middleware `class` as a Laravel Rust middleware: `handle()` translated, or a stub
    /// that answers 501. Returns (module::function, why not translated, its gap class,
    /// translated).
    fn stub(
        &mut self,
        class: &str,
        facts: &Facts,
        mctx: &MiddlewareCtx<'_>,
    ) -> (String, String, GapClass, bool) {
        let key = class.split(':').next().unwrap_or(class).to_owned();
        if let Some(s) = self.stubs.get(&key) {
            return (
                middleware_path(s, class),
                s.reason.clone(),
                self.stub_classes
                    .get(&key)
                    .copied()
                    .unwrap_or(GapClass::NotYet),
                s.body.is_some(),
            );
        }
        // `Class:a,b` passes `a` and `b` to `handle()` after `$next`: a translated middleware
        // with parameters is a struct each route builds with its own text.
        let attempt = translate_middleware(facts, &key, mctx);
        if let Some((source, result, counts, uses)) = &attempt {
            self.coverage.methods_total += 1;
            self.coverage.expressions_total += counts.expressions;
            if let Ok(stmts) = result {
                self.coverage.methods_translated += 1;
                self.coverage.expressions_translated += counts.translated;
                let function =
                    names::unique(names::ident(names::basename(&key)), &mut self.stub_names);
                let mut unit = crate::report::counts(
                    Unit::new(
                        Kind::Middleware,
                        format!("middleware:{key}"),
                        Status::Generated,
                    )
                    .file(format!("src/http/middleware/{function}.rs"))
                    .source(Some(source.clone()))
                    .reason("`handle()` translated"),
                    1,
                    1,
                    counts.expressions,
                    counts.translated,
                );
                if uses.tenant {
                    unit = unit.bridged(
                        Bridge::TenantContext,
                        "tenancy()->initialize()".to_owned(),
                        Some(source.clone()),
                        "The PHP app resolves the tenant by ID through `cognate-bridge.contexts.tenant`. The remaining middleware and request handler use its database schema.".to_owned(),
                    );
                }
                self.units.push(unit);
                let params = facts
                    .class(&key)
                    .and_then(|(_, parsed)| {
                        parsed
                            .class(&key)
                            .and_then(|c| c.method("handle"))
                            .and_then(|h| body::middleware_params(h).ok())
                    })
                    .unwrap_or_default();
                let stub = ir::MiddlewareStub {
                    module: function.clone(),
                    function: function.clone(),
                    php_class: key.clone(),
                    parameters: Vec::new(),
                    reason: String::new(),
                    body: Some(stmts.clone()),
                    source: Some(source.clone()),
                    uses: *uses,
                    params,
                };
                let path = middleware_path(&stub, class);
                self.stubs.insert(key.clone(), stub);
                return (path, String::new(), GapClass::NotYet, true);
            }
        }
        let body_gaps = match &attempt {
            Some((_, Err(gaps), _, _)) => gaps.clone(),
            _ => Vec::new(),
        };
        let (reason, gap_class) = match tenancy_point(facts, class) {
            Some(at) => (
                format!(
                    "the app's middleware starts stancl/tenancy at {at}: PHP resolves the tenant and the request runs in its context (bridge `tenant_context`); the middleware body around it isn't translated yet, so the tenant isn't resolved through the bridge yet"
                ),
                GapClass::ThirdParty,
            ),
            None => match facts.http_middleware.as_ref().and_then(|h| h.unread(&key)) {
                Some(why) => (why.to_owned(), GapClass::ThirdParty),
                None => stub_reason(class),
            },
        };
        let function = names::unique(names::ident(names::basename(&key)), &mut self.stub_names);
        let stub = ir::MiddlewareStub {
            module: function.clone(),
            function: function.clone(),
            php_class: key.clone(),
            parameters: class
                .split_once(':')
                .map(|(_, p)| vec![p.to_owned()])
                .unwrap_or_default(),
            reason: reason.clone(),
            body: None,
            source: None,
            uses: crate::body::MiddlewareUses::default(),
            params: Vec::new(),
        };
        let mut unit = Unit::new(
            Kind::Middleware,
            format!("middleware:{key}"),
            Status::Partial,
        )
        .file(format!("src/http/middleware/{function}.rs"))
        .reason("stub: answers 501 until written");
        // Attempted and not translated: its expressions count, none as translated.
        if let Some((_, _, c, _)) = &attempt {
            unit = crate::report::counts(unit, 1, 0, c.expressions, 0);
        }
        unit.gaps.push(Gap {
            class: gap_class,
            construct: format!("middleware {}", names::basename(&key)),
            location: None,
            evidence: reason.clone(),
            bridge: None,
        });
        // What stopped `handle()`'s translation, with file and line.
        unit.gaps.extend(body_gaps);
        self.units.push(unit);
        self.stub_classes.insert(key.clone(), gap_class);
        self.stubs.insert(key, stub);
        (format!("{function}::{function}"), reason, gap_class, false)
    }

    /// The 501 stub of the guard middleware `class` (`auth`, `guest`, `verified`) when the app
    /// has no session guard (`why`): its path, as `stub` gives it.
    fn guardless_stub(&mut self, class: &str, why: &str) -> String {
        let key = class.split(':').next().unwrap_or(class).to_owned();
        let function = names::ident(&format!("{}_without_guard", names::basename(&key)));
        self.refused_stub(class, &function, why)
    }

    /// The 501 stub, called `function`, of the middleware `class` or of what the PHP app does
    /// with a route's middleware that the generated app can't (`PhpRoute::unapplied`).
    fn refused_stub(&mut self, class: &str, function: &str, why: &str) -> String {
        let key = class.split(':').next().unwrap_or(class).to_owned();
        if let Some(s) = self.stubs.get(&key) {
            return middleware_path(s, class);
        }
        let function = names::unique(function.to_owned(), &mut self.stub_names);
        let stub = ir::MiddlewareStub {
            module: function.clone(),
            function: function.clone(),
            php_class: key.clone(),
            parameters: class
                .split_once(':')
                .map(|(_, p)| vec![p.to_owned()])
                .unwrap_or_default(),
            reason: why.to_owned(),
            body: None,
            source: None,
            uses: crate::body::MiddlewareUses::default(),
            params: Vec::new(),
        };
        let mut unit = Unit::new(
            Kind::Middleware,
            format!("middleware:{key}"),
            Status::Partial,
        )
        .file(format!("src/http/middleware/{function}.rs"))
        .reason("stub: answers 501 until written");
        unit.gaps.push(Gap {
            class: GapClass::NotYet,
            construct: format!("middleware {}", names::basename(&key)),
            location: None,
            evidence: why.to_owned(),
            bridge: None,
        });
        self.units.push(unit);
        self.stub_classes.insert(key.clone(), GapClass::NotYet);
        self.stubs.insert(key, stub);
        format!("{function}::{function}")
    }

    fn module_for(&mut self, class: &str) -> String {
        if let Some(m) = self.module_of_class.get(class) {
            return m.clone();
        }
        let base = if class == "Closure" {
            "closures".to_owned()
        } else {
            names::ident(names::basename(class))
        };
        let mut name = base.clone();
        if self.module_names.contains(&name) {
            let segments: Vec<&str> = class.split('\\').collect();
            let prefix = segments
                .len()
                .checked_sub(2)
                .map(|i| names::ident(segments[i]))
                .unwrap_or_default();
            name = format!("{prefix}_{base}");
        }
        let name = names::unique(name, &mut self.module_names);
        self.module_of_class.insert(class.to_owned(), name.clone());
        self.handlers.insert(
            name.clone(),
            ir::HandlerModule {
                module: name.clone(),
                php_class: class.to_owned(),
                handlers: Vec::new(),
                helpers: Vec::new(),
            },
        );
        name
    }

    fn function_name(&mut self, module: &str, wanted: &str) -> String {
        let set = self.function_names.entry(module.to_owned()).or_default();
        names::unique(names::ident(wanted), set)
    }

    /// The app's session guard on every route of `r`'s action.
    fn guard_of(&self, facts: &Facts, r: &PhpRoute) -> body::login::Guard {
        let mut guard = body::login::Guard {
            required: true,
            refused: self.login_refused.clone(),
            // Laravel's own is `AuthorizesRequests`.
            own_authorize: r.action.split_once('@').is_some_and(|(class, _)| {
                let authorize = hooks::Member::Method("authorize");
                hooks::find(facts, class, authorize, hooks::LARAVEL) != hooks::Found::Absent
            }),
            ..Default::default()
        };
        guard.no_tokens = self.no_tokens.clone();
        let same =
            |x: &&PhpRoute| x.action == r.action && (r.action != "Closure" || x.path == r.path);
        // Every route of the action finds its user by a token, which needs no session.
        if self.no_tokens.is_none()
            && facts
                .routes
                .iter()
                .filter(same)
                .all(|x| !is_web(&x.middleware) && x.middleware.iter().any(|m| is_sanctum(m)))
        {
            guard.via = body::login::Via::Token;
            guard.model = self.user_model.as_ref().map(|(name, _)| name.clone());
            return guard;
        }
        let mut why = self.no_login.clone();
        for x in facts.routes.iter().filter(same) {
            if !is_web(&x.middleware) {
                why.get_or_insert_with(|| {
                    format!("`{}` has no session to find a user in", x.label())
                });
            }
            let auth = |m: &&String| {
                let name = m.split(':').next().unwrap_or(m);
                name == "auth" || name.ends_with("\\Authenticate")
            };
            for m in x.middleware.iter().filter(auth) {
                if !matches!(map_middleware(m), Some(MiddlewareRef::Authenticate)) {
                    why.get_or_insert_with(|| {
                        format!("`{}` runs `{m}`, whose guard gives the user", x.label())
                    });
                }
            }
            guard.required &= x.middleware.iter().any(|m| auth(&m));
        }
        match why {
            Some(why) => guard.why = why,
            None => guard.model = self.user_model.as_ref().map(|(name, _)| name.clone()),
        }
        guard
    }

    #[allow(clippy::too_many_arguments)]
    fn handler(
        &mut self,
        facts: &Facts,
        structs: &BTreeMap<String, String>,
        fields: &Fields,
        relations: &Relations,
        route_names: &BTreeMap<String, String>,
        r: &PhpRoute,
        uri_params: &[String],
        reach: &BTreeMap<String, Vec<(String, Vec<String>)>>,
        views: &crate::view_files::Views<'_>,
        app: &body::AppCtx<'_>,
    ) -> (String, String, bool) {
        let mysql = (app.driver == Some(ir::Driver::MySql)).then_some(app);
        let action = if r.action == "Closure" {
            format!("Closure@{}", r.path.clone().unwrap_or_else(|| r.label()))
        } else {
            r.action.clone()
        };
        // The domain's parameters (`{account}.example.com`): PHP passes them before the path's.
        let host_params: Vec<String> = r
            .domain
            .as_deref()
            .unwrap_or("")
            .split('{')
            .skip(1)
            .filter_map(|s| s.split_once('}'))
            .map(|(n, _)| n.trim_end_matches('?').to_owned())
            .collect();
        let binds = route_binds(facts, r);
        // Another route of the same action shares its translation only with the same route
        // parameters: the domain's and the path's (names, which are optional), the same
        // defaults() and the same model bindings. The translation binds them by name where PHP
        // passes them by position, so another list is translated again, for its own route
        // (`body::translate`, `absent_of`); so is another binding (`{post}` by id and
        // `{post:slug}` by its slug).
        let key = format!(
            "{action}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{binds:?}",
            host_params.join("/"),
            uri_params.join("/"),
            serde_json::to_string(&r.defaults).unwrap_or_default()
        );
        if let Some((m, f, ok)) = self.done.get(&key) {
            if let Some(module) = self.handlers.get_mut(m)
                && let Some(h) = module.handlers.iter_mut().find(|h| &h.function == f)
            {
                h.routes.push(r.label());
            }
            return (m.clone(), f.clone(), *ok);
        }
        let (class, method) = match r.action.split_once('@') {
            Some((c, m)) => (c.to_owned(), m.to_owned()),
            None if r.action == "Closure" => ("Closure".to_owned(), String::new()),
            None => (r.action.clone(), "__invoke".to_owned()),
        };
        let module = self.module_for(&class);
        let wanted = if class == "Closure" {
            r.name.clone().map(|n| names::ident(&n)).unwrap_or_else(|| {
                let m = r
                    .methods
                    .first()
                    .map(|m| m.to_ascii_lowercase())
                    .unwrap_or_default();
                let u = names::snake(&r.uri);
                if u.is_empty() {
                    format!("{m}_root")
                } else {
                    format!("{m}_{u}")
                }
            })
        } else if method == "__invoke" {
            "invoke".to_owned()
        } else {
            method.clone()
        };
        let function = self.function_name(&module, &wanted);
        let php_label = if class == "Closure" {
            format!("Closure ({})", r.path.clone().unwrap_or_default())
        } else {
            format!("{class}@{method}")
        };
        let mut source = None;
        let mut gaps = Vec::new();
        let mut body = None;
        let mut counts = Counts::default();

        let known = known_controller(facts, r);
        let package = package_of(facts, &class);
        if let Some((package, why)) = package.clone().filter(|_| known.is_none()) {
            gaps.push(Gap {
                class: GapClass::ThirdParty,
                construct: package.clone(),
                location: None,
                evidence: why,
                bridge: None,
            });
        } else if let Some(gap) = unparsed_gap(facts, &class, r.path.as_deref()) {
            gaps.push(gap);
        } else {
            // Find the PHP function.
            let found: Option<(String, php::FunctionLike)> = if let Some(known) = known.clone() {
                Some(known)
            } else if class == "Closure" {
                match r.path.as_deref().and_then(|p| p.rsplit_once(':')) {
                    Some((file, line))
                        if !file.starts_with("vendor/") && !file.starts_with('/') =>
                    {
                        let line: u32 = line.parse().unwrap_or(0);
                        facts
                            .parse(file)
                            .and_then(|f| {
                                f.closures().into_iter().find(|c| c.line == line).cloned()
                            })
                            .map(|c| (file.to_owned(), c))
                    }
                    Some((file, _)) => {
                        let package = file
                            .strip_prefix("vendor/")
                            .map(|rest| rest.split('/').take(2).collect::<Vec<_>>().join("/"))
                            .unwrap_or_else(|| file.to_owned());
                        if package == "laravel/framework" {
                            gaps.push(Gap {
                                class: GapClass::NotYet,
                                construct: "route registered by Laravel itself".to_owned(),
                                location: Some(file.to_owned()),
                                evidence: format!(
                                    "The generator has no mapping for the framework route `{}`.",
                                    r.uri
                                ),
                                bridge: None,
                            });
                        } else {
                            gaps.push(Gap {
                                class: GapClass::ThirdParty,
                                construct: format!("{package} route"),
                                location: Some(file.to_owned()),
                                evidence: format!("`{}` is registered by `{package}` and has no generated handler.", r.uri),
                                bridge: None,
                            });
                        }
                        None
                    }
                    None => {
                        gaps.push(Gap {
                            class: GapClass::NotYet,
                            construct: "closure route without a source location".to_owned(),
                            location: None,
                            evidence: "php-facts didn't record where the closure is".to_owned(),
                            bridge: None,
                        });
                        None
                    }
                }
            } else {
                facts.class(&class).and_then(|(file, parsed)| {
                    parsed
                        .class(&class)
                        .and_then(|c| c.method(&method).cloned())
                        .map(|m| (file, m))
                })
            };
            match found {
                Some((file, f)) => {
                    // A known controller's file already names its line.
                    source = Some(match &known {
                        Some(_) => file.clone(),
                        None => format!("{file}:{}", f.line),
                    });
                    // A form request it takes, as the `validate()` it is.
                    let opened = form_request::open(facts, &f);
                    let unknown_form = mysql.is_some() && matches!(&opened, Some(Err(_)));
                    let (mut f, form) = match opened {
                        Some(Ok(o)) => (o.handler.clone(), Some(o)),
                        _ => (f, None),
                    };
                    let mut guard = self.guard_of(facts, r);
                    let key = self.user_model.as_ref().map_or("id", |(_, key)| key);
                    body::login::open(&mut f, &mut guard, key);
                    inputs::name_validated(&mut f.body);
                    form_request::read_fields(&mut f, uri_params);
                    form_request::read_input(&mut f, uri_params);
                    app.guard.replace(guard);
                    // A request class that isn't read may ask the database.
                    let unverified = unknown_form.then(|| "FormRequest".to_owned());
                    // Inputs for every validate() in the body.
                    let calls = inputs::validate_calls(&f.body);
                    let routes = reach.get(&r.action).cloned().unwrap_or_default();
                    let mut first_input: Option<(String, String, ir::Input)> = None;
                    for (i, call) in calls.iter().enumerate() {
                        // The one `open()` put in front of the body: the class says who may submit
                        // it, and the translated body asks it.
                        let form = form.as_ref().filter(|_| i == 0);
                        let auth = match (inputs::authorization(&routes), form) {
                            (Authorization::Undecided { .. }, Some(o)) => {
                                Authorization::FormRequest {
                                    class: o.class.clone(),
                                    authorize: o.authorize.clone(),
                                }
                            }
                            (auth, _) => auth,
                        };
                        let input_module = format!("{module}_inputs");
                        let mut name = format!(
                            "{}{}Input",
                            names::type_name(
                                names::basename(&class).trim_end_matches("Controller")
                            ),
                            names::type_name(&wanted)
                        );
                        if class == "Closure" {
                            name = format!("{}Input", names::type_name(&wanted));
                        }
                        if i > 0 {
                            name = format!("{name}{}", i + 1);
                        }
                        let name = names::unique(name, &mut self.input_names);
                        let src = format!("{file}:{}", call.line);
                        match inputs::input(
                            name.clone(),
                            php_label.clone(),
                            form.map_or_else(|| src.clone(), |o| format!("{}:{}", o.file, o.line)),
                            call,
                            auth.clone(),
                            facts,
                        ) {
                            Ok(input) => {
                                // Where it stands, for a `validate()` that isn't the first
                                // statement (`body_app.rs`).
                                app.inputs.borrow_mut().insert(
                                    src.clone(),
                                    (
                                        input_module.clone(),
                                        name.clone(),
                                        body::input_types(&input),
                                    ),
                                );
                                app.input_files
                                    .borrow_mut()
                                    .insert(name.clone(), body::upload::files(&input, &f.body));
                                app.ignored
                                    .borrow_mut()
                                    .insert(name.clone(), input.rules.ignored.clone());
                                app.input_keys.borrow_mut().insert(
                                    name.clone(),
                                    input
                                        .fields
                                        .iter()
                                        .map(|f| f.key.clone().unwrap_or_else(|| f.name.clone()))
                                        .collect(),
                                );
                                if i == 0 && call.assigned_to.is_some() {
                                    first_input =
                                        Some((input_module.clone(), name.clone(), input.clone()));
                                }
                                self.input_unit(&input, &input_module);
                                self.inputs
                                    .entry(input_module.clone())
                                    .or_insert_with(|| ir::InputModule {
                                        module: input_module.clone(),
                                        php_class: class.clone(),
                                        inputs: Vec::new(),
                                    })
                                    .inputs
                                    .push(input);
                            }
                            Err(why) => {
                                let mut unit = Unit::new(
                                    Kind::Input,
                                    format!("input:{php_label}#{}", i + 1),
                                    Status::KeptInPhp,
                                )
                                .source(Some(src.clone()))
                                .reason(why.clone());
                                unit.gaps.push(Gap {
                                    class: GapClass::NotYet,
                                    construct: "validate() with computed rules".to_owned(),
                                    location: Some(src),
                                    evidence: why,
                                    bridge: None,
                                });
                                self.units.push(unit);
                            }
                        }
                    }
                    let ctx = body::Ctx {
                        structs,
                        fields: fields.clone(),
                        relations: relations.clone(),
                        route_names,
                        views: Some(views),
                        mode: body::Mode::Handler,
                        this_props: BTreeMap::new(),
                        file: file.clone(),
                        lang: Some(&facts.lang().lang),
                        services: self.services.as_ref(),
                        injected: facts
                            .class(&class)
                            .and_then(|(_, p)| p.class(&class).map(body::injected))
                            .unwrap_or_default(),
                        app: Some(app),
                        class: (class != "Closure").then(|| class.clone()),
                        returns: None,
                        global: false,
                        tenant_routes: may_run_in_tenant(facts, &r.action, &r.path),
                        host_params: host_params.clone(),
                    };
                    let input_ref = first_input
                        .as_ref()
                        .map(|(m, n, i)| (m.as_str(), n.as_str(), i));
                    // `adapter_call`: a package call is wired only when no route of the handler has
                    // a session (the package might read the logged-in user).
                    let sessionless = facts
                        .routes
                        .iter()
                        .filter(|x| {
                            x.action == r.action && (r.action != "Closure" || x.path == r.path)
                        })
                        .all(|x| {
                            !x.middleware
                                .iter()
                                .any(|m| m == "web" || m.ends_with("\\StartSession"))
                        });
                    let calls_before = app.adapters.uses.borrow().len();
                    app.adapters
                        .scope
                        .replace(Some((format!("handler:{php_label}"), sessionless)));
                    let (b, c) = if let Some(reason) = unverified {
                        let construct = format!("unverified MySQL {reason}");
                        (Body::Stub(body::Stub {
                            category: construct.clone(),
                            gaps: vec![Gap {
                                class: GapClass::NotYet,
                                construct,
                                location: source.clone(),
                                evidence: "This query has not been verified against Laravel on MySQL. No statements run.".to_owned(),
                                bridge: None,
                            }],
                        }), Counts::default())
                    } else {
                        body::translate(
                            &ctx,
                            &f,
                            uri_params,
                            r.defaults.as_deref(),
                            input_ref,
                            &binds,
                        )
                    };
                    app.adapters.scope.replace(None);
                    app.guard.take();
                    // `session_write`: the keys each kept write proves, for the PHP side's allow
                    // list and the report.
                    if let Body::Translated(t) = &b {
                        self.ends_tenant |= body::session::ends_tenant(&t.stmts);
                        let mut found = Vec::new();
                        body::session::writes(&t.stmts, &mut found);
                        for w in found {
                            self.session_writes
                                .push((format!("handler:{php_label}"), w));
                        }
                    }
                    // A call the body doesn't keep (cut by a guard prefix, or a body that isn't
                    // translated) isn't wired.
                    let kept = matches!(&b, Body::Translated(t) if body::adapters::calls_package(&t.stmts));
                    if !kept {
                        app.adapters.uses.borrow_mut().truncate(calls_before);
                    }
                    counts = c;
                    let in_full = matches!(&b, Body::Translated(t) if t.cut.is_none());
                    body = match (known, package) {
                        // Not translated in full: the package's route, as it was.
                        // The report says what stopped the translation.
                        (Some(_), Some((construct, why))) if !in_full => {
                            let stopped = match &b {
                                Body::Translated(t) => t.cut.as_ref().map(|c| &c.gaps),
                                Body::Stub(s) => Some(&s.gaps),
                            };
                            let because = stopped.and_then(|g| g.first()).map(|g| {
                                format!("; not translated here: {} {}", g.construct, g.evidence)
                            });
                            gaps.push(Gap {
                                class: GapClass::ThirdParty,
                                construct,
                                location: None,
                                evidence: why + because.as_deref().unwrap_or_default().trim_end(),
                                bridge: None,
                            });
                            None
                        }
                        _ => Some(b),
                    };
                }
                None if gaps.is_empty() => gaps.push(Gap {
                    class: GapClass::NotYet,
                    construct: "action whose source wasn't found".to_owned(),
                    location: None,
                    evidence: format!("`{php_label}` isn't in the app's PSR-4 directories"),
                    bridge: None,
                }),
                None => {}
            }
        }
        let body = body.unwrap_or_else(|| {
            Body::Stub(body::Stub {
                category: gaps
                    .first()
                    .map(|g| match g.class {
                        GapClass::ThirdParty => format!("third-party package: {}", g.construct),
                        _ => format!("not translated yet: {}", g.construct),
                    })
                    .unwrap_or_default(),
                gaps: gaps.clone(),
            })
        });
        let ok = matches!(&body, Body::Translated(t) if t.cut.is_none());
        // A stub body answers 501 as a whole: none of what was translated runs.
        let translated = match &body {
            Body::Translated(_) => counts.translated,
            Body::Stub(_) => 0,
        };
        self.coverage.methods_total += 1;
        self.coverage.expressions_total += counts.expressions;
        self.coverage.expressions_translated += translated;
        if ok {
            self.coverage.methods_translated += 1;
        }
        let (status, gaps) = match &body {
            Body::Translated(t) => match &t.cut {
                None if t.runtime_gaps.is_empty() => (Status::Generated, Vec::new()),
                None => (Status::Partial, t.runtime_gaps.clone()),
                Some(cut) => {
                    *self
                        .summary
                        .stub_categories
                        .entry("guard prefix".to_owned())
                        .or_default() += 1;
                    (Status::Partial, cut.gaps.clone())
                }
            },
            Body::Stub(s) => {
                *self
                    .summary
                    .stub_categories
                    .entry(short_category(&s.category))
                    .or_default() += 1;
                (Status::Partial, s.gaps.clone())
            }
        };
        let mut unit = crate::report::counts(
            Unit::new(Kind::Handler, format!("handler:{php_label}"), status)
                .file(format!("src/http/handlers/{module}.rs"))
                .source(source.clone()),
            1,
            usize::from(ok),
            counts.expressions,
            translated,
        );
        if let Body::Stub(s) = &body {
            unit = unit.reason(format!("501 stub: {}", s.category));
        }
        if let Body::Translated(t) = &body
            && t.cut.is_none()
            && !t.runtime_gaps.is_empty()
        {
            unit = unit.reason(
                "The analysis covers the full body. The listed gaps identify paths that require a 501 response.",
            );
        }
        // A route whose handler fails closed on some path isn't complete.
        let ok = ok && matches!(&body, Body::Translated(t) if t.runtime_gaps.is_empty());
        if let Body::Translated(t) = &body
            && let Some(cut) = &t.cut
        {
            unit = unit
                .reason(format!(
                    "guard prefix: translated up to {} (its first {}), 501 from there; nothing before it writes",
                    cut.location, cut.reason
                ))
                .detail("cut", &cut.location)
                .detail("cut_reason", cut.reason);
        }
        unit.gaps = gaps;
        self.units.push(unit);
        self.handlers
            .get_mut(&module)
            .expect("module")
            .handlers
            .push(ir::Handler {
                function: function.clone(),
                php: php_label,
                source,
                routes: vec![r.label()],
                body,
            });
        self.done
            .insert(key, (module.clone(), function.clone(), ok));
        (module, function, ok)
    }

    /// Applies a human's answers (`--decisions`) to the inputs left undecided: an answer that is
    /// bound to the current code and holds for every route makes the input `Decided`; a stale one
    /// leaves it denying, and says why. Every undecided input gets the hashes an answer must bind.
    fn apply_decisions(
        &mut self,
        facts: &Facts,
        answers: &[crate::decisions::Decision],
    ) -> Vec<crate::report::Decided> {
        use crate::decisions::{Binds, ClassHash, FileHash, file_sha256, stale};
        let route_middleware: BTreeMap<String, Vec<String>> = facts
            .routes
            .iter()
            .map(|r| (r.label(), r.middleware.clone()))
            .collect();
        let mut decided = Vec::new();
        let translated: BTreeSet<String> = self
            .stubs
            .iter()
            .filter(|(_, s)| s.body.is_some())
            .map(|(k, _)| k.clone())
            .collect();
        let mut derived = Vec::new();
        let mut review = Vec::new();
        // What each app middleware proves (`derive.rs`), read once.
        let mut findings: BTreeMap<String, crate::derive::Finding> = BTreeMap::new();
        for module in self.inputs.values_mut() {
            for input in &mut module.inputs {
                let Authorization::Undecided { routes, .. } = &input.auth else {
                    continue;
                };
                let routes = routes.clone();
                let unit_id = format!("input:{}", input.name);
                let file = input
                    .source
                    .rsplit_once(':')
                    .map(|(f, _)| f.to_owned())
                    .unwrap_or_else(|| input.source.clone());
                // The app's own middleware on the routes that reach it, with their files.
                let mut classes: BTreeSet<String> = BTreeSet::new();
                for r in &routes {
                    for m in route_middleware.get(r).into_iter().flatten() {
                        let class = m.split(':').next().unwrap_or(m);
                        if class.starts_with("App\\") || class.starts_with("Modules\\") {
                            classes.insert(class.to_owned());
                        }
                    }
                }
                let binds = Binds {
                    classes: Vec::new(),
                    input: FileHash {
                        file: file.clone(),
                        sha256: file_sha256(&facts.app_dir, &file).unwrap_or_default(),
                    },
                    middleware: classes
                        .iter()
                        .filter_map(|c| {
                            let (f, _) = facts.class(c)?;
                            Some(ClassHash {
                                class: c.clone(),
                                sha256: file_sha256(&facts.app_dir, &f).unwrap_or_default(),
                                file: f,
                            })
                        })
                        .collect(),
                };
                // Each route's own app middleware, and what each proves.
                let on_route: Vec<(String, Vec<String>)> = routes
                    .iter()
                    .map(|r| {
                        let mine = route_middleware
                            .get(r)
                            .into_iter()
                            .flatten()
                            .filter(|m| m.starts_with("App\\") || m.starts_with("Modules\\"))
                            .cloned()
                            .collect();
                        (r.clone(), mine)
                    })
                    .collect();
                for c in &classes {
                    findings.entry(c.clone()).or_insert_with(|| {
                        crate::derive::middleware(facts, c, translated.contains(c.as_str()))
                    });
                }
                let entry = self.decisions.iter_mut().find(|d| d.unit == unit_id);
                let Some(answer) = answers.iter().find(|a| a.unit == unit_id) else {
                    if let Some(e) = entry {
                        e.binds = Some(binds.clone());
                    }
                    match crate::review::derive_input(&unit_id, &on_route, &findings) {
                        Some(d) => {
                            input.auth = Authorization::Derived {
                                middleware: d.middleware.clone(),
                                evidence: d
                                    .evidence
                                    .iter()
                                    .map(|e| {
                                        format!(
                                            "{} ({}): guards {}; caller recorded at {}",
                                            e.class,
                                            e.file,
                                            e.guards.join(", "),
                                            e.records.join(", ")
                                        )
                                    })
                                    .collect(),
                            };
                            self.decisions.retain(|x| x.unit != unit_id);
                            if let Some(u) = self.units.iter_mut().find(|u| u.id == unit_id) {
                                u.status = if input.untranslated.is_empty() {
                                    Status::Generated
                                } else {
                                    Status::Partial
                                };
                                u.reasons = vec![format!(
                                    "authorization derived from the route's middleware ({}): each refuses with 401/403 and records the caller (report `derived`)",
                                    d.middleware.join(", ")
                                )];
                            }
                            derived.push(d);
                        }
                        None => review.push(crate::review::authorization_item(
                            &unit_id, &routes, &on_route, &findings, &binds, None,
                        )),
                    }
                    continue;
                };
                // Stale, or not holding for every route: the code keeps denying.
                let problem = stale(&facts.app_dir, answer, &file).or_else(|| {
                    if answer.answer != "middleware" {
                        return None;
                    }
                    for r in &routes {
                        let on_route: Vec<&String> = route_middleware
                            .get(r)
                            .into_iter()
                            .flatten()
                            .filter(|m| answer.middleware.iter().any(|a| a == *m))
                            .collect();
                        if on_route.is_empty() {
                            return Some(format!(
                                "`{r}` runs none of the decision's middleware"
                            ));
                        }
                        if !on_route.iter().any(|m| translated.contains(m.as_str())) {
                            return Some(format!(
                                "the decision's middleware on `{r}` isn't translated in full, so it can't be relied on"
                            ));
                        }
                    }
                    None
                });
                if let Some(why) = problem {
                    let why = format!("decision `{}` doesn't apply: {why}", answer.id);
                    review.push(crate::review::authorization_item(
                        &unit_id,
                        &routes,
                        &on_route,
                        &findings,
                        &binds,
                        Some(why.clone()),
                    ));
                    if let Some(e) = entry {
                        e.binds = Some(binds);
                        e.stale = Some(why.clone());
                    }
                    if let Some(u) = self.units.iter_mut().find(|u| u.id == unit_id) {
                        u.reasons.push(why);
                    }
                    continue;
                }
                input.auth = Authorization::Decided {
                    id: answer.id.clone(),
                    by: answer.by.clone(),
                    at: answer.at.clone(),
                    answer: answer.answer.clone(),
                    middleware: answer.middleware.clone(),
                };
                self.decisions.retain(|d| d.unit != unit_id);
                if let Some(u) = self.units.iter_mut().find(|u| u.id == unit_id) {
                    u.status = if input.untranslated.is_empty() {
                        Status::Generated
                    } else {
                        Status::Partial
                    };
                    u.reasons = vec![format!(
                        "authorization from decision `{}` ({} at {}): {}",
                        answer.id,
                        answer.by,
                        answer.at,
                        match answer.answer.as_str() {
                            "middleware" => format!(
                                "left to the route's middleware ({})",
                                answer.middleware.join(", ")
                            ),
                            other => other.to_owned(),
                        }
                    )];
                }
                decided.push(crate::report::Decided {
                    unit: unit_id,
                    decision: answer.id.clone(),
                    answer: answer.answer.clone(),
                    middleware: answer.middleware.clone(),
                    by: answer.by.clone(),
                    at: answer.at.clone(),
                });
            }
        }
        derived.sort_by(|a, b| a.unit.cmp(&b.unit));
        review.sort_by(|a, b| a.unit.cmp(&b.unit));
        self.derived = derived;
        self.review = review;
        decided
    }

    fn input_unit(&mut self, input: &ir::Input, module: &str) {
        let id = format!("input:{}", input.name);
        let (status, reason) = match &input.auth {
            Authorization::Authenticated { derived_from } => (
                if input.untranslated.is_empty() {
                    Status::Generated
                } else {
                    Status::Partial
                },
                format!("authenticated (from {})", derived_from.join("; ")),
            ),
            Authorization::Policy { derived_from } => (
                Status::Partial,
                format!(
                    "policy check from {}: the `can:` middleware isn't wired to the generated policies yet, so `authorize` denies",
                    derived_from.join("; ")
                ),
            ),
            Authorization::Undecided { routes, hint } => {
                self.decisions.push(Decision {
                    binds: None,
                    stale: None,
                    unit: id.clone(),
                    question: format!("Who may submit `{}` ({})? Reached by {}.", input.name, input.php, routes.join(", ")),
                    options: vec!["anyone".to_owned(), "authenticated".to_owned(), "authorize (a policy or a custom check)".to_owned()],
                    emitted: "`authorize` returns false: every request is refused with 403 until a human decides".to_owned(),
                    hint: Some(hint.clone()),
                });
                (
                    Status::NeedsDecision,
                    format!("authorization not derivable: {hint}"),
                )
            }
            // Derivations and decisions are applied after every route was read
            // (`apply_decisions`).
            Authorization::Derived { middleware, .. } => (
                Status::Generated,
                format!("authorization derived from {}", middleware.join(", ")),
            ),
            Authorization::FormRequest { class, authorize } => (
                if input.untranslated.is_empty() {
                    Status::Generated
                } else {
                    Status::Partial
                },
                match authorize {
                    Some(at) => format!("the app's `{class}::authorize()` answers ({at})"),
                    None => format!(
                        "the app's `{class}` has no `authorize()`: Laravel lets every request through"
                    ),
                },
            ),
            Authorization::Decided { id, .. } => (
                if input.untranslated.is_empty() {
                    Status::Generated
                } else {
                    Status::Partial
                },
                format!("authorization from decision `{id}`"),
            ),
        };
        let mut unit = Unit::new(Kind::Input, id, status)
            .file(format!("src/http/inputs/{module}.rs"))
            .source(Some(input.source.clone()))
            .reason(reason)
            .detail("fields", input.fields.len());
        for u in &input.untranslated {
            unit.gaps.push(Gap {
                class: GapClass::NotYet,
                construct: "validation rule".to_owned(),
                location: Some(input.source.clone()),
                evidence: u.clone(),
                bridge: None,
            });
        }
        self.units.push(unit);
    }
}

fn short_category(c: &str) -> String {
    c.to_owned()
}

/// A package that owns the class, with the evidence.
fn package_of(facts: &Facts, class: &str) -> Option<(String, String)> {
    let layer = facts.audit_layer(class).unwrap_or_default();
    let filament = class.starts_with("Filament\\")
        || layer.starts_with("filament")
        || class.contains("\\Filament\\");
    let livewire = class.starts_with("Livewire\\")
        || layer.starts_with("livewire")
        || class.contains("\\Livewire\\");
    if filament {
        return Some((
            "Filament page or resource".to_owned(),
            format!(
                "`{class}` is a Filament page (a Livewire component). The bridge cannot render components"
            ),
        ));
    }
    if livewire {
        return Some((
            "Livewire component".to_owned(),
            format!(
                "`{class}` is a Livewire component. The bridge cannot render Livewire components"
            ),
        ));
    }
    for (prefix, package) in [
        ("Laravel\\Horizon\\", "laravel/horizon"),
        ("Dedoc\\Scramble\\", "dedoc/scramble"),
        ("Laravel\\Sanctum\\", "laravel/sanctum"),
        ("Stancl\\", "stancl/tenancy"),
        ("Laravel\\Boost\\", "laravel/boost"),
        ("Laravel\\Pulse\\", "laravel/pulse"),
        ("Laravel\\Telescope\\", "laravel/telescope"),
        ("Illuminate\\", "laravel/framework"),
    ] {
        if class.starts_with(prefix) {
            return Some((
                format!("{package} route"),
                format!(
                    "`{class}` belongs to `{package}`; its controller is package code (the bridge can call exposed PHP methods, not package controllers)"
                ),
            ));
        }
    }
    None
}

/// The handler module of the redirect routes (`src/http/handlers/route_redirects.rs`).
pub const REDIRECTS_MODULE: &str = "route_redirects";

/// A `Route::redirect()` / `Route::permanentRedirect()` call in a route file.
#[derive(Debug, Clone)]
struct RedirectSource {
    /// The source URI, without its leading and trailing `/`.
    from: String,
    /// The destination as written.
    to: String,
    /// `None`: not a number written in the code.
    status: Option<u16>,
    /// `routes/web.php:12`.
    at: Option<String>,
}

/// The app's route files, its modules' included.
fn route_files(facts: &Facts) -> Vec<String> {
    let mut files = facts.php_files_in("routes");
    if let Ok(entries) = std::fs::read_dir(facts.app_dir.join("Modules")) {
        let mut mods: Vec<_> = entries
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        mods.sort();
        for m in mods {
            files.extend(facts.php_files_in(&format!("Modules/{m}/routes")));
        }
    }
    files
}

/// `Route::redirect('/a', '/b', 301)` and `Route::permanentRedirect(...)` in the app's route
/// files.
fn redirect_sources(facts: &Facts) -> Vec<RedirectSource> {
    let mut out = Vec::new();
    for f in route_files(facts) {
        let Some(file) = facts.parse(&f) else {
            continue;
        };
        let text = std::fs::read_to_string(facts.app_dir.join(&f)).unwrap_or_default();
        for s in &file.statements {
            php::visit_stmt(s, &mut |e| {
                if let Expr::StaticCall {
                    class,
                    method,
                    args,
                } = e
                    && (class.ends_with("Facades\\Route") || class == "Route")
                    && (method == "redirect" || method == "permanentRedirect")
                    && let (Some(Expr::Str(from)), Some(Expr::Str(to))) =
                        (Expr::positional(args, 0), Expr::positional(args, 1))
                {
                    let status = if method == "permanentRedirect" {
                        Some(301)
                    } else {
                        match Expr::positional(args, 2) {
                            None => Some(302),
                            Some(Expr::Int(s)) => u16::try_from(*s).ok(),
                            Some(_) => None,
                        }
                    };
                    // The line of the call: the first line naming the method and the source
                    // URI, else the statement's.
                    let line = text
                        .lines()
                        .position(|l| {
                            l.contains(&format!("{method}("))
                                && (l.contains(&format!("'{from}'"))
                                    || l.contains(&format!("\"{from}\"")))
                        })
                        .map(|i| i as u32 + 1)
                        .unwrap_or_else(|| s.line());
                    out.push(RedirectSource {
                        from: from.trim_matches('/').to_owned(),
                        to: to.clone(),
                        status,
                        at: Some(format!("{f}:{line}")),
                    });
                }
            });
        }
    }
    out
}

/// Where a redirect route goes: the destination and status its route holds, as `Route::redirect()`
/// left them in its `defaults()`. The call in the route files gives only its place then: two groups
/// may each write the same one. It gives all of it for php-facts files without the defaults.
fn redirect_of(sources: &[RedirectSource], r: &PhpRoute) -> Option<RedirectSource> {
    let Some(defaults) = &r.defaults else {
        return find_redirect(sources, &r.uri);
    };
    let held = |key: &str| defaults.iter().find(|(k, _)| k == key).map(|(_, v)| v);
    let to = held("destination")?.as_str()?.to_owned();
    let status = u16::try_from(held("status")?.as_u64()?).ok()?;
    let uri = r.uri.trim_matches('/');
    let mut written = sources.iter().filter(|s| {
        s.to == to
            && s.status.is_none_or(|written| written == status)
            && (s.from == uri || uri.ends_with(&format!("/{}", s.from)))
    });
    // The router holds what a computed status was when the facts were written.
    let computed = written.clone().any(|s| s.status.is_none());
    let at = match (written.next(), written.next()) {
        (Some(one), None) => one.at.clone(),
        _ => None,
    };
    Some(RedirectSource {
        from: uri.to_owned(),
        to,
        status: (!computed).then_some(status),
        at,
    })
}

fn find_redirect(sources: &[RedirectSource], uri: &str) -> Option<RedirectSource> {
    let uri = uri.trim_matches('/');
    let exact: Vec<_> = sources.iter().filter(|r| r.from == uri).collect();
    let pick = if exact.len() == 1 {
        exact
    } else {
        sources
            .iter()
            .filter(|r| uri.ends_with(&format!("/{}", r.from)))
            .collect()
    };
    match pick.as_slice() {
        [one] => Some((*one).clone()),
        _ => None,
    }
}

/// PHP tries routes in registration order and the first that matches answers; laravel-rust's
/// router (matchit) takes a literal segment before a parameter and a parameter before a wildcard,
/// whatever the order. These tests compare, request by request, what PHP answers (each route's
/// regex as Symfony compiles it, `connector::compile`) with what the generated app answers (the
/// registered patterns as matchit picks them, then the generated dispatcher's candidates).
#[cfg(test)]
mod php_order_tests {
    use super::*;

    /// A route of a synthetic app, in PHP's order: methods, PHP URI, `where()`s, middleware.
    struct R {
        methods: &'static [&'static str],
        uri: &'static str,
        wheres: &'static [(&'static str, &'static str)],
        middleware: &'static [&'static str],
    }

    const fn get(uri: &'static str) -> R {
        R {
            methods: &["GET", "HEAD"],
            uri,
            wheres: &[],
            middleware: &[],
        }
    }

    const fn post(uri: &'static str) -> R {
        R {
            methods: &["POST"],
            uri,
            wheres: &[],
            middleware: &[],
        }
    }

    const fn on(methods: &'static [&'static str], uri: &'static str) -> R {
        R {
            methods,
            uri,
            wheres: &[],
            middleware: &[],
        }
    }

    fn label(r: &R) -> String {
        format!("{} {}", r.methods.join("|"), r.uri)
    }

    fn wheres(r: &R) -> BTreeMap<String, String> {
        r.wheres
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    /// What answers a request.
    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Answer {
        Route(String),
        NotFound,
        NotAllowed(Vec<String>),
        /// 501: a route the generated app doesn't answer here.
        NotHere,
    }

    fn allowed(methods: &BTreeSet<String>) -> Answer {
        Answer::NotAllowed(methods.iter().cloned().collect())
    }

    /// PHP: the first route, in order, whose regex matches the path and that takes the method;
    /// else a 405 with every matching route's methods (`RouteCollection::match`'s alternate-verb
    /// check), else a 404.
    fn php(routes: &[R], method: &str, path: &str) -> Answer {
        let mut methods = BTreeSet::new();
        for r in routes {
            let compiled = crate::connector::compile(r.uri, None, &wheres(r));
            assert!(
                compiled.approx.is_empty(),
                "{}: {:?}",
                r.uri,
                compiled.approx
            );
            if !regex::Regex::new(&compiled.regex).unwrap().is_match(path) {
                continue;
            }
            if r.methods.contains(&method) {
                return Answer::Route(label(r));
            }
            methods.extend(r.methods.iter().map(|m| (*m).to_owned()));
        }
        if methods.is_empty() {
            Answer::NotFound
        } else {
            allowed(&methods)
        }
    }

    fn php_route(r: &R, order: usize) -> PhpRoute {
        PhpRoute {
            domain: None,
            methods: r.methods.iter().map(|m| (*m).to_owned()).collect(),
            uri: r.uri.to_owned(),
            name: None,
            action: "Closure".to_owned(),
            middleware: r.middleware.iter().map(|m| (*m).to_owned()).collect(),
            path: None,
            wheres: wheres(r),
            order: Some(order),
            excluded_middleware: None,
            scheme: None,
            session_lock: false,
            middleware_expanded: None,
            defaults: Some(Vec::new()),
            explicit_bindings: None,
            bindings: None,
            unapplied: Vec::new(),
        }
    }

    fn pending(routes: &[R]) -> Vec<Pending> {
        routes
            .iter()
            .enumerate()
            .map(|(order, r)| {
                let rust = PhpUri::parse(r.uri).to_rust(&wheres(r)).unwrap();
                Pending {
                    group: 2,
                    route: ir::Route {
                        methods: r.methods.iter().map(|m| (*m).to_owned()).collect(),
                        uri: rust.uri.clone(),
                        php_uri: r.uri.to_owned(),
                        domain: None,
                        name: None,
                        middleware: r
                            .middleware
                            .iter()
                            .map(|m| MiddlewareRef::Stub((*m).to_owned()))
                            .collect(),
                        target: RouteTarget::Handler {
                            module: "routes".to_owned(),
                            function: format!("route_{order}"),
                        },
                        php_action: label(r),
                        order: Some(order),
                    },
                    rust,
                    order: Some(order),
                    unit: format!("route:{}", label(r)),
                    label: label(r),
                    facts: crate::route_order::Facts::of(&php_route(r, order)),
                }
            })
            .collect()
    }

    /// A Laravel Rust pattern's segment.
    enum Seg<'a> {
        Text(&'a str),
        Param { prefix: &'a str, name: &'a str },
        Rest(&'a str),
    }

    fn segs(uri: &str) -> Vec<Seg<'_>> {
        uri.trim_start_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .map(|s| match s.find('{') {
                None => Seg::Text(s),
                Some(i) => {
                    let inner = s[i + 1..].trim_end_matches('}').trim_end_matches('?');
                    match inner.strip_prefix('*') {
                        Some(name) => Seg::Rest(name),
                        None => Seg::Param {
                            prefix: &s[..i],
                            name: inner,
                        },
                    }
                }
            })
            .collect()
    }

    /// matchit 0.8's pick among the registered patterns for a path: per segment a literal first,
    /// then a parameter (the longer static prefix first), then a wildcard, backtracking to a
    /// skipped one when the rest doesn't match. The pattern and its parameters' values.
    fn matchit<'a>(uris: &[&'a str], path: &str) -> Option<(&'a str, BTreeMap<String, String>)> {
        let parts: Vec<&str> = path
            .trim_start_matches('/')
            .split('/')
            .filter(|s| !s.is_empty())
            .collect();
        fn walk<'a>(
            uris: &[(&'a str, Vec<Seg<'a>>)],
            parts: &[&str],
            at: usize,
            params: &mut BTreeMap<String, String>,
        ) -> Option<&'a str> {
            let ends: Vec<&&'a str> = uris
                .iter()
                .filter(|(_, s)| s.len() == at)
                .map(|(u, _)| u)
                .collect();
            if at == parts.len() {
                return ends.first().map(|u| **u);
            }
            let here = |f: &dyn Fn(&Seg<'a>) -> bool| -> Vec<(&'a str, Vec<Seg<'a>>)> {
                uris.iter()
                    .filter(|(_, s)| s.get(at).is_some_and(f))
                    .map(|(u, _)| (*u, segs(u)))
                    .collect()
            };
            let texts = here(&|s| matches!(s, Seg::Text(t) if *t == parts[at]));
            if !texts.is_empty()
                && let Some(u) = walk(&texts, parts, at + 1, params)
            {
                return Some(u);
            }
            let mut prefixes: Vec<&str> = uris
                .iter()
                .filter_map(|(_, s)| match s.get(at) {
                    Some(Seg::Param { prefix, .. }) => Some(*prefix),
                    _ => None,
                })
                .collect();
            prefixes.sort_by_key(|p| std::cmp::Reverse(p.len()));
            prefixes.dedup();
            for prefix in prefixes {
                let Some(value) = parts[at].strip_prefix(prefix).filter(|v| !v.is_empty()) else {
                    continue;
                };
                let with = here(&|s| matches!(s, Seg::Param { prefix: p, .. } if *p == prefix));
                let mut inner = params.clone();
                if let Some(u) = walk(&with, parts, at + 1, &mut inner) {
                    if let Some(Seg::Param { name, .. }) = segs(u).get(at) {
                        inner.insert((*name).to_owned(), value.to_owned());
                    }
                    *params = inner;
                    return Some(u);
                }
            }
            let rest = here(&|s| matches!(s, Seg::Rest(_)));
            if let Some((u, s)) = rest.first() {
                if let Some(Seg::Rest(name)) = s.get(at) {
                    params.insert((*name).to_owned(), parts[at..].join("/"));
                }
                return Some(u);
            }
            None
        }
        let all: Vec<(&'a str, Vec<Seg<'a>>)> = uris.iter().map(|u| (*u, segs(u))).collect();
        let mut params = BTreeMap::new();
        walk(&all, &parts, 0, &mut params).map(|u| (u, params))
    }

    /// The generated app: the pattern matchit picks; a 405 with the pattern's methods when none of
    /// its routes takes the method; then the route's handler, or its dispatcher's candidates in
    /// order (method, then each check; a 501 candidate answers 501); when none matches, the
    /// dispatcher's 405 with the methods of the candidates that match the path and of the path's
    /// other routes, else its 404.
    fn rust(routes: &[R], method: &str, path: &str) -> Answer {
        let (registered, dispatchers, _, _) = dispatch(pending(routes), &[], true, "api");
        let mut uris: Vec<&str> = registered.iter().map(|(_, r)| r.uri.as_str()).collect();
        uris.sort_unstable();
        uris.dedup();
        let Some((uri, params)) = matchit(&uris, path) else {
            return Answer::NotFound;
        };
        let on: Vec<&ir::Route> = registered
            .iter()
            .map(|(_, r)| r)
            .filter(|r| r.uri == uri)
            .collect();
        let takes = |methods: &[String]| {
            let set = method_set(methods);
            set.contains(method)
        };
        let Some(route) = on.iter().find(|r| takes(&r.methods)) else {
            let mut methods = BTreeSet::new();
            for r in &on {
                methods.extend(method_set(&r.methods));
            }
            return allowed(&methods);
        };
        match &route.target {
            RouteTarget::Handler { .. } => Answer::Route(route.php_action.clone()),
            RouteTarget::Dispatch { function } => {
                let d = dispatchers
                    .iter()
                    .find(|d| &d.function == function)
                    .unwrap();
                let fits = |c: &ir::DispatchCandidate| {
                    c.checks.iter().all(|(param, re)| {
                        regex::Regex::new(re)
                            .unwrap()
                            .is_match(params.get(param).map_or("", String::as_str))
                    })
                };
                for c in &d.candidates {
                    if d.check_method && !takes(&c.methods) {
                        continue;
                    }
                    if fits(c) {
                        return match c.not_here {
                            Some(_) => Answer::NotHere,
                            None => Answer::Route(c.php_route.clone()),
                        };
                    }
                }
                let mut methods = BTreeSet::new();
                if d.check_method {
                    for c in d.candidates.iter().filter(|c| fits(c)) {
                        methods.extend(method_set(&c.methods));
                    }
                    methods.extend(d.elsewhere.iter().cloned());
                }
                if methods.is_empty() {
                    Answer::NotFound
                } else {
                    allowed(&methods)
                }
            }
        }
    }

    fn route(r: &R) -> Answer {
        Answer::Route(label(r))
    }

    /// `labels/{label}` before `labels/new`: PHP gives `/labels/new` to the parameter route, and
    /// `labels/new` is never reached; matchit takes the literal.
    #[test]
    fn a_literal_registered_after_a_parameter_is_shadowed_as_in_php() {
        let routes = [get("labels/{label}"), get("labels/new")];
        assert_eq!(php(&routes, "GET", "/labels/new"), route(&routes[0]));
        assert_eq!(rust(&routes, "GET", "/labels/new"), route(&routes[0]));
        assert_eq!(rust(&routes, "GET", "/labels/7"), route(&routes[0]));
    }

    /// `shelves/{shelf}/top` before `shelves/archive/{what}`: `/shelves/archive/top` is the first
    /// route's in PHP, the rest of `shelves/archive/*` the second's.
    #[test]
    fn a_partly_shadowed_literal_answers_as_in_php() {
        let routes = [get("shelves/{shelf}/top"), get("shelves/archive/{what}")];
        for path in [
            "/shelves/archive/top",
            "/shelves/archive/old",
            "/shelves/9/top",
        ] {
            assert_eq!(
                rust(&routes, "GET", path),
                php(&routes, "GET", path),
                "{path}"
            );
        }
    }

    /// The literal route takes another method: PHP answers `GET /labels/new` with the parameter
    /// route and `POST` with the literal one; another method is a 405 listing both.
    #[test]
    fn a_shadowing_route_of_another_method_answers_as_in_php() {
        let routes = [get("labels/{label}"), post("labels/new")];
        for (method, path) in [
            ("GET", "/labels/new"),
            ("HEAD", "/labels/new"),
            ("POST", "/labels/new"),
            ("PUT", "/labels/new"),
            ("POST", "/labels/7"),
        ] {
            assert_eq!(
                rust(&routes, method, path),
                php(&routes, method, path),
                "{method} {path}"
            );
        }
    }

    /// A constraint the literal doesn't meet: no overlap, both routers agree, nothing changes.
    #[test]
    fn a_constraint_the_literal_fails_leaves_the_literal_route_alone() {
        let routes = [
            R {
                wheres: &[("label", "[0-9]+")],
                ..get("labels/{label}")
            },
            get("labels/new"),
        ];
        for path in ["/labels/new", "/labels/7", "/labels/x"] {
            assert_eq!(
                rust(&routes, "GET", path),
                php(&routes, "GET", path),
                "{path}"
            );
        }
    }

    /// Two routes PHP orders differently from matchit with different middleware: a dispatcher
    /// can't run one route's middleware for the other, so both answer 501 (not translated here),
    /// never the later route's handler for the earlier route's request.
    #[test]
    fn a_pair_the_dispatcher_cant_express_answers_501_for_both() {
        let routes = [
            R {
                middleware: &["auth"],
                ..get("labels/{label}")
            },
            get("labels/new"),
        ];
        for path in ["/labels/new", "/labels/7"] {
            assert_eq!(rust(&routes, "GET", path), Answer::NotHere, "{path}");
        }
        let routes = [
            R {
                wheres: &[("path", ".*")],
                ..get("files/{path}")
            },
            get("files/new"),
        ];
        for path in ["/files/new", "/files/a/b"] {
            assert_eq!(rust(&routes, "GET", path), Answer::NotHere, "{path}");
        }
    }

    const VERBS: [&str; 7] = ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"];

    /// Every method on every path answers as PHP does.
    fn same_answers(routes: &[R], paths: &[&str]) {
        for path in paths {
            for method in VERBS {
                assert_eq!(
                    rust(routes, method, path),
                    php(routes, method, path),
                    "{method} {path}"
                );
            }
        }
    }

    /// `quills/new` (POST) before `quills/{quill}` (GET): matchit takes the literal for
    /// `/quills/new`, where PHP passes over it for a GET to the parameter route; another method is
    /// a 405 listing both routes' methods.
    #[test]
    fn php_passes_over_an_earlier_literal_of_another_method() {
        let routes = [post("quills/new"), get("quills/{quill}")];
        same_answers(&routes, &["/quills/new", "/quills/7"]);
    }

    /// A resource's routes in Laravel's order: `kites/create` (GET) comes before the member
    /// routes, which PHP gives a PUT, PATCH or DELETE of `/kites/create` (`kite` = `create`).
    #[test]
    fn a_resource_s_create_route_passes_the_other_verbs_to_the_member_routes() {
        let routes = [
            get("kites"),
            get("kites/create"),
            post("kites"),
            get("kites/{kite}"),
            get("kites/{kite}/edit"),
            on(&["PUT", "PATCH"], "kites/{kite}"),
            on(&["DELETE"], "kites/{kite}"),
        ];
        same_answers(
            &routes,
            &["/kites", "/kites/create", "/kites/5", "/kites/5/edit"],
        );
    }

    /// `reels/{reel}/wind` with a constraint before `reels/{reel}/{step}`: matchit takes the
    /// literal's pattern, where PHP passes over it when the constraint fails.
    #[test]
    fn php_passes_over_an_earlier_route_whose_constraint_fails() {
        let routes = [
            R {
                wheres: &[("reel", "[0-9]+")],
                ..get("reels/{reel}/wind")
            },
            get("reels/{reel}/{step}"),
        ];
        same_answers(
            &routes,
            &["/reels/5/wind", "/reels/abc/wind", "/reels/abc/coil"],
        );
    }

    /// Routes with constraints: a path whose constraints fail is a 404 for every method (PHP's
    /// alternate-verb check uses the whole regex), not Laravel Rust's 405; one whose constraint
    /// holds is a 405 listing the route's methods, and the literal of another method keeps its own.
    #[test]
    fn a_constraint_that_fails_is_a_404_for_every_method() {
        let routes = [
            post("spools/new"),
            R {
                wheres: &[("spool", "[0-9]+")],
                ..get("spools/{spool}")
            },
        ];
        same_answers(&routes, &["/spools/new", "/spools/5", "/spools/abc"]);
        let routes = [
            R {
                wheres: &[("hook", "[0-9]+")],
                ..get("hooks/{hook}/tie")
            },
            R {
                wheres: &[("knot", "[0-9]+")],
                ..get("hooks/{hook}/{knot}")
            },
        ];
        same_answers(
            &routes,
            &[
                "/hooks/5/tie",
                "/hooks/abc/7",
                "/hooks/abc/tie",
                "/hooks/5/7",
            ],
        );
    }

    /// An optional parameter after a literal route of another method: PHP passes over the literal
    /// for a GET, and the literal's dispatcher gives the optional parameter the path's value.
    #[test]
    fn php_passes_over_a_literal_to_an_optional_parameter() {
        let routes = [post("maps/new"), get("maps/{map?}")];
        same_answers(&routes, &["/maps/new", "/maps/x"]);
    }

    /// Where a dispatcher can't run the route PHP passes over the earlier one to (a wildcard,
    /// other middleware), that route answers 501, on the earlier route's paths too (never the
    /// router's 405); the earlier route answers the requests PHP gives it.
    #[test]
    fn a_route_php_passes_on_to_that_a_dispatcher_cant_run_answers_501() {
        let routes = [
            post("things"),
            R {
                wheres: &[("any", ".*")],
                ..get("{any}")
            },
        ];
        assert_eq!(
            rust(&routes, "POST", "/things"),
            php(&routes, "POST", "/things")
        );
        for path in ["/things", "/other", "/a/b"] {
            assert_eq!(rust(&routes, "GET", path), Answer::NotHere, "{path}");
        }
        let routes = [
            post("tubs/new"),
            R {
                middleware: &["auth"],
                ..get("tubs/{tub}")
            },
        ];
        assert_eq!(
            rust(&routes, "POST", "/tubs/new"),
            php(&routes, "POST", "/tubs/new")
        );
        for path in ["/tubs/new", "/tubs/7"] {
            assert_eq!(rust(&routes, "GET", path), Answer::NotHere, "{path}");
        }
    }

    /// PHP passes over a route only for the methods no route on its pattern takes: a `GET` and a
    /// `POST` route on one path, then a wildcard, answer as PHP does with no dispatcher.
    #[test]
    fn the_path_s_other_routes_take_their_methods_first() {
        let routes = [
            get("login"),
            post("login"),
            R {
                wheres: &[("any", ".*")],
                ..get("{any}")
            },
        ];
        same_answers(&routes, &["/login", "/other", "/a/b"]);
        let (_, _, _, not_here) = dispatch(pending(&routes), &[], true, "api");
        assert!(not_here.is_empty(), "{not_here:?}");
    }

    /// The generator's rule and the connector's are one ([`crate::route_order::order_differs`]):
    /// each pair above is told apart the same way, and a pair matchit already orders as PHP does
    /// (the earlier route takes every method of the later one, with no constraint) isn't one.
    #[test]
    fn the_fall_through_rule_is_the_route_order_rule() {
        use crate::route_order::{Facts, OrderDiffers, order_differs, taken};
        let facts = |r: &R| Facts::of(&php_route(r, 0));
        let pair = |a: &R, b: &R| {
            let a = facts(a);
            order_differs(&a, &facts(b), &taken(&a, []))
        };
        // A constraint that can't fail on the pattern's paths isn't one.
        let any = R {
            wheres: &[("path", ".*")],
            ..get("docs/{path}")
        };
        assert_eq!(pair(&any, &get("{x}/{y}")), None);
        // Another route on the earlier one's pattern takes the method first.
        let (login, more) = (facts(&post("login")), facts(&get("login")));
        let fallback = R {
            wheres: &[("any", ".*")],
            ..get("{any}")
        };
        assert_eq!(
            order_differs(&login, &facts(&fallback), &taken(&login, [&more])),
            None
        );
        assert_eq!(
            order_differs(&login, &facts(&fallback), &taken(&login, [])),
            Some(OrderDiffers::PassedOver)
        );
        assert_eq!(
            pair(&post("quills/new"), &get("quills/{quill}")),
            Some(OrderDiffers::PassedOver)
        );
        assert_eq!(
            pair(&get("labels/{label}"), &get("labels/new")),
            Some(OrderDiffers::LaterFirst)
        );
        assert_eq!(pair(&get("kites/create"), &get("kites/{kite}")), None);
        assert_eq!(pair(&get("kites"), &post("kites")), None);
        assert_eq!(pair(&get("kites/create"), &get("kites/{kite}/edit")), None);
        let checked = R {
            wheres: &[("reel", "[0-9]+")],
            ..get("reels/{reel}/wind")
        };
        assert_eq!(
            pair(&checked, &get("reels/{reel}/{step}")),
            Some(OrderDiffers::PassedOver)
        );
    }
}
