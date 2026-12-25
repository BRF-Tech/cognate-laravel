//! The `web` group's CSRF middleware as the PHP app configures it: read from the app's code
//! with `file:line` evidence, like the app's global middleware (`routes.rs`, `global_middleware`).
//! Both targets check a request of the `web` group the way the app's own Laravel major does, with
//! what this module reads into [`ir::CsrfConfig`]. The major comes from php-facts
//! (`generator.laravel`, the installed `laravel/framework`), never from a guess:
//! - Laravel 13: `PreventRequestForgery::handle`
//!   (`Foundation/Http/Middleware/PreventRequestForgery.php:95-112`): a reading request, an
//!   excluded path, then the origin step (`hasValidOrigin`, `:143-160`: `Sec-Fetch-Site:
//!   same-origin` passes, `same-site` with `allowSameSite`, `originOnly` refuses the rest with
//!   `403`), then the token (`tokensMatch`, `:168-175`);
//! - Laravel 12: `VerifyCsrfToken::handle` (`Foundation/Http/Middleware/VerifyCsrfToken.php:79-95`):
//!   a reading request, an excluded path, then the token; no origin step;
//! - any other major, or none recorded: the token only, as Laravel 12 (fails closed: never the
//!   origin step). An `originOnly` configuration can't be checked without the origin step, so it
//!   is unread there (the `web` group answers 501).
//!
//! What is read, in the order PHP applies it:
//! - `bootstrap/app.php`'s `withMiddleware` closures, statement by statement:
//!   `$middleware->preventRequestForgery(except: [..], originOnly: .., allowSameSite: ..)`
//!   (`Foundation/Configuration/Middleware.php:665-675`: `except()` only when the list isn't empty,
//!   then `useOriginOnly` and `allowSameSite`, so the last call sets both),
//!   `validateCsrfTokens(except: [..])` (`:685`, the same with both false), the class's own
//!   static calls (`PreventRequestForgery::except([..])`, `::allowSameSite()`,
//!   `::useOriginOnly()`), and a group change that takes the middleware out of the `web` group or
//!   puts an app class that extends it in its place (`web(remove: ..)`, `web(replace: ..)`,
//!   `removeFromGroup('web', ..)`, `replaceInGroup('web', ..)`);
//! - that app class: its `$except` and `$addHttpCookie`, when it changes nothing else;
//! - the routes that leave the middleware out (`withoutMiddleware`), from the router
//!   (`php-facts`' `excluded_middleware`; older facts: the route files are searched, and any such
//!   call is a review entry).
//!
//! Anything else that can change the configuration (a value that isn't a literal, a call inside
//! a condition, a static call outside the closure, an app class that overrides a method) isn't
//! guessed: it goes to [`ir::CsrfConfig::unread`] and to the review list, and the generated check
//! refuses the `web` group's requests until the code owner writes it literally.

use crate::facts::Facts;
use crate::ir::CsrfConfig;
use crate::php::{Arg, Expr, Stmt};
use crate::report::Review;

/// Laravel 13's CSRF middleware and its deprecated names, which extend it unchanged
/// (`VerifyCsrfToken.php`, `ValidateCsrfToken.php`). Laravel 12 has only the two old names:
/// `VerifyCsrfToken` is the check, and the `web` group runs `ValidateCsrfToken`, which extends it.
pub const PREVENT_REQUEST_FORGERY: &str =
    "Illuminate\\Foundation\\Http\\Middleware\\PreventRequestForgery";
const VERIFY: &str = "Illuminate\\Foundation\\Http\\Middleware\\VerifyCsrfToken";
const VALIDATE: &str = "Illuminate\\Foundation\\Http\\Middleware\\ValidateCsrfToken";
const LARAVEL_ALIASES: &[&str] = &[VERIFY, VALIDATE];

/// Whether the installed Laravel is from before `PreventRequestForgery`.
fn before_13(facts: &Facts) -> bool {
    laravel_major(facts).is_some_and(|major| major < 13)
}

const BOOTSTRAP: &str = "bootstrap/app.php";

/// A route that leaves the CSRF middleware out, as the router has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExcludedRoute {
    pub domain: Option<String>,
    pub methods: Vec<String>,
    /// The PHP URI, as `route:list` prints it.
    pub uri: String,
}

/// What [`analyze`] read.
#[derive(Debug, Clone, Default)]
pub struct Read {
    /// The configuration, without `excluded_routes` (the routes module maps [`Read::excluded`]
    /// to the Laravel Rust routes).
    pub config: CsrfConfig,
    pub excluded: Vec<ExcludedRoute>,
}

/// Reads the `web` group's CSRF configuration.
pub fn analyze(facts: &Facts) -> Read {
    let mut r = Reader {
        facts,
        // `Configuration/Middleware.php` `getMiddlewareGroups()`.
        class: Some(
            if before_13(facts) {
                VALIDATE
            } else {
                PREVENT_REQUEST_FORGERY
            }
            .to_owned(),
        ),
        never_verify: Vec::new(),
        origin_only: false,
        allow_same_site: false,
        evidence: Vec::new(),
        unread: Vec::new(),
        checked_anyway: Vec::new(),
        checked_routes: Vec::new(),
    };
    r.bootstrap();
    r.elsewhere();
    let (origin_check, rules) = rules_of(facts);
    if !origin_check && r.origin_only {
        r.unread.push(format!(
            "`originOnly`: Laravel 13's PreventRequestForgery option, and {rules}: the check can't take PHP's origin-only rule without the origin step"
        ));
    }
    let mut config = CsrfConfig {
        class: r.class.clone(),
        except: Vec::new(),
        origin_only: r.origin_only,
        allow_same_site: r.allow_same_site,
        origin_check,
        rules,
        add_http_cookie: true,
        excluded_routes: Vec::new(),
        evidence: Vec::new(),
        unread: Vec::new(),
        checked_anyway: Vec::new(),
        checked_routes: Vec::new(),
    };
    if let Some(class) = r.class.clone() {
        let own = r.app_class(&class, &mut config.add_http_cookie);
        // `getExcludedPaths()` (`:295-298`): the class's own `$except`, then `except()`'s.
        config.except = own;
    }
    config.except.extend(r.never_verify.iter().cloned());
    let excluded = r.excluded_routes();
    config.evidence = r.evidence;
    config.unread = r.unread;
    config.checked_anyway = r.checked_anyway;
    config.checked_routes = r.checked_routes;
    Read { config, excluded }
}

/// The installed Laravel's major, from php-facts' `generator.laravel` (`13.45.0`, `v12.75.0`):
/// `None` when php-facts doesn't record one or it doesn't start with a number.
pub fn laravel_major(facts: &Facts) -> Option<u64> {
    let version = facts.laravel_version.as_deref()?;
    let digits: String = version
        .trim_start_matches(['v', 'V'])
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

/// Whether the check takes Laravel 13's origin step, and why: the comment the generated check
/// carries.
fn rules_of(facts: &Facts) -> (bool, String) {
    let version = facts.laravel_version.as_deref().unwrap_or("");
    match laravel_major(facts) {
        Some(13) => (
            true,
            format!(
                "php-facts records Laravel {version}: PreventRequestForgery's rules (a `Sec-Fetch-Site` that says same-origin passes before the token, PreventRequestForgery.php:143-160)"
            ),
        ),
        Some(12) => (
            false,
            format!(
                "php-facts records Laravel {version}: VerifyCsrfToken's rules (the token only, VerifyCsrfToken.php:79-95)"
            ),
        ),
        Some(_) => (
            false,
            format!(
                "php-facts records Laravel {version}, a major the generator has no CSRF rules for: the token only (it fails closed)"
            ),
        ),
        None => (
            false,
            "php-facts records no Laravel version (`generator.laravel`): the token only (it fails closed)"
                .to_owned(),
        ),
    }
}

/// The review entry for a configuration the generator couldn't read or prove, when there is one.
pub fn review(config: &CsrfConfig) -> Option<Review> {
    if config.unread.is_empty() && config.checked_anyway.is_empty() {
        return None;
    }
    let mut found = config.evidence.clone();
    found.extend(config.unread.iter().cloned());
    found.extend(config.checked_anyway.iter().cloned());
    let fix = "write the configuration literally in bootstrap/app.php's withMiddleware closure: `$middleware->preventRequestForgery(except: ['path/*'], originOnly: false, allowSameSite: false)` with literal values, and leave the middleware out of a route with `->withoutMiddleware(PreventRequestForgery::class)` on that route".to_owned();
    let facts = "generate php-facts again with this release's php/bin/cognate-facts: it records the middleware each route leaves out (`excluded_middleware`), and only those routes skip the check".to_owned();
    let (why, options, owner_fix) = if config.unread.is_empty() {
        (
            "Older php-facts don't record which routes leave the CSRF middleware out (`->withoutMiddleware(..)`), and the route files have a call that may. The generated app keeps CSRF protection when it cannot confirm an exclusion. GET, HEAD, OPTIONS and known exceptions are exempt. In Laravel 13 a valid request origin also suffices. An origin-only check can return 403. When a token is required, a missing or mismatched token can cause a 419 on a route PHP exempts. This uncertainty alone does not cause a 501.".to_owned(),
            vec![
                format!("(i) {facts}"),
                "(ii) forward the routes to the PHP app whole (http_forward)".to_owned(),
            ],
            vec![facts],
        )
    } else {
        (
            "The generated app checks the CSRF token as the app's Laravel major does (Laravel 13's PreventRequestForgery, Laravel 12's VerifyCsrfToken; the major from php-facts), with the excluded paths, `originOnly` and `allowSameSite` read from the code; a value the code computes, a call in a condition or an app class that changes the middleware's methods can't be read, and guessing would let a forged request through or refuse a good one. Until then the `web` group answers 501 (only its writes, where the visitors' session is the app's own).".to_owned(),
            vec![
                format!("(i) {fix}"),
                "(ii) forward the routes to the PHP app whole (http_forward)".to_owned(),
            ],
            vec![fix],
        )
    };
    Some(Review {
        unit: "csrf:web".to_owned(),
        kind: "csrf".to_owned(),
        question: "Which requests does the `web` group's CSRF middleware let through?".to_owned(),
        found,
        why,
        proposed: serde_json::Value::Null,
        options,
        owner_fix,
    })
}

struct Reader<'a> {
    facts: &'a Facts,
    /// The middleware the `web` group runs; `None` when the app took it out.
    class: Option<String>,
    /// `PreventRequestForgery::$neverVerify`: `except()`'s paths, `array_unique` in order.
    never_verify: Vec<String>,
    origin_only: bool,
    allow_same_site: bool,
    evidence: Vec<String>,
    unread: Vec<String>,
    /// With older php-facts: what may leave the middleware out of a route; checked
    /// anyway (`ir::CsrfConfig::checked_anyway`).
    checked_anyway: Vec<String>,
    /// (route, site) of each route those name (`ir::CsrfConfig::checked_routes`).
    checked_routes: Vec<(String, String)>,
}

impl Reader<'_> {
    /// `bootstrap/app.php`: the `withMiddleware` closures' statements, in order.
    fn bootstrap(&mut self) {
        let facts = self.facts;
        let Some(parsed) = facts.parse(BOOTSTRAP) else {
            return;
        };
        for s in &parsed.statements {
            let line = s.line();
            let mut closures: Vec<(Option<String>, Vec<Stmt>)> = Vec::new();
            let mut statics: Vec<String> = Vec::new();
            crate::php::visit_stmt(s, &mut |e| match e {
                Expr::MethodCall { method, args, .. } if method == "withMiddleware" => {
                    match args.first().map(|a| &a.value) {
                        Some(Expr::Closure(f)) => closures
                            .push((f.params.first().map(|p| p.name.clone()), f.body.clone())),
                        Some(_) => statics.push(
                            "withMiddleware() with something other than a closure".to_owned(),
                        ),
                        None => {}
                    }
                }
                Expr::StaticCall { class, method, .. } if self.is_csrf_class(class) => {
                    statics.push(format!("`{}::{method}()`", short(class)));
                }
                _ => {}
            });
            // A static call of the middleware inside a closure is read with the closure's
            // statements; one outside runs before them, at a moment the generator doesn't model.
            for (_, body) in &closures {
                for b in body {
                    crate::php::visit_stmt(b, &mut |e| {
                        if let Expr::StaticCall { class, method, .. } = e
                            && self.is_csrf_class(class)
                        {
                            let what = format!("`{}::{method}()`", short(class));
                            if let Some(at) = statics.iter().position(|x| *x == what) {
                                statics.remove(at);
                            }
                        }
                    });
                }
            }
            for what in statics {
                self.unread.push(format!("{BOOTSTRAP}:{line}: {what}"));
            }
            for (param, body) in closures {
                if let Some(param) = param {
                    for b in &body {
                        self.closure_stmt(&param, b);
                    }
                }
            }
        }
    }

    /// One statement of a `withMiddleware` closure whose parameter is `$param`.
    fn closure_stmt(&mut self, param: &str, s: &Stmt) {
        let line = s.line();
        let at = format!("{BOOTSTRAP}:{line}");
        let e = match s {
            Stmt::Expr(_, e) | Stmt::Return(_, Some(e)) => e,
            _ => {
                if self.mentions(s, param) {
                    self.unread.push(format!(
                        "{at}: a statement around the middleware configuration (a condition or a loop)"
                    ));
                }
                return;
            }
        };
        if let Some(calls) = chain(e, param) {
            for (method, args) in calls {
                self.middleware_call(&at, &method, &args);
            }
            return;
        }
        if let Expr::StaticCall {
            class,
            method,
            args,
        } = e
            && self.is_csrf_class(class)
        {
            self.static_call(&at, class, method, args);
            return;
        }
        if self.mentions(s, param) {
            self.unread.push(format!(
                "{at}: `${param}` used in a way the generator doesn't read"
            ));
        }
    }

    /// Whether a statement names `$param` or one of the CSRF classes anywhere.
    fn mentions(&self, s: &Stmt, param: &str) -> bool {
        let mut found = false;
        crate::php::visit_stmt(s, &mut |e| match e {
            Expr::Var(v) if v == param => found = true,
            Expr::ClassName(c) | Expr::StaticCall { class: c, .. } if self.is_csrf_class(c) => {
                found = true;
            }
            _ => {}
        });
        found
    }

    /// One call on the `Middleware` configuration object.
    fn middleware_call(&mut self, at: &str, method: &str, args: &[Arg]) {
        match method {
            "preventRequestForgery" | "validateCsrfTokens" => {
                let names: &[&str] = if method == "validateCsrfTokens" {
                    &["except"]
                } else {
                    &["except", "originOnly", "allowSameSite"]
                };
                let Some(values) = bind(args, names) else {
                    self.unread.push(format!(
                        "{at}: {method}() with arguments the generator doesn't read"
                    ));
                    return;
                };
                let except = match &values[0] {
                    None => Some(Vec::new()),
                    Some(e) => string_list(e),
                };
                let flag = |v: &Option<&Expr>| match v {
                    None => Some(false),
                    Some(Expr::Bool(b)) => Some(*b),
                    Some(_) => None,
                };
                let origin_only = values.get(1).map_or(Some(false), flag);
                let allow_same_site = values.get(2).map_or(Some(false), flag);
                let (Some(except), Some(origin_only), Some(allow_same_site)) =
                    (except, origin_only, allow_same_site)
                else {
                    self.unread.push(format!(
                        "{at}: {method}() with a value that isn't a literal"
                    ));
                    return;
                };
                self.except(&except);
                self.origin_only = origin_only;
                self.allow_same_site = allow_same_site;
                self.evidence.push(format!(
                    "{at}: {method}(except: [{}]{})",
                    quoted(&except),
                    if method == "validateCsrfTokens" {
                        String::new()
                    } else {
                        format!(", originOnly: {origin_only}, allowSameSite: {allow_same_site}")
                    }
                ));
            }
            "web" => {
                let Some(values) = bind(args, &["append", "prepend", "remove", "replace"]) else {
                    self.unread.push(format!(
                        "{at}: web() with arguments the generator doesn't read"
                    ));
                    return;
                };
                for (i, v) in values.iter().enumerate() {
                    let Some(v) = v else { continue };
                    match i {
                        2 => self.group_remove(at, v),
                        3 => self.group_replace(at, v),
                        _ => self.group_add(at, v),
                    }
                }
            }
            "removeFromGroup"
            | "replaceInGroup"
            | "appendToGroup"
            | "prependToGroup"
            | "insertBeforeInGroup"
            | "insertAfterInGroup"
            | "group" => match args.first().map(|a| &a.value) {
                Some(Expr::Str(g)) if g != "web" => {}
                Some(Expr::Str(_)) => {
                    let arg = |i: usize| args.get(i).map(|a| &a.value);
                    match method {
                        "removeFromGroup" => {
                            if let Some(v) = arg(1) {
                                self.group_remove(at, v);
                            }
                        }
                        "replaceInGroup" => match (arg(1), arg(2)) {
                            (Some(search), Some(replace)) => {
                                let pair = Expr::Array(vec![crate::php::ArrayItem {
                                    key: Some(search.clone()),
                                    value: replace.clone(),
                                    spread: false,
                                }]);
                                self.group_replace(at, &pair);
                            }
                            _ => self.unread.push(format!("{at}: {method}('web', ..)")),
                        },
                        "appendToGroup" | "prependToGroup" => {
                            if let Some(v) = arg(1) {
                                self.group_add(at, v);
                            }
                        }
                        "insertBeforeInGroup" | "insertAfterInGroup" => {
                            if let Some(v) = arg(2) {
                                self.group_add(at, v);
                            }
                        }
                        _ => self.group_define(at, arg(1)),
                    }
                }
                _ => self
                    .unread
                    .push(format!("{at}: {method}() on a group the code computes")),
            },
            // Aliases and the priority list name the middleware without changing the group.
            "alias" | "priority" | "prependToPriorityList" | "appendToPriorityList" => {}
            _ => {
                if args.iter().any(|a| self.names_csrf(&a.value)) {
                    self.unread
                        .push(format!("{at}: {method}() with the CSRF middleware"));
                }
            }
        }
    }

    /// `PreventRequestForgery::except([..])` and the other static setters, inside the closure.
    fn static_call(&mut self, at: &str, class: &str, method: &str, args: &[Arg]) {
        let what = format!("`{}::{method}()`", short(class));
        fn one(args: &[Arg]) -> Option<Option<&Expr>> {
            match args {
                [] => Some(None),
                [a] if a.name.is_none() && !a.spread => Some(Some(&a.value)),
                _ => None,
            }
        }
        let ok = match (method, one(args)) {
            ("except", Some(Some(v))) => {
                match string_list(v).or_else(|| v.as_str().map(|s| vec![s.to_owned()])) {
                    Some(list) => {
                        self.except(&list);
                        true
                    }
                    None => false,
                }
            }
            ("allowSameSite", Some(None)) => {
                self.allow_same_site = true;
                true
            }
            ("useOriginOnly", Some(None)) => {
                self.origin_only = true;
                true
            }
            ("allowSameSite", Some(Some(Expr::Bool(b)))) => {
                self.allow_same_site = *b;
                true
            }
            ("useOriginOnly", Some(Some(Expr::Bool(b)))) => {
                self.origin_only = *b;
                true
            }
            _ => false,
        };
        if ok {
            self.evidence.push(format!("{at}: {what}"));
        } else {
            self.unread.push(format!("{at}: {what}"));
        }
    }

    /// `PreventRequestForgery::except()`: `array_values(array_unique(array_merge(..)))`.
    fn except(&mut self, paths: &[String]) {
        for p in paths {
            if !self.never_verify.contains(p) {
                self.never_verify.push(p.clone());
            }
        }
    }

    /// `group('web', [..])`: the group as the app lists it (`Middleware.php:275-282`, merged over
    /// Laravel's in `getMiddlewareGroups`).
    fn group_define(&mut self, at: &str, v: Option<&Expr>) {
        let Some(classes) = v.and_then(class_list) else {
            self.unread.push(format!(
                "{at}: the `web` group defined with a list the code computes"
            ));
            return;
        };
        let csrf: Vec<String> = classes
            .into_iter()
            .filter(|c| self.is_csrf_class(c))
            .collect();
        match csrf.as_slice() {
            [] => {
                self.class = None;
                self.evidence.push(format!(
                    "{at}: the `web` group defined without a CSRF middleware"
                ));
            }
            [one] => {
                self.evidence.push(format!(
                    "{at}: the `web` group defined with `{}`",
                    short(one)
                ));
                self.class = Some(one.clone());
            }
            _ => self.unread.push(format!(
                "{at}: the `web` group defined with more than one CSRF middleware"
            )),
        }
    }

    fn group_remove(&mut self, at: &str, v: &Expr) {
        let Some(classes) = class_list(v) else {
            if self.may_name_csrf(v) {
                self.unread.push(format!(
                    "{at}: a removal from the `web` group the code computes"
                ));
            }
            return;
        };
        if let Some(current) = self.class.clone()
            && classes.contains(&current)
        {
            self.class = None;
            self.evidence.push(format!(
                "{at}: `{}` taken out of the `web` group",
                short(&current)
            ));
        } else if classes.iter().any(|c| self.is_csrf_class(c)) {
            self.unread.push(format!(
                "{at}: a CSRF middleware removed from the `web` group that isn't the one it runs"
            ));
        }
    }

    fn group_replace(&mut self, at: &str, v: &Expr) {
        let Expr::Array(items) = v else {
            if self.may_name_csrf(v) {
                self.unread.push(format!(
                    "{at}: a replacement in the `web` group the code computes"
                ));
            }
            return;
        };
        for item in items {
            let search = item.key.as_ref().and_then(class_name);
            let replace = class_name(&item.value);
            match (search, replace) {
                (Some(search), Some(replace))
                    if Some(&search) == self.class.as_ref() && self.is_csrf_class(&replace) =>
                {
                    self.evidence.push(format!(
                        "{at}: the `web` group runs `{}` in place of `{}`",
                        short(&replace),
                        short(&search)
                    ));
                    self.class = Some(replace);
                }
                (Some(search), Some(replace))
                    if !self.is_csrf_class(&search) && !self.is_csrf_class(&replace) => {}
                _ => self.unread.push(format!(
                    "{at}: a replacement of the CSRF middleware in the `web` group the generator doesn't read"
                )),
            }
        }
    }

    fn group_add(&mut self, at: &str, v: &Expr) {
        match class_list(v) {
            Some(classes) if !classes.iter().any(|c| self.is_csrf_class(c)) => {}
            Some(_) => self.unread.push(format!(
                "{at}: a second CSRF middleware added to the `web` group"
            )),
            None => {
                if self.may_name_csrf(v) {
                    self.unread.push(format!(
                        "{at}: middleware added to the `web` group the code computes"
                    ));
                }
            }
        }
    }

    /// Static calls of the CSRF middleware outside `bootstrap/app.php` (a service provider, a
    /// route file): they run after the `withMiddleware` closure, or only on some requests.
    fn elsewhere(&mut self) {
        let facts = self.facts;
        let mut files = facts.php_files_in("app/Providers");
        files.extend(facts.php_files_in("routes"));
        for file in files {
            let Some(parsed) = facts.parse(&file) else {
                continue;
            };
            let mut found: Vec<(u32, String)> = Vec::new();
            let methods = parsed
                .classes
                .iter()
                .flat_map(|c| c.methods.iter())
                .flat_map(|m| m.body.iter());
            for s in parsed.statements.iter().chain(methods) {
                let line = s.line();
                crate::php::visit_stmt(s, &mut |e| {
                    if let Expr::StaticCall { class, method, .. } = e
                        && self.is_csrf_class(class)
                        && method != "class"
                    {
                        found.push((line, format!("`{}::{method}()`", short(class))));
                    }
                });
            }
            for (line, what) in found {
                self.unread.push(format!("{file}:{line}: {what}"));
            }
        }
    }

    /// The `$except` and `$addHttpCookie` of the app class the `web` group runs, when it changes
    /// nothing else of the middleware.
    fn app_class(&mut self, class: &str, add_http_cookie: &mut bool) -> Vec<String> {
        if class == PREVENT_REQUEST_FORGERY || LARAVEL_ALIASES.contains(&class) {
            return Vec::new();
        }
        let facts = self.facts;
        let Some((file, parsed)) = facts.class(class) else {
            self.unread
                .push(format!("`{class}`: the class isn't in the app's code"));
            return Vec::new();
        };
        let Some(c) = parsed.class(class) else {
            return Vec::new();
        };
        let at = format!("{file}:{}", c.line);
        let parent_ok = c
            .extends
            .as_deref()
            .map(|p| p.trim_start_matches('\\'))
            .is_some_and(|p| p == PREVENT_REQUEST_FORGERY || LARAVEL_ALIASES.contains(&p));
        if !parent_ok {
            self.unread.push(format!(
                "{at}: `{}` doesn't extend Laravel's CSRF middleware directly",
                short(class)
            ));
        }
        if !c.traits.is_empty() {
            self.unread
                .push(format!("{at}: `{}` uses a trait", short(class)));
        }
        for m in &c.methods {
            self.unread.push(format!(
                "{file}:{}: `{}` overrides {}()",
                m.line,
                short(class),
                m.name
            ));
        }
        let mut own = Vec::new();
        for p in &c.properties {
            let pat = format!("{file}:{}", p.line);
            match (p.name.as_str(), p.is_static, &p.default) {
                ("except", false, Some(v)) => match string_list(v) {
                    Some(list) => {
                        self.evidence
                            .push(format!("{pat}: `$except = [{}]`", quoted(&list)));
                        own = list;
                    }
                    None => self
                        .unread
                        .push(format!("{pat}: `$except` isn't a list of literal paths")),
                },
                ("addHttpCookie", false, Some(Expr::Bool(b))) => {
                    *add_http_cookie = *b;
                    self.evidence.push(format!("{pat}: `$addHttpCookie = {b}`"));
                }
                ("addHttpCookie", _, _) | ("except", _, _) => self
                    .unread
                    .push(format!("{pat}: `${}` isn't a literal", p.name)),
                ("neverVerify" | "allowSameSite" | "originOnly", _, _) => self.unread.push(
                    format!("{pat}: `${}` declared again in the app class", p.name),
                ),
                _ => {}
            }
        }
        own
    }

    /// The routes that leave the middleware out, from the router; with facts from before
    /// php-facts recorded them, every `withoutMiddleware()` in the route files that may name it
    /// is a review entry.
    fn excluded_routes(&mut self) -> Vec<ExcludedRoute> {
        let facts = self.facts;
        let Some(class) = self.class.clone() else {
            return Vec::new();
        };
        let recorded = facts.routes.iter().any(|r| r.excluded_middleware.is_some());
        if !recorded {
            for file in facts.php_files_in("routes") {
                let Some(parsed) = facts.parse(&file) else {
                    continue;
                };
                // `withRouting(api: ..)` loads routes/api.php under `api`; the others as written.
                let base = if file == "routes/api.php" { "api" } else { "" };
                let mut sites: Vec<Site> = Vec::new();
                self.route_sites(&parsed.statements, Some(base.to_owned()), None, &mut sites);
                for site in sites {
                    let line = site.line;
                    let routes: Vec<String> =
                        site.routes.iter().map(|r| self.route_label(r)).collect();
                    for r in &routes {
                        self.checked_routes
                            .push((r.clone(), format!("{file}:{line}")));
                    }
                    let tail = "The generated app keeps CSRF protection. A request PHP accepts can receive 419 if a required token is missing or invalid.";
                    self.checked_anyway.push(match (routes.is_empty(), site.unnamed) {
                        (false, false) => format!(
                            "{file}:{line}: `withoutMiddleware()` may leave the CSRF middleware out of {}. {tail}",
                            routes.join(", ")
                        ),
                        (false, true) => format!(
                            "{file}:{line}: `withoutMiddleware()` may leave the CSRF middleware out of {}, and of routes the route file doesn't let the generator name (for those, the site only). {tail}",
                            routes.join(", ")
                        ),
                        (true, _) => format!(
                            "{file}:{line}: `withoutMiddleware()` may leave the CSRF middleware out of routes the generator can't name from older php-facts (the site only). {tail}"
                        ),
                    });
                }
            }
            return Vec::new();
        }
        let mut out = Vec::new();
        for r in &facts.routes {
            let Some(excluded) = &r.excluded_middleware else {
                continue;
            };
            // Router::gatherRouteMiddleware: a middleware is left out when it is named, or when
            // its class extends one that is.
            if excluded.iter().any(|x| {
                let x = x.trim_start_matches('\\');
                x == class || self.extends(&class, x)
            }) {
                self.evidence.push(format!(
                    "route {}: withoutMiddleware(`{}`)",
                    r.label(),
                    short(&class)
                ));
                out.push(ExcludedRoute {
                    domain: r.domain.clone(),
                    methods: r.methods.clone(),
                    uri: r.uri.clone(),
                });
            }
        }
        out
    }

    /// The `withoutMiddleware()` sites of a route file's statements that may name the CSRF
    /// middleware, each with the routes it covers as the file writes them (`prefix` is the
    /// enclosing groups' literal prefix, `None` when one isn't literal; `inherited` the site of an
    /// enclosing group whose chain leaves the middleware out).
    fn route_sites(
        &self,
        stmts: &[Stmt],
        prefix: Option<String>,
        inherited: Option<usize>,
        sites: &mut Vec<Site>,
    ) {
        for s in stmts {
            let line = s.line();
            let mentions = self.leaves_csrf_out(s);
            let Stmt::Expr(_, e) = s else {
                if mentions {
                    sites.push(Site::unnamed(line));
                } else if let Some(at) = inherited {
                    sites[at].unnamed = true;
                }
                continue;
            };
            let Some((root, calls)) = route_chain(e) else {
                if mentions {
                    sites.push(Site::unnamed(line));
                }
                continue;
            };
            let own = calls.iter().chain(std::iter::once(&root)).any(|(m, args)| {
                m == "withoutMiddleware" && args.iter().any(|a| self.may_name_csrf(&a.value))
            });
            let site = if own {
                sites.push(Site {
                    line,
                    routes: Vec::new(),
                    unnamed: false,
                });
                Some(sites.len() - 1)
            } else {
                inherited
            };
            // The chain's own prefix: `prefix('x')`, `group(['prefix' => 'x'], ..)`.
            let mut here = prefix.clone();
            for (m, args) in std::iter::once(&root).chain(calls.iter()) {
                let p = match (m.as_str(), args.first().map(|a| &a.value)) {
                    ("prefix", Some(Expr::Str(p))) => Some(Some(p.clone())),
                    ("prefix", _) => Some(None),
                    ("group", Some(Expr::Array(items))) => items
                        .iter()
                        .find(|i| i.key.as_ref().and_then(Expr::as_str) == Some("prefix"))
                        .map(|i| i.value.as_str().map(str::to_owned)),
                    _ => None,
                };
                match p {
                    Some(Some(p)) => here = here.map(|h| join_uri(&h, &p)),
                    Some(None) => here = None,
                    None => {}
                }
            }
            let group = std::iter::once(&root)
                .chain(calls.iter())
                .find(|(m, _)| m == "group")
                .and_then(|(_, args)| match args.last().map(|a| &a.value) {
                    Some(Expr::Closure(f)) => Some(f.body.clone()),
                    _ => None,
                });
            if let Some(body) = group {
                self.route_sites(&body, here, site, sites);
                continue;
            }
            let Some(at) = site else { continue };
            let (verbs, uri) = match (root.0.as_str(), &root.1[..]) {
                (
                    v @ ("get" | "post" | "put" | "patch" | "delete" | "options" | "any"),
                    [u, ..],
                ) => (vec![v.to_ascii_uppercase()], u.value.as_str()),
                ("match", [m, u, ..]) => (
                    string_list(&m.value)
                        .unwrap_or_default()
                        .iter()
                        .map(|v| v.to_ascii_uppercase())
                        .collect(),
                    u.value.as_str(),
                ),
                _ => (Vec::new(), None),
            };
            match (uri, &here) {
                (Some(uri), Some(p)) if !verbs.is_empty() => {
                    sites[at].routes.push((verbs, join_uri(p, uri)));
                }
                _ => sites[at].unnamed = true,
            }
        }
    }

    /// Whether a statement calls `withoutMiddleware()` with what may be the CSRF middleware.
    fn leaves_csrf_out(&self, s: &Stmt) -> bool {
        let mut hit = false;
        crate::php::visit_stmt(s, &mut |e| {
            let args = match e {
                Expr::MethodCall { method, args, .. } | Expr::StaticCall { method, args, .. }
                    if method == "withoutMiddleware" =>
                {
                    args
                }
                _ => return,
            };
            if args.iter().any(|a| self.may_name_csrf(&a.value)) {
                hit = true;
            }
        });
        hit
    }

    /// A route a site covers, as php-facts names it (`POST feeds/telescope`), or as the route file
    /// writes it when php-facts has no such route.
    fn route_label(&self, (verbs, uri): &(Vec<String>, String)) -> String {
        let any = verbs.iter().any(|v| v == "ANY");
        self.facts
            .routes
            .iter()
            .find(|r| {
                r.uri.trim_matches('/') == uri.trim_matches('/')
                    && (any || r.methods.iter().any(|m| verbs.contains(m)))
            })
            .map(|r| r.label())
            .unwrap_or_else(|| format!("{} {uri} (as the route file writes it)", verbs.join("|")))
    }

    /// Whether `class` extends `parent`, through the app's classes (`Facts::ancestors`) and
    /// Laravel's names: each of `LARAVEL_ALIASES` extends `PreventRequestForgery`; on Laravel 12
    /// `ValidateCsrfToken` extends `VerifyCsrfToken`, which extends nothing.
    fn extends(&self, class: &str, parent: &str) -> bool {
        let mut chain = vec![class.to_owned()];
        chain.extend(self.facts.ancestors(class));
        let last = chain.last().map_or("", String::as_str);
        if before_13(self.facts) {
            if last == VALIDATE {
                chain.push(VERIFY.to_owned());
            }
        } else if LARAVEL_ALIASES.contains(&last) {
            chain.push(PREVENT_REQUEST_FORGERY.to_owned());
        }
        chain[1..].iter().any(|p| p == parent)
    }

    /// Laravel's CSRF middleware, one of its names, or an app class that extends one.
    fn is_csrf_class(&self, class: &str) -> bool {
        let class = class.trim_start_matches('\\');
        class == PREVENT_REQUEST_FORGERY
            || LARAVEL_ALIASES.contains(&class)
            || ((class.starts_with("App\\") || class.starts_with("Modules\\"))
                && (self.extends(class, PREVENT_REQUEST_FORGERY)
                    || self.extends(class, VERIFY)
                    || self.extends(class, VALIDATE)))
    }

    /// Whether a literal value names a CSRF class.
    fn names_csrf(&self, v: &Expr) -> bool {
        let mut found = false;
        crate::php::visit_expr(v, &mut |e| {
            if let Expr::ClassName(c) = e
                && self.is_csrf_class(c)
            {
                found = true;
            }
            if let Expr::Str(s) = e
                && self.is_csrf_class(s)
            {
                found = true;
            }
        });
        found
    }

    /// Whether a value may name a CSRF class: it names one, or it isn't a literal list of names.
    fn may_name_csrf(&self, v: &Expr) -> bool {
        self.names_csrf(v) || class_list(v).is_none()
    }
}

/// A `withoutMiddleware()` call that may name the CSRF middleware, in a route file read with
/// older php-facts, and the routes it covers.
struct Site {
    line: u32,
    /// (methods, URI) of each route the route file lets the generator name.
    routes: Vec<(Vec<String>, String)>,
    /// It covers routes (too) that the generator can't name.
    unnamed: bool,
}

impl Site {
    fn unnamed(line: u32) -> Self {
        Site {
            line,
            routes: Vec::new(),
            unnamed: true,
        }
    }
}

/// A chain on the `Route` facade (`Route::post('x', ..)->name(..)->withoutMiddleware(..)`): the
/// static call it starts with and the calls after it, in order.
#[allow(clippy::type_complexity)]
fn route_chain(e: &Expr) -> Option<((String, Vec<Arg>), Vec<(String, Vec<Arg>)>)> {
    let mut calls = Vec::new();
    let mut e = e;
    loop {
        match e {
            Expr::MethodCall {
                object,
                method,
                args,
                ..
            } => {
                calls.push((method.clone(), args.clone()));
                e = object;
            }
            Expr::StaticCall {
                class,
                method,
                args,
            } if short(class) == "Route" => {
                calls.reverse();
                return Some(((method.clone(), args.clone()), calls));
            }
            _ => return None,
        }
    }
}

/// `prefix` and `uri` joined as Laravel's router joins a group's prefix and a route's URI.
fn join_uri(prefix: &str, uri: &str) -> String {
    let p = prefix.trim_matches('/');
    let u = uri.trim_matches('/');
    match (p.is_empty(), u.is_empty()) {
        (true, _) => u.to_owned(),
        (false, true) => p.to_owned(),
        (false, false) => format!("{p}/{u}"),
    }
}

/// The calls of a chain on `$param` (`$middleware->a(..)->b(..)`), in the order they run.
pub(crate) fn chain(e: &Expr, param: &str) -> Option<Vec<(String, Vec<Arg>)>> {
    let mut calls = Vec::new();
    let mut e = e;
    loop {
        match e {
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } => {
                calls.push((method.clone(), args.clone()));
                e = object;
            }
            Expr::Var(v) if v == param && !calls.is_empty() => {
                calls.reverse();
                return Some(calls);
            }
            _ => return None,
        }
    }
}

/// A call's arguments bound to its parameters, positional or named; `None` with a spread or an
/// unknown name. A parameter that isn't given is `None`.
pub(crate) fn bind<'a>(args: &'a [Arg], names: &[&str]) -> Option<Vec<Option<&'a Expr>>> {
    let mut out: Vec<Option<&Expr>> = vec![None; names.len()];
    for (i, a) in args.iter().enumerate() {
        if a.spread {
            return None;
        }
        let at = match &a.name {
            Some(n) => names.iter().position(|x| x == n)?,
            None => i,
        };
        if at >= names.len() || out[at].is_some() {
            return None;
        }
        out[at] = Some(&a.value);
    }
    Some(out)
}

/// A literal list of strings (`['webhooks/*', 'pay']`); a list's keys don't matter
/// (`array_merge`, `Arr::wrap`).
pub(crate) fn string_list(e: &Expr) -> Option<Vec<String>> {
    let Expr::Array(items) = e else {
        return None;
    };
    items
        .iter()
        .map(|i| {
            if i.spread {
                return None;
            }
            i.value.as_str().map(str::to_owned)
        })
        .collect()
}

/// A class name a literal gives (`X::class` or a string).
fn class_name(e: &Expr) -> Option<String> {
    match e {
        Expr::ClassName(c) | Expr::Str(c) => Some(c.trim_start_matches('\\').to_owned()),
        _ => None,
    }
}

/// A literal class name or list of them (`Arr::wrap`).
fn class_list(e: &Expr) -> Option<Vec<String>> {
    if let Some(c) = class_name(e) {
        return Some(vec![c]);
    }
    let Expr::Array(items) = e else {
        return None;
    };
    items
        .iter()
        .map(|i| if i.spread { None } else { class_name(&i.value) })
        .collect()
}

fn short(class: &str) -> &str {
    class.rsplit('\\').next().unwrap_or(class)
}

fn quoted(list: &[String]) -> String {
    list.iter()
        .map(|p| format!("'{p}'"))
        .collect::<Vec<_>>()
        .join(", ")
}
