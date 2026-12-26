//! A write to the PHP app's session in a handler: `session()->forget(..)`, `session()->put(..)`,
//! `$request->session()->...`, `Session::..`, `session([..])` (v0.8: a review entry; v0.11: the
//! bridge's `session_write`).
//!
//! The Rust app has sessions of its own and never shares PHP's (docs/compat.md, sessions), so it
//! writes a key PHP's code reads (the user an admin panel acts for) through the bridge: `POST
//! /_cognate-bridge/session/write` (docs/bridge.md). The generator proves from the PHP source which keys
//! each statement writes: a literal, a class name (`X::class`), a class constant of the app's
//! whose value is text, and text built from those with `.`, interpolation, `sha1()`,
//! `strtolower()` and `strtoupper()`, computed here as PHP computes them. The keys go to
//! `cognate-bridge.session.keys`, the endpoint's allow list (exact keys, never a pattern), with
//! `file:line`. A key it can't compute (one read from the request, a variable) isn't written: the
//! statement is a gap and the review list says what was found (`cognate/review.json`).
//!
//! The writes are queued where PHP makes them and sent once, when the handler has its response
//! (`crate::bridge::SessionWrites::finish`): PHP changes its session in memory and
//! `StartSession` saves it once, after the action, whatever the action returned or threw.

use std::collections::BTreeSet;

use super::{E, Mode, S, T, Ty, leaves, walk};
use crate::decisions::{Binds, FileHash, file_sha256};
use crate::php::{self, BinOp, Expr};
use crate::report::{Decision, GapClass, Review};

/// Session methods that change it.
const WRITES: &[&str] = &[
    "forget",
    "put",
    "pull",
    "flush",
    "regenerate",
    "invalidate",
    "remove",
    "push",
    "increment",
    "decrement",
    "flash",
    "now",
    "reflash",
    "keep",
    "migrate",
    "regenerateToken",
    "save",
];

/// stancl/tenancy's event `Tenancy::end()` fires first, initialized or not.
const ENDING_TENANCY: &str = "Stancl\\Tenancy\\Events\\EndingTenancy";

/// One change to the PHP app's session, in the order PHP makes it.
#[derive(Debug, Clone, PartialEq)]
pub enum SessionOp {
    /// `put($key, $value)`: the value as PHP's `json_decode(.., true)` gives it back (scalars,
    /// lists and maps only).
    Put { key: String, value: E },
    /// `forget($keys)` (and `remove($key)`/`pull($key)` whose value is dropped).
    Forget(Vec<String>),
    /// `regenerate($destroy)`: a new session ID, the data kept, and a new CSRF token.
    Regenerate { destroy: bool },
    /// `migrate($destroy)`: a new session ID, the data kept.
    Migrate { destroy: bool },
}

/// A statement that writes the PHP app's session.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionWrite {
    pub ops: Vec<SessionOp>,
    /// `file:line`.
    pub location: String,
    /// `$request->session()->forget()`.
    pub construct: String,
    /// The keys it writes, each with the PHP it was computed from.
    pub keys: Vec<(String, String)>,
}

/// The session write a statement makes, as `session()->forget()`, if it makes one.
pub(super) fn session_write(e: &Expr) -> Option<String> {
    match e {
        Expr::MethodCall { object, method, .. } if WRITES.contains(&method.as_str()) => {
            match &**object {
                Expr::Call(name, args) if name == "session" && args.is_empty() => {
                    Some(format!("session()->{method}()"))
                }
                Expr::MethodCall {
                    method: inner,
                    args,
                    ..
                } if inner == "session" && args.is_empty() => {
                    Some(format!("$request->session()->{method}()"))
                }
                _ => None,
            }
        }
        Expr::StaticCall { class, method, .. }
            if WRITES.contains(&method.as_str())
                && (class == "Session" || class.ends_with("\\Facades\\Session")) =>
        {
            Some(format!("Session::{method}()"))
        }
        // `session(['key' => ..])` puts.
        Expr::Call(name, args) if name == "session" && args.len() == 1 => {
            matches!(crate::php::Expr::positional(args, 0), Some(Expr::Array(_)))
                .then(|| "session([...])".to_owned())
        }
        _ => None,
    }
}

/// Visits translated statements, nested blocks included.
fn each(stmts: &[S], f: &mut dyn FnMut(&S)) {
    use super::AppS;
    for s in stmts {
        f(s);
        match s {
            S::If {
                branches,
                otherwise,
            } => {
                for (_, b) in branches {
                    each(b, f);
                }
                if let Some(o) = otherwise {
                    each(o, f);
                }
            }
            S::ForEach { body, .. } | S::InTenant { body, .. } => each(body, f),
            S::LetSome { otherwise, .. } => each(otherwise, f),
            S::App(a) => match &**a {
                AppS::InTenant { body, .. }
                | AppS::Transaction { body, .. }
                | AppS::While { body, .. }
                | AppS::MustSome { body, .. } => each(body, f),
                AppS::Try(t) => {
                    each(&t.body, f);
                    for c in &t.catches {
                        each(&c.body, f);
                    }
                }
                AppS::ForEachJson(l) => each(&l.body, f),
                _ => {}
            },
            _ => {}
        }
    }
}

/// Every session write of translated statements, nested blocks included.
pub fn writes(stmts: &[S], out: &mut Vec<SessionWrite>) {
    each(stmts, &mut |s| {
        if let S::SessionWrite(w) = s {
            out.push(w.clone());
        }
    });
}

/// Whether translated statements end a tenant (`tenancy()->end()`): the crate needs
/// `crate::bridge::end_tenant`.
pub fn ends_tenant(stmts: &[S]) -> bool {
    let mut found = false;
    each(stmts, &mut |s| found |= matches!(s, S::EndTenant(_)));
    found
}

/// What a path through a handler has done: the session write that gives PHP's session a new
/// token, and the page that prints a token.
#[derive(Clone, Default)]
struct TokenPath {
    renewed: Option<SessionWrite>,
    page: Option<String>,
}

impl TokenPath {
    fn or(self, other: Self) -> Self {
        Self {
            renewed: self.renewed.or(other.renewed),
            page: self.page.or(other.page),
        }
    }
}

/// PHP's `sha1()`: lowercase hex.
pub fn sha1_hex(text: &str) -> String {
    use sha1::Digest as _;
    let digest = sha1::Sha1::digest(text.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

impl T<'_, '_> {
    /// A handler that gives PHP's session a new CSRF token and renders a page that prints one:
    /// PHP renders it after the action, with the new token. The bridge sends the write with the
    /// response, so the page would have the old one, and its form would be answered 419. A gap,
    /// and the line of the write.
    pub(super) fn renewed_token(&mut self, stmts: &[S]) -> Option<u32> {
        let mut found = None;
        self.token_paths(stmts, TokenPath::default(), &mut found);
        let (write, page) = found?;
        let line = write
            .location
            .rsplit(':')
            .next()
            .and_then(|n| n.parse().ok())?;
        self.gap(
            line,
            GapClass::NotYet,
            "a page with the CSRF token that the request changed",
            format!(
                "`{}` gives PHP's session a new token, and {page} the one it had",
                write.construct
            ),
        );
        Some(line)
    }

    /// What the paths that go on after `stmts` have done; `None` when none does.
    fn token_paths(
        &self,
        stmts: &[S],
        mut at: TokenPath,
        found: &mut Option<(SessionWrite, String)>,
    ) -> Option<TokenPath> {
        for s in stmts {
            match s {
                S::If {
                    branches,
                    otherwise,
                } => {
                    let mut after: Option<TokenPath> = None;
                    let mut go_on = |path: Option<TokenPath>| {
                        after = match (after.take(), path) {
                            (Some(a), Some(b)) => Some(a.or(b)),
                            (a, b) => a.or(b),
                        };
                    };
                    for (condition, body) in branches {
                        self.token_step(&S::Expr(condition.clone()), &mut at, found);
                        go_on(self.token_paths(body, at.clone(), found));
                    }
                    go_on(match otherwise {
                        Some(body) => self.token_paths(body, at.clone(), found),
                        None => Some(at.clone()),
                    });
                    at = after?;
                }
                S::LetSome {
                    value, otherwise, ..
                } => {
                    self.token_step(&S::Expr(value.clone()), &mut at, found);
                    self.token_paths(otherwise, at.clone(), found);
                }
                // The other blocks count as one step.
                _ => {
                    self.token_step(s, &mut at, found);
                    if leaves(std::slice::from_ref(s)) {
                        return None;
                    }
                }
            }
        }
        Some(at)
    }

    fn token_step(&self, s: &S, at: &mut TokenPath, found: &mut Option<(SessionWrite, String)>) {
        let s = std::slice::from_ref(s);
        let mut all = Vec::new();
        writes(s, &mut all);
        let renews = |w: &SessionWrite| {
            let new = |op: &SessionOp| matches!(op, SessionOp::Regenerate { .. });
            w.ops.iter().any(new)
        };
        if at.renewed.is_none() {
            at.renewed = all.into_iter().find(renews);
        }
        if at.page.is_none() {
            at.page = self.token_page(s, &mut BTreeSet::new());
        }
        if found.is_none()
            && let (Some(write), Some(page)) = (&at.renewed, &at.page)
        {
            *found = Some((write.clone(), page.clone()));
        }
    }

    /// The page with a CSRF token that `stmts` render, or one that may have it.
    fn token_page(&self, stmts: &[S], seen: &mut BTreeSet<String>) -> Option<String> {
        let renders = walk::renders(stmts);
        for name in &renders.views {
            match self.ctx.views.map(|v| v.load(name)) {
                Some(Ok(view)) if view.gaps.is_empty() && !view.prints_token => {}
                Some(Ok(view)) if view.prints_token => {
                    return Some(format!("the view `{name}` prints"));
                }
                _ => return Some(format!("the view `{name}`, which isn't read, may print")),
            }
        }
        if let Some(name) = renders.untranslated.first() {
            return Some(format!(
                "the view `{name}`, which isn't converted, may print"
            ));
        }
        for function in renders.calls {
            if !seen.insert(function.clone()) {
                continue;
            }
            let Some(body) = self.ctx.app.and_then(|a| a.body_of(&function)) else {
                return Some(format!("a page of `{function}()` may print"));
            };
            if let Some(page) = self.token_page(&body, seen) {
                return Some(page);
            }
        }
        None
    }

    /// `$request->session()->forget('key')` and the other writes the bridge carries: queued for
    /// the handler's `crate::bridge::SessionWrites`.
    pub(super) fn session_write_stmt(
        &mut self,
        line: u32,
        e: &Expr,
        write: &str,
    ) -> Option<Vec<S>> {
        let location = format!("{}:{line}", self.ctx.file);
        if self.ctx.mode != Mode::Handler {
            self.gap(
                line,
                GapClass::NotYet,
                "write to the PHP app's session outside a route handler",
                format!(
                    "`{write}`: the bridge's session write is sent with the handler's response"
                ),
            );
            return None;
        }
        let (method, args): (&str, &[php::Arg]) = match e {
            Expr::MethodCall {
                object,
                method,
                args,
                ..
            } => {
                // `$request->session()` on the handler's own request.
                if let Expr::MethodCall { object: r, .. } = &**object
                    && !self.is_request(r)
                {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "write to the session of something other than the request",
                        format!("`{write}`"),
                    );
                    return None;
                }
                (method.as_str(), args.as_slice())
            }
            Expr::StaticCall { method, args, .. } => (method.as_str(), args.as_slice()),
            Expr::Call(_, args) => ("put", args.as_slice()),
            _ => return None,
        };
        if args.iter().any(|a| a.spread || a.name.is_some()) {
            self.gap(
                line,
                GapClass::NotYet,
                "session write with named or spread arguments",
                format!("`{write}`"),
            );
            return None;
        }
        let mut ops = Vec::new();
        let mut keys = Vec::new();
        match (method, args.len()) {
            ("forget" | "remove" | "pull", 1..=2) => {
                // PHP runs what the second argument says, though nothing reads it.
                if args.len() != 1 {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        &format!("session {method}() with more than one argument"),
                        format!("`{write}`"),
                    );
                    return None;
                }
                let items: Vec<&Expr> = match &args[0].value {
                    Expr::Array(items) if method == "forget" => {
                        if items.iter().any(|i| i.key.is_some() || i.spread) {
                            self.session_key_review(line, write, "an array with keys");
                            return None;
                        }
                        items.iter().map(|i| &i.value).collect()
                    }
                    other => vec![other],
                };
                let mut forget = Vec::new();
                for k in items {
                    let (key, how) = self.session_key(line, write, k)?;
                    forget.push(key.clone());
                    keys.push((key, how));
                }
                ops.push(SessionOp::Forget(forget));
            }
            ("put", 2) => {
                let (key, how) = self.session_key(line, write, &args[0].value)?;
                let value = self.session_value(line, write, &args[1].value)?;
                keys.push((key.clone(), how));
                ops.push(SessionOp::Put { key, value });
            }
            ("put", 1) => {
                let Expr::Array(items) = &args[0].value else {
                    self.session_key_review(line, write, "a computed array of keys and values");
                    return None;
                };
                for item in items {
                    if item.spread {
                        self.session_key_review(line, write, "a spread array");
                        return None;
                    }
                    let Some(k) = &item.key else {
                        self.session_key_review(line, write, "an array item without a key");
                        return None;
                    };
                    let (key, how) = self.session_key(line, write, k)?;
                    let value = self.session_value(line, write, &item.value)?;
                    keys.push((key.clone(), how));
                    ops.push(SessionOp::Put { key, value });
                }
            }
            ("regenerate" | "migrate", 0..=1) => {
                let destroy = match Expr::positional(args, 0) {
                    None => false,
                    Some(Expr::Bool(b)) => *b,
                    Some(_) => {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            "session regenerate() or migrate() with a computed `$destroy`",
                            format!("`{write}`"),
                        );
                        return None;
                    }
                };
                ops.push(if method == "regenerate" {
                    SessionOp::Regenerate { destroy }
                } else {
                    SessionOp::Migrate { destroy }
                });
            }
            _ => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    &format!("session {method}() through the bridge"),
                    format!(
                        "`{write}`: the bridge's session write carries put, forget, regenerate and migrate; `flush()` and `invalidate()` would write every key, which no allow list of exact keys covers"
                    ),
                );
                return None;
            }
        }
        self.needs_request = true;
        Some(vec![S::SessionWrite(SessionWrite {
            ops,
            location,
            construct: write.to_owned(),
            keys,
        })])
    }

    /// A session key proved from the code: the key, and the PHP it was computed from. Not
    /// proved: a review entry and `None`.
    fn session_key(&mut self, line: u32, write: &str, e: &Expr) -> Option<(String, String)> {
        match self.fold_text(e, 0) {
            Some(found) => Some(found),
            None => {
                self.session_key_review(line, write, &format!("the key `{}`", describe_php(e)));
                None
            }
        }
    }

    /// Text PHP computes the same way every time from the code alone: `(value, the PHP it came
    /// from)`.
    fn fold_text(&self, e: &Expr, depth: usize) -> Option<(String, String)> {
        if depth > 8 {
            return None;
        }
        match e {
            Expr::Str(s) => Some((s.clone(), format!("'{s}'"))),
            Expr::Int(n) => Some((n.to_string(), n.to_string())),
            // `X::class` is the class's name without the leading backslash (`self::class` the
            // class the code is in; `static::class` is decided at run time).
            Expr::ClassName(c) => {
                let c = match c.as_str() {
                    "self" => self.ctx.class.clone()?,
                    "static" | "parent" => return None,
                    other => other.trim_start_matches('\\').to_owned(),
                };
                let short = crate::names::basename(&c).to_owned();
                Some((c, format!("{short}::class")))
            }
            Expr::Binary(BinOp::Concat, a, b) => {
                let (x, hx) = self.fold_text(a, depth + 1)?;
                let (y, hy) = self.fold_text(b, depth + 1)?;
                Some((format!("{x}{y}"), format!("{hx}.{hy}")))
            }
            Expr::Interp(parts) => {
                let mut v = String::new();
                let mut h = String::new();
                for p in parts {
                    let (x, hx) = self.fold_text(p, depth + 1)?;
                    v.push_str(&x);
                    h.push_str(&hx);
                }
                Some((v, h))
            }
            Expr::Call(f, args) if args.len() == 1 && !args[0].spread && args[0].name.is_none() => {
                let (x, hx) = self.fold_text(&args[0].value, depth + 1)?;
                let v = match f.as_str() {
                    "sha1" => sha1_hex(&x),
                    "strtolower" => x.to_ascii_lowercase(),
                    "strtoupper" => x.to_ascii_uppercase(),
                    _ => return None,
                };
                Some((v, format!("{f}({hx})")))
            }
            // A class constant of the app's whose value is one of the above.
            Expr::ClassConst(class, name) => {
                let class = match class.as_str() {
                    "self" => self.ctx.class.clone()?,
                    "static" | "parent" => return None,
                    other => other.trim_start_matches('\\').to_owned(),
                };
                let app = self.ctx.app?;
                let (_, parsed) = app.facts.class(&class)?;
                let c = parsed.class(&class)?;
                let (_, value) = c.constants.iter().find(|(n, _)| n == name)?;
                let (v, _) = self.fold_text(value, depth + 1)?;
                Some((v, format!("{}::{name}", crate::names::basename(&class))))
            }
            _ => None,
        }
    }

    /// A value `put()` stores: scalars, lists and maps (the bridge carries JSON, and PHP's
    /// `json_decode(.., true)` gives back the same PHP value); an object (a model, a date) would
    /// be serialized by PHP, which the bridge never carries.
    fn session_value(&mut self, line: u32, write: &str, e: &Expr) -> Option<E> {
        let (v, ty) = self.expr(line, e)?;
        let plain = |t: &Ty| {
            matches!(
                t,
                Ty::Str | Ty::Int | Ty::Float | Ty::Bool | Ty::Json | Ty::Null
            )
        };
        let ok = match &ty {
            Ty::Opt(inner) => plain(inner),
            t => plain(t),
        };
        if !ok {
            self.gap(
                line,
                GapClass::NotYet,
                "session value that isn't a scalar, a list or a map",
                format!("`{write}`: {ty:?}; PHP would store the object serialized"),
            );
            return None;
        }
        Some(self.to_json(v, &ty))
    }

    /// A session write whose key the generator can't prove: a gap, and an entry on the review
    /// list (once per statement) for a human to decide.
    fn session_key_review(&mut self, line: u32, write: &str, what: &str) {
        let file = self.ctx.file.clone();
        self.gap(
            line,
            GapClass::NotYet,
            "session key the code doesn't prove (a decision: see cognate/review.json)",
            format!("`{write}`: {what} isn't text the generator can compute from the code"),
        );
        let Some(app) = self.ctx.app else {
            return;
        };
        let unit = format!("session:{file}:{line}");
        let mut reviews = app.reviews.borrow_mut();
        if reviews.iter().any(|r| r.unit == unit) {
            return;
        }
        let found = vec![format!(
            "{file}:{line}: `{write}` writes the session of the request; {what} is computed at run time"
        )];
        let binds = Binds {
            input: FileHash {
                file: file.clone(),
                sha256: file_sha256(&app.facts.app_dir, &file).unwrap_or_default(),
            },
            middleware: Vec::new(),
            classes: Vec::new(),
        };
        let options = vec![
            "(i) the code owner writes the key as a literal, a class constant or text built from them with `.`, so the generator proves it and lists it in `cognate-bridge.session.keys`".to_owned(),
            "(ii) forward the route to the PHP app whole (http_forward)".to_owned(),
        ];
        reviews.push(Review {
            unit: unit.clone(),
            kind: "session_write".to_owned(),
            question: format!("Which session keys can `{write}` at {file}:{line} write?"),
            found,
            why: "The bridge writes the PHP session only under keys listed one by one in `cognate-bridge.session.keys`, each proved from the code; a key computed at run time can't be listed, and a pattern is never allowed.".to_owned(),
            proposed: serde_json::Value::Null,
            options: options.clone(),
            owner_fix: vec![options[0].clone()],
        });
        drop(reviews);
        app.questions.borrow_mut().push(Decision {
            unit,
            question: format!("Which session keys can `{write}` at {file}:{line} write?"),
            options: vec!["owner_fix".to_owned(), "forward".to_owned()],
            emitted: "a gap: the body answers 501 from this statement on".to_owned(),
            hint: Some(
                "no option is proposed: the project owner decides (cognate/review.json)".to_owned(),
            ),
            binds: Some(binds),
            stale: None,
        });
    }

    /// `tenancy()->end()` (stancl/tenancy) in a handler or one of the app's functions (v0.11).
    /// stancl's `Tenancy::end()` fires `EndingTenancy`, then returns at once when no tenant is
    /// initialized (vendor/stancl/tenancy/src/Tenancy.php, `end()`). With no listener on
    /// `EndingTenancy` it changes nothing outside a tenant; inside one, the rest of the request
    /// would have to leave the tenant's connection, which the generated code's scopes can't
    /// (they end with the future that holds them): there it fails closed
    /// (`crate::bridge::end_tenant`, 501), a path the report counts as a runtime gap unless
    /// nothing on the handler's routes can have started a tenant before it.
    pub(super) fn tenancy_end_stmt(&mut self, line: u32, e: &Expr) -> Option<Option<Vec<S>>> {
        let Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } = e
        else {
            return None;
        };
        if method != "end"
            || !args.is_empty()
            || !matches!(&**object, Expr::Call(n, a) if n == "tenancy" && a.is_empty())
            || !matches!(self.ctx.mode, Mode::Handler | Mode::Function)
        {
            return None;
        }
        let app = self.ctx.app?;
        // php-facts' `laravel.events` lists the app's own events' listeners, not a package's, so
        // the app's code is read: stancl's event map (`EndingTenancy::class => []` in the app's
        // TenancyServiceProvider) is the only mention it may have.
        let wildcard = app.facts.events.as_ref().is_some_and(|ev| {
            ev.wildcards
                .iter()
                .any(|w| super::events::str_is(w, ENDING_TENANCY))
        });
        let mention = ending_tenancy_listener(&app.facts.app_dir);
        if wildcard || mention.is_some() {
            self.gap(
                line,
                GapClass::ThirdParty,
                "tenancy()->end()",
                format!(
                    "stancl/tenancy fires `EndingTenancy` on every `end()` (vendor/stancl/tenancy/src/Tenancy.php, `end()`), and the app may listen to it ({}): its listeners run only in PHP",
                    mention.unwrap_or_else(|| "a wildcard listener".to_owned())
                ),
            );
            return Some(None);
        }
        let location = format!("{}:{line}", self.ctx.file);
        // A tenant this request may be in: one the body started, one a middleware of its routes
        // starts, or a callback (a tenant's `run()`) around it.
        let started = self.uses.tenant || self.ctx.tenant_routes || self.tx.is_some();
        if started {
            let g = crate::report::Gap {
                class: GapClass::NotYet,
                construct: "tenancy()->end() inside a tenant".to_owned(),
                location: Some(location.clone()),
                evidence: "PHP leaves the tenant connection for the rest of the request. The generated app cannot end an active tenant scope here and returns 501.".to_owned(),
                bridge: None,
            };
            if !self.runtime_gaps.contains(&g) {
                self.runtime_gaps.push(g);
            }
        }
        Some(Some(vec![S::EndTenant(location)]))
    }
}

/// Where the app's code may listen to stancl's `EndingTenancy`: any mention of it in `app/` or
/// `Modules/` but an import and an empty entry of stancl's event map
/// (`Events\EndingTenancy::class => [],`). `None`: no listener of the app's.
fn ending_tenancy_listener(app_dir: &std::path::Path) -> Option<String> {
    fn walk(dir: &std::path::Path, rel: &str, out: &mut Vec<(String, std::path::PathBuf)>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().into_owned();
            let path = e.path();
            let r = format!("{rel}/{name}");
            if path.is_dir() {
                if name != "vendor" && name != "node_modules" {
                    walk(&path, &r, out);
                }
            } else if name.ends_with(".php") {
                out.push((r, path));
            }
        }
    }
    let mut files = Vec::new();
    for top in ["app", "Modules"] {
        walk(&app_dir.join(top), top, &mut files);
    }
    for (rel, path) in files {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        for (i, l) in text.lines().enumerate() {
            if !l.contains("EndingTenancy") {
                continue;
            }
            let t = l.trim();
            if t.starts_with("use ") || t.starts_with("//") || t.starts_with('*') {
                continue;
            }
            let empty = t
                .split_once("EndingTenancy::class")
                .and_then(|(_, rest)| rest.trim().strip_prefix("=>"))
                .is_some_and(|rest| matches!(rest.trim(), "[]," | "[]"));
            if !empty {
                return Some(format!("{rel}:{}", i + 1));
            }
        }
    }
    None
}

/// A short PHP rendering of an expression, for a review entry.
fn describe_php(e: &Expr) -> String {
    match e {
        Expr::Var(v) => format!("${v}"),
        Expr::Str(s) => format!("'{s}'"),
        Expr::Call(f, _) => format!("{f}(..)"),
        Expr::MethodCall { method, .. } => format!("->{method}(..)"),
        Expr::StaticCall { class, method, .. } => {
            format!("{}::{method}(..)", crate::names::basename(class))
        }
        Expr::Binary(BinOp::Concat, a, b) => format!("{}.{}", describe_php(a), describe_php(b)),
        Expr::Interp(_) => "an interpolated string".to_owned(),
        Expr::Index(..) => "an array element".to_owned(),
        Expr::Prop { name, .. } => format!("->{name}"),
        _ => "a computed value".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    /// [`super::sha1_hex`] against PHP's `sha1()` (FIPS 180 test vectors).
    #[test]
    fn sha1_is_php_sha1() {
        assert_eq!(
            super::sha1_hex(""),
            "da39a3ee5e6b4b0d3255bfef95601890afd80709"
        );
        assert_eq!(
            super::sha1_hex("abc"),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
    }
}
