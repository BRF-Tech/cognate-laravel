//! The middleware the PHP app runs on a route without the route naming it: the global list, the
//! members of the route's groups, and what an alias stands for.
//!
//! `route:list` prints a group's name, never its members, and no global middleware. php-facts'
//! `laravel.http_middleware` has them (http-middleware.php: the HTTP kernel and the router of the
//! app booted as for a web request), whoever added them: `bootstrap/app.php`, an
//! `app/Http/Kernel.php`, a service provider or a package. [`HttpMiddleware::apply`] rewrites each
//! route's `middleware` with them, so everything after it treats a group's member as one the
//! route names: applied as PHP does, or a 501 stub. A middleware that isn't in the lists below is
//! never taken for harmless.
//!
//! What the generated app does differently and can't leave out is in [`PhpRoute::unapplied`]:
//! the route answers 501. With php-facts from before the field, that is every route.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use crate::facts::PhpRoute;

/// Global middleware that needs nothing from the generated app, and why. An app class that
/// extends one isn't it.
pub const GLOBAL_KNOWN: &[(&str, &str)] = &[
    (
        "Illuminate\\Http\\Middleware\\ValidatePathEncoding",
        "refuses only a path whose encoding is broken",
    ),
    (
        "Illuminate\\Foundation\\Http\\Middleware\\InvokeDeferredCallbacks",
        "runs what `defer()` queued, and a handler with `defer()` isn't translated",
    ),
    (
        "Illuminate\\Http\\Middleware\\TrustProxies",
        "refuses nothing: whose `X-Forwarded-*` headers count is one of the settings `http_settings` reads",
    ),
    (
        "Illuminate\\Http\\Middleware\\HandleCors",
        "the generated app has a CORS middleware of its own, with the settings `http_settings` reads",
    ),
    (
        "Illuminate\\Foundation\\Http\\Middleware\\PreventRequestsDuringMaintenance",
        "acts only while `php artisan down` holds, which is a state of the PHP deployment",
    ),
    (
        "Illuminate\\Http\\Middleware\\ValidatePostSize",
        "applies PHP's `post_max_size`; the generated app's server has a body limit of its own",
    ),
    (
        TRIM,
        "the generated app trims input where a handler reads it; `http_settings` refuses exceptions of the app's",
    ),
    (
        EMPTY_TO_NULL,
        "the generated app reads an empty input as null; `http_settings` refuses exceptions of the app's",
    ),
    (
        "Cognate\\Bridge\\Http\\ForwardedRequests",
        "Cognate's own: it acts only on a request the generated app forwards to PHP",
    ),
    (
        "Livewire\\Features\\SupportDisablingBackButtonCache\\DisableBackButtonCacheMiddleware",
        "adds headers only after a Livewire component ran, and a route with one is PHP's",
    ),
];

/// Global middleware of a package that never changes an answer, and what the generated app goes
/// without: it is left out, and the report says so. Each `handle()` was read in sentry-laravel
/// 3.8.2, 4.32.0 and 5.0.0-RC1: it returns `$next($request)` as it is on every path.
pub const GLOBAL_SKIPPED: &[(&str, &str)] = &[
    (
        "Sentry\\Laravel\\Http\\SetRequestMiddleware",
        "it keeps a copy of the request for Sentry's events",
    ),
    (
        "Sentry\\Laravel\\Http\\SetRequestIpMiddleware",
        "it adds the client's address to Sentry's events",
    ),
    (
        "Sentry\\Laravel\\Http\\FlushEventsMiddleware",
        "it sends Sentry's events after the answer",
    ),
    (
        "Sentry\\Laravel\\Tracing\\Middleware",
        "it times the request for Sentry's traces",
    ),
];

/// A package's global middleware whose source was read: [`HttpMiddleware::read_sources`] takes the
/// class for this one only while each of `files` in the app's `vendor/` is a version that was.
#[derive(Debug)]
pub struct ReadSource {
    pub class: &'static str,
    /// Its Composer package, and the versions that were read.
    package: &'static str,
    versions: &'static str,
    /// The generated app does what it does; the others are left out.
    pub applied: bool,
    /// What it does and what the generated app goes without, for the report.
    pub what: &'static str,
    /// The files that decide it, with the SHA-256 of each version read.
    files: &'static [(&'static str, &'static [&'static str])],
}

/// Filament's: it can change an answer of the `web` routes, which the generated app refuses
/// (`ir::App::filament_notifications`).
pub const FILAMENT_NOTIFICATIONS: &str =
    "Filament\\Notifications\\Http\\Middleware\\PublishNotifications";

/// Inertia's: the generated app applies it (`ir::App::inertia_redirects`).
pub const INERTIA_REDIRECTS: &str = "Inertia\\Middleware\\EnsureGetOnRedirect";

/// Every tagged version with the class was read, up to the last in `versions`. The ones before
/// have no such global middleware.
pub const GLOBAL_READ: &[ReadSource] = &[
    ReadSource {
        class: "Laravel\\Nightwatch\\Hooks\\GlobalMiddleware",
        package: "laravel/nightwatch",
        versions: "1.1.2 to 1.30.7",
        applied: false,
        // `handle()` returns `$next($request)` as it is on every path; `terminate()` runs after
        // the answer.
        what: "it times the request for Nightwatch and never changes an answer; what the generated app answers isn't monitored",
        files: &[(
            "vendor/laravel/nightwatch/src/Hooks/GlobalMiddleware.php",
            &[
                // 1.1.2, 1.3.0, 1.7.2, 1.8.4 and 1.20.0 on.
                "4e14fc0f8b9a636d368f5e04f8b61058bd4f59bdb405b596fba5b862db3b5347",
                "607860b46dd69180c7b0a264b414fafb750b37f7d3bcd7264d0db7441299d6ab",
                "3d4787bc890c0eb873934eea9592e6ac656bdb9a6116c84c010647272e835b40",
                "f531b86f19a55b2b03f5741577aa40fbfb10c5be349eb52ef08827950daa4918",
                "672eaeb1a7695a1a6ee1bf2cb86ee8819c96c94d361ff15662114988f3a4e070",
            ],
        )],
    },
    ReadSource {
        class: FILAMENT_NOTIFICATIONS,
        package: "filament/notifications",
        versions: "4.15.2 to 4.17.7 and 5.10.2 to 5.12.7",
        applied: false,
        // The package's provider also runs `InitializeNotificationMailbox` on every route
        // (`RouteMatched`), which `route:list` can't show: it writes the mailbox's name into the
        // session, and the next request PHP answers writes a missing one.
        what: "it adds the session's notifications to an answer to a Livewire request (`X-Livewire`) and changes no other; on a `web` route the generated app answers 501 to a request whose answer it may change",
        files: &[
            (
                "vendor/filament/notifications/src/Http/Middleware/PublishNotifications.php",
                &[
                    // 4.15.2 and 5.10.2, 4.15.3 on, 5.10.3 on.
                    "46c15ce457c6e69991cbe051b1189c2f3a6e97e705015fd0a171073007b09bcf",
                    "092ea7507967b58dd99d6704e39370a2bf2dd7e4821413f8a43042bd04a43a15",
                    "b5084714d4c81ad2858eea043cbcd403722e153e82a0aef4f1ba0f147d2ed45c",
                ],
            ),
            (
                "vendor/filament/notifications/src/Http/Middleware/InitializeNotificationMailbox.php",
                &["2ac3d71001f2c4ee3ac0eba500bb2d865157940ebfd9f10bb85540d215ae4810"],
            ),
            (
                "vendor/filament/notifications/src/NotificationMailbox.php",
                &[
                    // 4.15.2, 4.15.3, 4.16.0 and 4.16.1 on; 5.10.2, 5.10.3, 5.11.0 and 5.11.1 on.
                    "9dad1d17a6a59dfc39c4be2b6b64a23491ba935e435b6313e0bf2a84a5594e15",
                    "04dcd8a10411ccdd0d4a554979d19237dca41fe5ac0445d6890ffa0ebea2fcc5",
                    "15cabc02f07fd562d80a6b5af4140a91328279b427cb0f37891a4e4d42159d0c",
                    "c168f5b2486c8cae725e8c270c76ec1c9c7a43ea38ea0ac4d2b82ec5288de598",
                ],
            ),
        ],
    },
    ReadSource {
        class: INERTIA_REDIRECTS,
        package: "inertiajs/inertia-laravel",
        versions: "3.0.5 to 3.8.0",
        applied: true,
        what: "a 302 to an Inertia request (`X-Inertia`) that is a PUT, PATCH or DELETE is a 303",
        files: &[
            (
                "vendor/inertiajs/inertia-laravel/src/Middleware/EnsureGetOnRedirect.php",
                &["82144e83745b10ff2676b3e8ec2c1e33f35de56edd98b317afc330058a92ca34"],
            ),
            (
                "vendor/inertiajs/inertia-laravel/src/Support/Header.php",
                &[
                    // 3.0.5, then 3.2.0 on.
                    "f86602e899945c5eb0f743e2128c8ea36b12a1a8aa540ea250b85d1180d1b7cc",
                    "2e253f658bb43c050362717e45a3ca0bfb53e8ecacbb58b9fd4a0713a8270c55",
                ],
            ),
        ],
    },
    ReadSource {
        class: "Inertia\\Middleware\\EnsureDeferredCallbacksRun",
        package: "inertiajs/inertia-laravel",
        versions: "3.4.0 to 3.8.0",
        applied: false,
        // On a 409 that sends the client elsewhere it marks what `defer()` queued, so that
        // `InvokeDeferredCallbacks` runs it. Laravel 11 to 13 queue there from `defer()`,
        // `Cache::flexible()`, `Concurrency::defer()` and a deferred HTTP batch, and none of them
        // is translated, and from the `deferred` and `background` queue drivers, on which the
        // generated app answers 501 (`body::tx::unsent_driver`).
        what: "it lets what `defer()` queued run after a 409 redirect of Inertia's, and never changes an answer; a handler that queues with `defer()` isn't translated",
        files: &[
            (
                "vendor/inertiajs/inertia-laravel/src/Middleware/EnsureDeferredCallbacksRun.php",
                &["1f1d67d39a5884faeb3ab45a7474625527ec1d63348746b9232f339e3cc58c66"],
            ),
            (
                "vendor/inertiajs/inertia-laravel/src/Support/Header.php",
                &[
                    // 3.0.5, then 3.2.0 on.
                    "f86602e899945c5eb0f743e2128c8ea36b12a1a8aa540ea250b85d1180d1b7cc",
                    "2e253f658bb43c050362717e45a3ca0bfb53e8ecacbb58b9fd4a0713a8270c55",
                ],
            ),
        ],
    },
];

impl ReadSource {
    /// Why the app's copy isn't one of the versions that were read, and what can be done; `None`
    /// when it is.
    fn unread(&self, app_dir: &Path) -> Option<String> {
        let ReadSource {
            package, versions, ..
        } = self;
        for (file, read) in self.files {
            let Some(sha) = crate::decisions::file_sha256(app_dir, file) else {
                return Some(format!(
                    "`{package}` adds it, and what it does depends on the version, but `{file}` isn't in the app directory: run `composer install` there and generate again. Versions Cognate knows: {versions}"
                ));
            };
            if !read.contains(&sha.as_str()) {
                let installed =
                    installed(app_dir, package).map_or(String::new(), |v| format!(" {v}"));
                return Some(format!(
                    "`{package}`{installed} adds it, and Cognate doesn't know what this version does to an answer: `{file}` isn't as in the versions it knows ({versions}). Install one of those, take a Cognate release that knows this one, or let PHP answer the app's routes until then"
                ));
            }
        }
        None
    }
}

/// The version of `package` in the app's `vendor/`, as Composer recorded it.
pub(crate) fn installed(app_dir: &Path, package: &str) -> Option<String> {
    let text = std::fs::read_to_string(app_dir.join("vendor/composer/installed.json")).ok()?;
    let json: Value = serde_json::from_str(&text).ok()?;
    let packages = json["packages"].as_array().or_else(|| json.as_array())?;
    let entry = packages.iter().find(|p| p["name"] == package)?;
    entry["version"].as_str().map(str::to_owned)
}

pub(crate) const TRIM: &str = "Illuminate\\Foundation\\Http\\Middleware\\TrimStrings";
pub(crate) const EMPTY_TO_NULL: &str =
    "Illuminate\\Foundation\\Http\\Middleware\\ConvertEmptyStringsToNull";

/// Global middleware the generated app applies whether the PHP app runs it or not.
const GLOBAL_ALWAYS: &[&str] = &[TRIM, EMPTY_TO_NULL];

/// Members of the `web` group the generated app's `web` group runs as well, always.
pub(crate) const WEB_ALWAYS: &[&str] = &[
    "Illuminate\\Cookie\\Middleware\\EncryptCookies",
    "Illuminate\\Cookie\\Middleware\\AddQueuedCookiesToResponse",
    "Illuminate\\Session\\Middleware\\StartSession",
    "Illuminate\\View\\Middleware\\ShareErrorsFromSession",
];

/// Laravel's CSRF middleware under its three names; [`crate::csrf`] reads which one runs and how.
pub const CSRF: &[&str] = &[
    crate::csrf::PREVENT_REQUEST_FORGERY,
    "Illuminate\\Foundation\\Http\\Middleware\\ValidateCsrfToken",
    "Illuminate\\Foundation\\Http\\Middleware\\VerifyCsrfToken",
];

/// Ends a session whose password hash is no longer its user's.
pub(crate) const AUTHENTICATE_SESSION: &str =
    "Illuminate\\Session\\Middleware\\AuthenticateSession";

/// Route model binding: `routes::route_binds` reads from each route whether it runs.
const SUBSTITUTE_BINDINGS: &str = "Illuminate\\Routing\\Middleware\\SubstituteBindings";

/// The aliases the generator knows by name, and the class each must stand for.
const ALIASES: &[(&str, &str)] = &[
    ("auth", "Illuminate\\Auth\\Middleware\\Authenticate"),
    ("auth.session", AUTHENTICATE_SESSION),
    ("bindings", SUBSTITUTE_BINDINGS),
    ("can", "Illuminate\\Auth\\Middleware\\Authorize"),
    (
        "guest",
        "Illuminate\\Auth\\Middleware\\RedirectIfAuthenticated",
    ),
    (
        "signed",
        "Illuminate\\Routing\\Middleware\\ValidateSignature",
    ),
    (
        "throttle",
        "Illuminate\\Routing\\Middleware\\ThrottleRequests",
    ),
    (
        "verified",
        "Illuminate\\Auth\\Middleware\\EnsureEmailIsVerified",
    ),
];

/// Something about a route's middleware the generated app can't do as PHP does.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Unapplied {
    /// What the report calls it.
    pub name: String,
    pub why: String,
}

impl Unapplied {
    fn new(name: String, why: &str) -> Self {
        Unapplied {
            name,
            why: why.to_owned(),
        }
    }
}

/// php-facts' `laravel.http_middleware`.
#[derive(Debug, Clone, Default)]
pub struct HttpMiddleware {
    /// Every request's middleware, in the order PHP runs it.
    pub global: Vec<String>,
    groups: BTreeMap<String, Vec<String>>,
    aliases: BTreeMap<String, String>,
    /// How the app configures them, as php-facts has it ([`crate::http_settings`]); null with
    /// php-facts from before the field.
    pub settings: Value,
    /// The global middleware [`Self::read_sources`] knows, in PHP's order.
    pub read: Vec<&'static ReadSource>,
    /// The ones it doesn't, with the reason.
    unread: BTreeMap<String, String>,
}

/// Whether a route runs a middleware one of its groups holds or it names.
enum Runs {
    Yes,
    /// The route leaves it out (`withoutMiddleware()`).
    No,
    /// The route leaves something out, and the router doesn't list this one.
    Unknown,
}

impl HttpMiddleware {
    /// `None` when the facts don't have the field, or not in the form php-facts writes.
    pub fn of(facts: &Value) -> Option<Self> {
        let v = facts["laravel"].get("http_middleware")?;
        let groups = map(&v["groups"], list)?;
        let aliases = map(&v["aliases"], |c| c.as_str().map(class))?;
        Some(HttpMiddleware {
            global: list(&v["global"])?,
            groups,
            aliases,
            settings: v["settings"].clone(),
            read: Vec::new(),
            unread: BTreeMap::new(),
        })
    }

    /// Looks up the app's [`GLOBAL_READ`] middleware in its `vendor/`. Without the files, or with
    /// others than were read, the class stays one the generated app answers 501 for.
    pub fn read_sources(mut self, app_dir: &Path) -> Self {
        for m in &self.global {
            let Some(source) = GLOBAL_READ.iter().find(|s| s.class == m) else {
                continue;
            };
            match source.unread(app_dir) {
                None => self.read.push(source),
                Some(why) => {
                    self.unread.insert(m.clone(), why);
                }
            }
        }
        self
    }

    /// Why the global [`GLOBAL_READ`] middleware `class` isn't one that was read.
    pub fn unread(&self, class: &str) -> Option<&str> {
        self.unread.get(class).map(String::as_str)
    }

    /// Whether the app runs the [`GLOBAL_READ`] middleware `class` in a version that was read.
    pub fn reads(&self, class: &str) -> bool {
        self.read.iter().any(|s| s.class == class)
    }

    /// The global middleware the generated app must run or answer 501 for, in PHP's order.
    pub fn global_own(&self) -> Vec<String> {
        self.global
            .iter()
            .filter(|m| {
                let mut known = GLOBAL_KNOWN.iter().chain(GLOBAL_SKIPPED);
                !known.any(|(known, _)| known == m) && !self.reads(m)
            })
            .cloned()
            .collect()
    }

    /// The app's [`GLOBAL_SKIPPED`] middleware.
    pub fn global_skipped(&self) -> impl Iterator<Item = &(&'static str, &'static str)> {
        GLOBAL_SKIPPED
            .iter()
            .filter(|(m, _)| self.global.iter().any(|g| g == m))
    }

    /// Whether the `web` group runs Laravel's `AuthenticateSession`.
    pub fn web_authenticates_sessions(&self) -> bool {
        self.group("web")
            .unwrap_or_default()
            .iter()
            .any(|m| m == AUTHENTICATE_SESSION)
    }

    /// Whether the `web` group runs the CSRF middleware `class` and no other, or none for `None`:
    /// what [`crate::csrf`] read from the app's code is what the booted app holds.
    pub fn web_runs_csrf(&self, class: Option<&str>) -> bool {
        let members = self.group("web").unwrap_or_default();
        let laravels = members.iter().any(|m| CSRF.contains(&m.as_str()));
        match class {
            None => !laravels,
            Some(c) if CSRF.contains(&c) => laravels,
            Some(c) => !laravels && members.iter().any(|m| m == c),
        }
    }

    /// Rewrites `routes`' middleware with what each route runs without naming it.
    pub fn apply(http: Option<&Self>, routes: &mut [PhpRoute]) {
        for r in routes {
            match http {
                Some(http) => http.apply_to(r),
                None => r.unapplied.push(Unapplied::new(
                    "unknown HTTP middleware".to_owned(),
                    "these php-facts don't record the app's HTTP middleware (`laravel.http_middleware`), so the route may run one the generated app leaves out: run php-facts again",
                )),
            }
        }
    }

    fn apply_to(&self, r: &mut PhpRoute) {
        let mut unapplied: Vec<Unapplied> = GLOBAL_ALWAYS
            .iter()
            .filter(|m| !self.global.iter().any(|g| g == *m))
            .map(|m| {
                Unapplied::new(
                    format!("no global {}", base(m)),
                    "the PHP app took it out of the global middleware, and the generated app can't: a handler would read other input",
                )
            })
            .collect();
        let excluded: Vec<String> = r
            .excluded_middleware
            .iter()
            .flatten()
            .flat_map(|m| self.resolve(m))
            .collect();
        let mut out: Vec<String> = Vec::new();
        for name in &r.middleware {
            let Some(members) = self.group(name) else {
                let class = self.class_of(name);
                let known = ALIASES.iter().find(|(alias, _)| *alias == base_name(name));
                // An alias the generator knows by name that stands for another class here, and any
                // alias of an app class, which is translated as if the route named the class.
                let shown = match known {
                    Some((_, laravel)) if base_name(&class) != *laravel => class.clone(),
                    None if is_app_class(&class) => class.clone(),
                    _ => name.clone(),
                };
                self.take(r, &excluded, &class, shown, &mut out, &mut unapplied);
                continue;
            };
            out.push(name.clone());
            let web = name == "web";
            if !web && name != "api" {
                // Another group has no counterpart: its name is a stub.
                continue;
            }
            for m in &members {
                let known = m == SUBSTITUTE_BINDINGS
                    || (web && (WEB_ALWAYS.contains(&m.as_str()) || CSRF.contains(&m.as_str())));
                if !known && !members_named(&r.middleware, self, m) {
                    self.take(r, &excluded, m, m.clone(), &mut out, &mut unapplied);
                }
            }
            for m in WEB_ALWAYS.iter().filter(|_| web) {
                let runs =
                    members.iter().any(|x| x == m) && matches!(runs(r, &excluded, m), Runs::Yes);
                if !runs {
                    unapplied.push(Unapplied::new(
                        format!("web without {}", base(m)),
                        "the PHP app doesn't run it on this route, and the generated app's `web` group can't leave it out",
                    ));
                }
            }
        }
        // The session middleware outside the `web` group: the generated app has all of the
        // group's or none.
        let is = |list: &[&str]| out.iter().any(|m| list.contains(&m.as_str()));
        let named = is(WEB_ALWAYS) || is(CSRF);
        let all = WEB_ALWAYS.iter().all(|m| is(&[*m])) && is(CSRF);
        if !out.iter().any(|m| m == "web") && named && !all {
            unapplied.push(Unapplied::new(
                "part of the web group".to_owned(),
                "the route runs some of the `web` group's middleware without the others, and the generated app has them only together",
            ));
        }
        self.sort(r, &mut out, &mut unapplied);
        r.middleware = out;
        unapplied.append(&mut r.unapplied);
        r.unapplied = unapplied;
    }

    /// Adds the middleware `class`, `shown` in the report, unless the route leaves it out.
    fn take(
        &self,
        r: &PhpRoute,
        excluded: &[String],
        class: &str,
        shown: String,
        out: &mut Vec<String>,
        unapplied: &mut Vec<Unapplied>,
    ) {
        match runs(r, excluded, class) {
            Runs::Yes if out.contains(&shown) => {}
            Runs::Yes => out.push(shown),
            Runs::No => {}
            Runs::Unknown => unapplied.push(Unapplied::new(
                format!("{shown} or not"),
                "the route leaves middleware out, and php-facts' resolved list doesn't say whether this one runs",
            )),
        }
    }

    /// Puts the middleware in the order the router runs it: Laravel sorts a route's middleware
    /// by its priority list (`SortedMiddleware`), so `['App\X', 'auth']` runs `auth` first.
    fn sort(&self, r: &PhpRoute, out: &mut [String], unapplied: &mut Vec<Unapplied>) {
        let Some(order) = &r.middleware_expanded else {
            return;
        };
        let place = |m: &String| {
            if self.groups.contains_key(m) {
                return Some(0);
            }
            let class = self.class_of(m);
            order.iter().position(|x| same(x, &class)).map(|i| i + 1)
        };
        if out.iter().any(|m| place(m).is_none()) {
            if out.iter().filter(|m| place(m) != Some(0)).count() > 1 {
                unapplied.push(Unapplied::new(
                    "middleware in an unknown order".to_owned(),
                    "php-facts' resolved list lacks one of the route's middleware, so the order PHP runs them in isn't known",
                ));
            }
            return;
        }
        out.sort_by_key(place);
    }

    /// The middleware of the web route `r` that PHP runs before the `web` group's own (cookies,
    /// session, CSRF; `csrf` is the app's CSRF class), and the ones it runs between those.
    ///
    /// A group's or the app's `prepend` puts them there, and the router's priority list leaves an
    /// app middleware where it is. Facts without the resolved list give the registered order.
    pub fn around_web(&self, r: &PhpRoute, csrf: Option<&str>) -> (Vec<String>, Vec<String>) {
        let order: Vec<String> = match &r.middleware_expanded {
            Some(list) => list.iter().map(|m| class(m)).collect(),
            None => r.middleware.iter().flat_map(|m| self.resolve(m)).collect(),
        };
        let theirs =
            |m: &str| WEB_ALWAYS.contains(&m) || CSRF.contains(&m) || csrf.is_some_and(|c| c == m);
        let (Some(first), Some(last)) = (
            order.iter().position(|m| theirs(m)),
            order.iter().rposition(|m| theirs(m)),
        ) else {
            return Default::default();
        };
        let (mut before, mut inside) = (Vec::new(), Vec::new());
        for m in &r.middleware {
            let class = self.class_of(m);
            if self.groups.contains_key(m) || theirs(&class) || class == SUBSTITUTE_BINDINGS {
                continue;
            }
            match order.iter().position(|x| *x == class) {
                Some(at) if at < first => before.push(m.clone()),
                Some(at) if at < last => inside.push(m.clone()),
                _ => {}
            }
        }
        (before, inside)
    }

    /// The middleware of `r` that PHP runs after `SubstituteBindings`, so not for a request whose
    /// model is missing.
    pub fn after_bindings<'r>(&self, r: &'r PhpRoute) -> Vec<&'r String> {
        let order: Vec<String> = r
            .middleware_expanded
            .iter()
            .flatten()
            .map(|m| class(m))
            .collect();
        let at = |class: &str| order.iter().position(|m| m == class);
        let Some(bound) = at(SUBSTITUTE_BINDINGS) else {
            return Vec::new();
        };
        r.middleware
            .iter()
            .filter(|m| at(&self.class_of(m)).is_some_and(|i| i > bound))
            .collect()
    }

    /// Whether PHP runs the global middleware `m` before one that trims the request's input.
    pub fn before_trim(&self, m: &str) -> bool {
        let at = |m: &str| self.global.iter().position(|g| g == m);
        let trims = GLOBAL_ALWAYS.iter().filter_map(|t| at(t)).max();
        matches!((at(m), trims), (Some(own), Some(trims)) if own < trims)
    }

    /// The classes a middleware name stands for: a group's members, or one.
    fn resolve(&self, name: &str) -> Vec<String> {
        self.group(name)
            .unwrap_or_else(|| vec![self.class_of(name)])
    }

    /// The members of the group `name`, groups inside it resolved, as
    /// `MiddlewareNameResolver::parseMiddlewareGroup` does; `None` when it isn't a group.
    fn group(&self, name: &str) -> Option<Vec<String>> {
        fn walk(
            http: &HttpMiddleware,
            name: &str,
            within: &mut Vec<String>,
            out: &mut Vec<String>,
        ) {
            for m in http.groups.get(name).into_iter().flatten() {
                if http.groups.contains_key(m) {
                    // A group inside itself: PHP throws.
                    if !within.contains(m) {
                        within.push(m.clone());
                        walk(http, m, within, out);
                        within.pop();
                    }
                } else {
                    out.push(http.class_of(m));
                }
            }
        }
        self.groups.get(name)?;
        let mut out = Vec::new();
        walk(self, name, &mut vec![name.to_owned()], &mut out);
        Some(out)
    }

    /// The class one name stands for, its parameters kept: `throttle:api` is
    /// `Illuminate\Routing\Middleware\ThrottleRequests:api`.
    fn class_of(&self, name: &str) -> String {
        let name = name.trim_start_matches('\\');
        let (alias, parameters) = match name.split_once(':') {
            Some((alias, p)) => (alias, format!(":{p}")),
            None => (name, String::new()),
        };
        let class = self.aliases.get(alias).map_or(alias, String::as_str);
        format!("{class}{parameters}")
    }
}

/// Whether the route names the group member `class` itself: the router runs it once.
fn members_named(names: &[String], http: &HttpMiddleware, class: &str) -> bool {
    names
        .iter()
        .any(|n| !http.groups.contains_key(n) && http.class_of(n) == class)
}

/// Whether `r`, which leaves `excluded` out, runs `class`. The router takes a subclass of an
/// excluded class out as well, which only its resolved list shows.
fn runs(r: &PhpRoute, excluded: &[String], class: &str) -> Runs {
    if excluded.iter().any(|x| x == class) {
        return Runs::No;
    }
    match &r.middleware_expanded {
        Some(list) if !excluded.is_empty() && !list.iter().any(|x| same(x, class)) => Runs::Unknown,
        _ => Runs::Yes,
    }
}

fn same(listed: &str, class: &str) -> bool {
    listed.trim_start_matches('\\') == class
}

fn is_app_class(m: &str) -> bool {
    m.starts_with("App\\") || m.starts_with("Modules\\")
}

fn base_name(m: &str) -> &str {
    m.split(':').next().unwrap_or(m)
}

fn base(class: &str) -> &str {
    class.rsplit('\\').next().unwrap_or(class)
}

fn class(name: &str) -> String {
    name.trim_start_matches('\\').to_owned()
}

fn list(v: &Value) -> Option<Vec<String>> {
    v.as_array()?
        .iter()
        .map(|m| m.as_str().map(class))
        .collect()
}

fn map<T>(v: &Value, of: impl Fn(&Value) -> Option<T>) -> Option<BTreeMap<String, T>> {
    v.as_object()?
        .iter()
        .map(|(k, v)| Some((k.clone(), of(v)?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ENCRYPT: &str = "Illuminate\\Cookie\\Middleware\\EncryptCookies";
    const SESSION: &str = "Illuminate\\Session\\Middleware\\StartSession";
    const AUTH: &str = "Illuminate\\Auth\\Middleware\\Authenticate";

    /// A default app's, with `change`.
    fn http(change: impl FnOnce(&mut Value)) -> HttpMiddleware {
        let mut web: Vec<&str> = WEB_ALWAYS.to_vec();
        web.extend([CSRF[0], SUBSTITUTE_BINDINGS]);
        let mut v = json!({
            "global": [TRIM, EMPTY_TO_NULL],
            "groups": { "web": web, "api": [SUBSTITUTE_BINDINGS] },
            "aliases": { "auth": AUTH },
        });
        change(&mut v);
        HttpMiddleware::of(&json!({ "laravel": { "http_middleware": v } })).expect("read")
    }

    /// What a route naming `names` and leaving `out` out runs, and what isn't applied.
    fn run(
        http: &HttpMiddleware,
        names: &[&str],
        out: &[&str],
        resolved: Option<&[&str]>,
    ) -> (Vec<String>, Vec<String>) {
        let facts = json!({ "laravel": { "routes": [{
            "method": "GET", "uri": "a", "middleware": names,
            "excluded_middleware": out, "middleware_expanded": resolved,
        }] } });
        let mut routes = crate::facts::routes_of(&facts);
        routes[0].unapplied.clear();
        HttpMiddleware::apply(Some(http), &mut routes);
        let r = routes.remove(0);
        let unapplied = r.unapplied.into_iter().map(|u| u.name).collect();
        (r.middleware, unapplied)
    }

    #[test]
    fn a_default_app_adds_nothing() {
        let http = http(|_| ());
        assert!(http.global_own().is_empty());
        for names in [&["web"][..], &["api"], &["web", "auth"], &[]] {
            let (runs, unapplied) = run(&http, names, &[], None);
            assert_eq!(runs, names);
            assert!(unapplied.is_empty(), "{unapplied:?}");
        }
    }

    #[test]
    fn a_subclass_is_not_the_framework_class() {
        let own = "App\\Http\\Middleware\\EncryptCookies";
        let http = http(|v| {
            v["groups"]["web"][0] = own.into();
            v["global"][0] = "App\\Http\\Middleware\\TrimStrings".into();
        });
        assert_eq!(http.global_own(), ["App\\Http\\Middleware\\TrimStrings"]);
        let (runs, unapplied) = run(&http, &["web"], &[], None);
        assert_eq!(runs, ["web", own]);
        assert_eq!(
            unapplied,
            ["no global TrimStrings", "web without EncryptCookies"]
        );
    }

    #[test]
    fn the_session_middleware_comes_all_together_or_not_at_all() {
        let (_, unapplied) = run(&http(|_| ()), &["web"], &[SESSION], None);
        assert_eq!(unapplied, ["web without StartSession"]);
        let stateful = http(|v| v["groups"]["api"] = json!([ENCRYPT, SESSION]));
        let (_, unapplied) = run(&stateful, &["api"], &[], None);
        assert_eq!(unapplied, ["part of the web group"]);
    }

    #[test]
    fn what_a_route_leaves_out_follows_the_resolved_list() {
        let http = http(|v| v["groups"]["api"] = json!(["auth", "Acme\\Gate"]));
        let gate = "Acme\\Gate".to_owned();
        let (runs, unapplied) = run(&http, &["api"], &["auth"], Some(&["Acme\\Gate"]));
        assert_eq!((runs, unapplied.len()), (vec!["api".to_owned(), gate], 0));
        // `Acme\Gate` may extend what the route leaves out: the router then leaves it out too.
        let (runs, unapplied) = run(&http, &["api"], &["Acme\\Base"], Some(&[AUTH]));
        assert_eq!(runs, ["api", AUTH]);
        assert_eq!(unapplied, ["Acme\\Gate or not"]);
    }

    #[test]
    fn an_alias_of_an_app_class_is_the_class() {
        let role = "App\\Http\\Middleware\\EnsureRole";
        let http = http(|v| {
            v["aliases"]["role"] = role.into();
            v["aliases"]["permission"] = "Acme\\Permission".into();
        });
        let (runs, _) = run(
            &http,
            &["api", "role:manager", "permission:edit"],
            &[],
            None,
        );
        assert_eq!(runs, ["api", &format!("{role}:manager"), "permission:edit"]);
    }

    #[test]
    fn a_middleware_before_or_inside_the_web_group_is_found() {
        let own = ["App\\First", "App\\Between", "App\\Last"];
        let http = http(|v| {
            let web = v["groups"]["web"].as_array_mut().unwrap();
            web.push(own[2].into());
            web.insert(4, own[1].into());
            web.insert(0, own[0].into());
        });
        let route = |expanded: Option<Vec<String>>| {
            let facts = json!({ "laravel": { "routes": [{
                "method": "GET", "uri": "a", "middleware": ["web"], "middleware_expanded": expanded,
            }] } });
            let mut routes = crate::facts::routes_of(&facts);
            HttpMiddleware::apply(Some(&http), &mut routes);
            http.around_web(&routes[0], Some(CSRF[0]))
        };
        let found = (vec![own[0].to_owned()], vec![own[1].to_owned()]);
        assert_eq!(route(None), found);
        assert_eq!(route(http.group("web")), found);
        // The priority list moved the session middleware before it.
        let mut sorted = http.group("web").unwrap();
        sorted.rotate_left(1);
        assert_eq!(route(Some(sorted)).0, Vec::<String>::new());
    }

    #[test]
    fn a_global_middleware_before_the_trimming_is_found() {
        let http = http(|v| {
            v["global"] = json!(["App\\A", TRIM, "App\\B", EMPTY_TO_NULL, "App\\C"]);
        });
        let before = ["App\\A", "App\\B", "App\\C"].map(|m| http.before_trim(m));
        assert_eq!(before, [true, true, false]);
    }

    #[test]
    fn the_csrf_middleware_must_be_the_one_the_code_configures() {
        let web = http(|_| ());
        assert!(web.web_runs_csrf(Some(CSRF[0])));
        assert!(!web.web_runs_csrf(None));
        assert!(!web.web_runs_csrf(Some("App\\Csrf")));
        let own = http(|v| v["groups"]["web"][4] = "App\\Csrf".into());
        assert!(own.web_runs_csrf(Some("App\\Csrf")));
        assert!(!own.web_runs_csrf(Some(CSRF[0])));
    }

    #[test]
    fn facts_of_another_form_are_not_read() {
        let of = |v: Value| HttpMiddleware::of(&json!({ "laravel": { "http_middleware": v } }));
        assert!(HttpMiddleware::of(&json!({ "laravel": {} })).is_none());
        assert!(of(json!({ "global": [], "groups": {} })).is_none());
        assert!(of(json!({ "global": [1], "groups": {}, "aliases": {} })).is_none());
        assert!(of(json!({ "global": [], "groups": {}, "aliases": {} })).is_some());
    }
}
