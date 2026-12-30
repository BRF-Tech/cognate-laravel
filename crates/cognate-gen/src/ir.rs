//! The generator's intermediate representation. It says WHAT the app has (models, tables,
//! settings, routes, inputs, handler bodies) in terms that don't depend on a Laravel Rust
//! release. A [`crate::target`] turns it into code for one release; when Laravel Rust 1.0
//! changes an API, only the target changes.

use crate::body::Body;
use crate::schema::{Table, View};

#[derive(Debug, Clone, Default)]
pub struct App {
    /// The Cargo package name of the generated crate.
    pub package: String,
    /// The PHP app's name (its directory), for comments.
    pub php_app: String,
    pub driver: Driver,
    /// Read replicas need an explicit setting when PHP may override its default.
    pub requires_db_sticky: bool,
    pub journal_mode: JournalMode,
    pub connection: ConnectionSettings,
    /// `config('app.timezone')`: the zone of the generated clock (`src/clock.rs`).
    pub timezone: LangSetting,
    /// The app's own methods handlers call, translated (`src/app_code.rs`).
    pub app_fns: Vec<crate::body::AppFn>,
    pub models: Vec<Model>,
    pub enums: Vec<EnumType>,
    pub morphs: Vec<MorphEnum>,
    pub migration: Migration,
    pub sections: Vec<Section>,
    pub routes: Routes,
    pub middleware: Vec<MiddlewareStub>,
    /// Translated middleware that may write, by generated module.
    pub writing_middleware: std::collections::BTreeMap<String, String>,
    pub handlers: Vec<HandlerModule>,
    pub inputs: Vec<InputModule>,
    /// Route dispatchers: one Laravel Rust route standing for PHP routes it can't register as
    /// they are (`{component}.js`, `where()` constraints, several PHP routes on one pattern).
    pub dispatchers: Vec<Dispatcher>,
    /// The Laravel Rust target's registration in PHP's order across patterns.
    pub rust_order: RustOrder,
    /// Laravel's health route (`/up`), when the app has it.
    pub health: Option<Health>,
    /// Blade views converted to MiniJinja: (crate path, template).
    pub views: Vec<(String, String)>,
    pub jobs: Vec<Job>,
    pub commands: Vec<Command>,
    pub policies: Vec<Policy>,
    /// What the Rust app reaches through the PHP bridge (docs/bridge.md).
    pub bridge: BridgeWiring,
    /// Where the generated crate takes the `cognate` crate from, when the bridge is used.
    pub cognate: CognateDep,
    /// Laravel's `serve` disks, mounted the way Laravel Rust serves a local disk.
    pub disks: Vec<ServedDisk>,
    /// `Route::redirect()` / `Route::permanentRedirect()` routes, answered as PHP's
    /// `RedirectController` answers them (`src/http/handlers/route_redirects.rs`).
    pub redirects: Vec<RedirectRoute>,
    /// Localization (`src/lang/`): the app's language lines, when it has any or uses them.
    pub lang: Option<Lang>,
    /// Application services (`src/services/`), one module per PHP namespace.
    pub services: Vec<ServiceModule>,
    /// What each member of the services runs, of the services' own members, by
    /// `php_ir::member_key`: an interface's method runs its classes', a singleton the providers
    /// fill (`php_ir::BOOTED`) their calls. A member the target can't print fails closed, and so
    /// does whatever reaches it.
    pub service_calls: std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
    /// The app's `withExceptions` render callbacks, translated, in order.
    pub error_render: Option<Vec<crate::error_ir::RenderCallback>>,
    /// Laravel's HTML error pages (`page` in `src/errors.rs`), when PHP's rules can be followed.
    pub error_pages: Option<ErrorPages>,
    /// The JSON PHP's exception handler sends for an error (`prepareJsonResponse`), or `None`
    /// when bootstrap/app.php changes how errors render in a way that isn't translated.
    pub error_json: Option<ErrorJson>,
    /// The config values translated services read with `config()`: key -> where it comes from.
    pub php_config: Vec<(String, PhpConfigValue)>,
    /// The app's queue connections, when a translated body dispatches a job (`src/queueing.rs`).
    pub queue: Option<QueueConfig>,
    /// A translated function reads the request it runs in (`src/request_context.rs`).
    pub request_context: bool,
    /// A translated query has a `like` clause: `crate::php::like`.
    pub likes: bool,
    /// The keys `$request->key` reads.
    pub request_properties: Vec<String>,
    /// A translated body answers with a paginator (`src/http/page.rs`).
    pub pages: bool,
    /// A translated body writes a many-to-many relation's join table (`JoinTable` in `src/php.rs`).
    pub pivot_writes: bool,
    /// A JSON answer shows a `pivot` (`with_pivots` in `src/php.rs`).
    pub pivots: bool,
    /// A handler's redirect reads or writes the session (`body_redirect.rs`): `src/http/flash.rs`.
    pub redirect_session: bool,
    /// A handler calls `redirect()->intended()`.
    pub pulls_intended: bool,
    /// PHP runs Filament's `PublishNotifications` on every request
    /// (`http_middleware::FILAMENT_NOTIFICATIONS`): the `web` routes refuse the answers it may
    /// change.
    pub filament_notifications: bool,
    /// PHP runs Inertia's `EnsureGetOnRedirect` on every request
    /// (`http_middleware::INERTIA_REDIRECTS`), and so does the generated app.
    pub inertia_redirects: bool,
    /// The app's Laravel major, when the facts name it: PHP's `isJson()` differs between majors
    /// (`src/http/php_input.rs`).
    pub laravel_major: Option<u64>,
    /// What the app's Laravel answers in another way since a release of its major.
    pub laravel_rules: crate::laravel_rules::LaravelRules,
    /// What the app's Symfony answers in another way since a release of its branch.
    pub symfony_rules: crate::symfony_rules::SymfonyRules,
    /// How the app's PHP versions round a float; `None` when they don't settle it and nothing
    /// rounds (`src/php_round.rs`).
    pub rounding: Option<crate::php_range::Rounding>,
    /// The PHP versions whose differences the runtime answers by (`src/php_version.rs`).
    pub php_versions: crate::php_range::Versions,
    /// The translated code's calls that can stop a request on a float the app's PHP versions round
    /// differently, for the report (`guards.rs`).
    pub guards: crate::guards::Guards,
    /// The app's value classes that hold models: structs of `src/app_code.rs`.
    pub records: Vec<crate::body::app::RecordDef>,
    /// A translated body sends a request with Laravel's `Http` client: `src/http_client.rs`.
    pub http_client: bool,
    /// A translated body uses the PHP app's cache store (generators v0.12): `src/php_cache.rs`,
    /// from this config.
    pub php_cache: Option<crate::cache_store::Config>,
    /// The app's `vendor/symfony/console` progress bar breaks the line before every redraw past
    /// step 0 (Symfony Console 8.1), not before every redraw but the first (7.4, 8.2).
    pub progress_newline_by_step: bool,
    /// The major version of the app's Guzzle, whose default `User-Agent` is `GuzzleHttp/<major>`.
    pub guzzle_major: u32,
    /// The `web` group's CSRF middleware as the app configures it (php-session-csrf, `csrf.rs`).
    pub csrf: CsrfConfig,
    /// How the app configures its other HTTP middleware (`http_settings.rs`).
    pub http: HttpSettings,
    /// The `web` routes that may show PHP's flash (php-session-csrf, fail closed: `flash.rs`).
    pub flash_readers: Vec<FlashReader>,
    /// The `web` pages that may write PHP's session (`flash.rs`).
    pub session_writers: Vec<SessionWriter>,
    /// The `web` pages that write nothing there, and may stop and leave the request to PHP
    /// (`php_routes.rs`): the touch holds the session only for what PHP would miss then.
    pub session_stops: Vec<SessionWriter>,
    /// Sanctum's personal access tokens, where the generated app issues or reads them.
    pub tokens: Option<crate::body::login::Tokens>,
    /// The `web` routes that validate the request before anything else.
    pub validates_first: Vec<ValidatesFirst>,
}

impl App {
    /// The app as the Laravel Rust target registers its routes: [`App::rust_order`]'s route lists
    /// and dispatchers in place of the plain ones.
    pub fn in_php_order(&self) -> App {
        let mut app = self.clone();
        app.routes.web = self.rust_order.web.clone();
        app.routes.api = self.rust_order.api.clone();
        app.routes.plain = self.rust_order.plain.clone();
        app.dispatchers = self.rust_order.dispatchers.clone();
        app.flash_readers = self.rust_order.flash_readers.clone();
        app.session_writers = self.rust_order.session_writers.clone();
        app.session_stops = self.rust_order.session_stops.clone();
        app.validates_first = self.rust_order.validates_first.clone();
        app
    }

    /// The generated app's name for its own session cookie, `default` unless PHP's is like it. The templates
    /// decide the same (`own_stores.rs` `session_cookie`, `php/stores.go` `OwnSessionCookie`).
    pub fn own_session_cookie(&self, default: &str) -> String {
        let letters = |name: &str| {
            name.chars()
                .filter(char::is_ascii_alphanumeric)
                .collect::<String>()
                .to_ascii_lowercase()
        };
        match &self.http.session_cookie {
            Some(name) if letters(name) == letters(default) => format!("{default}_cognate"),
            _ => default.to_owned(),
        }
    }
}

/// What the generated app does as the PHP app's HTTP middleware is configured to do.
#[derive(Debug, Clone, PartialEq)]
pub struct HttpSettings {
    pub cors: Cors,
    /// The proxies whose forwarding headers count, unless `TRUSTED_PROXIES` names others:
    /// addresses, networks, or `*` for whoever connects.
    pub proxies: Vec<String>,
    /// The path of the route named `login`, where PHP sends a guest.
    pub login: Option<String>,
    /// Where the `guest` middleware sends a logged-in user.
    pub home: String,
    /// `config('session.cookie')`: the name of the PHP app's session cookie, where php-facts has it.
    pub session_cookie: Option<String>,
    /// The paths `php artisan down` leaves open; empty where php-facts doesn't have them.
    pub down_except: Vec<String>,
    /// The input the app leaves out of `TrimStrings` ([`TRIM_EXCEPT`] aside), as `Str::is()` takes it.
    pub trim_except: Vec<String>,
    /// The input the app keeps out of the session ([`DONT_FLASH`] aside), by name or by dotted path.
    pub dont_flash: Vec<String>,
}

/// The input Laravel's `TrimStrings` leaves as it is.
pub const TRIM_EXCEPT: &[&str] = &["current_password", "password", "password_confirmation"];

/// The input Laravel never keeps in the session.
pub const DONT_FLASH: &[&str] = &["current_password", "password", "password_confirmation"];

impl Default for HttpSettings {
    fn default() -> Self {
        HttpSettings {
            cors: Cors::Default,
            proxies: Vec::new(),
            login: None,
            home: "/".to_owned(),
            session_cookie: None,
            down_except: Vec::new(),
            trim_except: Vec::new(),
            dont_flash: Vec::new(),
        }
    }
}

/// The CORS middleware.
#[derive(Debug, Clone, PartialEq)]
pub enum Cors {
    /// Laravel's own settings ([`CorsSettings::default`]).
    Default,
    /// The app doesn't run it, or no path has it.
    Off,
    Set(CorsSettings),
    /// Its settings can't be applied: the routes `paths` may match answer 501, and so does a
    /// request to such a path that no route takes.
    Unknown {
        paths: Vec<String>,
        why: String,
    },
}

impl Cors {
    /// The settings PHP's service applies; `None` when they aren't known or nothing has them.
    pub fn settings(&self) -> Option<CorsSettings> {
        match self {
            Cors::Default => Some(CorsSettings::default()),
            Cors::Set(set) => Some(set.clone()),
            Cors::Off | Cors::Unknown { .. } => None,
        }
    }
}

/// `config/cors.php`. A list that is `None` allows everything (`['*']`).
#[derive(Debug, Clone, PartialEq)]
pub struct CorsSettings {
    pub paths: Vec<String>,
    /// One `*` in it stands for any characters.
    pub origins: Option<Vec<String>>,
    pub methods: Option<Vec<String>>,
    pub headers: Option<Vec<String>>,
    pub exposed: Vec<String>,
    /// Seconds.
    pub max_age: Option<u64>,
    pub credentials: bool,
}

/// Laravel's own `config/cors.php`.
impl Default for CorsSettings {
    fn default() -> Self {
        CorsSettings {
            paths: vec!["api/*".to_owned(), "sanctum/csrf-cookie".to_owned()],
            origins: None,
            methods: None,
            headers: None,
            exposed: Vec::new(),
            max_age: Some(0),
            credentials: false,
        }
    }
}

/// The `web` group's CSRF middleware as the PHP app configures it, read from its code with
/// `file:line` evidence (`csrf.rs`). A target that answers the `web` group's requests itself checks
/// each one the way the app's own Laravel major does with it: Laravel 13's
/// `PreventRequestForgery::handle` (`Foundation/Http/Middleware/PreventRequestForgery.php:95-112`),
/// Laravel 12's `VerifyCsrfToken::handle` (`VerifyCsrfToken.php:79-95`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CsrfConfig {
    /// The middleware the `web` group runs: Laravel's `PreventRequestForgery` (the default), an
    /// app class that extends it, or `None` when the app took it out of the group.
    pub class: Option<String>,
    /// `getExcludedPaths()` (`:295-298`): the app class's own `$except`, then the paths
    /// `except()` registered (`preventRequestForgery(except: ..)`, `validateCsrfTokens(except: ..)`).
    pub except: Vec<String>,
    /// `preventRequestForgery(originOnly: true)`: only `Sec-Fetch-Site` decides, a mismatch is
    /// `403 Origin mismatch.`, and no `XSRF-TOKEN` cookie is sent.
    pub origin_only: bool,
    /// `preventRequestForgery(allowSameSite: true)`: `Sec-Fetch-Site: same-site` passes too.
    pub allow_same_site: bool,
    /// Laravel 13's origin step (`hasValidOrigin`, `PreventRequestForgery.php:143-160`): a request
    /// whose `Sec-Fetch-Site` says `same-origin` (or `same-site` with `allow_same_site`) passes
    /// without a token, and `origin_only` refuses the others. True only when php-facts records
    /// Laravel 13 (`generator.laravel`); Laravel 12's `VerifyCsrfToken` has no such step, and
    /// an app whose major php-facts doesn't record gets the token only (it fails closed).
    pub origin_check: bool,
    /// Which major's rules the check takes and why (`csrf.rs`), for the generated comment.
    pub rules: String,
    /// `$addHttpCookie`: false in an app class that sends no `XSRF-TOKEN` cookie.
    pub add_http_cookie: bool,
    /// The `web` routes that leave the middleware out (`->withoutMiddleware(..)`).
    pub excluded_routes: Vec<CsrfExcludedRoute>,
    /// Where each fact was read: `file:line: what`.
    pub evidence: Vec<String>,
    /// What the generator couldn't read literally, `file:line: what` (one review entry, kind
    /// `csrf`). Not empty: the generated check refuses the `web` group's requests (501) until the
    /// code owner writes it literally.
    pub unread: Vec<String>,
    /// Sites where older php-facts cannot confirm a CSRF exclusion (`file:line: what`).
    /// The generated app keeps the middleware. When a token is required, the app can
    /// return 419 for a request PHP would accept. A replay cannot measure this difference.
    pub checked_anyway: Vec<String>,
    /// The routes `checked_anyway` names, as php-facts names them (`POST feeds/telescope`), each
    /// with its `withoutMiddleware()` site (`routes/web.php:19`): the differential test's
    /// coverage marks them, since a replay runs with the check off.
    pub checked_routes: Vec<(String, String)>,
}

/// A `web` route that leaves the CSRF middleware out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsrfExcludedRoute {
    /// The request methods of the PHP route (`POST`).
    pub methods: Vec<String>,
    pub domain: Option<String>,
    /// The route's URI as Laravel Rust registers it (`/hooks/{source}`).
    pub uri: String,
    /// The PHP route, for comments (`POST hooks/{source}`).
    pub php: String,
}

/// `config/queue.php` as PHP reads it when a job is dispatched: the default connection and each
/// connection's driver and `after_commit`.
#[derive(Debug, Clone, PartialEq)]
pub struct QueueConfig {
    /// Where it was read (`config/queue.php`, or Laravel's own copy in `vendor/`).
    pub source: String,
    pub default: ConfigText,
    /// (name, driver, after_commit), in the file's order, then the ones Laravel adds
    /// (`body::tx::MERGED`).
    pub connections: Vec<(String, String, ConfigBool)>,
    /// The database connection PHP writes the `database` connection's jobs on; empty text is the
    /// current default one. `None`: it is computed, so whether the row belongs to an open
    /// transaction isn't known.
    pub database: Option<ConfigText>,
    /// Without a name that is the central connection, in a tenant too: stancl's queue bootstrapper
    /// has Laravel before 13.30 make the queue before the tenant's connection is the default one.
    pub central: bool,
    /// What the `redis` connections among them are made of (`queue_redis.rs`).
    pub redis: Option<crate::queue_redis::RedisQueues>,
}

/// A config value PHP reads as text: a literal, or `env('NAME', default)`.
#[derive(Debug, Clone, PartialEq)]
pub enum ConfigText {
    Literal(String),
    Env(String, Option<String>),
}

/// A config value PHP reads as a boolean: a literal, or `env('NAME', default)`.
#[derive(Debug, Clone, PartialEq)]
pub enum ConfigBool {
    Literal(bool),
    Env(String, bool),
}

/// Laravel's HTML error pages: the `errors::` views PHP renders for an HTTP exception, converted
/// to MiniJinja templates in the `errors` view namespace (their files are in [`App::views`]).
#[derive(Debug, Clone, Default)]
pub struct ErrorPages {
    /// The `errors::<name>` views PHP looks up (`404`, `4xx`, ...), by name: the text Blade prints
    /// before and after the converted page (what a view that extends another prints outside its
    /// sections; the layout's last newline, which MiniJinja drops), or `None` when PHP has the
    /// view but it isn't converted (the app then keeps Laravel Rust's page for that status).
    pub views: Vec<(String, Option<(String, String)>)>,
    /// The views translate in the request's locale (the app has language files).
    pub lang: bool,
    /// The views whose page PHP renders with bytes that depend on the app's Laravel major, where
    /// the generator has no copy of that major's views (no `vendor/`): their pages answer 501.
    pub refused: Vec<String>,
    /// A status no view takes is Symfony's `HtmlErrorRenderer` page, and the app's version of it is
    /// one the generator has (`error_pages::SYMFONY`).
    pub symfony: bool,
}

/// How PHP's exception handler decides on JSON for an error, and which errors it leaves to their
/// own `render()`: what the generated error handler needs to send `prepareJsonResponse`'s body
/// (and, with [`ErrorPages`], to pick the page).
#[derive(Debug, Clone, PartialEq)]
pub struct ErrorJson {
    /// The app's `shouldRenderJsonWhen` callback, translated, or `None` for Laravel's default
    /// (`$request->expectsJson()`).
    pub json_when: Option<crate::error_ir::JsonWhenFn>,
    /// App exception classes with their own `render()`: PHP answers what it returns, never
    /// Laravel's page or JSON.
    pub renders_itself: Vec<String>,
}

/// Where a config value the services read comes from (`config/<file>.php`).
#[derive(Debug, Clone, PartialEq)]
pub enum PhpConfigValue {
    /// `env('NAME', default)`, with a literal default.
    Env { name: String, default: PhpLiteral },
    /// A literal (which may itself read `env()` under a cast).
    Literal(PhpLiteral),
    /// The config files set it to something that isn't read, or may set it: `config()` stops there
    /// (`UNREAD_SETTING`). A key they don't have isn't in the list, and `config()` gives its
    /// default.
    Missing,
}

/// The value, and in an array with computed keys also the key, `config()` stops at.
pub const UNREAD_SETTING: &str = "\0unread";

/// A PHP value a config file writes out, as PHP evaluates it: the target renders it in its own
/// language (`php_rt::Value` in Rust).
#[derive(Debug, Clone, PartialEq)]
pub enum PhpLiteral {
    Null,
    Bool(bool),
    Int(i64),
    /// A finite float.
    Float(f64),
    /// A string; also `X::class`, resolved to the class's name.
    Str(String),
    /// A list of literals (`[10, 20, 50]`), in order.
    List(Vec<PhpLiteral>),
    /// `env('NAME', default)` inside a cast.
    Env {
        name: String,
        default: Box<PhpLiteral>,
    },
    /// PHP's `(int)`, `(float)` or `(bool)` of a value.
    Cast(PhpCast, Box<PhpLiteral>),
}

/// A scalar cast PHP applies to a config value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhpCast {
    Int,
    Float,
    Bool,
}

/// Where the generated crate takes the `cognate` crate (the bridge's Rust side) from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum CognateDep {
    /// The release on crates.io with exactly the generator's version.
    #[default]
    Release,
    /// A path, written as given (relative to the generated crate, or absolute).
    Path(String),
}

/// The bridge wiring of the generated app.
#[derive(Debug, Clone, Default)]
pub struct BridgeWiring {
    /// `http_forward`: the path prefixes package routes live under, in order.
    pub forward: Vec<ForwardPrefix>,
    /// `tenant_context`: a translated middleware starts a stancl/tenancy tenant, which the PHP
    /// app resolves (`resolve_context`) and the Rust app's queries follow (`context_connection`).
    pub tenant: bool,
    /// stancl/tenancy's `QueueTenancyBootstrapper` is registered: dispatched jobs carry the
    /// current tenant (`crate::bridge::current_tenant`) and run in it (`tenant` is then on too).
    pub queue_tenant: bool,
    /// `adapter_call`: package calls in translated handlers, through generated adapters
    /// (`cognate/bridge-adapters.json`).
    pub adapters: Vec<crate::body::adapters::AdapterUse>,
    /// PHP session guards the Rust app asks the PHP app about (`Auth::guard('x')->check()`):
    /// laravel-rust has one session guard, so the others log users in only in PHP.
    pub guards: Vec<String>,
    /// Attributes the Rust app reads on those guards' users (`cognate-bridge.auth.attributes`).
    pub guard_attributes: Vec<String>,
    /// `session_write`: the PHP session keys translated handlers write through the bridge, each
    /// with the `file:line`s that write it (`cognate-bridge.session.keys`, the allow list).
    pub session_keys: Vec<(String, Vec<String>)>,
    /// A translated handler writes PHP's session: one that only gives it another ID has no key.
    pub session_writes: bool,
    /// The flash keys the generated app writes to PHP's session and reads from it
    /// (`cognate-bridge.session.flash`); the old input and the messages need no entry.
    pub session_flash: Vec<String>,
    /// A translated body calls `tenancy()->end()` (`crate::bridge::end_tenant`).
    pub end_tenant: bool,
    /// The caller asked for PHP's session on the `web` routes (`Options::php_session`).
    pub php_session: bool,
    /// The user PHP's session names, for the `web` routes that read who is logged in.
    pub session_user: Option<SessionUser>,
    /// Every route of the PHP app, when some are left to PHP (`php_routes.rs`); else none.
    pub routes: Vec<FrontRoute>,
    /// What the code of each route with [`FrontRoute::looked_at`] asks of the input, by its ID.
    pub asks: std::collections::BTreeMap<String, crate::asks::Asks>,
    /// The settings that name the database connection of generated queries, which the app checks
    /// once when it starts (`php_routes.rs`): one it doesn't set up stops the start, so no request
    /// meets it. Empty where the app answers 501 instead.
    pub start_connections: Vec<String>,
    /// What may answer 501 is PHP's (`Untranslated::Php`): what a service may stop at is looked for
    /// in its own code (`service_stops.rs`), and what only the environment decides is checked when
    /// the app starts.
    pub leaves_routes: bool,
    /// The routes where a stored value stops only before an effect (`effects::stored`).
    pub stored: crate::effects::Stored,
    /// The PHP version the app was generated for (`Options::php`), such as `8.4`.
    pub php: Option<String>,
    /// What the PHP routes read of a forwarded request that has to be listed, as JSON
    /// (`cognate/forward-guard.json`); `None` from php-facts that don't say.
    pub forward_policy: Option<String>,
}

/// A route of the PHP app, as the generated app looks at it before its own router
/// (`cognate::FrontRoute`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontRoute {
    /// `connector::route_id`.
    pub id: String,
    pub methods: Vec<String>,
    pub scheme: Option<String>,
    pub regex: String,
    pub host_regex: Option<String>,
    pub approx: bool,
    /// PHP answers it.
    pub php: bool,
    /// The app answers it, and PHP's list has it too: PHP gets some of its requests, or it shares
    /// a path with one PHP gets requests of.
    pub shared: bool,
    /// The app answers it, but for the requests whose input only PHP can judge (`asks.rs`).
    pub looked_at: bool,
    /// Its code may stop where only PHP knows the answer: PHP then answers the request from the
    /// start, when it did nothing yet (`target/marks.rs`).
    pub stops: bool,
    /// Its code does what one PHP version does (`Options::php`): the app looks at its requests, and
    /// PHP gets them until it says that it runs that version.
    pub of_version: bool,
}

/// The Laravel Rust app's own `guest`, for a home other than `/`: a [`MiddlewareRef::Stub`].
pub const GUEST_MIDDLEWARE: &str = "laravel_guest";

/// What the generated app asks of the user in PHP's session (`session/touch` with `user`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionUser {
    /// The PHP app's default guard.
    pub guard: String,
    /// The `web` group runs `AuthenticateSession`.
    pub checks_password: bool,
    /// What `verified` needs, where a route runs it (`MiddlewareRef::RequireVerifiedUser`).
    pub verified: Option<Verified>,
}

/// Laravel's `EnsureEmailIsVerified` for this app's user model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified {
    /// The model implements `MustVerifyEmail`: `email_verified_at` decides. Any other user passes.
    pub must: bool,
    /// The path of the route named `verification.notice`; PHP fails for its name without one.
    pub notice: Option<String>,
}

impl BridgeWiring {
    /// Whether the app looks at some requests' input before its code runs
    /// ([`FrontRoute::looked_at`]).
    pub fn looks(&self) -> bool {
        self.routes.iter().any(|r| r.looked_at)
    }

    pub fn is_used(&self) -> bool {
        self.is_needed() || !self.routes.is_empty()
    }

    /// Whether the app can't start without PHP's address. The routes left to PHP don't ask for it:
    /// without it they answer 501.
    pub fn is_needed(&self) -> bool {
        !self.forward.is_empty()
            || self.tenant
            || !self.adapters.is_empty()
            || !self.guards.is_empty()
            || self.session_writes
            || self.end_tenant
            || self.php_session
    }

    /// Whether the app's `web` routes keep PHP's session. A visitor has one session: where the PHP
    /// app answers some of the pages, asks for the login or reads a key, both sides use PHP's. A
    /// call of a package and a forwarded route without a session leave the app its own.
    ///
    /// A tenant counts: PHP may keep each tenant's sessions apart, and the app's own wouldn't be.
    pub fn shares_session(&self) -> bool {
        self.forward.iter().any(|f| f.session)
            || self.tenant
            || self.queue_tenant
            || !self.guards.is_empty()
            || self.session_writes
            || self.end_tenant
            || self.php_session
    }
}

/// One `http_forward` prefix: every path at or below it goes to the PHP app whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForwardPrefix {
    /// `/admin`: a leading `/`, no trailing one, whole segments.
    pub prefix: String,
    /// The packages whose routes are under it.
    pub packages: Vec<String>,
    /// How many PHP routes it carries.
    pub routes: usize,
    /// A route under it starts a session, or php-facts doesn't say.
    pub session: bool,
}

/// A local disk Laravel serves (`'serve' => true`): `GET {uri}/{path}` (`ServeFile`) and
/// `PUT {uri}/{path}` (`ReceiveFile`), answered the way PHP answers them (see `disks`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServedDisk {
    pub name: String,
    /// The root, relative to the app's base path (`storage/app/private`), or absolute.
    pub root: String,
    /// The URI the routes are under (`/storage`).
    pub mount: String,
    /// The PHP routes it stands for.
    pub routes: Vec<String>,
    /// `'visibility' => 'public'`: `ServeFile` needs no signature.
    pub public: bool,
    /// The app's Laravel reads `upload` from the input (JSON or form body, then the query), not
    /// only from the query string (it changed within Laravel 13).
    pub upload_from_input: bool,
    /// The app's Laravel reads `expires` from the raw query string when the cleaned query has
    /// none.
    pub expires_fallback: bool,
    /// The app's Laravel refuses a `signature` that isn't a string, where earlier releases cast it.
    pub signature_must_be_text: bool,
    /// The app's Laravel refuses an `expires` that isn't a string, where earlier releases compare
    /// it to the time.
    pub expires_must_be_text: bool,
    /// The app's Laravel takes one `expires` of digits alone, and refuses any other.
    pub expires_once: bool,
}

/// A `Route::redirect('/from', '/to', $status)` route: its handler answers as PHP's
/// `RedirectController::__invoke` does (see `templates/laravel-rust/redirect.rs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedirectRoute {
    /// The handler function in `handlers::route_redirects`.
    pub function: String,
    /// The PHP route (`GET|HEAD|POST|PUT|PATCH|DELETE|OPTIONS old/{id}`).
    pub route: String,
    /// The destination as the route file gives it.
    pub destination: String,
    pub status: u16,
    /// Where the route file registers it (`routes/web.php:12`).
    pub source: Option<String>,
}

/// The services of one PHP namespace, translated into a tree over PHP's value semantics
/// ([`crate::php_ir`]). It uses no Laravel API, so it is release-independent; a target prints it
/// over its runtime of PHP's values (the Rust target: `src/services/<module>.rs`, the
/// equivalence driver's arms in `src/services/mod.rs`, `php_rt` next to them).
#[derive(Debug, Clone)]
pub struct ServiceModule {
    /// `kitchen_recipes` (from `App\Kitchen\Recipes`).
    pub module: String,
    pub php_classes: Vec<String>,
    /// Its classes, interfaces and enums, by PHP name.
    pub items: Vec<crate::php_ir::ClassItem>,
    /// The container singletons the app's service providers fill (`cognate_booted()`), by PHP
    /// name.
    pub booted: Vec<crate::php_ir::Booted>,
    /// Each member's own coverage counts, by (PHP class, PHP member; `__construct` for the
    /// constructor): methods, methods translated in full, expressions, expressions translated.
    /// The class's service unit sums them; a target that leaves a member out leaves its
    /// translated counts out.
    pub member_counts: std::collections::BTreeMap<(String, String), (usize, usize, usize, usize)>,
}

/// A queued job: a `Queueable` struct with a `#[job]` `handle`.
#[derive(Debug, Clone)]
pub struct Job {
    pub name: String,
    pub module: String,
    pub php_class: String,
    pub source: String,
    /// (field, type), from the constructor's parameters.
    pub fields: Vec<(String, crate::body::Ty)>,
    /// PHP's `$tries`: `#[job(tries = ..)]`.
    pub tries: Option<i64>,
    /// PHP's `backoff()` (a method returning a literal list or number) or `$backoff`, in
    /// seconds: `#[job(backoff = [..])]`.
    pub backoff: Vec<i64>,
    /// `handle` reads `$this->attempts()`: it takes laravel-rust's `&Attempt`.
    pub attempt: bool,
    /// PHP's `$timeout` in seconds: `#[job(timeout = ..)]`.
    pub timeout: Option<i64>,
    /// PHP's `$maxExceptions`: `#[job(max_errors = ..)]`.
    pub max_exceptions: Option<i64>,
    /// PHP's `failed(Throwable $e)`: the exception's variable and the translated body
    /// (laravel-rust's `failed` hook).
    pub failed: Option<(String, Vec<crate::body::S>)>,
    /// `None`: not translated (`gaps` says why); `handle` fails.
    pub body: Option<Vec<crate::body::S>>,
    pub gaps: Vec<crate::report::Gap>,
    /// The paths of a translated `handle` that fail closed while it runs.
    pub runtime_gaps: Vec<crate::report::Gap>,
    /// What `handle` does, statement by statement (`late.rs`), and `failed`.
    pub parts: Vec<crate::late::Part>,
    pub failed_parts: Vec<crate::late::Part>,
    /// `SerializesModels` (which `Queueable` has): a model property travels as its key and is
    /// read again where the job runs.
    pub serializes_models: bool,
    /// stancl/tenancy's `QueueTenancyBootstrapper` (where the app registers it): the job carries
    /// the key of the tenant it was dispatched in (`tenant_id`) and runs in it.
    pub tenant: Option<String>,
}

/// A console command: a `#[command]` function.
#[derive(Debug, Clone)]
pub struct Command {
    pub function: String,
    pub module: String,
    pub php_class: String,
    pub source: String,
    /// `app:import`
    pub name: String,
    pub description: Option<String>,
    pub args: Vec<CommandArg>,
    pub body: Option<Vec<crate::body::S>>,
    pub gaps: Vec<crate::report::Gap>,
    /// The paths of a translated `handle` that fail closed while it runs.
    pub runtime_gaps: Vec<crate::report::Gap>,
}

#[derive(Debug, Clone)]
pub struct CommandArg {
    /// The PHP name (`$this->argument('file')`).
    pub php: String,
    pub name: String,
    pub kind: ArgKind,
    pub default: Option<String>,
    pub doc: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgKind {
    /// `{file}`
    Positional,
    /// `{file?}`
    OptionalPositional,
    /// `{--force}`
    Flag,
    /// `{--limit=}`
    Value,
    /// `{--mode=fast}`
    ValueWithDefault,
}

/// A policy: a `#[policy]` impl, one function per ability.
#[derive(Debug, Clone)]
pub struct Policy {
    pub name: String,
    pub module: String,
    pub php_class: String,
    pub source: String,
    pub methods: Vec<PolicyMethod>,
}

#[derive(Debug, Clone)]
pub struct PolicyMethod {
    pub name: String,
    pub php: String,
    pub line: u32,
    /// (argument, Rust type: `&User`).
    pub params: Vec<(String, String)>,
    /// `None`: not translated; the ability denies.
    pub body: Option<Vec<crate::body::S>>,
    /// The body runs a query: `async fn`.
    pub asynchronous: bool,
    pub gaps: Vec<crate::report::Gap>,
}

/// Laravel's health page, rendered as PHP renders it.
#[derive(Debug, Clone)]
pub struct Health {
    pub function: String,
    /// `{"status": "up"}` for a request that expects JSON, as Laravel 13's `HealthCheck`
    /// controller answers it. The closure earlier versions register always answers the page.
    pub json: bool,
    pub parts: Vec<HealthPart>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HealthPart {
    Text(String),
    /// `config('app.name')`, escaped.
    AppName,
    /// The milliseconds the response took (`LARAVEL_START` is defined when PHP serves over HTTP).
    ElapsedMs,
}

/// A generated handler that matches PHP's routes on one Laravel Rust route, in PHP's order.
#[derive(Debug, Clone)]
pub struct Dispatcher {
    pub function: String,
    pub uri: String,
    pub candidates: Vec<DispatchCandidate>,
    /// Some candidates answer fewer methods than the route: check the request's method.
    pub check_method: bool,
    /// Also registered without its optional wildcard (`/panel` for `/panel/{*view}`): the
    /// function `<function>_bare` answers it.
    pub bare_uri: Option<String>,
    /// The methods the other routes registered on its path take: PHP's `405` lists them with
    /// the candidates' (they match whatever path the pattern matches). Set where the dispatcher
    /// is also registered for the methods no route takes there (`routes.rs`, `add_miss_routes`).
    pub elsewhere: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct DispatchCandidate {
    /// `GET|HEAD livewire/js/{component}.js`
    pub php_route: String,
    pub methods: Vec<String>,
    /// (Laravel Rust parameter, anchored regex).
    pub checks: Vec<(String, String)>,
    /// The PHP parameters in URI order: (PHP name, Laravel Rust parameter, from a capture).
    pub params: Vec<(String, String, bool)>,
    /// The handler it runs.
    pub module: String,
    pub function: String,
    /// PHP parameters whose value is text of the pattern (a route of another pattern laid over
    /// this one, where this one has text and the route a parameter): (PHP name, value).
    pub constants: Vec<(String, String)>,
    /// The candidate answers 501 (not translated here) when it matches, for this reason: PHP
    /// would answer with a route the generated app can't run here.
    pub not_here: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Driver {
    #[default]
    Sqlite,
    Postgres,
    MySql,
}

// ---------------------------------------------------------------------------------------------
// Models
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Model {
    /// The PHP class, `App\Models\Post`.
    pub class: String,
    /// The Rust struct name, unique in the app.
    pub name: String,
    /// The file module under `src/models/`.
    pub module: String,
    pub table: String,
    /// The value PHP stores in `*_type` columns for this model (morph map alias or class name).
    pub morph_name: String,
    pub fields: Vec<Field>,
    pub relations: Vec<Relation>,
    /// Doc lines: soft deletes, tenancy, what was left out and why.
    pub notes: Vec<String>,
    /// The app's user model (config/auth.php), with a hashed `password`: it derives
    /// `Authenticatable` and the app registers the session guard with it.
    pub authenticatable: bool,
    /// The columns the model leaves out, which its JSON can't show: (column, why), in the
    /// table's order, then those php-facts reports and the schema hasn't got.
    pub left_out: Vec<(String, String)>,
    /// What PHP does on its writes beyond the values given (`model_writes.rs`).
    /// Boxed: the translation clones models into the frames of its recursion.
    pub writes: Box<crate::model_writes::Writes>,
    /// PHP soft-deletes it (`SoftDeletes`): each query leaves out the rows whose `deleted_at` is
    /// set, unless it asks for them. The generated queries have the condition themselves; a read
    /// that hasn't got it answers 501 (`body_soft.rs`).
    pub soft: bool,
    /// Its rows are in the application's own database, not in the current tenant's
    /// (`getConnectionName()` answers stancl/tenancy's central connection).
    pub central: bool,
    /// PHP reads and writes it on a connection of its own (`models::own_connection`; every central
    /// model has one). A read or a write that doesn't name that connection answers 501
    /// (`body_central.rs`).
    pub pinned: bool,
}

impl Model {
    /// The timestamp column a write of the model stamps in PHP that the model leaves out, with
    /// why: `updated_at` on every write, `created_at` too on an insert (Eloquent's
    /// `HasTimestamps::updateTimestamps()`). The generated write can't set it, so the row would
    /// keep what PHP replaces.
    pub fn stamp_left_out(&self, insert: bool) -> Option<(&str, &str)> {
        let columns: &[&str] = if insert {
            &["created_at", "updated_at"]
        } else {
            &["updated_at"]
        };
        columns
            .iter()
            .filter(|c| self.writes.stamps(c))
            .find_map(|c| {
                self.left_out
                    .iter()
                    .find(|(x, _)| x == c)
                    .map(|(x, why)| (x.as_str(), why.as_str()))
            })
    }

    /// A timestamp column a write of the model stamps in PHP that its table hasn't got: PHP's
    /// query fails there.
    pub fn stamp_missing(&self, insert: bool) -> Option<&'static str> {
        [insert.then_some("created_at"), Some("updated_at")]
            .into_iter()
            .flatten()
            .find(|c| {
                self.writes.stamps(c)
                    && !self.fields.iter().any(|f| f.name == *c)
                    && !self.left_out.iter().any(|(x, _)| x == c)
            })
    }

    /// Whether PHP stamps the timestamp `column` (`created_at`, `updated_at`) on a write of the
    /// model, and the model has it.
    pub fn stamps(&self, column: &str) -> bool {
        self.writes.stamps(column) && self.fields.iter().any(|f| f.name == column)
    }
}

#[derive(Debug, Clone)]
pub struct Field {
    /// The Rust field name.
    pub name: String,
    /// The column, when it differs from `name`.
    pub column: Option<String>,
    pub ty: FieldType,
    pub nullable: bool,
    /// The column has a database default (or is assigned by the database).
    pub has_default: bool,
    /// The key, when it isn't `id`.
    pub key: bool,
    /// Left out of JSON (PHP `$hidden`, or a type that must never be serialized).
    pub hidden: bool,
    pub doc: Option<String>,
    /// PHP's cast of the column, unnormalized (`array`, `json`, `encrypted:array`, a cast
    /// class's name, ...); `None` for a column without one. php-facts' (model:show's) for a
    /// column it lists; for one it didn't list, the one the model's provable cast set gives it
    /// (`models::cast_set`), which the field models exactly, as if model:show had confirmed it.
    pub cast: Option<String>,
    /// A time column (`Timestamp`, `DateTime`) PHP doesn't hold as a date the generated model
    /// can hold: no date cast, so the attribute is the text given or stored, or a cast status
    /// the generator can't establish. `None` for every other field, a time column with a
    /// `datetime` cast included.
    pub uncast_time: Option<UncastTime>,
    /// A column whose value PHP fetches differently by PHP minor version where the app's
    /// declared PHP range doesn't settle it as the generated model holds it (a PostgreSQL float
    /// column without a cast, [`crate::php_range::FLOAT8_FETCH`]): why, as a gap's evidence. A
    /// read of its value answers 501; writes, filters and null tests don't depend on it.
    pub version_read: Option<String>,
    /// A PostgreSQL `real` (float4) column, with a cast or without: PHP reads it through
    /// float4's text and binds a float written to it or compared with it as text
    /// ([`crate::models::REAL4_GAP`]). Its write, its value in a query and a read of it answer
    /// 501 on every PHP range, next to `version_read`'s gap where there is one; a null test
    /// doesn't depend on it.
    pub real4: bool,
    /// Rust defers a SQLite tinyint(1) storage-class check until the value is read.
    pub sqlite_tiny: bool,
    /// A MySQL FLOAT column, or a DECIMAL one with a float cast: Rust reads its text as PHP
    /// does and holds the number in a type of its own (`crate::php::MysqlFloat`).
    pub mysql_float: bool,
    /// A MySQL CHAR column, which gives its text back without the spaces it ends with.
    pub mysql_char: bool,
    /// The scale of a MySQL DECIMAL column with a float cast. PHP's model keeps the number it
    /// was given, the row the rounded one.
    pub scale: Option<u32>,
    /// A MySQL column that holds numbers with a fraction: the scale of a DECIMAL, -1 for a DOUBLE
    /// and -2 for a FLOAT (`body_number.rs`).
    pub number: Option<i32>,
    /// A `json` or `jsonb` column without a cast: PHP's attribute is the column's text. An array
    /// given to it is `json_encode()`d by an update and refused by an insert, which isn't
    /// generated.
    pub json_text: bool,
}

/// A time or `date` column without a date cast, or whose cast status is unknown
/// ([`Field::uncast_time`]). The generated model holds a `DbTime`, which writes and shows a
/// point in time: its value is never shown or computed with (PHP shows the text as stored), and
/// text is written only where the time table proves the bytes (the runtime's
/// `uncast_time_text`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UncastTime {
    /// The column's type as the migrated database reports it.
    pub sql_type: String,
    /// Why the generator can't tell whether PHP holds the column as a date (a cast other than
    /// `datetime`, one only the source declares, model:show reporting no attributes, a set
    /// mutator, the model's own `$dateFormat`): nothing is written to it either.
    pub unknown: Option<String>,
    /// The time table (php/tests/fixtures/time-writes.json) proves how PHP writes text to this
    /// column type on the app's driver: SQLite's `datetime`, PostgreSQL's
    /// `timestamp(0) without time zone`.
    pub proven: bool,
    /// The driver the column's type was read on (the generated code checks it at run time).
    pub driver: Driver,
    /// A SQL `date` column: PHP holds its text as well, and the time table has no rows for it,
    /// so nothing is written to it.
    pub date: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldType {
    I16,
    I32,
    I64,
    F32,
    F64,
    Decimal,
    Bool,
    Text,
    Uuid,
    Json,
    Timestamp,
    Date,
    Time,
    DateTime,
    Bytes,
    IpAddr,
    PasswordHash,
    /// The user model's `remember_token`.
    RememberToken,
    /// A generated Rust enum (from a PHP backed enum cast).
    Enum(String),
    /// The `*_type` column of a morph relation: the morph enum's name.
    MorphType(String),
}

#[derive(Debug, Clone)]
pub struct Relation {
    pub kind: RelationKind,
    pub field: String,
    /// The related Rust struct (for `MorphTo`, the morph enum).
    pub target: String,
    /// `BelongsTo<Option<T>>`, `HasOne<Option<T>>`, `MorphTo<Option<E>>`.
    pub optional: bool,
    /// Attribute arguments, in order: `foreign_key = "author_id"`, ...
    pub args: Vec<(String, String)>,
    /// `MorphMany`/`MorphOne`: the child's `morph_to` field (`Comment::commentable`).
    pub morph_field: Option<(String, String)>,
    /// The PHP relation method.
    pub php_name: String,
    /// The key columns PHP joins on, whatever the Rust conventions: for `BelongsTo` (this
    /// table's foreign key, the related table's owner key); for `HasOne`/`HasMany` (the related
    /// table's foreign key, this table's local key). Empty for the other kinds.
    pub keys: Option<(String, String)>,
    /// The order the definition gives (`->orderBy('position')`, `->latest()`): (column of the
    /// related table, descending). A query started from the relation (`$m->rel()->get()`, and a
    /// has-many read as a property) applies it; an eager load (`with()`) of an ordered relation
    /// is a gap, as laravel-rust loads relations unordered (v0.11).
    pub order: Vec<(String, bool)>,
    /// The app counts it somewhere (`withCount('posts')`): Laravel Go's model needs a field for it.
    pub counted: bool,
    /// A many-to-many relation's join table.
    pub pivot: Option<Pivot>,
}

/// The join table of a many-to-many relation, as PHP reads and writes it.
#[derive(Debug, Clone)]
pub struct Pivot {
    pub table: String,
    /// Its columns of this model's key and of the related one.
    pub own: String,
    pub related: String,
    /// The two models' key columns.
    pub own_key: String,
    pub related_key: String,
    /// What `withPivot()` and `withTimestamps()` read besides.
    pub columns: Vec<String>,
    /// The timestamp columns PHP writes.
    pub created: Option<String>,
    pub updated: Option<String>,
    /// `pivot`, or the name `as()` gives.
    pub accessor: String,
    /// Why what PHP reads or writes isn't known.
    pub unread: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelationKind {
    BelongsTo,
    HasOne,
    HasMany,
    BelongsToMany,
    MorphTo,
    MorphMany,
    MorphOne,
}

#[derive(Debug, Clone)]
pub struct EnumType {
    pub name: String,
    pub php_class: String,
    /// The module (under `src/models/`) that declares it.
    pub module: String,
    /// Variant name and the value PHP stores.
    pub variants: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct MorphEnum {
    pub name: String,
    pub module: String,
    /// Variant name and model struct.
    pub variants: Vec<(String, String)>,
}

// ---------------------------------------------------------------------------------------------
// The base migration

#[derive(Debug, Clone)]
pub struct MySqlMigration {
    pub statements: Vec<String>,
    pub settings: MySqlSettings,
    pub rule_values: RuleValues,
}

/// How `exists` and `unique` bind a number or a bool: `DatabasePresenceVerifier` gives it to the
/// query as it is before Laravel 12.73 and 13.43, and as its text since.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleValues {
    AsText,
    AsSent,
    /// php-facts records no version that says which.
    Unknown,
}

#[derive(Debug, Clone, Default)]
pub struct MySqlSettings {
    pub timezone: Option<LangSetting>,
    pub collation: Option<LangSetting>,
}
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct Migration {
    /// MySQL uses the same verified statements in both targets.
    pub mysql: Option<MySqlMigration>,
    pub tables: Vec<Table>,
    pub views: Vec<View>,
    /// Tables left out, with the reason.
    pub skipped: Vec<(String, String)>,
}

// ---------------------------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Section {
    /// `config/billing.php`
    pub file: String,
    /// The PHP config key prefix, `billing`.
    pub key: String,
    pub name: String,
    pub module: String,
    pub fields: Vec<SectionField>,
    /// Settings PHP writes as constants (`'module_key' => 'shop'`, `'levels' => [10, 20]`).
    pub constants: Vec<SectionConst>,
}

/// A constant setting: an associated constant of the section.
#[derive(Debug, Clone)]
pub struct SectionConst {
    /// `MODULE_KEY`
    pub name: String,
    /// `billing.module_key`
    pub php_key: String,
    pub value: ConstValue,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConstValue {
    Scalar(Literal),
    Null,
    /// A list of scalars of one kind (ints and floats together are floats, as PHP keeps them
    /// apart but a Rust slice can't).
    List(Vec<Literal>),
}

#[derive(Debug, Clone)]
pub struct SectionField {
    pub name: String,
    pub env: String,
    pub ty: SettingType,
    /// A default literal, already in the target-neutral form: a string, an integer, a float or
    /// a bool.
    pub default: Option<Literal>,
    pub separator: Option<String>,
    /// `billing.stripe.key`
    pub php_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingType {
    Text,
    OptText,
    Int,
    OptInt,
    Float,
    Bool,
    List,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Literal {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
}

// ---------------------------------------------------------------------------------------------
// Routes
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct Routes {
    pub web: Vec<Route>,
    pub api: Vec<Route>,
    /// Routes with neither group.
    pub plain: Vec<Route>,
    /// What PHP runs on every `web` route before the group's cookies, session and CSRF check (the
    /// app's global middleware, then what the group prepends): each one's `middleware` starts
    /// with these, and a target runs them at the start of its own `web` group.
    pub web_first: Vec<MiddlewareRef>,
    /// The API prefix when it isn't `/api` (`None` keeps Laravel Rust's default).
    pub api_prefix: Option<String>,
    /// The health route's path (`/up`), when Laravel Rust's own `.health(..)` serves it.
    pub health: Option<String>,
    /// Routes Laravel Rust can't register, with the reason (written as comments).
    pub unregistered: Vec<(Route, String)>,
}

impl Routes {
    /// The middleware a target registers on `r` itself.
    pub fn on_route<'r>(&self, r: &'r Route, web: bool) -> &'r [MiddlewareRef] {
        let first: &[MiddlewareRef] = if web { &self.web_first } else { &[] };
        r.middleware.strip_prefix(first).unwrap_or(&r.middleware)
    }
}

/// The Laravel Rust target's registration in PHP's order across patterns (`routes.rs`, "PHP's
/// order across patterns"): its route lists and dispatchers, which it renders in place of
/// [`App::routes`]'s and [`App::dispatchers`]. A target with a router of its own (Laravel Go)
/// keeps PHP's order its own way and reads the plain registration.
#[derive(Debug, Clone, Default)]
pub struct RustOrder {
    pub web: Vec<Route>,
    pub api: Vec<Route>,
    pub plain: Vec<Route>,
    pub dispatchers: Vec<Dispatcher>,
    /// The route units the Rust target answers with 501 (not translated here): (unit, reason).
    pub not_here: Vec<(String, String)>,
    /// [`App::flash_readers`] for this registration.
    pub flash_readers: Vec<FlashReader>,
    /// [`App::session_writers`] for this registration.
    pub session_writers: Vec<SessionWriter>,
    /// [`App::session_stops`] for this registration.
    pub session_stops: Vec<SessionWriter>,
    /// [`App::validates_first`] for this registration.
    pub validates_first: Vec<ValidatesFirst>,
}

/// A `web` route whose handler validates the request before it does anything else, behind
/// middleware that writes nothing: when its first validation refuses the request, nothing has been
/// written yet, and PHP can answer the same request instead (`flash.rs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatesFirst {
    pub methods: Vec<String>,
    pub uri: String,
    pub domain: Option<String>,
}

/// A `web` route the Rust app answers that may show what PHP flashed for the request (php-session-csrf,
/// fail closed: `flash.rs`): when the touch says PHP's flash was there (`flash_consumed`), it
/// answers `500` instead of a page without it. `why`: what keeps the generator from proving it
/// doesn't read the flash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlashReader {
    pub methods: Vec<String>,
    pub uri: String,
    pub domain: Option<String>,
    pub why: Vec<String>,
    /// The flash keys its page reads, when every reason is a read of one: the touch asks PHP for
    /// them (`session/touch` with `flash`) and the page shows them.
    pub keys: Option<Vec<String>>,
}

/// A `web` page (a route that answers `GET`) whose handler may leave something in PHP's session:
/// the touch holds the session, and it is saved once at the end. Every other method does so always.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionWriter {
    pub methods: Vec<String>,
    pub uri: String,
    pub domain: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Route {
    pub methods: Vec<String>,
    /// The Laravel Rust URI (leading `/`; the API prefix removed for `api` routes).
    pub uri: String,
    /// The PHP URI as `route:list` prints it.
    pub php_uri: String,
    pub domain: Option<String>,
    pub name: Option<String>,
    pub middleware: Vec<MiddlewareRef>,
    pub target: RouteTarget,
    /// What PHP runs, for comments: `App\Http\Controllers\X@show`, `Closure (routes/web.php:6)`.
    pub php_action: String,
    /// The route's position in PHP's router (php-facts' `order`), the order PHP tries routes in;
    /// a dispatcher has its first candidate's. `None` with php-facts files from before the
    /// router stage.
    pub order: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RouteTarget {
    /// A handler function: `module::function`.
    Handler { module: String, function: String },
    /// A generated dispatcher in `handlers::dispatch`.
    Dispatch { function: String },
}

#[derive(Debug, Clone, PartialEq)]
pub enum MiddlewareRef {
    Authenticate,
    /// `auth:sanctum`: the user of a personal access token.
    AuthenticateToken,
    RedirectIfAuthenticated,
    RequireVerifiedEmail,
    /// The same on a user of PHP's session (`SessionUser::verified`).
    RequireVerifiedUser,
    ValidateSignature,
    /// A generated middleware function: `module::function`.
    Stub(String),
}

/// A stand-in for a PHP middleware with no Laravel Rust counterpart: it answers 501.
#[derive(Debug, Clone)]
pub struct MiddlewareStub {
    pub module: String,
    pub function: String,
    pub php_class: String,
    /// Parameters PHP passes (`SetUpPanel:central`).
    pub parameters: Vec<String>,
    /// Why it isn't mapped: (a) / (b) / (c) with the evidence.
    pub reason: String,
    /// `handle()` translated in full: the middleware runs it instead of answering 501.
    pub body: Option<Vec<crate::body::S>>,
    /// `handle()`'s PHP source (`file:line`).
    pub source: Option<String>,
    /// What the translated body needs from the crate (the bridge's tenant, `sha2`).
    pub uses: crate::body::MiddlewareUses,
    /// A translated middleware's own parameters (`handle($request, $next, string $role)`), with
    /// their literal defaults: it becomes a struct that each route builds with its text
    /// (`Class:admin` → `Struct(&["admin"])`).
    pub params: Vec<(String, Option<String>)>,
}

#[derive(Debug, Clone)]
pub struct HandlerModule {
    pub module: String,
    /// The PHP class (or `Closure`), for the module doc.
    pub php_class: String,
    pub handlers: Vec<Handler>,
    /// Private helper methods translated alongside.
    pub helpers: Vec<Handler>,
}

#[derive(Debug, Clone)]
pub struct Handler {
    pub function: String,
    pub php: String,
    pub source: Option<String>,
    pub routes: Vec<String>,
    pub body: Body,
}

// ---------------------------------------------------------------------------------------------
// Validated inputs
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct InputModule {
    pub module: String,
    pub php_class: String,
    pub inputs: Vec<Input>,
}

#[derive(Debug, Clone)]
pub struct Input {
    pub name: String,
    pub php: String,
    pub source: String,
    pub fields: Vec<InputField>,
    pub auth: Authorization,
    /// Rules that weren't translated, for the doc comment.
    pub untranslated: Vec<String>,
    /// The call as PHP wrote it, which the generated validator runs.
    pub rules: PhpRules,
}

/// `$request->validate($rules, $messages, $attributes)` in PHP's order and spelling. The target's
/// runtime reads a rule's text as Laravel does, so that what it can't run is refused only for a
/// request PHP runs it for.
#[derive(Debug, Clone, Default)]
pub struct PhpRules {
    pub fields: Vec<PhpField>,
    /// The second argument: `field.rule` or `rule`, and its text.
    pub messages: Vec<(String, String)>,
    /// The third argument: a field and the name messages give it.
    pub attributes: Vec<(String, String)>,
    /// The values the call's `unique` rules leave out ([`PhpRule::Ignoring`]).
    pub ignored: Vec<crate::php::Expr>,
    /// Why no request can be validated here: an argument that isn't a literal array of text.
    pub unread: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PhpField {
    /// The rule key, dots and `*` included.
    pub key: String,
    pub rules: Vec<PhpRule>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhpRule {
    /// `max:3`.
    Text(String),
    /// `Rule::enum()`: the values of the enum's cases, `whole` when they are ints.
    Enum { values: Vec<String>, whole: bool },
    /// `unique:posts,slug` but for the row whose `column` holds [`PhpRules::ignored`]`[at]`; or
    /// `current_password`, whose hash is that value.
    Ignoring {
        rule: String,
        column: String,
        at: usize,
    },
    /// A rule object or a closure, by name.
    Unread(String),
}

#[derive(Debug, Clone)]
pub struct InputField {
    pub name: String,
    /// The request key, when it differs from `name`.
    pub key: Option<String>,
    pub ty: InputType,
    pub presence: Presence,
    pub rules: Vec<Rule>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputType {
    Text,
    Int,
    Float,
    Bool,
    List,
    File,
}

/// How a field may be missing or null.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    /// `required`: `T`.
    Required,
    /// `nullable`: may be missing or null: `Option<T>`.
    Nullable,
    /// Neither: may be missing, never null: `Sometimes<T>`.
    Sometimes,
    /// `required|nullable`: present, may be null.
    PresentNullable,
}

/// A validation rule, by meaning.
#[derive(Debug, Clone, PartialEq)]
pub enum Rule {
    Required,
    Present,
    Filled,
    Bail,
    MinLength(u64),
    MaxLength(u64),
    MinValue(f64),
    MaxValue(f64),
    Between(f64, f64),
    MinItems(u64),
    MaxItems(u64),
    MaxSizeKb(u64),
    OneOf(Vec<String>),
    NotOneOf(Vec<String>),
    Email,
    Url,
    Uuid,
    Ulid,
    Ip,
    Ipv4,
    Ipv6,
    Json,
    Alpha,
    AlphaNum,
    AlphaDash,
    Ascii,
    Lowercase,
    Uppercase,
    HexColor,
    MacAddress,
    Timezone,
    Date,
    DateFormat(String),
    Regex(String),
    NotRegex(String),
    Confirmed,
    Same(String),
    Different(String),
    Accepted,
    Declined,
    Digits(u64),
    DigitsBetween(u64, u64),
    StartsWith(Vec<String>),
    EndsWith(Vec<String>),
    Gt(String),
    Gte(String),
    Lt(String),
    Lte(String),
    After(String),
    AfterOrEqual(String),
    Before(String),
    BeforeOrEqual(String),
    AfterToday,
    TodayOrAfter,
    BeforeToday,
    TodayOrBefore,
    Distinct,
    Exists(String, String),
    Unique(String, String),
}

/// Who may submit an input. Never `anyone` by default: it comes from the route's middleware, from
/// the app's own form request, or it is a decision for a human.
#[derive(Debug, Clone, PartialEq)]
pub enum Authorization {
    Authenticated {
        derived_from: Vec<String>,
    },
    /// A policy check PHP makes in middleware (`can:update,post`). The `can:` middleware isn't wired
    /// to the generated policies yet, so the code denies until it is.
    Policy {
        derived_from: Vec<String>,
    },
    /// Couldn't be derived: the code denies, and the report lists the question.
    Undecided {
        routes: Vec<String>,
        hint: String,
    },
    /// Proved from the app's own middleware (`derive.rs`): the request gets through only when
    /// one of `middleware` let it through.
    Derived {
        middleware: Vec<String>,
        /// The proof, one line per middleware (`file:line`s).
        evidence: Vec<String>,
    },
    /// The app's form request answers: the body asks its `authorize()` before the rules run
    /// (`form_request.rs`), and Laravel lets every request through where the class has none.
    FormRequest {
        class: String,
        /// `authorize()`'s `file:line`; `None` when the class has none.
        authorize: Option<String>,
    },
    /// A human answered (`--decisions`), and the answer still holds for the code.
    Decided {
        /// The decision's id, by whom and when.
        id: String,
        by: String,
        at: String,
        /// `authenticated`, `anyone` or `middleware`.
        answer: String,
        /// For `middleware`: the classes one of which must have let the request through.
        middleware: Vec<String>,
    },
}

// ---------------------------------------------------------------------------------------------
// Localization
// ---------------------------------------------------------------------------------------------

/// The app's language lines and locale settings: `lang/` (or `resources/lang/`), Laravel's own
/// `lang/en/*.php` from `vendor/`, and `config('app.locale')` / `config('app.fallback_locale')`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Lang {
    /// `config('app.locale')`.
    pub locale: LangSetting,
    /// `config('app.fallback_locale')`.
    pub fallback: LangSetting,
    /// `lang/<locale>.json`, per locale (sorted), keys sorted; values are PHP strings.
    pub json: Vec<(String, Vec<(String, String)>)>,
    /// `lang/<locale>/<group>.php` merged over the lang paths, and package overrides.
    pub groups: Vec<LangGroup>,
}

/// What PHP's SQLite or PostgreSQL connection sets on each session that may change an answer
/// (config/database.php). The default is a connection that sets nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConnectionSettings {
    /// SQLite's `foreign_key_constraints`: off when the connection doesn't name it.
    pub foreign_keys: Toggle,
    /// PostgreSQL's `search_path`; `None` leaves the server's.
    pub search_path: Option<LangSetting>,
    /// PostgreSQL's `sslmode`, when it is one of [`SSL_MODES`] or a variable.
    pub sslmode: Option<LangSetting>,
    /// Whether PHP's PostgreSQL session keeps the server's time zone.
    pub server_zone: ServerZone,
    /// Variables a setting reads that the generated application supports only with some values.
    pub checks: Vec<EnvCheck>,
}

/// PHP's PostgreSQL connection sets no time zone of its own without `timezone`. The generated
/// application's session is in UTC, so it has to ask the server for its zone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ServerZone {
    #[default]
    Unused,
    Kept,
    /// Kept when this variable has no value.
    KeptWithout(String),
}

/// The modes that refuse a connection without TLS, the weakest first.
pub const SSL_MODES: [&str; 3] = ["require", "verify-ca", "verify-full"];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Toggle {
    pub env: Option<String>,
    pub default: bool,
}

/// `accepted` is in lower case; the variable may also have no value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvCheck {
    pub env: String,
    pub key: &'static str,
    pub accepted: &'static [&'static str],
}

impl EnvCheck {
    /// What the generated application says when it stops.
    pub fn refusal(&self) -> String {
        let only = match self.accepted.first() {
            Some(value) => format!("only as {value}"),
            None => "only without a value".to_owned(),
        };
        format!(
            "config/database.php reads the connection's {} from {}, which this application supports {only}",
            self.key, self.env
        )
    }
}

/// The journal mode of PHP's SQLite connection (`journal_mode` in config/database.php).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum JournalMode {
    /// PHP sets none: the file keeps the one it has.
    #[default]
    File,
    /// PHP sets it on each connection, unless neither the variable nor the default has a value.
    Set {
        env: Option<String>,
        default: Option<String>,
    },
    /// The generator can't read it.
    Unknown,
}

/// A locale setting: a constant, or an environment variable with its default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LangSetting {
    pub env: Option<String>,
    pub default: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LangGroup {
    /// `*` for the app's own groups, the package's namespace for `lang/vendor/<namespace>/`.
    pub namespace: String,
    pub group: String,
    pub locale: String,
    pub lines: Vec<(String, LangNode)>,
    /// The files it was merged from, for comments and the report.
    pub sources: Vec<String>,
}

/// A value in a language file.
#[derive(Debug, Clone, PartialEq)]
pub enum LangNode {
    Text(String),
    /// A non-string scalar: PHP's `(string)` of it and its JSON.
    Scalar {
        php: String,
        json: String,
    },
    Group(Vec<(String, LangNode)>),
}
