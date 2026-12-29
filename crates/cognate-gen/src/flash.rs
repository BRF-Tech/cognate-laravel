//! php-session-csrf, fail closed (B''): which `web` routes the Rust app answers may show what PHP flashed for
//! the request (`old()`, the validation errors, a status line). PHP's StartSession ages the flash
//! on every `web` request (`Store::save`, Store.php:181-185), and so does `session/touch`, as one
//! request of PHP's would: the request that follows a redirect with a flash consumes it. A page
//! whose every read of it is known by its key asks the touch for those keys and shows them. Any
//! other page that may show it answers an explicit `500` when PHP's flash was there
//! (`flash_consumed`), never a page without it. Every other route drops the flash, as PHP does on
//! a page that doesn't show it.
//!
//! A route is a reader unless the generator proves it isn't: its handler is translated in full
//! (no stub, no cut, no path that fails closed at run time), so are the app functions it calls,
//! every middleware on it runs translated code (no stand-in), and every view it renders (and the
//! views those use) is converted without `old()`, with no view composer the app or a package
//! registers. Unknown is a reader: a gap, an unresolved or computed view, a stand-in, a composer.
//! Session reads in a handler, `session()` and `$errors` in a view, `@error`, components and
//! `@livewire` are gaps today, so they make the handler or the view untranslated.
//!
//! What a page's handler may leave in PHP's session is here too ([`writers`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use regex::Regex;

use crate::body::app::AppE;
use crate::body::redirect::Flash;
use crate::body::{AppFn, Body, E, HParam, S, walk};
use crate::facts::Facts;
use crate::ir;
use crate::view_files::Views;

/// A validation failure can redirect to a page served by this app even when the
/// validation isn't the handler's first action. Keep local form history for web
/// controllers with inputs, including handlers under a route dispatcher. Reading
/// flash alone (or validating only API requests) doesn't require that history.
pub fn needs_form_history(app: &ir::App) -> bool {
    // routes.rs groups each controller's validated inputs under "{module}_inputs".
    let validates = |module: &str| {
        app.inputs
            .iter()
            .any(|m| m.module.strip_suffix("_inputs") == Some(module) && !m.inputs.is_empty())
    };
    !app.validates_first.is_empty()
        || app.routes.web.iter().any(|r| match &r.target {
            ir::RouteTarget::Handler { module, .. } => validates(module),
            ir::RouteTarget::Dispatch { function } => app.dispatchers.iter().any(|d| {
                &d.function == function && d.candidates.iter().any(|c| validates(&c.module))
            }),
        })
}

/// The `web` pages a guest is sent to the login from before anything else runs: `auth` comes first, and
/// nothing of the app's decides what its exception answers. The touch keeps their address for
/// `redirect()->intended()` in the save it makes anyway; after any other page that is a save more.
pub fn guest_pages(app: &ir::App) -> impl Iterator<Item = &ir::Route> {
    let plain = app.http.login.is_some()
        && app.error_render.as_ref().is_none_or(Vec::is_empty)
        && app
            .error_json
            .as_ref()
            .is_some_and(|json| json.json_when.is_none());
    app.routes.web.iter().filter(move |r| {
        plain
            && r.methods.iter().any(|m| m == "GET")
            && r.middleware.first() == Some(&ir::MiddlewareRef::Authenticate)
    })
}

/// The `web` routes that certainly ask who is logged in: they run `auth`, `guest` or `verified`.
pub fn user_pages(app: &ir::App) -> impl Iterator<Item = &ir::Route> {
    use ir::MiddlewareRef as M;
    let asks = |m: &M| match m {
        M::Authenticate
        | M::RedirectIfAuthenticated
        | M::RequireVerifiedEmail
        | M::RequireVerifiedUser => true,
        M::Stub(name) => name == ir::GUEST_MIDDLEWARE,
        _ => false,
    };
    let asked = app.bridge.session_user.is_some();
    let web = app.routes.web.iter();
    web.filter(move |r| asked && r.middleware.iter().any(asks))
}

/// What the analysis reads.
pub struct Inputs<'a> {
    pub routes: &'a ir::Routes,
    pub dispatchers: &'a [ir::Dispatcher],
    pub handlers: &'a [ir::HandlerModule],
    pub middleware: &'a [ir::MiddlewareStub],
    pub app_fns: &'a [AppFn],
    /// Where the app or a package registers a view composer, creator or shared data
    /// ([`view_composers`]).
    pub composers: &'a [String],
}

/// The `web` routes that may show PHP's flash, each with why.
pub fn readers(input: &Inputs<'_>, views: &Views<'_>) -> Vec<ir::FlashReader> {
    let mut a = Analysis {
        input,
        views,
        handlers: BTreeMap::new(),
        fns: BTreeMap::new(),
        keys: std::cell::RefCell::default(),
    };
    let mut out = Vec::new();
    for r in &input.routes.web {
        let why = a.route(r);
        if !why.is_empty() {
            out.push(ir::FlashReader {
                methods: r.methods.clone(),
                uri: r.uri.clone(),
                domain: r.domain.clone(),
                keys: a.keys_of(&why),
                why,
            });
        }
        if let ir::RouteTarget::Dispatch { function } = &r.target
            && let Some(bare) = input
                .dispatchers
                .iter()
                .find(|d| &d.function == function)
                .and_then(|d| d.bare_uri.clone())
        {
            let why = a.route(r);
            if !why.is_empty() {
                out.push(ir::FlashReader {
                    methods: r.methods.clone(),
                    uri: bare,
                    domain: r.domain.clone(),
                    keys: a.keys_of(&why),
                    why,
                });
            }
        }
    }
    out
}

/// The `web` pages whose handler, or an app function it calls, may leave something in PHP's session
/// ([`ir::SessionWriter`]).
pub fn writers(input: &Inputs<'_>) -> Vec<ir::SessionWriter> {
    let leaves = |module: &str, function: &str| {
        input
            .handlers
            .iter()
            .filter(|m| m.module == module)
            .flat_map(|m| &m.handlers)
            .filter(|h| h.function == function)
            .any(|h| {
                let Body::Translated(t) = &h.body else {
                    return false;
                };
                t.params.iter().any(|p| matches!(p, HParam::Valid { .. }))
                    || leaves_session(input.app_fns, &t.stmts)
            })
    };
    let mut out = Vec::new();
    for r in &input.routes.web {
        if !r.methods.iter().any(|m| m == "GET") {
            continue;
        }
        let bare = match &r.target {
            ir::RouteTarget::Handler { module, function } => {
                leaves(module, function).then_some(None)
            }
            ir::RouteTarget::Dispatch { function } => input
                .dispatchers
                .iter()
                .find(|d| &d.function == function)
                .filter(|d| d.candidates.iter().any(|c| leaves(&c.module, &c.function)))
                .map(|d| d.bare_uri.clone()),
        };
        if let Some(bare) = bare {
            for uri in std::iter::once(r.uri.clone()).chain(bare) {
                out.push(ir::SessionWriter {
                    methods: r.methods.clone(),
                    uri,
                    domain: r.domain.clone(),
                });
            }
        }
    }
    out
}

/// Whether the statements, or an app function they call, may leave something in PHP's session.
pub(crate) fn leaves_session(app_fns: &[AppFn], stmts: &[S]) -> bool {
    let mut found = false;
    let mut seen = BTreeSet::new();
    let mut bodies = vec![stmts];
    while let Some(body) = bodies.pop() {
        walk::each_call_in_stmts(body, &mut |v| match v {
            walk::Visit::Leaves(_) => found = true,
            walk::Visit::Call { function, .. } if seen.insert(function.to_owned()) => {
                bodies.extend(
                    app_fns
                        .iter()
                        .find(|f| f.rust == function || f.key == function)
                        .and_then(|f| f.body.as_deref().ok()),
                );
            }
            _ => {}
        });
    }
    found
}

/// The keys the handlers' redirects flash with `->with()`.
pub fn written(handlers: &[ir::HandlerModule]) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    for h in handlers.iter().flat_map(|m| &m.handlers) {
        if let Body::Translated(t) = &h.body {
            walk::each_call_in_stmts(&t.stmts, &mut |v| {
                if let walk::Visit::Leaves(flash) = v {
                    keys.extend(flash.iter().filter_map(|f| match f {
                        Flash::With { key, .. } => Some(key.clone()),
                        Flash::Errors(_) | Flash::Input(_) => None,
                    }));
                }
            });
        }
    }
    keys
}

/// The session's key for what a view reads of the flash (`view_files::Entry::flash`).
fn key_of(place: &str) -> Option<String> {
    let (_, what) = place.split_once(": ")?;
    if what.starts_with("old(") {
        return Some(INPUT.to_owned());
    }
    if what == ERRORS_READ {
        return Some(ERRORS.to_owned());
    }
    let key = what.strip_prefix("session('")?.strip_suffix("')")?;
    // What PHP's session keeps for itself, and a login, never leaves it (`SessionFlash::allow`).
    let own = ["_", "login_", "password_hash_"];
    key.split('.')
        .next()
        .filter(|k| *k != "url" && !own.iter().any(|o| k.starts_with(o)))
        .map(str::to_owned)
}

/// The session's key for `old()`.
pub const INPUT: &str = "_old_input";

/// The session's key for `$errors`.
pub const ERRORS: &str = "errors";

/// A view's read of `$errors` or `@error`.
pub const ERRORS_READ: &str = "$errors";

/// The `web` routes whose first validation runs before anything is written
/// ([`ir::ValidatesFirst`]): the handler's first statement after its route bindings validates, and
/// every middleware on the route is Laravel's own check or a translated one that writes nothing
/// and calls none of the app's functions.
pub fn validates_first(
    facts: &Facts,
    routes: &ir::Routes,
    handlers: &[ir::HandlerModule],
    middleware: &[ir::MiddlewareStub],
) -> Vec<ir::ValidatesFirst> {
    let quiet = |path: &str| {
        let module = path.split("::").next().unwrap_or(path);
        middleware
            .iter()
            .find(|s| s.module == module)
            .is_some_and(|s| writes_nothing(facts, s))
    };
    let mut out = Vec::new();
    for r in &routes.web {
        let ir::RouteTarget::Handler { module, function } = &r.target else {
            continue;
        };
        let first = handlers
            .iter()
            .filter(|m| &m.module == module)
            .flat_map(|m| &m.handlers)
            .any(|h| &h.function == function && starts_with_validation(&h.body));
        let quiet = r.middleware.iter().all(|m| match m {
            ir::MiddlewareRef::Stub(path) => quiet(path),
            _ => true,
        });
        if first && quiet {
            out.push(ir::ValidatesFirst {
                methods: r.methods.clone(),
                uri: r.uri.clone(),
                domain: r.domain.clone(),
            });
        }
    }
    out
}

fn starts_with_validation(body: &Body) -> bool {
    let Body::Translated(t) = body else {
        return false;
    };
    t.params.iter().any(|p| matches!(p, HParam::Valid { .. }))
        || matches!(
            t.stmts.get(t.bindings()),
            Some(S::Let { value: E::App(e), .. })
                if matches!(&**e, AppE::Validated { .. } | AppE::ValidatedJson { .. })
        )
}

pub(crate) fn writes_nothing(facts: &Facts, stub: &ir::MiddlewareStub) -> bool {
    let Some(stmts) = &stub.body else {
        return false;
    };
    if stub.source.is_none() {
        // The route's bindings, looked up before its middleware (`Router::bind_first`).
        return true;
    }
    let Some((_, parsed)) = facts.class(&stub.php_class) else {
        return false;
    };
    let Some(class) = parsed.class(&stub.php_class) else {
        return false;
    };
    let injected = crate::body::injected(class);
    walk::renders(stmts).calls.is_empty()
        && class
            .method("handle")
            .is_some_and(|h| !h.body.iter().any(|s| crate::body::php_writes(s, &injected)))
}

struct Analysis<'a, 'v> {
    input: &'a Inputs<'a>,
    views: &'a Views<'v>,
    /// (module, function) -> why.
    handlers: BTreeMap<(String, String), Vec<String>>,
    /// App function (key or Rust name) -> (why, renders a view).
    fns: BTreeMap<String, (Vec<String>, bool)>,
    /// A reason that is one view's read of the flash -> the key it reads.
    keys: std::cell::RefCell<BTreeMap<String, String>>,
}

impl Analysis<'_, '_> {
    /// The keys a page reads, when each of its reasons is a read of a known one.
    fn keys_of(&self, why: &[String]) -> Option<Vec<String>> {
        let known = self.keys.borrow();
        let keys: Option<BTreeSet<String>> = why.iter().map(|w| known.get(w).cloned()).collect();
        keys.map(|keys| keys.into_iter().collect())
    }

    fn route(&mut self, r: &ir::Route) -> Vec<String> {
        let mut why = Vec::new();
        for m in &r.middleware {
            if let ir::MiddlewareRef::Stub(path) = m {
                let module = path.split("::").next().unwrap_or(path);
                match self.input.middleware.iter().find(|s| s.module == module) {
                    Some(s) if s.body.is_some() => {}
                    Some(s) => why.push(format!(
                        "middleware `{}` is a stand-in that answers 501 ({})",
                        s.php_class, s.reason
                    )),
                    None => why.push(format!(
                        "middleware `{path}` isn't among the generated ones"
                    )),
                }
            }
        }
        let targets: Vec<(String, String)> = match &r.target {
            ir::RouteTarget::Handler { module, function } => {
                vec![(module.clone(), function.clone())]
            }
            ir::RouteTarget::Dispatch { function } => {
                match self
                    .input
                    .dispatchers
                    .iter()
                    .find(|d| &d.function == function)
                {
                    Some(d) => d
                        .candidates
                        .iter()
                        .filter(|c| c.not_here.is_none())
                        .map(|c| (c.module.clone(), c.function.clone()))
                        .collect(),
                    None => {
                        why.push(format!(
                            "dispatcher `{function}` isn't among the generated ones"
                        ));
                        Vec::new()
                    }
                }
            }
        };
        for t in targets {
            for w in self.handler(&t) {
                if !why.contains(&w) {
                    why.push(w);
                }
            }
        }
        why
    }

    fn handler(&mut self, key: &(String, String)) -> Vec<String> {
        if let Some(w) = self.handlers.get(key) {
            return w.clone();
        }
        // `Route::redirect()`: Laravel's RedirectController answers a redirect, nothing else.
        if key.0 == crate::routes::REDIRECTS_MODULE {
            return Vec::new();
        }
        let found = self
            .input
            .handlers
            .iter()
            .filter(|m| m.module == key.0)
            .flat_map(|m| m.handlers.iter())
            .find(|h| h.function == key.1);
        let why = match found {
            None => vec![format!(
                "handler `{}::{}` isn't among the generated ones",
                key.0, key.1
            )],
            Some(h) => match &h.body {
                Body::Stub(s) => vec![format!(
                    "its handler `{}` isn't translated ({})",
                    h.php, s.category
                )],
                Body::Translated(t) => {
                    let mut why = Vec::new();
                    if t.cut.is_some() {
                        why.push(format!(
                            "its handler `{}` is translated up to a cut (501 past it)",
                            h.php
                        ));
                    }
                    if !t.runtime_gaps.is_empty() {
                        why.push(format!(
                            "its handler `{}` fails closed at run time on some paths",
                            h.php
                        ));
                    }
                    let renders = walk::renders(&t.stmts);
                    let mut viewing = !renders.views.is_empty() || !renders.untranslated.is_empty();
                    why.extend(self.rendered(&renders));
                    for f in &renders.calls {
                        let (w, v) = self.app_fn(f, &mut BTreeSet::new());
                        viewing |= v;
                        why.extend(w);
                    }
                    if viewing && let Some(first) = self.input.composers.first() {
                        let more = self.input.composers.len() - 1;
                        why.push(if more == 0 {
                            format!(
                                "it renders a view, and a view composer may read the session: {first}"
                            )
                        } else {
                            format!(
                                "it renders a view, and a view composer may read the session: {first} (and {more} more)"
                            )
                        });
                    }
                    why
                }
            },
        };
        let mut uniq = Vec::new();
        for w in why {
            if !uniq.contains(&w) {
                uniq.push(w);
            }
        }
        self.handlers.insert(key.clone(), uniq.clone());
        uniq
    }

    /// Why the views a body renders may show the flash.
    fn rendered(&self, renders: &walk::Renders) -> Vec<String> {
        let mut why = Vec::new();
        for v in &renders.views {
            match self.views.load(v) {
                Ok(entry) => {
                    for place in &entry.flash {
                        let reason = format!("view `{v}` reads PHP's flash: {place}");
                        if let Some(key) = key_of(place) {
                            self.keys.borrow_mut().insert(reason.clone(), key);
                        }
                        why.push(reason);
                    }
                    if !entry.gaps.is_empty() {
                        why.push(format!(
                            "view `{v}` has gaps ({} of them)",
                            entry.gaps.len()
                        ));
                    }
                }
                Err(g) => why.push(format!("view `{v}` can't be loaded: {}", g.evidence)),
            }
        }
        for v in &renders.untranslated {
            why.push(format!(
                "a computed view name may be `{v}`, which isn't converted"
            ));
        }
        why
    }

    /// An app function a handler calls: why it may show the flash, and whether it renders a view
    /// (at any depth).
    fn app_fn(&mut self, name: &str, seen: &mut BTreeSet<String>) -> (Vec<String>, bool) {
        if let Some(r) = self.fns.get(name) {
            return r.clone();
        }
        if !seen.insert(name.to_owned()) {
            return (Vec::new(), false);
        }
        let found = self
            .input
            .app_fns
            .iter()
            .find(|f| f.rust == name || f.key == name);
        let out = match found {
            None => (
                vec![format!(
                    "it calls `{name}`, which isn't among the translated app functions"
                )],
                false,
            ),
            Some(f) => match &f.body {
                Err(_) => (
                    vec![format!("it calls `{}`, which isn't translated", f.key)],
                    false,
                ),
                Ok(stmts) => {
                    let mut why = Vec::new();
                    if f.cut.is_some() {
                        why.push(format!("it calls `{}`, translated up to a cut", f.key));
                    }
                    if !f.runtime_gaps.is_empty() || !f.tx_runtime_gaps.is_empty() {
                        why.push(format!(
                            "it calls `{}`, which fails closed at run time on some paths",
                            f.key
                        ));
                    }
                    let renders = walk::renders(stmts);
                    let mut viewing = !renders.views.is_empty() || !renders.untranslated.is_empty();
                    why.extend(self.rendered(&renders));
                    for g in &renders.calls {
                        let (w, v) = self.app_fn(g, seen);
                        viewing |= v;
                        why.extend(w);
                    }
                    (why, viewing)
                }
            },
        };
        self.fns.insert(name.to_owned(), out.clone());
        out
    }
}

/// Where the app or a Laravel package (one that `vendor/composer/installed.json` lists with
/// service providers) registers a view composer, a creator or shared view data, which may read
/// the session: `app/Providers/ViewServiceProvider.php:21: View::composer('*', ..)`. A
/// registration whose first argument is a literal view name of a namespace that isn't the app's
/// own (`'filament::page'`) concerns the package's own views only and is left out.
pub fn view_composers(facts: &Facts, own_namespaces: &BTreeSet<String>) -> Vec<String> {
    let re = composer_regex();
    let mut out = Vec::new();
    for dir in ["app", "bootstrap", "routes", "Modules", "src"] {
        scan(&facts.app_dir, dir, &re, own_namespaces, &mut out, 12);
    }
    for (name, dirs) in packages_with_providers(&facts.app_dir).unwrap_or_default() {
        if name == "laravel/framework" {
            continue;
        }
        for dir in dirs {
            scan(&facts.app_dir, &dir, &re, own_namespaces, &mut out, 12);
        }
    }
    out
}

/// A view composer, creator or shared data registered on the view factory (`View::composer`,
/// `view()->share`, `app('view')->creator`, `$this->app['view']->..`, a variable or property
/// holding the factory), or `Inertia::share`; the first argument follows.
fn composer_regex() -> Regex {
    Regex::new(
        r#"(?:\bView\s*::\s*(?:composer|creator|share|composers|creators)|\bInertia\s*::\s*share|(?:\bview\(\s*\)|\bapp\(\s*['"]view['"]\s*\)|\[\s*['"]view['"]\s*\]|\$\w*(?:[vV]iew|[fF]actory)\w*|->view)\s*->\s*(?:composer|creator|share|composers|creators))\s*\(\s*(.{0,200})"#,
    )
    .expect("composer regex")
}

/// The packages Laravel discovers (service providers in `extra.laravel`), each with its autoload
/// directories (`psr-4`, `psr-0`, `classmap`) under `vendor/<name>`: the package's own code, never
/// the whole directory a path repository's symlink points at.
fn packages_with_providers(root: &Path) -> Option<Vec<(String, Vec<String>)>> {
    let text = std::fs::read_to_string(root.join("vendor/composer/installed.json")).ok()?;
    let doc: serde_json::Value = serde_json::from_str(&text).ok()?;
    let packages = doc
        .get("packages")
        .and_then(serde_json::Value::as_array)
        .or_else(|| doc.as_array())?;
    let mut out = Vec::new();
    for p in packages {
        if !p["extra"]["laravel"]["providers"]
            .as_array()
            .is_some_and(|a| !a.is_empty())
        {
            continue;
        }
        let Some(name) = p.get("name").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let mut dirs = Vec::new();
        let mut add = |v: &serde_json::Value| {
            let list: Vec<&str> = match v {
                serde_json::Value::String(s) => vec![s.as_str()],
                serde_json::Value::Array(a) => {
                    a.iter().filter_map(serde_json::Value::as_str).collect()
                }
                _ => Vec::new(),
            };
            for d in list {
                let d = d.trim_matches('/');
                if !d.contains("..") {
                    dirs.push(if d.is_empty() {
                        format!("vendor/{name}")
                    } else {
                        format!("vendor/{name}/{d}")
                    });
                }
            }
        };
        let autoload = &p["autoload"];
        for kind in ["psr-4", "psr-0"] {
            if let Some(map) = autoload[kind].as_object() {
                for v in map.values() {
                    add(v);
                }
            }
        }
        add(&autoload["classmap"]);
        dirs.sort();
        dirs.dedup();
        out.push((name.to_owned(), dirs));
    }
    Some(out)
}

/// What the PHP app keeps in its session beyond a flash: the first segment of each key, with where
/// it is written. No session value leaves PHP, so a view that reads one of them is a gap.
pub struct Kept {
    keys: BTreeMap<String, String>,
    /// Where the app writes under a key the code doesn't spell out.
    computed: Option<String>,
}

impl Kept {
    /// Why `session('key')` may be more than a flash.
    pub fn why(&self, key: &str) -> Option<&str> {
        let first = key.split('.').next().unwrap_or(key);
        self.keys
            .get(first)
            .or(self.computed.as_ref())
            .map(String::as_str)
    }
}

/// The session keys the app's code and its packages' write other than by a flash. A key a package
/// computes isn't known.
pub fn kept_in_session(facts: &Facts) -> Kept {
    let re = Regex::new(
        r#"(?:\bsession\(\s*\)\s*->|\bSession\s*::|\b\w*[sS]ession\s*->|['"]session['"]\s*[\])]\s*->)\s*(?:put|push|increment|decrement|replace|remember)\s*\(|\bsession\(\s*\["#,
    )
    .expect("session write regex");
    let mut kept = Kept {
        // Laravel's own (`Session\Store`, `Routing\Redirector`, `Auth\Middleware\RequirePassword`).
        keys: ["_token", "_previous", "_flash", "url", "auth"]
            .map(|k| (k.to_owned(), "Laravel keeps it there".to_owned()))
            .into(),
        computed: None,
    };
    let mut read = |path: &str, text: &str, app: bool| {
        for m in re.find_iter(text) {
            // `session([` ends with the array's bracket, which is part of the argument.
            let args = text[m.end()..].trim_start();
            let args = if m.as_str().ends_with('[') {
                &text[m.end() - 1..]
            } else {
                args
            };
            let line = text[..m.start()].matches('\n').count() + 1;
            let place = format!("written at {path}:{line}");
            match session_keys(args) {
                Some(keys) => {
                    for k in keys {
                        kept.keys.entry(k).or_insert_with(|| place.clone());
                    }
                }
                None if app => {
                    kept.computed.get_or_insert(place);
                }
                None => {}
            }
        }
    };
    for dir in ["app", "bootstrap", "routes", "Modules", "src"] {
        php_files(&facts.app_dir, dir, 12, &mut |p, t| read(p, t, true));
    }
    for (name, dirs) in packages_with_providers(&facts.app_dir).unwrap_or_default() {
        if name != "laravel/framework" {
            for dir in dirs {
                php_files(&facts.app_dir, &dir, 12, &mut |p, t| read(p, t, false));
            }
        }
    }
    kept
}

/// The first segments of the keys a session write's first argument names: a literal, or an array
/// of literal keys. `None` when one of them is computed.
fn session_keys(args: &str) -> Option<Vec<String>> {
    fn literal(s: &str) -> Option<(String, &str)> {
        let s = s.trim_start();
        let quote = s.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
        let (key, rest) = s[1..].split_once(quote)?;
        let first = key.split('.').next()?;
        (!first.contains(['$', '\\', '{'])).then(|| (first.to_owned(), rest.trim_start()))
    }
    if !args.starts_with('[') {
        let (key, rest) = literal(args)?;
        // `'cart.'.$id` is known up to its dot, `'cart_'.$id` isn't.
        let whole = rest.starts_with([',', ')']) || args[1..].starts_with(&format!("{key}."));
        return whole.then(|| vec![key]);
    }
    let mut keys = Vec::new();
    let (mut depth, mut quote, mut escaped, mut from) = (0_usize, None, false, 1);
    for (i, c) in args.char_indices() {
        if let Some(q) = quote {
            if !escaped && c == q {
                quote = None;
            }
            escaped = c == '\\' && !escaped;
            continue;
        }
        match c {
            '\'' | '"' => quote = Some(c),
            '[' | '(' | '{' => depth += 1,
            ']' | ')' | '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth == 0 || (depth == 1 && c == ',') {
            let item = args[from..i].trim();
            if !item.is_empty() {
                let (key, rest) = literal(item)?;
                keys.push(rest.starts_with("=>").then_some(key)?);
            }
            from = i + 1;
        }
        if depth == 0 {
            return Some(keys);
        }
    }
    None
}

fn scan(
    root: &Path,
    rel: &str,
    re: &Regex,
    own: &BTreeSet<String>,
    out: &mut Vec<String>,
    depth: usize,
) {
    php_files(root, rel, depth, &mut |path, text| {
        for (i, line) in text.lines().enumerate() {
            for c in re.captures_iter(line) {
                if package_views_only(c.get(1).map_or("", |m| m.as_str()), own) {
                    continue;
                }
                let call = c.get(0).map_or("", |m| m.as_str());
                let shown: String = call.chars().take(80).collect();
                out.push(format!("{path}:{}: {}", i + 1, shown.trim()));
            }
        }
    });
}

/// Every PHP file under `rel` (its path in the app, its text), in order, tests left out.
fn php_files(root: &Path, rel: &str, depth: usize, read: &mut dyn FnMut(&str, &str)) {
    let dir = root.join(rel);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        let path = format!("{rel}/{name}");
        // Never through a symlink: a path repository's link points at a whole checkout.
        let Ok(kind) = e.file_type() else { continue };
        if kind.is_symlink() {
            continue;
        }
        if kind.is_dir() {
            if depth > 0 && name != "tests" && name != "Tests" && !name.starts_with('.') {
                php_files(root, &path, depth - 1, read);
            }
        } else if name.ends_with(".php") {
            let Ok(text) = std::fs::read_to_string(e.path()) else {
                continue;
            };
            read(&path, &text);
        }
    }
}

/// The first argument names only views of a package's own namespace: `'ns::x'`, or a list of
/// such literals on the same line.
fn package_views_only(args: &str, own: &BTreeSet<String>) -> bool {
    static LITERAL: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let literal =
        LITERAL.get_or_init(|| Regex::new(r#"^\s*['"]([^'"]*)['"]"#).expect("literal regex"));
    let namespaced = |s: &str| {
        s.split_once("::")
            .is_some_and(|(ns, _)| !ns.is_empty() && !ns.contains('*') && !own.contains(ns))
    };
    if let Some(c) = literal.captures(args) {
        return namespaced(&c[1]);
    }
    if let Some(list) = args.trim_start().strip_prefix('[') {
        let Some(end) = list.find(']') else {
            return false;
        };
        let items: Vec<&str> = list[..end]
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        return !items.is_empty()
            && items.iter().all(|i| {
                let i = i.trim_matches(|c| c == '\'' || c == '"');
                namespaced(i)
            });
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_a_session_write_names() {
        for (args, keys) in [
            ("'cart', $x)", Some(vec!["cart"])),
            ("\"cart.$id\", 1)", Some(vec!["cart"])),
            ("'cart.'.$id, 1)", Some(vec!["cart"])),
            ("'cart_'.$id, 1)", None),
            ("\"cart_$id\", 1)", None),
            ("$key, 1)", None),
            ("[])", Some(vec![])),
            (
                "['a' => f(1, 'x'), \"b.c\" => ['z' => ']'],\n])",
                Some(vec!["a", "b"]),
            ),
            ("['a' => 1, $k => 2])", None),
            ("[...$all])", None),
            ("['a'", None),
        ] {
            let keys = keys.map(|k| k.into_iter().map(str::to_owned).collect::<Vec<_>>());
            assert_eq!(session_keys(args), keys, "{args}");
        }
    }

    #[test]
    fn the_key_a_view_s_read_of_the_flash_names() {
        for (place, key) in [
            ("resources/views/a.blade.php:3: old(\"title\")", Some(INPUT)),
            ("a.blade.php:3: old(\"title\", \"a: b\")", Some(INPUT)),
            ("a.blade.php:9: $errors", Some(ERRORS)),
            ("a.blade.php:9: session('status')", Some("status")),
            ("a.blade.php:9: session('note.text')", Some("note")),
            ("a.blade.php:9: session('_token')", None),
            ("a.blade.php:9: session('url.intended')", None),
            ("a.blade.php:9: something else", None),
        ] {
            assert_eq!(key_of(place).as_deref(), key, "{place}");
        }
    }

    #[test]
    fn a_package_s_own_views_are_left_out() {
        let own = BTreeSet::from(["shop".to_owned()]);
        assert!(package_views_only("'filament::page', fn () => 1)", &own));
        assert!(package_views_only(
            "['pkg::a', \"pkg::b\"], X::class)",
            &own
        ));
        assert!(!package_views_only("'*', fn ($view) => 1)", &own));
        assert!(!package_views_only("'layouts.app', X::class)", &own));
        assert!(!package_views_only("'shop::page', X::class)", &own));
        assert!(!package_views_only("$names, X::class)", &own));
        assert!(!package_views_only(
            "['pkg::a', 'layouts.app'], X::class)",
            &own
        ));
    }

    #[test]
    fn only_view_registrations_count() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("app/Providers");
        std::fs::create_dir_all(&app).unwrap();
        let file = |name: &str, body: &str| {
            std::fs::write(app.join(name), format!("<?php\n{body}\n")).unwrap();
        };
        file("A.php", "View::composer('*', fn ($v) => $v);");
        file(
            "B.php",
            "$this->app['view']->creator('layouts.app', X::class);",
        );
        file("C.php", "$viewFactory->share('status', session('status'));");
        file("D.php", "$this->composer(['install', '--no-scripts']);");
        file("E.php", "View::composer('pkg::page', fn ($v) => $v);");
        let mut found = Vec::new();
        scan(
            dir.path(),
            "app",
            &composer_regex(),
            &BTreeSet::new(),
            &mut found,
            4,
        );
        let files: Vec<&str> = found.iter().map(|f| f.split(':').next().unwrap()).collect();
        assert_eq!(
            files,
            [
                "app/Providers/A.php",
                "app/Providers/B.php",
                "app/Providers/C.php"
            ],
            "{found:?}"
        );
    }
}
