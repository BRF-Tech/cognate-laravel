//! Where the app's code configures its HTTP middleware, and whether it does so on every start.
//!
//! php-facts read the middleware and its settings from an app booted on one machine. A call inside
//! a condition (`if (env('BEHIND_PROXY')) { $middleware->trustProxies(at: '*'); }`) leaves another
//! value where the condition doesn't hold, and the collected one doesn't show it. So only a call in
//! a form this module knows counts as sure: a statement of its own, with no statement before it that
//! can leave early, in a `withMiddleware()` closure of `bootstrap/app.php` or in the `boot()` or
//! `register()` of a provider the app registers plainly. Anything else that touches the middleware
//! isn't sure, whatever its form, and neither is code the parser's view leaves out (`switch`,
//! `require`). [`crate::http_settings`] answers 501 for those.

use crate::csrf::{bind, chain};
use crate::facts::Facts;
use crate::php::{
    Arg, BinOp, Class, Expr, File, Stmt, for_each_expr_in_stmt, visit_expr, visit_stmt,
};

pub const BOOTSTRAP: &str = "bootstrap/app.php";
const PROVIDERS: &str = "bootstrap/providers.php";
/// The files whose own statements run on every start.
const EVERY_START: &[&str] = &[BOOTSTRAP, "routes/web.php", "routes/api.php"];
/// The class of `$middleware`, in lower case: a file that names it may be given the object.
const CONFIGURATION: &str = "configuration\\middleware";

/// What a call configures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    Cors,
    Proxies,
    Hosts,
    Trim,
    EmptyToNull,
    Cookies,
    Signature,
    Guests,
    Users,
}

/// The methods of `$middleware` that set one.
const METHODS: &[(&str, &[Setting])] = &[
    ("trustProxies", &[Setting::Proxies]),
    ("trustHosts", &[Setting::Hosts]),
    ("trimStrings", &[Setting::Trim]),
    ("convertEmptyStringsToNull", &[Setting::EmptyToNull]),
    ("encryptCookies", &[Setting::Cookies]),
    ("validateSignatures", &[Setting::Signature]),
    ("redirectGuestsTo", &[Setting::Guests]),
    ("redirectUsersTo", &[Setting::Users]),
    ("redirectTo", &[Setting::Guests, Setting::Users]),
];

/// The static setters, by the class's own name: an app class that extends one shares the values.
const STATICS: &[(&str, &str, &[Setting])] = &[
    ("HandleCors", "skipWhen", &[Setting::Cors]),
    ("TrustProxies", "at", &[Setting::Proxies]),
    ("TrustProxies", "withHeaders", &[Setting::Proxies]),
    ("TrimStrings", "except", &[Setting::Trim]),
    ("TrimStrings", "skipWhen", &[Setting::Trim]),
    (
        "ConvertEmptyStringsToNull",
        "skipWhen",
        &[Setting::EmptyToNull],
    ),
    ("EncryptCookies", "except", &[Setting::Cookies]),
    ("ValidateSignature", "except", &[Setting::Signature]),
    ("Authenticate", "redirectUsing", &[Setting::Guests]),
    (
        "RedirectIfAuthenticated",
        "redirectUsing",
        &[Setting::Users],
    ),
];

/// The routes a change of the middleware reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reached {
    All,
    Group(&'static str),
    /// The group the first argument names.
    Named,
}

/// The methods of `$middleware` that change no list: the CSRF ones ([`crate::csrf`] reads those),
/// maintenance mode, and `throttleWithRedis()` (a rate-limited route is a 501 anyway).
const CHANGE_NOTHING: &[&str] = &[
    "preventRequestForgery",
    "validateCsrfTokens",
    "preventRequestsDuringMaintenance",
    "throttleWithRedis",
];

/// The methods of `$middleware` that change which middleware runs, or in what order. One that is
/// in none of these tables counts as a change of everything.
const CONFIGURES: &[(&str, Reached)] = &[
    ("prepend", Reached::All),
    ("append", Reached::All),
    ("remove", Reached::All),
    ("replace", Reached::All),
    ("insertBefore", Reached::All),
    ("insertAfter", Reached::All),
    ("use", Reached::All),
    ("alias", Reached::All),
    ("priority", Reached::All),
    ("prependToPriorityList", Reached::All),
    ("appendToPriorityList", Reached::All),
    ("group", Reached::Named),
    ("prependToGroup", Reached::Named),
    ("appendToGroup", Reached::Named),
    ("removeFromGroup", Reached::Named),
    ("replaceInGroup", Reached::Named),
    ("insertBeforeInGroup", Reached::Named),
    ("insertAfterInGroup", Reached::Named),
    ("web", Reached::Group("web")),
    ("authenticateSessions", Reached::Group("web")),
    ("api", Reached::Group("api")),
    ("statefulApi", Reached::Group("api")),
    ("throttleApi", Reached::Group("api")),
];

/// Those of the router and the HTTP kernel, whatever they are called on: no other class of Laravel
/// has a method of one of these names.
const ROUTES: &[(&str, Reached)] = &[
    ("aliasMiddleware", Reached::All),
    ("middlewareGroup", Reached::Named),
    ("prependMiddlewareToGroup", Reached::Named),
    ("pushMiddlewareToGroup", Reached::Named),
    ("removeMiddlewareFromGroup", Reached::Named),
    ("appendMiddlewareToGroup", Reached::Named),
    ("flushMiddlewareGroups", Reached::All),
    ("prependMiddleware", Reached::All),
    ("pushMiddleware", Reached::All),
    ("setGlobalMiddleware", Reached::All),
    ("setMiddlewareGroups", Reached::All),
    ("setMiddlewareAliases", Reached::All),
    ("setMiddlewarePriority", Reached::All),
    ("prependToMiddlewarePriority", Reached::All),
    ("appendToMiddlewarePriority", Reached::All),
    ("addToMiddlewarePriorityBefore", Reached::All),
    ("addToMiddlewarePriorityAfter", Reached::All),
];

/// Methods of the application that run the closure they are given on every start.
const HOOKS: &[&str] = &[
    "booted",
    "booting",
    "resolving",
    "afterResolving",
    "callAfterResolving",
];

/// Functions whose answer is the same for the same lists.
const PURE: &[&str] = &[
    "array_merge",
    "array_reverse",
    "array_unique",
    "array_values",
];

/// Middleware that changes no answer the generated app gives, whether PHP runs it or not
/// ([`crate::http_middleware::GLOBAL_KNOWN`] says why).
const NO_ANSWER: &[&str] = &[
    "Illuminate\\Http\\Middleware\\ValidatePathEncoding",
    "Illuminate\\Http\\Middleware\\ValidatePostSize",
    "Illuminate\\Foundation\\Http\\Middleware\\InvokeDeferredCallbacks",
    "Illuminate\\Foundation\\Http\\Middleware\\PreventRequestsDuringMaintenance",
];

/// The lists an `App\Http\Kernel` holds.
const KERNEL_LISTS: &[&str] = &[
    "middleware",
    "middlewareGroups",
    "middlewareAliases",
    "routeMiddleware",
    "middlewarePriority",
];

/// One call that sets a [`Setting`].
#[derive(Debug, Clone)]
pub struct Call {
    pub settings: &'static [Setting],
    /// `bootstrap/app.php:12`.
    pub place: String,
    /// The method's name as Laravel writes it.
    pub method: &'static str,
    pub args: Vec<Arg>,
    /// Whether every start of the app runs it.
    pub sure: bool,
}

impl Call {
    /// Its arguments bound to `names`; `None` where they can't be.
    pub fn bound(&self, names: &[&str]) -> Option<Vec<Option<&Expr>>> {
        bind(&self.args, names)
    }

    /// Whether what it sets is the same on every start: it is sure and computes nothing. A
    /// closure is one value, whatever it answers later.
    pub fn same_everywhere(&self) -> bool {
        self.sure && steady_args(&self.args, &[])
    }

    /// The strings its only argument lists, when it is written so.
    pub fn strings(&self) -> Option<Vec<&str>> {
        match self.args.as_slice() {
            [only] => match &only.value {
                Expr::Str(one) => Some(vec![one.as_str()]),
                Expr::Array(items) => items.iter().map(|i| i.value.as_str()).collect(),
                _ => None,
            },
            _ => None,
        }
    }
}

/// A change of the middleware that may not be the one php-facts read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// The group it changes; `None` when it may reach any route.
    pub group: Option<String>,
    pub why: String,
}

/// What [`read`] found.
#[derive(Debug, Default)]
pub struct Calls {
    /// The sure ones first, in the order PHP runs them.
    calls: Vec<Call>,
    /// `config(['cors.paths' => ..])` and the like: the place and the key.
    config: Vec<(String, String)>,
    pub changes: Vec<Change>,
}

impl Calls {
    pub fn of(&self, setting: Setting) -> impl Iterator<Item = &Call> {
        self.calls
            .iter()
            .filter(move |c| c.settings.contains(&setting))
    }

    /// The first place that writes the configuration file `name` at run time, and the key.
    pub fn writes(&self, name: &str) -> Option<&(String, String)> {
        self.config
            .iter()
            .find(|(_, key)| key.split('.').next() == Some(name))
    }
}

/// Reads the app's PHP files. Views are left out: they render after the middleware ran.
pub fn read(facts: &Facts) -> Calls {
    let mut out = Calls::default();
    let mut others: Vec<Call> = Vec::new();
    let mut files = Vec::new();
    for rel in facts.app_php_files() {
        if rel.starts_with("resources/views/") || rel.starts_with("bootstrap/cache/") {
            continue;
        }
        let Ok(source) = std::fs::read(facts.app_dir.join(&rel)) else {
            continue;
        };
        let source = String::from_utf8_lossy(&source).to_ascii_lowercase();
        if names_one(&source)
            && let Some(file) = facts.parse(&rel)
        {
            files.push((rel, file, source));
        }
    }
    let registered = if files.is_empty() {
        Vec::new()
    } else {
        registered(facts)
    };
    // The functions that are given `$middleware` by a sure statement, and those that say they are.
    let mut handed: Vec<(String, String)> = Vec::new();
    let mut given: Vec<String> = Vec::new();
    for (rel, file, source) in &files {
        // `redirectTo()` is a method of other classes too.
        let configures = rel == BOOTSTRAP || source.contains(CONFIGURATION);
        let mut seen: Vec<String> = Vec::new();
        // The first statement with code out of the parser's view.
        let mut unread = None;
        for s in all_statements(file) {
            let place = format!("{rel}:{}", s.line());
            if unread.is_none() && hides(s) {
                unread = Some(place.clone());
            }
            visit_stmt(s, &mut |e| {
                match e {
                    Expr::MethodCall { method, .. } | Expr::StaticCall { method, .. } => {
                        seen.push(method.to_ascii_lowercase());
                    }
                    Expr::Str(text) if CONFIG_KEYS.iter().any(|k| text.starts_with(k)) => {
                        seen.push(CONFIG_KEYS[0].to_owned());
                    }
                    _ => {}
                }
                if let Some(found) = call(e, &place, false)
                    && (found.method != "redirectTo" || configures)
                {
                    others.push(found);
                }
                for key in config_keys(e) {
                    out.config.push((place.clone(), key));
                }
            });
        }
        if let Some(place) = unread {
            hidden(&place, source, &seen, configures, &mut others, &mut out);
        }
        if rel == BOOTSTRAP {
            // Each sure call is one of those just found, seen again.
            for sure in sure(&file.statements) {
                if let Some(at) = others
                    .iter()
                    .position(|o| o.method == sure.method && o.args == sure.args)
                {
                    others.remove(at);
                }
                out.calls.push(sure);
            }
        }
        changes(
            rel,
            file,
            &registered,
            &mut handed,
            &mut given,
            &mut out.changes,
        );
    }
    for (name, place) in handed {
        if !given.contains(&name) {
            out.changes.push(Change {
                group: None,
                why: format!(
                    "{place}: `$middleware` goes to {name}(), which the generator can't read: no function of that name in the app has a parameter typed `Illuminate\\Foundation\\Configuration\\Middleware`"
                ),
            });
        }
    }
    out.calls.append(&mut others);
    out
}

/// How the keys of the two configuration files are written, for [`hidden`].
const CONFIG_KEYS: &[&str] = &["cors.", "trustedproxy"];

/// What the source of a file names more often than its parsed statements do: a call inside code the
/// parser's view leaves out (a `switch`, a `do` loop). `seen` are the calls that are in view.
fn hidden(
    place: &str,
    source: &str,
    seen: &[String],
    configures: bool,
    others: &mut Vec<Call>,
    out: &mut Calls,
) {
    let missed = |name: &str| {
        let name = name.to_ascii_lowercase();
        let written = source
            .match_indices(&name)
            .filter(|(at, _)| {
                let before = source[..*at].trim_end();
                let after = source[at + name.len()..].trim_start();
                (before.ends_with("->") || before.ends_with("::")) && after.starts_with('(')
            })
            .count();
        written > seen.iter().filter(|s| **s == name).count()
    };
    let settings = METHODS.iter().map(|(m, s)| (*m, *s));
    let statics = STATICS
        .iter()
        .filter(|(class, ..)| source.contains(&class.to_ascii_lowercase()))
        .map(|(_, m, s)| (*m, *s));
    for (method, settings) in settings.chain(statics) {
        if method == "redirectTo" && !configures {
            continue;
        }
        if missed(method) {
            others.push(Call {
                settings,
                place: place.to_owned(),
                method,
                args: Vec::new(),
                sure: false,
            });
        }
    }
    for (method, _) in ROUTES {
        if missed(method) {
            out.changes.push(Change {
                group: None,
                why: format!(
                    "{place}: {method}() is in code the generator can't read (a `switch`, a `do` loop or the like), so PHP may run other middleware than php-facts read. Write the change as a statement of its own with literal classes"
                ),
            });
        }
    }
    let keys: usize = CONFIG_KEYS
        .iter()
        .flat_map(|k| [format!("'{k}"), format!("\"{k}")])
        .map(|k| source.matches(&k).count())
        .sum();
    if keys > seen.iter().filter(|s| *s == CONFIG_KEYS[0]).count() {
        for name in ["cors", "trustedproxy"] {
            out.config.push((place.to_owned(), name.to_owned()));
        }
    }
}

pub(crate) fn all_statements(file: &File) -> impl Iterator<Item = &Stmt> {
    let methods = file.classes.iter().flat_map(|c| &c.methods);
    let bodies = file.functions.iter().chain(methods).flat_map(|f| &f.body);
    file.statements.iter().chain(bodies)
}

/// Whether a statement has code the parser's view leaves out.
pub(crate) fn hides(s: &Stmt) -> bool {
    let mut found = holds(s, &|s| matches!(s, Stmt::Unsupported(..)));
    visit_stmt(s, &mut |e| {
        found |= match e {
            Expr::Unsupported(what) => what != "magic constant",
            Expr::Closure(f) => f
                .body
                .iter()
                .any(|s| holds(s, &|s| matches!(s, Stmt::Unsupported(..)))),
            _ => false,
        };
    });
    found
}

fn names_one(source: &str) -> bool {
    let named = |name: &str| source.contains(&name.to_ascii_lowercase());
    named("cors")
        || named("trustedproxy")
        || named("withMiddleware")
        || named(CONFIGURATION)
        || named("extends HttpKernel")
        || named("extends Kernel")
        || METHODS.iter().any(|(method, _)| named(method))
        || STATICS.iter().any(|(class, ..)| named(class))
        || ROUTES.iter().any(|(method, _)| named(method))
}

/// The call an expression is, if it sets one of the settings.
fn call(e: &Expr, place: &str, sure: bool) -> Option<Call> {
    let (settings, method, args) = match e {
        Expr::MethodCall { method, args, .. } => {
            let (name, settings) = METHODS
                .iter()
                .find(|(m, _)| method.eq_ignore_ascii_case(m))?;
            (*settings, *name, args)
        }
        Expr::StaticCall {
            class,
            method,
            args,
        } => {
            let class = class.rsplit('\\').next().unwrap_or(class);
            let (_, name, settings) = STATICS.iter().find(|(c, m, _)| {
                class.eq_ignore_ascii_case(c) && method.eq_ignore_ascii_case(m)
            })?;
            (*settings, *name, args)
        }
        _ => return None,
    };
    Some(Call {
        settings,
        place: place.to_owned(),
        method,
        args: args.clone(),
        sure,
    })
}

/// The settings every start of the app makes, in order.
fn sure(statements: &[Stmt]) -> Vec<Call> {
    let mut out = Vec::new();
    for s in statements {
        if let Stmt::Expr(_, e) | Stmt::Return(_, Some(e)) = s {
            for closure in given_to(e, "withMiddleware") {
                let Expr::Closure(f) = closure else {
                    continue;
                };
                let Some(param) = f.params.first() else {
                    continue;
                };
                for b in &f.body {
                    if let Stmt::Expr(line, e) | Stmt::Return(line, Some(e)) = b {
                        let place = format!("{BOOTSTRAP}:{line}");
                        if chain(e, &param.name).is_some() {
                            // The outermost call of a chain is the last one PHP runs.
                            let mut links = Vec::new();
                            let mut e = e;
                            while let Expr::MethodCall { object, .. } = e {
                                links.extend(call(e, &place, true));
                                e = object;
                            }
                            out.extend(links.into_iter().rev());
                        } else if matches!(e, Expr::StaticCall { .. }) {
                            out.extend(call(e, &place, true));
                        }
                    }
                    if may_leave(b) {
                        break;
                    }
                }
            }
        }
        if may_leave(s) {
            break;
        }
    }
    out
}

/// The first arguments of the calls of `name` in a chain, in the order they run.
pub(crate) fn given_to<'a>(e: &'a Expr, name: &str) -> Vec<&'a Expr> {
    let mut out = Vec::new();
    let mut e = e;
    loop {
        match e {
            Expr::Assign { value, .. } => e = value,
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } => {
                if method.eq_ignore_ascii_case(name) {
                    out.extend(args.first().map(|a| &a.value));
                }
                e = object;
            }
            _ => break,
        }
    }
    out.reverse();
    out
}

/// Whether `f` holds for a statement or one inside it; closures aren't entered.
fn holds(s: &Stmt, f: &dyn Fn(&Stmt) -> bool) -> bool {
    let any = |b: &[Stmt]| b.iter().any(|s| holds(s, f));
    f(s) || match s {
        Stmt::If {
            branches,
            otherwise,
            ..
        } => branches.iter().any(|(_, b)| any(b)) || otherwise.as_deref().is_some_and(any),
        Stmt::Foreach { body, .. } | Stmt::While { body, .. } => any(body),
        Stmt::Try {
            body,
            catches,
            finally,
            ..
        } => {
            any(body) || catches.iter().any(|c| any(&c.body)) || finally.as_deref().is_some_and(any)
        }
        _ => false,
    }
}

/// Whether a statement can end the code it is in, so that what follows it may not run.
pub fn may_leave(s: &Stmt) -> bool {
    holds(s, &|s| {
        matches!(s, Stmt::Return(..) | Stmt::Unsupported(..))
    })
}

/// Whether a statement of a loop can leave its round.
fn may_skip(s: &Stmt) -> bool {
    may_leave(s) || holds(s, &|s| matches!(s, Stmt::Break(_) | Stmt::Continue(_)))
}

/// Whether an expression has one value on every start. `vars` are the local variables that do.
fn steady(e: &Expr, vars: &[String]) -> bool {
    match e {
        Expr::Str(_)
        | Expr::Int(_)
        | Expr::Float(_)
        | Expr::Bool(_)
        | Expr::Null
        | Expr::ClassName(_)
        | Expr::ClassConst(..)
        | Expr::Closure(_) => true,
        Expr::Var(v) => vars.contains(v),
        Expr::Interp(parts) => parts.iter().all(|p| steady(p, vars)),
        Expr::Binary(BinOp::Concat | BinOp::BitOr, a, b) => steady(a, vars) && steady(b, vars),
        Expr::Array(items) => items
            .iter()
            .all(|i| i.key.as_ref().is_none_or(|k| steady(k, vars)) && steady(&i.value, vars)),
        Expr::Call(name, args) => PURE.contains(&name.as_str()) && steady_args(args, vars),
        // `Authorize::using('view', Order::class)`: a middleware's name with its parameters.
        Expr::StaticCall { method, args, .. } => method == "using" && steady_args(args, vars),
        _ => false,
    }
}

fn steady_args(args: &[Arg], vars: &[String]) -> bool {
    args.iter().all(|a| steady(&a.value, vars))
}

/// The changes of the middleware one file makes that php-facts may have read differently.
fn changes(
    rel: &str,
    file: &File,
    registered: &[String],
    handed: &mut Vec<(String, String)>,
    given: &mut Vec<String>,
    out: &mut Vec<Change>,
) {
    let mut walk = Walk {
        rel,
        param: None,
        vars: Vec::new(),
        helpers: Vec::new(),
        handed,
        out,
    };
    walk.body(&file.statements, EVERY_START.contains(&rel));
    for s in &file.statements {
        let line = s.line();
        visit_stmt(s, &mut |e| {
            let Expr::MethodCall { method, args, .. } = e else {
                return;
            };
            if !method.eq_ignore_ascii_case("withMiddleware") {
                return;
            }
            match args.first().map(|a| &a.value) {
                Some(Expr::Closure(f)) => {
                    let Some(param) = f.params.first() else {
                        return;
                    };
                    // The chain itself runs on every start only as a statement of its own.
                    let own = rel == BOOTSTRAP
                        && file
                            .statements
                            .iter()
                            .take_while(|s| !may_leave(s) || matches!(s, Stmt::Return(..)))
                            .any(|s| match s {
                                Stmt::Expr(_, e) | Stmt::Return(_, Some(e)) => {
                                    given_to(e, "withMiddleware")
                                        .iter()
                                        .any(|c| std::ptr::eq(*c, &args[0].value))
                                }
                                _ => false,
                            });
                    walk.param = Some(param.name.clone());
                    walk.vars.clear();
                    walk.body(&f.body, own);
                    walk.param = None;
                }
                Some(Expr::Null) | None => {}
                Some(_) if rel == BOOTSTRAP => {
                    walk.push(
                        None,
                        line,
                        "withMiddleware()",
                        "is given something else than a closure",
                    );
                }
                Some(_) => {}
            }
        });
    }
    let functions = file.functions.iter().map(|f| (f, false));
    let methods = file
        .classes
        .iter()
        .flat_map(|c| &c.methods)
        .map(|f| (f, true));
    for (f, method) in functions.chain(methods) {
        // A function that is given `$middleware`: where it is called from is read there.
        let param = f.params.iter().find(|p| {
            p.hint
                .as_deref()
                .is_some_and(|h| h.to_ascii_lowercase().ends_with(CONFIGURATION))
        });
        if let Some(param) = param {
            given.push(f.name.to_ascii_lowercase());
            walk.param = Some(param.name.clone());
            walk.vars.clear();
            walk.body(&f.body, true);
            walk.param = None;
        }
        if !method {
            walk.vars.clear();
            walk.body(&f.body, false);
        }
    }
    for class in &file.classes {
        walk.class(class, registered.contains(&class.fqn));
    }
}

struct Walk<'a> {
    rel: &'a str,
    /// The variable that holds Laravel's `Configuration\Middleware`; `None` where the router's and
    /// the kernel's methods are looked for.
    param: Option<String>,
    vars: Vec<String>,
    /// The methods a sure statement `$this->name();` calls.
    helpers: Vec<String>,
    /// The functions a sure statement hands `$middleware` to, and where.
    handed: &'a mut Vec<(String, String)>,
    out: &'a mut Vec<Change>,
}

impl Walk<'_> {
    /// A class: `boot()` and `register()` run on every start when its provider is registered on
    /// every start, and so do the methods they call in a statement of its own.
    fn class(&mut self, class: &Class, registered: bool) {
        let kernel = class
            .extends
            .as_deref()
            .is_some_and(|e| e.ends_with("Foundation\\Http\\Kernel"));
        let mut done: Vec<String> = Vec::new();
        self.helpers = vec!["boot".to_owned(), "register".to_owned()];
        while let Some(name) = self.helpers.pop() {
            if done.contains(&name) {
                continue;
            }
            if let Some(f) = class
                .methods
                .iter()
                .find(|m| m.name.eq_ignore_ascii_case(&name))
            {
                self.vars.clear();
                self.body(&f.body, registered);
            }
            done.push(name);
        }
        for f in &class.methods {
            if !done.iter().any(|d| d.eq_ignore_ascii_case(&f.name)) {
                self.vars.clear();
                self.body(&f.body, false);
            }
            for s in f.body.iter().filter(|_| kernel) {
                let line = s.line();
                visit_stmt(s, &mut |e| {
                    if let Expr::Assign { target, .. } = e
                        && kernel_list(target)
                    {
                        self.push(
                            None,
                            line,
                            "the kernel's list",
                            "changes while the app runs",
                        );
                    }
                });
            }
        }
        self.helpers.clear();
    }

    fn body(&mut self, body: &[Stmt], mut sure: bool) {
        for s in body {
            let line = s.line();
            if self.param.is_some() && hides(s) {
                self.push(
                    None,
                    line,
                    "code the generator can't read",
                    "is in the function that is given `$middleware`",
                );
            }
            match s {
                Stmt::Return(_, Some(Expr::Var(_))) => {}
                Stmt::Expr(_, Expr::Assign { target, value, .. })
                    if matches!(**target, Expr::Var(_)) =>
                {
                    self.own(value, line, sure);
                    self.forget(s);
                    if let Expr::Var(v) = &**target
                        && sure
                        && steady(value, &self.vars)
                    {
                        self.vars.push(v.clone());
                    }
                }
                Stmt::Expr(_, e) | Stmt::Return(_, Some(e)) => {
                    self.own(e, line, sure);
                    self.forget(s);
                }
                Stmt::Foreach {
                    subject,
                    value: Expr::Var(v),
                    body,
                    ..
                } if steady(subject, &self.vars) => {
                    self.forget(s);
                    self.vars.push(v.clone());
                    self.body(body, sure && !body.iter().any(may_skip));
                    self.vars.retain(|x| x != v);
                }
                _ => {
                    for_each_expr_in_stmt(s, &mut |e| self.nested(e, line));
                    self.forget(s);
                }
            }
            sure = sure && !may_leave(s);
        }
    }

    /// Takes the variables a statement writes out of the known ones.
    fn forget(&mut self, s: &Stmt) {
        visit_stmt(s, &mut |e| {
            if let Expr::Assign { target, .. } = e {
                let mut target = &**target;
                while let Expr::Index(object, _) = target {
                    target = object;
                }
                if let Expr::Var(v) = target {
                    self.vars.retain(|x| x != v);
                }
            }
        });
    }

    /// The expression of a statement: the calls of its chain run whenever the statement does, and
    /// what is inside their arguments may not.
    fn own(&mut self, whole: &Expr, line: u32, sure: bool) {
        let mut e = whole;
        loop {
            let (object, method, args) = match e {
                Expr::MethodCall {
                    object,
                    method,
                    args,
                    nullsafe: false,
                } => (Some(object), method, args),
                Expr::StaticCall { method, args, .. } | Expr::Call(method, args) => {
                    (None, method, args)
                }
                // What a chain is called on.
                Expr::Var(_) if !std::ptr::eq(e, whole) => return,
                _ => return self.nested(e, line),
            };
            self.change(e, line, sure);
            if sure
                && args.is_empty()
                && object.is_some_and(|o| matches!(&**o, Expr::Var(v) if v == "this"))
            {
                self.helpers.push(method.clone());
            }
            let hook = HOOKS.iter().any(|h| method.eq_ignore_ascii_case(h));
            for a in args {
                match &a.value {
                    Expr::Closure(f) if hook => self.body(&f.body, sure),
                    // `withMiddleware()`'s closure is read for its own variable.
                    Expr::Closure(_) if method.eq_ignore_ascii_case("withMiddleware") => {}
                    // Handing `$middleware` over changes nothing by itself.
                    Expr::Var(v) if Some(v) == self.param.as_ref() => {
                        if sure {
                            let place = format!("{}:{line}", self.rel);
                            self.handed.push((method.to_ascii_lowercase(), place));
                        } else {
                            self.handed_on(line);
                        }
                    }
                    value => self.nested(value, line),
                }
            }
            match object {
                Some(object) => e = object,
                None => return,
            }
        }
    }

    /// An expression that may not run: each change in it, and `$middleware` used for anything but
    /// a call on it.
    fn nested(&mut self, e: &Expr, line: u32) {
        let (mut named, mut called) = (0, 0);
        visit_expr(e, &mut |e| {
            self.change(e, line, false);
            let param = |e: &Expr| matches!(e, Expr::Var(v) if Some(v) == self.param.as_ref());
            named += usize::from(param(e));
            called += usize::from(matches!(e, Expr::MethodCall { object, .. } if param(object)));
        });
        if named > called {
            self.handed_on(line);
        }
    }

    fn handed_on(&mut self, line: u32) {
        self.push(
            None,
            line,
            "`$middleware`",
            "is handed on where the generator can't follow it",
        );
    }

    fn change(&mut self, e: &Expr, line: u32, sure: bool) {
        let (methods, method, args) = match (e, &self.param) {
            (Expr::MethodCall { method, args, .. }, Some(param)) => {
                if chain(e, param).is_none() {
                    return;
                }
                (CONFIGURES, method, args)
            }
            (
                Expr::MethodCall { method, args, .. } | Expr::StaticCall { method, args, .. },
                None,
            ) => (ROUTES, method, args),
            _ => return,
        };
        let Some((name, reached)) = methods.iter().find(|(m, _)| method.eq_ignore_ascii_case(m))
        else {
            let mut known = METHODS.iter().map(|(m, _)| m).chain(CHANGE_NOTHING);
            if self.param.is_some() && !known.any(|m| method.eq_ignore_ascii_case(m)) {
                self.push(
                    None,
                    line,
                    &format!("{method}()"),
                    "isn't a method of `$middleware` the generator knows",
                );
            }
            return;
        };
        let computed = !steady_args(args, &self.vars);
        if (sure && !computed) || changes_no_answer(args) {
            return;
        }
        let group = match reached {
            Reached::All => None,
            Reached::Group(g) => Some((*g).to_owned()),
            Reached::Named => args
                .first()
                .and_then(|a| a.value.as_str())
                .map(str::to_owned),
        };
        self.push(
            group,
            line,
            &format!("{name}()"),
            if sure {
                "takes a value the code computes"
            } else {
                "runs under a condition, or where the generator can't tell that every start runs it"
            },
        );
    }

    fn push(&mut self, group: Option<String>, line: u32, what: &str, how: &str) {
        let change = Change {
            group,
            why: format!(
                "{}:{line}: {what} {how}, so PHP may run other middleware than php-facts read. Write the change as a statement of its own with literal classes",
                self.rel
            ),
        };
        if !self.out.contains(&change) {
            self.out.push(change);
        }
    }
}

/// Whether every middleware a call names is one of [`NO_ANSWER`].
fn changes_no_answer(args: &[Arg]) -> bool {
    fn all(e: &Expr) -> bool {
        match e {
            Expr::ClassName(c) | Expr::Str(c) => NO_ANSWER.contains(&c.trim_start_matches('\\')),
            Expr::Array(items) => {
                !items.is_empty() && items.iter().all(|i| i.key.is_none() && all(&i.value))
            }
            _ => false,
        }
    }
    !args.is_empty() && args.iter().all(|a| all(&a.value))
}

/// `$this->middleware`, `$this->middlewareGroups['web'][]` and the like.
fn kernel_list(target: &Expr) -> bool {
    match target {
        Expr::Index(object, _) => kernel_list(object),
        Expr::Prop { object, name, .. } => {
            matches!(&**object, Expr::Var(v) if v == "this")
                && KERNEL_LISTS.contains(&name.as_str())
        }
        _ => false,
    }
}

/// The service providers every start of the app registers: those listed plainly in
/// `bootstrap/providers.php`, `config/app.php` or `withProviders()`, and those one of them registers
/// in a statement of its own.
fn registered(facts: &Facts) -> Vec<String> {
    fn classes(e: Option<&Expr>, out: &mut Vec<String>) {
        if let Some(Expr::Array(items)) = e {
            out.extend(items.iter().filter_map(|i| match &i.value {
                Expr::ClassName(c) => Some(c.clone()),
                _ => None,
            }));
        }
    }
    let mut out = Vec::new();
    let returned = |file: &File| match file.statements.iter().find(|s| may_leave(s)) {
        Some(Stmt::Return(_, Some(e))) => Some(e.clone()),
        _ => None,
    };
    if let Some(file) = facts.parse(PROVIDERS) {
        classes(returned(&file).as_ref(), &mut out);
    }
    if let Some(file) = facts.parse("config/app.php")
        && let Some(Expr::Array(items)) = returned(&file)
    {
        for i in &items {
            if i.key.as_ref().and_then(Expr::as_str) == Some("providers") {
                classes(Some(&i.value), &mut out);
                // `ServiceProvider::defaultProviders()->merge([..])->toArray()`.
                for merged in given_to(&i.value, "merge") {
                    classes(Some(merged), &mut out);
                }
            }
        }
    }
    if let Some(file) = facts.parse(BOOTSTRAP) {
        for s in &file.statements {
            if let Stmt::Expr(_, e) | Stmt::Return(_, Some(e)) = s {
                for list in given_to(e, "withProviders") {
                    classes(Some(list), &mut out);
                }
            }
            if may_leave(s) {
                break;
            }
        }
    }
    let mut at = 0;
    while let Some(name) = out.get(at).cloned() {
        at += 1;
        let Some((_, file)) = facts.class(&name) else {
            continue;
        };
        let Some(class) = file.class(&name) else {
            continue;
        };
        for f in &class.methods {
            if !["boot", "register"].contains(&f.name.to_ascii_lowercase().as_str()) {
                continue;
            }
            for s in f.body.iter().take_while(|s| !may_leave(s)) {
                if let Stmt::Expr(_, Expr::MethodCall { method, args, .. }) = s
                    && method == "register"
                    && let Some(Expr::ClassName(c)) = args.first().map(|a| &a.value)
                    && !out.contains(c)
                {
                    out.push(c.clone());
                }
            }
        }
    }
    out
}

/// The keys of `config/cors.php` and `config/trustedproxy.php` an expression writes. A name
/// without a dot counts only where the configuration itself is written.
fn config_keys(e: &Expr) -> Vec<String> {
    let writes = |method: &str| {
        ["set", "push", "prepend"]
            .iter()
            .any(|m| method.eq_ignore_ascii_case(m))
    };
    let is_config = |e: &Expr| match e {
        Expr::Call(name, _) => name == "config",
        Expr::Index(_, Some(key)) => key.as_str() == Some("config"),
        _ => false,
    };
    let (given, whole) = match e {
        Expr::Call(name, args) if name == "config" => (
            args.first()
                .map(|a| &a.value)
                .filter(|v| matches!(v, Expr::Array(_))),
            true,
        ),
        Expr::MethodCall {
            object,
            method,
            args,
            ..
        } if writes(method) => (args.first().map(|a| &a.value), is_config(object)),
        Expr::StaticCall {
            class,
            method,
            args,
        } if writes(method) => (
            args.first().map(|a| &a.value),
            class.rsplit('\\').next() == Some("Config"),
        ),
        Expr::Assign { target, .. } => match &**target {
            Expr::Index(object, Some(key)) => (Some(&**key), is_config(object)),
            _ => (None, false),
        },
        _ => (None, false),
    };
    let keys: Vec<&str> = match given {
        Some(Expr::Str(key)) => vec![key],
        Some(Expr::Array(items)) => items
            .iter()
            .filter_map(|i| i.key.as_ref().and_then(Expr::as_str))
            .collect(),
        _ => Vec::new(),
    };
    keys.into_iter()
        .filter(|k| {
            let name = k.split('.').next().unwrap_or(k);
            matches!(name, "cors" | "trustedproxy") && (whole || name != *k)
        })
        .map(str::to_owned)
        .collect()
}

/// The set of `X-Forwarded-*` headers a literal gives: a number, or
/// `Request::HEADER_X_FORWARDED_FOR | ..` (the constants of symfony/http-foundation's `Request`).
pub fn header_bits(e: &Expr) -> Option<u64> {
    match e {
        Expr::Int(i) => u64::try_from(*i).ok(),
        Expr::Binary(BinOp::BitOr, a, b) => Some(header_bits(a)? | header_bits(b)?),
        Expr::ClassConst(class, name) if class.rsplit('\\').next() == Some("Request") => {
            Some(match name.as_str() {
                "HEADER_FORWARDED" => 0b00_0001,
                "HEADER_X_FORWARDED_FOR" => 0b00_0010,
                "HEADER_X_FORWARDED_HOST" => 0b00_0100,
                "HEADER_X_FORWARDED_PROTO" => 0b00_1000,
                "HEADER_X_FORWARDED_PORT" => 0b01_0000,
                "HEADER_X_FORWARDED_PREFIX" => 0b10_0000,
                "HEADER_X_FORWARDED_AWS_ELB" => 0b01_1010,
                "HEADER_X_FORWARDED_TRAEFIK" => 0b11_1110,
                _ => return None,
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The changes an app with these files makes that php-facts may have read differently: the
    /// group, and the place with the method.
    fn found(files: &[(&str, &str)]) -> Vec<(Option<String>, String)> {
        let dir = tempfile::tempdir().unwrap();
        let write = |rel: &str, source: &str| {
            let path = dir.path().join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, source).unwrap();
        };
        write(
            "composer.json",
            r#"{"autoload":{"psr-4":{"App\\":"app/"}}}"#,
        );
        for (rel, source) in files {
            write(rel, source);
        }
        write(
            "php-facts.json",
            r#"{"schema":"cognate.php-facts/1","laravel":{"routes":[]}}"#,
        );
        let facts = Facts::load(dir.path(), &dir.path().join("php-facts.json"), None).unwrap();
        read(&facts)
            .changes
            .into_iter()
            .map(|c| {
                let mut words = c.why.split(' ');
                let place = words.next().unwrap().trim_end_matches(':').to_owned();
                (c.group, format!("{place} {}", words.next().unwrap()))
            })
            .collect()
    }

    fn all(place: &str) -> Vec<(Option<String>, String)> {
        vec![(None, place.to_owned())]
    }

    fn bootstrap(code: &str) -> String {
        format!(
            "<?php\nuse App\\Http\\Middleware\\Audit;\nuse Illuminate\\Foundation\\Http\\Middleware\\PreventRequestsDuringMaintenance;\nreturn app()->withMiddleware(function ($middleware) {{\n{code}\n}})->create();"
        )
    }

    fn provider(name: &str, code: &str) -> String {
        format!(
            "<?php\nnamespace App\\Providers;\nuse App\\Http\\Middleware\\Audit;\nuse Illuminate\\Contracts\\Http\\Kernel;\nuse Illuminate\\Support\\Facades\\Route;\nclass {name} extends \\Illuminate\\Support\\ServiceProvider\n{{\n{code}\n}}"
        )
    }

    #[test]
    fn a_change_of_the_middleware_under_a_condition_is_found() {
        for (code, group, method) in [
            (
                "if (env('AUDIT')) { $middleware->append(Audit::class); }",
                None,
                "append()",
            ),
            (
                "if (! app()->isLocal()) { $middleware->web(append: [Audit::class]); }",
                Some("web"),
                "web()",
            ),
            (
                "env('AUDIT') && $middleware->appendToGroup('api', Audit::class);",
                Some("api"),
                "appendToGroup()",
            ),
            (
                "env('AUDIT') ? $middleware->remove(Audit::class) : null;",
                None,
                "remove()",
            ),
            (
                "$middleware->append(env('AUDIT') ? [Audit::class] : []);",
                None,
                "append()",
            ),
            (
                "$middleware->api(prepend: array_filter([env('AUDIT') ? Audit::class : null]));",
                Some("api"),
                "api()",
            ),
            (
                "foreach (config('audit.classes') as $c) { $middleware->append($c); }",
                None,
                "append()",
            ),
            (
                "try { $middleware->append(Audit::class); } catch (\\Throwable $e) {}",
                None,
                "append()",
            ),
            (
                "$middleware->group('staff', config('audit.classes'));",
                Some("staff"),
                "group()",
            ),
            (
                "if (env('AUDIT')) { \\App\\Audits::add($middleware); }",
                None,
                "`$middleware`",
            ),
            // Forms nobody listed: what isn't known to run on every start doesn't.
            (
                "foreach ([Audit::class] as $c) { if (! env('AUDIT')) { continue; } $middleware->append($c); }",
                None,
                "append()",
            ),
            (
                "foreach ([Audit::class] as $c) { $middleware->append($c); if (env('ONE')) { break; } }",
                None,
                "append()",
            ),
            (
                "switch (config('app.env')) { case 'local': $middleware->append(Audit::class); }",
                None,
                "code",
            ),
            (
                "do { $middleware->append(Audit::class); } while (false);",
                None,
                "code",
            ),
            ("require __DIR__.'/middleware.php';", None, "code"),
            (
                "$m = $middleware; $m->append(Audit::class);",
                None,
                "`$middleware`",
            ),
            ("$add = [$middleware, 'append'];", None, "`$middleware`"),
            ("$middleware->audited(Audit::class);", None, "audited()"),
            ("\\App\\Audits::add($middleware);", None, "`$middleware`"),
        ] {
            assert_eq!(
                found(&[(BOOTSTRAP, &bootstrap(code))]),
                vec![(group.map(str::to_owned), format!("{BOOTSTRAP}:5 {method}"))],
                "{code}"
            );
        }
        // After a statement that may leave.
        let early =
            bootstrap("if (app()->isLocal()) { return; }\n$middleware->append(Audit::class);");
        assert_eq!(
            found(&[(BOOTSTRAP, &early)]),
            all("bootstrap/app.php:6 append()")
        );
        // The whole closure on some starts only.
        let whole = "<?php\nif (env('AUDIT')) {\n return app()->withMiddleware(function ($m) {\n  $m->append('App\\X');\n })->create();\n}\nreturn app()->create();";
        assert_eq!(
            found(&[(BOOTSTRAP, whole)]),
            all("bootstrap/app.php:4 append()")
        );
    }

    #[test]
    fn a_change_every_start_makes_is_not() {
        for code in [
            "$middleware->append(Audit::class);",
            "$middleware->web(append: [Audit::class.':strict'])->api(remove: Audit::class);",
            "if (env('DEBUG')) { logger('on'); }\n$middleware->append(Audit::class);",
            "foreach ([Audit::class] as $c) { $middleware->append($c); }",
            "$list = [Audit::class, 'App\\X'];\n$middleware->use(array_merge($list, ['App\\Y']));",
            "$middleware->alias(['audit' => Audit::class])->append(Audit::using('strict'));",
            "$other = $middleware->append(Audit::class);",
            "$middleware->append(Audit::class);\nreturn $middleware;",
            // Neither changes an answer of the generated app.
            "if (env('AUDIT')) { $middleware->remove(PreventRequestsDuringMaintenance::class); }",
            "if (env('AUDIT')) { $middleware->preventRequestsDuringMaintenance(except: ['up']); }",
            "if (env('AUDIT')) { collect([1])->prepend(2); }",
        ] {
            let got = found(&[(BOOTSTRAP, &bootstrap(code))]);
            assert!(got.is_empty(), "{code}: {got:?}");
        }
    }

    #[test]
    fn a_class_that_is_given_the_configuration_is_read() {
        let audits = "<?php\nnamespace App;\nuse Illuminate\\Foundation\\Configuration\\Middleware;\nclass Audits {\n public static function add(Middleware $m) {\n  $m->append('App\\X');\n  if (env('AUDIT')) { $m->append('App\\Y'); }\n }\n}";
        assert_eq!(
            found(&[
                (BOOTSTRAP, &bootstrap("\\App\\Audits::add($middleware);")),
                ("app/Audits.php", audits)
            ]),
            all("app/Audits.php:7 append()")
        );
    }

    #[test]
    fn a_provider_is_read_as_every_start_runs_it() {
        let path = "app/Providers/AuditServiceProvider.php";
        let plain = "<?php\nreturn [App\\Providers\\AuditServiceProvider::class, App\\Providers\\AppServiceProvider::class];";
        let of = |code: &str| {
            let class = provider("AuditServiceProvider", code);
            found(&[(path, &class), (PROVIDERS, plain)])
        };
        for code in [
            "public function boot() { Route::pushMiddlewareToGroup('web', Audit::class); }",
            "public function boot() { $this->app->booted(function () { Route::aliasMiddleware('audit', Audit::class); }); }",
            // Laravel tenancy's own provider.
            "public function boot() { $this->events(); $this->first(); }\nprotected function first() { $list = [Audit::class, 'App\\X']; foreach (array_reverse($list) as $m) { $this->app[Kernel::class]->prependToMiddlewarePriority($m); } }",
        ] {
            let got = of(code);
            assert!(got.is_empty(), "{code}: {got:?}");
        }
        for (code, group) in [
            (
                "public function boot() { if (env('AUDIT')) { Route::pushMiddlewareToGroup('web', Audit::class); } }",
                Some("web"),
            ),
            (
                "public function boot() { if (env('AUDIT')) { $this->first(); } }\nprotected function first() { $this->app[Kernel::class]->pushMiddleware(Audit::class); }",
                None,
            ),
            (
                "public function boot() { if (! env('AUDIT')) { return; } Route::middlewareGroup('api', [Audit::class]); }",
                Some("api"),
            ),
            (
                "public function boot() { $list = [Audit::class]; if (env('AUDIT')) { $list[] = 'App\\X'; } Route::middlewareGroup('api', $list); }",
                Some("api"),
            ),
            (
                "public function boot() { switch (config('app.env')) { case 'local': Route::aliasMiddleware('audit', Audit::class); } }",
                None,
            ),
        ] {
            let got = of(code);
            assert_eq!(got.len(), 1, "{code}: {got:?}");
            assert_eq!(got[0].0.as_deref(), group, "{code}");
        }
        // The provider itself: registered on every start, on some, or in a way nobody knows.
        let sure = "public function boot() { Route::pushMiddlewareToGroup('web', Audit::class); }";
        let audit = provider("AuditServiceProvider", sure);
        let app = "<?php\nreturn [App\\Providers\\AppServiceProvider::class];";
        for (code, n) in [
            ("$this->app->register(AuditServiceProvider::class);", 0),
            (
                "if (env('AUDIT')) { $this->app->register(AuditServiceProvider::class); }",
                1,
            ),
            (
                "\\Illuminate\\Support\\Facades\\App::register(AuditServiceProvider::class);",
                1,
            ),
            (
                "$this->app->register(new AuditServiceProvider($this->app));",
                1,
            ),
            (
                "$this->app->register('App\\Providers\\AuditServiceProvider');",
                1,
            ),
        ] {
            let app_provider = provider(
                "AppServiceProvider",
                &format!("public function register() {{ {code} }}"),
            );
            let files = [
                (path, audit.as_str()),
                ("app/Providers/AppServiceProvider.php", &app_provider),
                (PROVIDERS, app),
            ];
            assert_eq!(found(&files).len(), n, "{code}");
        }
        for (rel, list, n) in [
            (
                PROVIDERS,
                "return [App\\Providers\\AuditServiceProvider::class];",
                0,
            ),
            (
                PROVIDERS,
                "return array_filter([env('AUDIT') ? App\\Providers\\AuditServiceProvider::class : null]);",
                1,
            ),
            (
                "config/app.php",
                "return ['providers' => [App\\Providers\\AuditServiceProvider::class]];",
                0,
            ),
            (
                "config/app.php",
                "return ['providers' => \\Illuminate\\Support\\ServiceProvider::defaultProviders()->merge([App\\Providers\\AuditServiceProvider::class])->toArray()];",
                0,
            ),
            (
                BOOTSTRAP,
                "return app()->withProviders([App\\Providers\\AuditServiceProvider::class])->create();",
                0,
            ),
            (PROVIDERS, "return [];", 1),
        ] {
            let list = format!("<?php\n{list}");
            assert_eq!(found(&[(path, &audit), (rel, &list)]).len(), n, "{list}");
        }
    }

    #[test]
    fn a_middleware_configured_by_something_else_than_a_closure_is_found() {
        let file = "<?php\nreturn app()->withMiddleware(new App\\Audits)->create();";
        assert_eq!(
            found(&[(BOOTSTRAP, file)]),
            all("bootstrap/app.php:2 withMiddleware()")
        );
        let none = "<?php\nreturn app()->withMiddleware()->create();";
        assert!(found(&[(BOOTSTRAP, none)]).is_empty());
    }

    #[test]
    fn a_kernel_that_changes_its_lists_is_found() {
        let kernel = |code: &str| {
            format!(
                "<?php\nnamespace App\\Http;\nuse Illuminate\\Foundation\\Http\\Kernel as HttpKernel;\nclass Kernel extends HttpKernel {{\n protected $middleware = [Middleware\\Audit::class];\n{code}\n}}"
            )
        };
        assert!(found(&[("app/Http/Kernel.php", &kernel(""))]).is_empty());
        let changed = kernel(
            "public function __construct() { if (env('AUDIT')) { $this->middlewareGroups['web'][] = 'App\\X'; } }",
        );
        assert_eq!(found(&[("app/Http/Kernel.php", &changed)]).len(), 1);
    }
}
