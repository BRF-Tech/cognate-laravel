//! How the app configures the HTTP middleware the generated app has a counterpart for: CORS, the
//! trusted proxies, what input isn't trimmed, which cookies aren't encrypted, what a signature
//! leaves out, and where a guest and a logged-in user are sent.
//!
//! The values are php-facts' `laravel.http_middleware.settings` (http-middleware.php), read from
//! the booted app, so whoever set them counts: `bootstrap/app.php`, a config file, a service
//! provider or a package. Each one is applied as PHP does, or the routes it reaches answer 501 and
//! the report names it ([`crate::http_middleware::Unapplied`]).
//!
//! CORS and the proxies hold values of a deployment, and php-facts read them on another machine.
//! They are taken only when the app's code gives the same value literally and on every start: one
//! that comes from `env()`, is computed or is set under a condition is a 501
//! ([`crate::middleware_calls`]). The same goes for a call that may set one of the others and
//! didn't where php-facts ran, and for one that adds or takes out a middleware.

use std::net::IpAddr;

use serde_json::{Map, Value, json};

use crate::facts::{Facts, PhpRoute};
use crate::http_middleware::{TRIM, Unapplied};
use crate::ir::{Cors, CorsSettings, HttpSettings};
use crate::middleware_calls::{BOOTSTRAP, Call, Calls, Setting, header_bits, may_leave};
use crate::php::{Expr, Stmt};

const HANDLE_CORS: &str = "Illuminate\\Http\\Middleware\\HandleCors";
const TRUST_PROXIES: &str = "Illuminate\\Http\\Middleware\\TrustProxies";
const TRUST_HOSTS: &str = "Illuminate\\Http\\Middleware\\TrustHosts";
const CORS_FILE: &str = "config/cors.php";
const PROXIES_FILE: &str = "config/trustedproxy.php";

/// The routes a setting reaches.
enum Reach {
    All,
    /// Those a CORS path pattern may match.
    Paths(Vec<String>),
    Web,
    /// Those in a group.
    Group(String),
    /// Those that run a middleware: its alias and its class.
    Runs(&'static str, &'static str),
}

const AUTH: Reach = Reach::Runs("auth", "Illuminate\\Auth\\Middleware\\Authenticate");
const GUEST: Reach = Reach::Runs(
    "guest",
    "Illuminate\\Auth\\Middleware\\RedirectIfAuthenticated",
);
const SIGNED: Reach = Reach::Runs(
    "signed",
    "Illuminate\\Routing\\Middleware\\ValidateSignature",
);

impl Reach {
    fn covers(&self, r: &PhpRoute) -> bool {
        match self {
            Reach::All => true,
            Reach::Paths(patterns) => patterns.iter().any(|p| may_match(p, &r.uri)),
            Reach::Web => r
                .middleware
                .iter()
                .any(|m| m == "web" || crate::http_middleware::WEB_ALWAYS.contains(&m.as_str())),
            Reach::Group(name) => r.middleware.contains(name),
            Reach::Runs(alias, class) => r.middleware.iter().any(|m| {
                let name = m.split(':').next().unwrap_or(m);
                name == *alias || name == *class
            }),
        }
    }
}

type Refused = Vec<(Reach, Unapplied)>;

/// Reads the settings, and marks the routes one of them reaches that can't be applied. With
/// php-facts from before `laravel.http_middleware` every route is a 501 already.
pub fn apply(facts: &mut Facts) {
    let Some(http) = facts.http_middleware.clone() else {
        return;
    };
    let mut refused = Vec::new();
    let mut settings = read(facts, &http.global, &http.settings, &mut refused);
    // The generated app answers CORS and reads its proxies before any middleware of the app's own.
    let own = http.global_own();
    let first = |class: &str| {
        let mut before = http.global.iter().take_while(|m| *m != class);
        before.find(|m| own.contains(m)).cloned()
    };
    if let Some(cors) = settings.cors.settings()
        && let Some(name) = first(HANDLE_CORS)
    {
        let why = format!(
            "PHP runs `{name}` before HandleCors, so an answer of its own has no CORS headers and a preflight request reaches it; the generated app runs CORS first"
        );
        settings.cors = Cors::Unknown {
            paths: cors.paths.clone(),
            why: why.clone(),
        };
        refused.push((
            Reach::Paths(cors.paths),
            Unapplied {
                name: "middleware before CORS".to_owned(),
                why,
            },
        ));
    }
    if !settings.proxies.is_empty()
        && let Some(name) = first(TRUST_PROXIES)
    {
        refused.push((
            Reach::All,
            Unapplied {
                name: "middleware before the trusted proxies".to_owned(),
                why: format!(
                    "PHP runs `{name}` before TrustProxies, so it sees the proxy's address, host and scheme; in the generated app it would see the client's"
                ),
            },
        ));
    }
    match crate::dont_flash::read(facts) {
        Ok(names) => settings.dont_flash = names,
        Err(why) => refused.push((
            Reach::Web,
            Unapplied {
                name: "input kept out of the session".to_owned(),
                why,
            },
        )),
    }
    for (reach, unapplied) in refused {
        for r in facts.routes.iter_mut().filter(|r| reach.covers(r)) {
            r.unapplied.push(unapplied.clone());
        }
    }
    facts.http_settings = settings;
}

fn read(facts: &Facts, global: &[String], v: &Value, refused: &mut Refused) -> HttpSettings {
    let mut out = HttpSettings::default();
    let mut refuse = |reach: Reach, name: &str, why: String| {
        refused.push((
            reach,
            Unapplied {
                name: name.to_owned(),
                why,
            },
        ));
    };
    if let Some(missing) = missing(v) {
        refuse(
            Reach::All,
            "unknown HTTP middleware settings",
            format!(
                "these php-facts don't record how the app configures its HTTP middleware (`laravel.http_middleware.settings`: no `{missing}`): run php-facts again"
            ),
        );
        return out;
    }

    let calls = crate::middleware_calls::read(facts);
    for change in &calls.changes {
        refuse(
            change.group.clone().map_or(Reach::All, Reach::Group),
            "middleware under a condition",
            change.why.clone(),
        );
    }
    match cors(facts, global, &calls, &v["cors"]) {
        Ok(cors) => out.cors = cors,
        Err((reach, why)) => {
            // The routes it may cover answer 501; no other gets a header PHP wouldn't send. A
            // pattern that may match a whole URL says nothing about the path.
            out.cors = Cors::Unknown {
                paths: match &reach {
                    Reach::Paths(paths) if paths.iter().all(|p| path_pattern(p)) => paths.clone(),
                    _ => vec!["*".to_owned()],
                },
                why: why.clone(),
            };
            refuse(reach, "CORS settings", why);
        }
    }
    if global.iter().any(|m| m == TRUST_PROXIES) {
        match proxies(facts, &calls, &v["proxies"]) {
            Ok(proxies) => out.proxies = proxies,
            Err(why) => refuse(Reach::All, "trusted proxies", why),
        }
    }
    if global.iter().any(|m| m == TRIM) {
        match strings(&v["trim"]["except"]) {
            Some(list) => out.trim_except = list,
            None => refuse(
                Reach::All,
                "input that isn't trimmed",
                "what the app leaves out of TrimStrings isn't a list of strings".to_owned(),
            ),
        }
        if v["trim"]["skip"] != 0 {
            refuse(
                Reach::All,
                "input that isn't trimmed",
                "a callback of the app (`trimStrings(except: [fn ..])`, `TrimStrings::skipWhen()`) decides for each request whether its input is trimmed".to_owned(),
            );
        }
    }
    if v["empty_to_null"]["skip"] != 0 {
        refuse(
            Reach::All,
            "empty input that stays a string",
            "a callback of the app (`convertEmptyStringsToNull(except: [fn ..])`, `ConvertEmptyStringsToNull::skipWhen()`) decides for each request whether an empty input becomes null".to_owned(),
        );
    }
    // Not a setting a route needs: without it, every path is closed.
    out.down_except = strings(&v["down"]["except"]).unwrap_or_default();
    out.session_cookie = v["cookies"]["session"]
        .as_str()
        .filter(|name| is_cookie_name(name))
        .map(str::to_owned);
    if let Some(list) = some(&v["cookies"]["clear"]) {
        refuse(
            Reach::Web,
            "a session cookie in clear",
            format!(
                "the app leaves {list} out of the cookie encryption, and the generated app encrypts it"
            ),
        );
    }
    if v["cookies"]["serialize"] != false {
        refuse(
            Reach::Web,
            "serialized cookies",
            "the app serializes its cookies (`EncryptCookies::serialize()`), and the generated app reads and writes them as strings".to_owned(),
        );
    }
    if let Some(list) = some(&v["signature"]["except"]) {
        refuse(
            SIGNED,
            "a signature that leaves parameters out",
            format!(
                "the app leaves {list} out of a signed URL's check, and the generated app checks every parameter"
            ),
        );
    }
    if v["guests"] != "default" {
        refuse(
            AUTH,
            "the guest's redirect",
            "the app's own `redirectGuestsTo()` decides where a guest goes".to_owned(),
        );
    }
    if v["users"] != "default" {
        refuse(
            GUEST,
            "the logged-in user's redirect",
            "the app's own `redirectUsersTo()` decides where a logged-in user goes".to_owned(),
        );
    }
    // Trusting hosts adds a global middleware, so where php-facts have it every route is a 501.
    if !global.iter().any(|m| m == TRUST_HOSTS)
        && let Some(call) = calls.of(Setting::Hosts).next()
    {
        refuse(
            Reach::All,
            "trusted hosts",
            format!(
                "{}: {}() didn't run where php-facts read the app; where it does, PHP refuses the other hosts",
                call.place, call.method
            ),
        );
    }
    // Another value than Laravel's is refused above already.
    let left_out = |v: &Value| *v == json!([]);
    for (setting, reach, name, default) in [
        (
            Setting::Trim,
            Reach::All,
            "input that isn't trimmed",
            v["trim"]["skip"] == 0,
        ),
        (
            Setting::EmptyToNull,
            Reach::All,
            "empty input that stays a string",
            v["empty_to_null"]["skip"] == 0,
        ),
        (
            Setting::Cookies,
            Reach::Web,
            "a session cookie in clear",
            left_out(&v["cookies"]["clear"]),
        ),
        (
            Setting::Signature,
            SIGNED,
            "a signature that leaves parameters out",
            left_out(&v["signature"]["except"]),
        ),
        (
            Setting::Guests,
            AUTH,
            "the guest's redirect",
            v["guests"] == "default",
        ),
        (
            Setting::Users,
            GUEST,
            "the logged-in user's redirect",
            v["users"] == "default",
        ),
    ] {
        let unsure = |c: &&Call| {
            !c.same_everywhere() && !(setting == Setting::Cookies && other_cookies(facts, c))
        };
        if default && let Some(call) = calls.of(setting).find(unsure) {
            refuse(
                reach,
                name,
                format!(
                    "{}: {}() depends on where the app runs (a condition or a computed value, or a place other than a statement of its own in withMiddleware()), so what php-facts read may not hold there",
                    call.place, call.method
                ),
            );
        }
    }
    // `route('login')`: the router keeps the last route of a name.
    match named(facts, "login") {
        Some(Ok(uri)) => out.login = Some(uri),
        Some(Err(why)) => refuse(AUTH, "the guest's redirect", why),
        None => {}
    }
    match home(facts) {
        Ok(uri) => out.home = uri,
        Err(why) => refuse(GUEST, "the logged-in user's redirect", why),
    }
    out
}

/// Whether a call leaves only cookies in clear that the generated app never reads: neither the
/// session's nor `XSRF-TOKEN`.
fn other_cookies(facts: &Facts, call: &Call) -> bool {
    let session = match config_file(facts, "config/session.php") {
        ConfigFile::Keys(keys) => keys
            .into_iter()
            .rfind(|(key, _)| key == "cookie")
            .and_then(|(_, value)| value?.as_str().map(str::to_owned)),
        _ => None,
    };
    // Laravel's default is the app's name and `session`.
    let is_session = |name: &str| match &session {
        Some(session) => name == session,
        None => name.to_ascii_lowercase().contains("session"),
    };
    call.strings()
        .is_some_and(|names| names.iter().all(|n| *n != "XSRF-TOKEN" && !is_session(n)))
}

/// Whether a cookie may have the name: RFC 6265's token.
fn is_cookie_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

/// The first key php-facts would have written that isn't there: it couldn't read the setting (a
/// Laravel that names it otherwise), or the facts are older.
fn missing(v: &Value) -> Option<&'static str> {
    [
        "/cors/config",
        "/cors/skip",
        "/proxies/at",
        "/proxies/headers",
        "/proxies/config",
        "/trim/except",
        "/trim/skip",
        "/empty_to_null/skip",
        "/cookies/clear",
        "/cookies/serialize",
        "/signature/except",
        "/guests",
        "/users",
    ]
    .into_iter()
    .find(|key| v.pointer(key).is_none())
    .map(|key| &key[1..])
}

/// What a list holds, for the report; `None` for an empty one.
fn some(v: &Value) -> Option<String> {
    let list = v.as_array().map_or_else(
        || vec![v.to_string()],
        |a| a.iter().map(|x| format!("`{}`", text(x))).collect(),
    );
    (!list.is_empty()).then(|| list.join(", "))
}

fn text(v: &Value) -> String {
    v.as_str().map_or_else(|| v.to_string(), str::to_owned)
}

/// The path of the route PHP's `route($name)` gives, or why it can't be written.
pub(crate) fn named(facts: &Facts, name: &str) -> Option<Result<String, String>> {
    let r = facts
        .routes
        .iter()
        .filter(|r| r.name.as_deref() == Some(name))
        .max_by_key(|r| r.order)?;
    Some(
        if r.domain.is_some() || r.scheme.is_some() || r.uri.contains('{') {
            Err(format!(
                "PHP redirects to the route named `{name}` (`{}`), which has parameters, a domain or a scheme",
                r.uri
            ))
        } else {
            Ok(path(&r.uri))
        },
    )
}

/// `RedirectIfAuthenticated::defaultRedirectUri()`: the route named `dashboard` or `home`, else
/// the GET route with that path, else `/`.
fn home(facts: &Facts) -> Result<String, String> {
    for name in ["dashboard", "home"] {
        if let Some(uri) = named(facts, name) {
            return uri;
        }
    }
    let get = |uri: &str| {
        facts.routes.iter().any(|r| {
            r.uri == uri && r.domain.is_none() && r.methods.iter().any(|m| m == "GET" || m == "ANY")
        })
    };
    Ok(["dashboard", "home"]
        .into_iter()
        .find(|uri| get(uri))
        .map_or_else(|| "/".to_owned(), path))
}

fn path(uri: &str) -> String {
    format!("/{}", uri.trim_matches('/'))
}

/// `config('cors')` for `HandleCors` (laravel/framework 13.x src/Illuminate/Http/Middleware/
/// HandleCors.php) and `CorsService::setOptions`.
fn cors(
    facts: &Facts,
    global: &[String],
    calls: &Calls,
    v: &Value,
) -> Result<Cors, (Reach, String)> {
    if !global.iter().any(|m| m == HANDLE_CORS) {
        return Ok(Cors::Off);
    }
    let laravels = json!({
        "paths": ["api/*", "sanctum/csrf-cookie"],
        "allowed_methods": ["*"],
        "allowed_origins": ["*"],
        "allowed_origins_patterns": [],
        "allowed_headers": ["*"],
        "exposed_headers": [],
        "max_age": 0,
        "supports_credentials": false,
    });
    if let Some((place, key)) = calls.writes("cors") {
        return Err((
            Reach::All,
            format!(
                "{place} sets `{key}` while the app runs, so {CORS_FILE} doesn't say what PHP applies"
            ),
        ));
    }
    let config = &v["config"];
    let mut expected = laravels.as_object().cloned().unwrap_or_default();
    let mut computed = Vec::new();
    match config_file(facts, CORS_FILE) {
        ConfigFile::None => {}
        ConfigFile::Unread => {
            return Err((
                Reach::All,
                format!("{CORS_FILE} isn't a literal array, so its values aren't known"),
            ));
        }
        ConfigFile::Keys(keys) => {
            for (key, value) in keys {
                match value {
                    Some(value) => {
                        expected.insert(key, value);
                    }
                    None => computed.push(key),
                }
            }
        }
    }
    let paths: Option<Vec<String>> = (!computed.iter().any(|k| k == "paths")
        && expected["paths"] == config["paths"])
        .then(|| strings(&config["paths"]))
        .flatten();
    let fail = |why: String| Err((paths.clone().map_or(Reach::All, Reach::Paths), why));
    if let Some(key) = computed.first() {
        return fail(format!(
            "{CORS_FILE} computes `{key}` (`env()`, a call or a variable): it depends on where the app runs. Write the value literally"
        ));
    }
    if v["skip"] != 0 || calls.of(Setting::Cors).next().is_some() {
        return fail(
            "a callback of the app (`HandleCors::skipWhen()`) decides for each request whether it gets CORS headers".to_owned(),
        );
    }
    // CorsService::setOptions takes the camel-case name of an option (`allowedOrigins`) over
    // Laravel's own, so a name that isn't one of the eight may decide instead of it.
    let other = |v: &Map<String, Value>| {
        v.keys()
            .find(|k| laravels.get(k.as_str()).is_none())
            .cloned()
    };
    if let Some(key) = other(&expected).or_else(|| config.as_object().and_then(other)) {
        return fail(format!(
            "`cors.{key}` isn't an option of Laravel's {CORS_FILE}, and PHP's CORS service may take it over one that is. Write the options under Laravel's names"
        ));
    }
    if let Some((key, _)) = expected.iter().find(|(k, x)| config.get(k) != Some(*x)) {
        return fail(format!(
            "`cors.{key}` isn't what {CORS_FILE} says once the app has booted: a service provider or a package sets it"
        ));
    }
    if *config == laravels {
        return Ok(Cors::Default);
    }
    let Some(paths) = &paths else {
        return fail("`cors.paths` isn't a list of paths (it names hosts)".to_owned());
    };
    // Laravel Go reads an empty list as its own default.
    if paths.is_empty() {
        return Ok(Cors::Off);
    }
    if let Some(p) = paths.iter().find(|p| !path_pattern(p)) {
        return fail(format!(
            "`cors.paths` has `{p}`, which may match a whole URL and not only a path"
        ));
    }
    if config["allowed_origins_patterns"] != json!([]) {
        return fail("`cors.allowed_origins_patterns` holds PHP regular expressions".to_owned());
    }
    let list = |key: &str| {
        strings(&config[key]).ok_or_else(|| format!("`cors.{key}` isn't a list of strings"))
    };
    // `['*']` is everything; an empty list is nothing, which neither framework can say.
    let allowed = |key: &str, ok: fn(&str) -> bool| -> Result<Option<Vec<String>>, String> {
        let list = list(key)?;
        if list.iter().any(|x| x == "*") {
            return Ok(None);
        }
        if list.is_empty() {
            return Err(format!("`cors.{key}` is empty"));
        }
        match list.iter().find(|x| !ok(x)) {
            Some(x) => Err(format!(
                "`cors.{key}` has `{x}`, which no browser sends or holds more than one `*`"
            )),
            None => Ok(Some(list)),
        }
    };
    let settings = || -> Result<CorsSettings, String> {
        let exposed = list("exposed_headers")?;
        if let Some(x) = exposed.iter().find(|x| !token(x)) {
            return Err(format!(
                "`cors.exposed_headers` has `{x}`, which isn't a header name"
            ));
        }
        let max_age = &config["max_age"];
        if !max_age.is_null() && max_age.as_u64().is_none_or(|s| s > u64::from(u32::MAX)) {
            return Err("`cors.max_age` isn't a number of seconds".to_owned());
        }
        Ok(CorsSettings {
            paths: paths
                .iter()
                .map(|p| {
                    if p == "/" {
                        p.clone()
                    } else {
                        p.trim_matches('/').to_owned()
                    }
                })
                .collect(),
            origins: allowed("allowed_origins", origin)?,
            methods: allowed("allowed_methods", token)?
                .map(|list| list.iter().map(|m| m.to_ascii_uppercase()).collect()),
            headers: allowed("allowed_headers", token)?,
            exposed,
            max_age: max_age.as_u64(),
            credentials: config["supports_credentials"]
                .as_bool()
                .ok_or("`cors.supports_credentials` isn't true or false")?,
        })
    };
    match settings() {
        Ok(settings) => Ok(Cors::Set(settings)),
        Err(why) => fail(why),
    }
}

/// Whether PHP's `$request->is($p)` alone decides what the pattern matches: `HandleCors` also
/// tries it on the whole URL, so one that starts with a wildcard matches more.
fn path_pattern(p: &str) -> bool {
    if p == "/" || p == "*" {
        return true;
    }
    let p = p.trim_matches('/');
    let head = p.split('*').next().unwrap_or("");
    !head.is_empty()
        && !p.contains('?')
        && !p.contains("://")
        && ["http://", "https://"]
            .iter()
            .all(|scheme| !scheme.starts_with(head) && !head.starts_with(scheme))
}

/// Whether the CORS pattern may match a path of the route: what comes before the first wildcard
/// of one starts with what comes before the other's first parameter, or the reverse.
fn may_match(pattern: &str, uri: &str) -> bool {
    let uri = uri.trim_matches('/');
    if pattern == "/" {
        return uri.is_empty() || uri.starts_with('{');
    }
    let head = pattern.trim_matches('/').split('*').next().unwrap_or("");
    let start = uri.split('{').next().unwrap_or("");
    head.starts_with(start) || start.starts_with(head)
}

/// An origin as a browser writes it; one `*` in it stands for any characters.
fn origin(o: &str) -> bool {
    o.split_once("://").is_some_and(|(scheme, host)| {
        !scheme.is_empty()
            && !host.is_empty()
            && !o.contains(char::is_uppercase)
            && o.matches('*').count() < 2
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-._:[]*".contains(c))
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.*".contains(c))
    })
}

/// An HTTP token: a method's or a header's name.
fn token(t: &str) -> bool {
    !t.is_empty()
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c))
}

/// `Request::HEADER_X_FORWARDED_FOR`, `_HOST`, `_PROTO`, `_PORT` and `_PREFIX`: the default.
const FORWARDED: u64 = 0b11_1110;
const FORWARDED_PREFIX: u64 = 0b10_0000;

/// The proxies `TrustProxies` trusts (laravel/framework 13.x src/Illuminate/Http/Middleware/
/// TrustProxies.php): addresses and networks, or `*` for whoever connects. One the PHP app may not
/// trust where it runs is never taken: whoever is trusted says which address, host and scheme a
/// request has.
fn proxies(facts: &Facts, calls: &Calls, v: &Value) -> Result<Vec<String>, String> {
    let set = |v: &Value| !matches!(v, Value::Null) && *v != "" && *v != json!([]);
    if let Some((place, key)) = calls.writes("trustedproxy") {
        return Err(format!(
            "{place} sets `{key}` while the app runs, so which proxies PHP trusts isn't known"
        ));
    }
    let (at, headers) = given(calls)?;
    if v["at"] != at {
        return Err(format!(
            "`TrustProxies` trusts {} once the app has booted, and the app's code says {at}: something else sets it",
            v["at"]
        ));
    }
    if !v["headers"].is_null() && v["headers"].as_u64() != headers {
        return Err(format!(
            "`TrustProxies` reads the headers {} once the app has booted, and no `trustProxies(headers: ..)` in the app's code says so",
            v["headers"]
        ));
    }
    let value = if set(&at) {
        &at
    } else {
        let literal = match config_file(facts, PROXIES_FILE) {
            ConfigFile::None => Some(Value::Null),
            ConfigFile::Unread => None,
            ConfigFile::Keys(keys) => keys
                .into_iter()
                .rfind(|(key, _)| key == "proxies")
                .map_or(Some(Value::Null), |(_, value)| value),
        };
        if literal.as_ref() != Some(&v["config"]) {
            return Err(format!(
                "`trustedproxy.proxies` isn't a literal in {PROXIES_FILE}: it depends on where the app runs"
            ));
        }
        &v["config"]
    };
    // `static::$alwaysTrustHeaders ?: $this->headers`.
    let headers = headers.filter(|h| *h != 0).unwrap_or(FORWARDED);
    if headers | FORWARDED_PREFIX != FORWARDED {
        return Err(format!(
            "the app reads other headers of its proxies than X-Forwarded-For, -Host, -Port and -Proto (`trustProxies(headers: ..)` is {headers})"
        ));
    }
    if !set(value) {
        return Ok(Vec::new());
    }
    let list: Vec<String> = match value.as_str() {
        Some("*" | "**") => return Ok(vec!["*".to_owned()]),
        Some(list) => list.split(',').map(|p| p.trim().to_owned()).collect(),
        None => strings(value).ok_or("the trusted proxies aren't a list of strings")?,
    };
    match list.iter().find(|p| !network(p)) {
        Some(p) => Err(format!(
            "the app trusts the proxy `{p}`, which isn't an address or a network (inside a list `*` is one of the strings PHP compares, not every proxy)"
        )),
        None => Ok(list),
    }
}

fn network(p: &str) -> bool {
    let (address, bits) = match p.split_once('/') {
        Some((address, bits)) => (address, Some(bits)),
        None => (p, None),
    };
    address.parse::<IpAddr>().is_ok_and(|ip| {
        bits.is_none_or(|b| {
            b.bytes().all(|c| c.is_ascii_digit())
                && b.parse::<u8>()
                    .is_ok_and(|b| b <= if ip.is_ipv4() { 32 } else { 128 })
        })
    })
}

/// The proxies and the headers the app's code sets on every start, or why they aren't known.
fn given(calls: &Calls) -> Result<(Value, Option<u64>), String> {
    let (mut at, mut headers) = (Value::Null, None);
    for call in calls.of(Setting::Proxies) {
        let (place, method) = (&call.place, call.method);
        if !call.sure {
            return Err(format!(
                "{place}: {method}() runs under a condition or outside withMiddleware(), so whom PHP trusts depends on where the app runs. Write `$middleware->trustProxies(at: ..)` with a literal, as a statement of its own in {BOOTSTRAP}'s withMiddleware()"
            ));
        }
        let names: &[&str] = match method {
            "at" => &["proxies"],
            "withHeaders" => &["headers"],
            _ => &["at", "headers"],
        };
        let computed = || {
            format!(
                "{place}: {method}() with a value the code computes (`env()`, a call or a variable): it depends on where the app runs. Write it literally"
            )
        };
        for (name, e) in names.iter().zip(call.bound(names).ok_or_else(computed)?) {
            match e {
                None | Some(Expr::Null) => {}
                Some(e) if *name == "headers" => {
                    headers = Some(header_bits(e).ok_or_else(computed)?);
                }
                Some(e) => at = literal(e).ok_or_else(computed)?,
            }
        }
    }
    Ok((at, headers))
}

enum ConfigFile {
    None,
    /// It isn't one `return [..]` with literal keys.
    Unread,
    /// Its keys, with their value when that is a literal.
    Keys(Vec<(String, Option<Value>)>),
}

fn config_file(facts: &Facts, rel: &str) -> ConfigFile {
    if !facts.app_dir.join(rel).is_file() {
        return ConfigFile::None;
    }
    let Some(file) = facts.parse(rel) else {
        return ConfigFile::Unread;
    };
    // An earlier `return` inside a condition may answer instead.
    let first = file.statements.iter().find(|s| may_leave(s));
    let Some(Stmt::Return(_, Some(Expr::Array(items)))) = first else {
        return ConfigFile::Unread;
    };
    items
        .iter()
        .map(|i| match &i.key {
            Some(Expr::Str(key)) if !i.spread => Some((key.clone(), literal(&i.value))),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()
        .map_or(ConfigFile::Unread, ConfigFile::Keys)
}

/// A literal as `json_encode` writes it.
fn literal(e: &Expr) -> Option<Value> {
    Some(match e {
        Expr::Str(s) => json!(s),
        Expr::Int(i) => json!(i),
        Expr::Bool(b) => json!(b),
        Expr::Null => Value::Null,
        Expr::Array(items) => {
            if items.iter().all(|i| i.key.is_none()) {
                return items
                    .iter()
                    .map(|i| if i.spread { None } else { literal(&i.value) })
                    .collect::<Option<Vec<_>>>()
                    .map(Value::Array);
            }
            let mut map = Map::new();
            for i in items {
                let Some(Expr::Str(key)) = &i.key else {
                    return None;
                };
                map.insert(key.clone(), literal(&i.value)?);
            }
            Value::Object(map)
        }
        _ => return None,
    })
}

fn strings(v: &Value) -> Option<Vec<String>> {
    v.as_array()?
        .iter()
        .map(|x| x.as_str().map(str::to_owned))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_session_cookies_name_is_the_php_apps() {
        for (session, want) in [
            (json!("harbour-session"), Some("harbour-session")),
            (json!("two words"), None),
            (json!(""), None),
            (Value::Null, None),
        ] {
            let (settings, refused) = app(&[], json!([]), |v| {
                v["cookies"]["session"] = session.clone()
            });
            assert_eq!(settings.session_cookie.as_deref(), want, "{session}");
            assert!(refused.is_empty(), "{refused:?}");
        }
    }

    /// A default app's settings, as http-middleware.php prints them.
    fn defaults() -> Value {
        json!({
            "cors": { "config": {
                "paths": ["api/*", "sanctum/csrf-cookie"], "allowed_methods": ["*"],
                "allowed_origins": ["*"], "allowed_origins_patterns": [], "allowed_headers": ["*"],
                "exposed_headers": [], "max_age": 0, "supports_credentials": false,
            }, "skip": 0 },
            "proxies": { "at": null, "headers": null, "config": null },
            "trim": { "except": [], "skip": 0 },
            "empty_to_null": { "skip": 0 },
            "cookies": { "clear": [], "serialize": false },
            "signature": { "except": [] },
            "guests": "default",
            "users": "default",
        })
    }

    /// The settings an app with `files` and the collected `change` gives, and the 501s of its
    /// routes: (method and URI, name).
    fn app(
        files: &[(&str, &str)],
        routes: Value,
        change: impl FnOnce(&mut Value),
    ) -> (HttpSettings, Vec<(String, String)>) {
        let dir = tempfile::tempdir().unwrap();
        for (rel, source) in files {
            let path = dir.path().join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, source).unwrap();
        }
        let mut settings = defaults();
        change(&mut settings);
        let facts = json!({ "schema": "cognate.php-facts/1", "laravel": {
            "routes": routes,
            "http_middleware": {
                "global": [TRUST_PROXIES, HANDLE_CORS, TRIM, crate::http_middleware::EMPTY_TO_NULL],
                "groups": {}, "aliases": {}, "settings": settings,
            },
        } });
        let path = dir.path().join("php-facts.json");
        std::fs::write(&path, facts.to_string()).unwrap();
        let facts = Facts::load(dir.path(), &path, None).unwrap();
        let refused = facts
            .routes
            .iter()
            .flat_map(|r| r.unapplied.iter().map(|u| (r.label(), u.name.clone())))
            .collect();
        (facts.http_settings, refused)
    }

    fn routes() -> Value {
        json!([
            { "method": "GET", "uri": "api/ports", "middleware": [] },
            { "method": "GET", "uri": "piers", "middleware": ["auth", "signed"] },
            { "method": "GET", "uri": "join", "middleware": ["guest"] },
        ])
    }

    fn all(name: &str) -> Vec<(String, String)> {
        ["GET api/ports", "GET piers", "GET join"]
            .map(|r| (r.to_owned(), name.to_owned()))
            .to_vec()
    }

    fn one(route: &str, name: &str) -> Vec<(String, String)> {
        vec![(format!("GET {route}"), name.to_owned())]
    }

    /// `bootstrap/app.php` with this code in its `withMiddleware()` closure.
    fn bootstrap(code: &str) -> String {
        format!(
            "<?php\nuse Illuminate\\Http\\Request;\nreturn app()->withMiddleware(function ($middleware) {{\n    {code}\n}})->create();"
        )
    }

    #[test]
    fn a_page_with_a_session_needs_the_names_the_app_never_flashes() {
        let with = |code: &str| {
            let file = format!(
                "<?php\nreturn app()->withExceptions(function ($exceptions) {{\n    {code}\n}})->create();"
            );
            let web = json!([
                { "method": "GET", "uri": "api/ports", "middleware": ["api"] },
                { "method": "POST", "uri": "piers", "middleware": ["web"] },
            ]);
            let (settings, refused) = app(&[(BOOTSTRAP, &file)], web, |_| ());
            (settings.dont_flash, refused)
        };
        assert_eq!(
            with("$exceptions->dontFlash('pin');"),
            (vec!["pin".to_owned()], vec![])
        );
        let name = "input kept out of the session".to_owned();
        assert_eq!(
            with("$exceptions->dontFlash($names);"),
            (vec![], vec![("POST piers".to_owned(), name)])
        );
    }

    /// The paths of settings that couldn't be applied.
    fn unknown(cors: &Cors) -> Option<Vec<&str>> {
        match cors {
            Cors::Unknown { paths, .. } => Some(paths.iter().map(String::as_str).collect()),
            _ => None,
        }
    }

    #[test]
    fn a_default_app_is_the_default() {
        let (settings, refused) = app(&[], routes(), |_| ());
        assert_eq!(settings, HttpSettings::default());
        assert!(refused.is_empty(), "{refused:?}");
    }

    #[test]
    fn the_input_the_app_does_not_trim_is_kept() {
        let file = bootstrap("$middleware->trimStrings(except: ['note', 'lines.*']);");
        let (settings, refused) = app(&[(BOOTSTRAP, &file)], routes(), |v| {
            v["trim"]["except"] = json!(["note", "lines.*"]);
        });
        assert_eq!(settings.trim_except, ["note", "lines.*"]);
        assert!(refused.is_empty(), "{refused:?}");
    }

    #[test]
    fn the_paths_artisan_down_leaves_open_are_phps() {
        let (settings, refused) = app(&[], routes(), |v| {
            v["down"] = json!({"except": ["up", "hooks/*"]});
        });
        assert_eq!(settings.down_except, ["up", "hooks/*"]);
        assert!(refused.is_empty(), "{refused:?}");
        // Facts of a version before this: closed, and no route is lost.
        let (settings, refused) = app(&[], routes(), |v| {
            v.as_object_mut().unwrap().remove("down");
        });
        assert!(settings.down_except.is_empty() && refused.is_empty());
    }

    #[test]
    fn a_setting_the_facts_do_not_have_is_a_501_everywhere() {
        let (_, refused) = app(&[], routes(), |v| *v = Value::Null);
        assert_eq!(refused, all("unknown HTTP middleware settings"));
        let (_, refused) = app(&[], routes(), |v| {
            v["trim"].as_object_mut().unwrap().remove("skip");
        });
        assert_eq!(refused, all("unknown HTTP middleware settings"));
    }

    #[test]
    fn each_setting_reaches_its_routes() {
        type Change = fn(&mut Value);
        let cases: &[(Change, Vec<(String, String)>)] = &[
            (
                |v| v["trim"]["except"] = json!([7]),
                all("input that isn't trimmed"),
            ),
            (
                |v| v["trim"]["skip"] = json!(1),
                all("input that isn't trimmed"),
            ),
            (
                |v| v["empty_to_null"]["skip"] = json!(1),
                all("empty input that stays a string"),
            ),
            (
                |v| v["signature"]["except"] = json!(["utm"]),
                one("piers", "a signature that leaves parameters out"),
            ),
            (
                |v| v["guests"] = json!("app"),
                one("piers", "the guest's redirect"),
            ),
            (
                |v| v["users"] = json!("app"),
                one("join", "the logged-in user's redirect"),
            ),
            (
                |v| v["cors"]["skip"] = json!(1),
                one("api/ports", "CORS settings"),
            ),
            (
                |v| v["cors"]["config"]["max_age"] = json!(60),
                one("api/ports", "CORS settings"),
            ),
            (|v| v["proxies"]["at"] = json!("*"), all("trusted proxies")),
            (
                |v| v["proxies"]["headers"] = json!(1),
                all("trusted proxies"),
            ),
            (
                |v| v["proxies"]["config"] = json!("10.0.0.1"),
                all("trusted proxies"),
            ),
        ];
        for (change, expected) in cases {
            let (_, refused) = app(&[], routes(), change);
            assert_eq!(&refused, expected);
        }
        let web = json!([{ "method": "GET", "uri": "piers", "middleware": ["Illuminate\\Session\\Middleware\\StartSession"] }]);
        let (_, refused) = app(&[], web, |v| {
            v["cookies"] = json!({ "clear": ["XSRF-TOKEN"], "serialize": true });
        });
        assert!(refused.contains(&one("piers", "a session cookie in clear")[0]));
        assert!(refused.contains(&one("piers", "serialized cookies")[0]));
    }

    #[test]
    fn a_literal_cors_file_is_applied() {
        let file = "<?php\nreturn ['paths' => ['/api/*', 'feed'], 'allowed_origins' => ['https://quay.example', 'https://*.quay.example'], 'allowed_methods' => ['get', 'POST'], 'max_age' => 600, 'supports_credentials' => true];";
        let set = |v: &mut Value| {
            let c = &mut v["cors"]["config"];
            c["paths"] = json!(["/api/*", "feed"]);
            c["allowed_origins"] = json!(["https://quay.example", "https://*.quay.example"]);
            c["allowed_methods"] = json!(["get", "POST"]);
            c["max_age"] = json!(600);
            c["supports_credentials"] = json!(true);
        };
        let (settings, refused) = app(&[(CORS_FILE, file)], routes(), set);
        assert!(refused.is_empty(), "{refused:?}");
        let list = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            settings.cors,
            Cors::Set(CorsSettings {
                paths: list(&["api/*", "feed"]),
                origins: Some(list(&["https://quay.example", "https://*.quay.example"])),
                methods: Some(list(&["GET", "POST"])),
                headers: None,
                exposed: Vec::new(),
                max_age: Some(600),
                credentials: true,
            })
        );
        // The same file, and another value in the booted app.
        let (settings, refused) = app(&[(CORS_FILE, file)], routes(), |v| {
            set(v);
            v["cors"]["config"]["allowed_origins"] = json!(["https://other.example"]);
        });
        assert_eq!(unknown(&settings.cors), Some(vec!["/api/*", "feed"]));
        assert_eq!(refused, one("api/ports", "CORS settings"));
    }

    #[test]
    fn cors_without_a_path_is_no_cors() {
        let (settings, refused) = app(
            &[(CORS_FILE, "<?php\nreturn ['paths' => []];")],
            routes(),
            |v| v["cors"]["config"]["paths"] = json!([]),
        );
        assert_eq!(settings.cors, Cors::Off);
        assert!(refused.is_empty(), "{refused:?}");
    }

    #[test]
    fn a_computed_cors_value_is_a_501_where_it_may_apply() {
        let file =
            "<?php\nreturn ['paths' => ['piers*'], 'allowed_origins' => [env('FRONT_URL')]];";
        let set = |v: &mut Value| {
            v["cors"]["config"]["paths"] = json!(["piers*"]);
            v["cors"]["config"]["allowed_origins"] = json!([null]);
        };
        let (settings, refused) = app(&[(CORS_FILE, file)], routes(), set);
        assert_eq!(unknown(&settings.cors), Some(vec!["piers*"]));
        assert_eq!(refused, one("piers", "CORS settings"));
        let file = "<?php\nreturn ['paths' => explode(',', env('CORS_PATHS'))];";
        let (settings, refused) = app(&[(CORS_FILE, file)], routes(), |_| ());
        assert_eq!(unknown(&settings.cors), Some(vec!["*"]));
        assert_eq!(refused, all("CORS settings"));
    }

    #[test]
    fn a_cors_pattern_that_may_match_a_url_is_not_a_path() {
        for ok in ["*", "/", "api/*", "/api/*", "api/*/feed", "httpd/*"] {
            assert!(path_pattern(ok), "{ok}");
        }
        for not in ["*/feed", "http*", "h*", "https://quay.example/*", "a?b", ""] {
            assert!(!path_pattern(not), "{not}");
        }
        assert!(may_match("api/*", "api/ports/{id}"));
        assert!(may_match("api/ports/*", "{any}"));
        assert!(!may_match("api/*", "piers"));
        assert!(may_match("/", "/"));
        assert!(!may_match("/", "piers"));
    }

    #[test]
    fn literal_proxies_are_trusted_and_no_others() {
        let trust = |code: &str, at: Value| {
            let file = bootstrap(&format!("$middleware->trustProxies({code});"));
            let (settings, refused) = app(&[("bootstrap/app.php", &file)], routes(), |v| {
                v["proxies"]["at"] = at;
            });
            (settings.proxies, refused.len())
        };
        let list = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(trust("at: '*'", json!("*")), (list(&["*"]), 0));
        assert_eq!(trust("'**'", json!("**")), (list(&["*"]), 0));
        assert_eq!(
            trust(
                "at: '10.0.0.1, 10.1.0.0/16'",
                json!("10.0.0.1, 10.1.0.0/16")
            ),
            (list(&["10.0.0.1", "10.1.0.0/16"]), 0)
        );
        assert_eq!(trust("at: ['::1']", json!(["::1"])), (list(&["::1"]), 0));
        assert_eq!(trust("headers: 62", Value::Null), (vec![], 0));
        // A `*` in a list trusts nobody in PHP; the others aren't addresses.
        for one in ["*", "REMOTE_ADDR", "PRIVATE_SUBNETS", "10.0.0.0/33", "quay"] {
            assert_eq!(trust(&format!("at: ['{one}']"), json!([one])), (vec![], 3));
        }
        assert_eq!(trust("at: env('PROXIES')", Value::Null), (vec![], 3));
        assert_eq!(trust("at: '*'", Value::Null), (vec![], 3));
        assert_eq!(trust("at: '10.0.0.1'", json!("*")), (vec![], 3));
    }

    #[test]
    fn the_headers_of_a_proxy_are_the_ones_both_frameworks_read() {
        let set = |code: &str, headers: u64| {
            let file = bootstrap(&format!("$middleware->trustProxies(headers: {code});"));
            let (_, got) = app(&[(BOOTSTRAP, &file)], routes(), |v| {
                v["proxies"]["headers"] = json!(headers);
            });
            got.len()
        };
        for (headers, refused) in [(62, 0), (30, 0), (1, 3), (26, 3), (63, 3)] {
            assert_eq!(set(&headers.to_string(), headers), refused, "{headers}");
        }
        let four = "Request::HEADER_X_FORWARDED_FOR | Request::HEADER_X_FORWARDED_HOST | Request::HEADER_X_FORWARDED_PORT | Request::HEADER_X_FORWARDED_PROTO";
        assert_eq!(set(four, 30), 0);
        assert_eq!(set("Request::HEADER_X_FORWARDED_AWS_ELB", 26), 3);
        // Another value than the code's, and one no code gives.
        assert_eq!(set(four, 62), 3);
        let (_, got) = app(&[], routes(), |v| v["proxies"]["headers"] = json!(62));
        assert_eq!(got.len(), 3);
    }

    #[test]
    fn a_guest_and_a_logged_in_user_go_where_php_sends_them() {
        let with = |more: Value| {
            let mut all = routes();
            all.as_array_mut()
                .unwrap()
                .extend(more.as_array().unwrap().clone());
            let (settings, refused) = app(&[], all, |_| ());
            (settings.login, settings.home, refused)
        };
        let login =
            |uri: &str| json!({ "method": "GET", "uri": uri, "name": "login", "middleware": [] });
        let (at, home, refused) =
            with(json!([login("enter"), { "method": "GET", "uri": "home", "middleware": [] }]));
        assert_eq!((at.as_deref(), home.as_str()), (Some("/enter"), "/home"));
        assert!(refused.is_empty());
        let (_, home, _) = with(
            json!([{ "method": "GET", "uri": "desk", "name": "dashboard", "middleware": [] }]),
        );
        assert_eq!(home, "/desk");
        let (at, _, refused) = with(json!([login("{team}/enter")]));
        assert_eq!(at, None);
        assert_eq!(refused, one("piers", "the guest's redirect"));
    }

    /// Where php-facts ran, each of these trusted whoever connects.
    #[test]
    fn a_proxy_trusted_on_some_starts_only_is_a_501() {
        let whole = |file: &str, path: &str| {
            let (settings, refused) = app(&[(path, file)], routes(), |v| {
                v["proxies"]["at"] = json!("*");
            });
            (settings.proxies, refused)
        };
        let nobody = (Vec::new(), all("trusted proxies"));
        for code in [
            "if (env('BEHIND_PROXY')) { $middleware->trustProxies(at: '*'); }",
            "if (env('BEHIND_PROXY')) { $middleware->trustProxies(at: '*'); } else { $middleware->trustProxies(at: '10.0.0.1'); }",
            "if (! env('BEHIND_PROXY')) { return; } $middleware->trustProxies(at: '*');",
            "env('BEHIND_PROXY') && $middleware->trustProxies(at: '*');",
            "env('BEHIND_PROXY') ? $middleware->trustProxies(at: '*') : null;",
            "match (env('BEHIND_PROXY')) { true => $middleware->trustProxies(at: '*'), default => null };",
            "foreach (proxies() as $_) { $middleware->trustProxies(at: '*'); }",
            "$middleware->trustProxies(at: '*'); if (env('ONE_PROXY')) { $middleware->trustProxies(at: '10.0.0.1'); }",
            "$middleware->trustProxies(at: '*'); if (env('BALANCER')) { $middleware->trustProxies(headers: 2); }",
            "$middleware->trustProxies(at: env('PROXIES', '*'));",
            "$middleware->trustProxies(at: '*'); $middleware->trustProxies(at: '10.0.0.1');",
            "$middleware->trustProxies(at: '*'); config(['trustedproxy.proxies' => null]);",
        ] {
            assert_eq!(whole(&bootstrap(code), BOOTSTRAP), nobody, "{code}");
        }
        // The whole closure on some starts only, and a call outside it.
        for (path, file) in [
            (
                BOOTSTRAP,
                "<?php\nif (env('BEHIND_PROXY')) {\n    return app()->withMiddleware(function ($middleware) { $middleware->trustProxies(at: '*'); })->create();\n}\nreturn app()->create();",
            ),
            (
                "routes/web.php",
                "<?php\nuse Illuminate\\Http\\Middleware\\TrustProxies;\nif (env('BEHIND_PROXY')) { TrustProxies::at('*'); }",
            ),
        ] {
            assert_eq!(whole(file, path), nobody, "{path}");
        }
        // Nothing can skip these.
        let everyone = (vec!["*".to_owned()], Vec::new());
        for code in [
            "$middleware->trustProxies(at: '*');",
            "if (env('DEBUG')) { logger('on'); } $middleware->trustProxies(at: '*');",
            "$middleware->append('App\\X')->trustProxies('10.0.0.1')->trustProxies(at: '*');",
            "\\Illuminate\\Http\\Middleware\\TrustProxies::at('*');",
        ] {
            assert_eq!(whole(&bootstrap(code), BOOTSTRAP), everyone, "{code}");
        }
        let arrow = "<?php\n$app = app()->withMiddleware(fn ($middleware) => $middleware->trustProxies(at: '*'));\nreturn $app->create();";
        assert_eq!(whole(arrow, BOOTSTRAP), everyone);
    }

    /// The facts are a default app's: where php-facts ran, the condition didn't hold.
    #[test]
    fn a_middleware_added_on_some_starts_only_is_a_501_with_its_place() {
        let file = bootstrap(
            "if (env('AUDIT')) { $middleware->append(\\App\\Http\\Middleware\\Audit::class); }",
        );
        let (_, refused) = app(&[(BOOTSTRAP, &file)], routes(), |_| ());
        assert_eq!(refused, all("middleware under a condition"));
        let file = bootstrap("if (env('AUDIT')) { $middleware->web(append: ['App\\X']); }");
        let grouped = json!([
            { "method": "GET", "uri": "api/ports", "middleware": ["api"] },
            { "method": "GET", "uri": "piers", "middleware": ["web"] },
        ]);
        let (_, refused) = app(&[(BOOTSTRAP, &file)], grouped, |_| ());
        let named: Vec<_> = refused
            .into_iter()
            .filter(|(_, name)| name == "middleware under a condition")
            .collect();
        assert_eq!(named, one("piers", "middleware under a condition"));
    }

    #[test]
    fn a_middleware_before_cors_or_the_proxies_is_a_501() {
        let refused = |global: &[&str], at: Value| {
            let dir = tempfile::tempdir().unwrap();
            let write = |rel: &str, source: &str| {
                let path = dir.path().join(rel);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, source).unwrap();
                path
            };
            let mut settings = defaults();
            if at != Value::Null {
                write(BOOTSTRAP, &bootstrap("$middleware->trustProxies(at: '*');"));
            }
            settings["proxies"]["at"] = at;
            let all = [global, &[TRIM, crate::http_middleware::EMPTY_TO_NULL]].concat();
            let path = write(
                "php-facts.json",
                &json!({ "schema": "cognate.php-facts/1", "laravel": { "routes": routes(), "http_middleware": {
                    "global": all, "groups": {}, "aliases": {}, "settings": settings,
                } } })
                .to_string(),
            );
            let facts = Facts::load(dir.path(), &path, None).unwrap();
            facts
                .routes
                .iter()
                .flat_map(|r| r.unapplied.iter().map(|u| (r.label(), u.name.clone())))
                .filter(|(_, name)| name.starts_with("middleware before"))
                .collect::<Vec<_>>()
        };
        let own = "App\\Http\\Middleware\\Audit";
        assert_eq!(
            refused(&[TRUST_PROXIES, own, HANDLE_CORS], json!("*")),
            one("api/ports", "middleware before CORS")
        );
        let both = refused(&[own, TRUST_PROXIES, HANDLE_CORS], json!("*"));
        assert_eq!(both.len(), 4, "{both:?}");
        // Without a trusted proxy its headers count for nobody.
        assert_eq!(
            refused(&[own, TRUST_PROXIES, HANDLE_CORS], Value::Null),
            one("api/ports", "middleware before CORS")
        );
        assert!(refused(&[TRUST_PROXIES, HANDLE_CORS, own], json!("*")).is_empty());
    }

    #[test]
    fn a_config_file_that_returns_early_is_not_read() {
        let cors = "<?php\nif (env('OPEN')) { return ['allowed_origins' => ['*']]; }\nreturn ['allowed_origins' => ['https://quay.example']];";
        let (settings, refused) = app(&[(CORS_FILE, cors)], routes(), |v| {
            v["cors"]["config"]["allowed_origins"] = json!(["https://quay.example"]);
        });
        assert_eq!(unknown(&settings.cors), Some(vec!["*"]));
        assert_eq!(refused, all("CORS settings"));
        let proxies =
            "<?php\nif (env('OPEN')) { return ['proxies' => null]; }\nreturn ['proxies' => '*'];";
        let (settings, refused) = app(&[(PROXIES_FILE, proxies)], routes(), |v| {
            v["proxies"]["config"] = json!("*");
        });
        assert_eq!(
            (settings.proxies, refused),
            (Vec::new(), all("trusted proxies"))
        );
    }

    /// Where php-facts ran, none of these did anything.
    #[test]
    fn a_setting_made_on_some_starts_only_is_a_501() {
        for (code, expected) in [
            (
                "trimStrings(except: ['note'])",
                all("input that isn't trimmed"),
            ),
            (
                "convertEmptyStringsToNull(except: [fn ($r) => true])",
                all("empty input that stays a string"),
            ),
            ("trustHosts(at: ['quay.example'])", all("trusted hosts")),
            (
                "validateSignatures(except: ['utm'])",
                one("piers", "a signature that leaves parameters out"),
            ),
            (
                "redirectGuestsTo('/enter')",
                one("piers", "the guest's redirect"),
            ),
            (
                "redirectUsersTo('/desk')",
                one("join", "the logged-in user's redirect"),
            ),
            ("trustProxies(headers: 2)", all("trusted proxies")),
        ] {
            let file = bootstrap(&format!("if (env('STRICT')) {{ $middleware->{code}; }}"));
            let (_, refused) = app(&[(BOOTSTRAP, &file)], routes(), |_| ());
            assert_eq!(refused, expected, "{code}");
        }
        let file =
            bootstrap("$middleware->validateSignatures(except: env('STRICT') ? [] : ['utm']);");
        let (_, refused) = app(&[(BOOTSTRAP, &file)], routes(), |_| ());
        assert_eq!(
            refused,
            one("piers", "a signature that leaves parameters out")
        );
        // A cookie the generated app never reads may be in clear or not; the session's may not.
        for (code, expected) in [
            ("EncryptCookies::except('theme');", Vec::new()),
            (
                "if (env('PLAIN')) { EncryptCookies::except(['theme', 'locale']); }",
                Vec::new(),
            ),
            (
                "EncryptCookies::except('my-app-session');",
                one("piers", "a session cookie in clear"),
            ),
            (
                "EncryptCookies::except(['XSRF-TOKEN']);",
                one("piers", "a session cookie in clear"),
            ),
            (
                "EncryptCookies::except(config('plain'));",
                one("piers", "a session cookie in clear"),
            ),
        ] {
            let file =
                format!("<?php\nuse Illuminate\\Cookie\\Middleware\\EncryptCookies;\n{code}");
            let web = json!([{ "method": "GET", "uri": "piers", "middleware": ["web"] }]);
            let (_, refused) = app(&[("routes/web.php", &file)], web, |_| ());
            let named: Vec<_> = refused
                .into_iter()
                .filter(|(_, name)| name == "a session cookie in clear")
                .collect();
            assert_eq!(named, expected, "{code}");
        }
        // A proxy trusted in code the generator can't read, where php-facts saw none.
        let file = bootstrap(
            "switch (config('app.env')) { case 'x': $middleware->trustProxies(at: '*'); }",
        );
        let (settings, refused) = app(&[(BOOTSTRAP, &file)], routes(), |_| ());
        assert!(settings.proxies.is_empty());
        assert!(refused.contains(&all("trusted proxies")[0]), "{refused:?}");
        // A literal on every start is what php-facts read, and another class has a redirectTo() too.
        let file = bootstrap("$middleware->encryptCookies(except: ['theme'])->trimStrings();");
        let other = "<?php\nif (request()->boolean('x')) { helm()->redirectTo('/enter'); }";
        let files = [(BOOTSTRAP, file.as_str()), ("routes/web.php", other)];
        let (_, refused) = app(&files, routes(), |_| ());
        assert!(refused.is_empty(), "{refused:?}");
    }

    #[test]
    fn a_cors_setting_written_while_the_app_runs_is_a_501() {
        for code in [
            "if (env('CLOSED')) { config(['cors.allowed_origins' => []]); }",
            "if (env('CLOSED')) { config()->set('cors', []); }",
            "if (env('CLOSED')) { Config::set('cors.paths', []); }",
            "if (env('CLOSED')) { app()['config']['cors.paths'] = []; }",
        ] {
            let file = format!("<?php\nuse Illuminate\\Support\\Facades\\Config;\n{code}");
            let (settings, refused) = app(&[("routes/web.php", &file)], routes(), |_| ());
            assert_eq!(
                (unknown(&settings.cors), refused),
                (Some(vec!["*"]), all("CORS settings")),
                "{code}"
            );
        }
        let file = "<?php\nuse Illuminate\\Http\\Middleware\\HandleCors;\nif (env('CLOSED')) { HandleCors::skipWhen(fn () => true); }";
        let (_, refused) = app(&[("routes/web.php", file)], routes(), |_| ());
        assert_eq!(refused, one("api/ports", "CORS settings"));
        let read = "<?php\n$paths = config('cors.paths'); $all = config()->get('cors'); $seen['cors'] = 1;";
        let (settings, refused) = app(&[("routes/web.php", read)], routes(), |_| ());
        assert_eq!((settings.cors, refused), (Cors::Default, Vec::new()));
    }

    /// fruitcake/php-cors takes `allowedOrigins` over `allowed_origins`, which is `*` here.
    #[test]
    fn a_cors_option_under_another_name_is_a_501() {
        for (key, php, value) in [
            (
                "allowedOrigins",
                "['https://quay.example']",
                json!(["https://quay.example"]),
            ),
            ("supportsCredentials", "false", json!(false)),
            ("maxAge", "5", json!(5)),
            ("origins", "[]", json!([])),
        ] {
            let file = format!("<?php\nreturn ['paths' => ['api/*'], '{key}' => {php}];");
            let (settings, refused) = app(&[(CORS_FILE, &file)], routes(), |v| {
                v["cors"]["config"]["paths"] = json!(["api/*"]);
                v["cors"]["config"][key] = value;
            });
            assert_eq!(unknown(&settings.cors), Some(vec!["api/*"]), "{key}");
            assert_eq!(refused, one("api/ports", "CORS settings"), "{key}");
        }
        // One a package puts there.
        let (settings, refused) = app(&[], routes(), |v| {
            v["cors"]["config"]["allowedOrigins"] = json!([]);
        });
        assert_eq!(
            (unknown(&settings.cors), refused),
            (
                Some(vec!["api/*", "sanctum/csrf-cookie"]),
                one("api/ports", "CORS settings")
            )
        );
    }
}
