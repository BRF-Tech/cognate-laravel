//! Who may submit an input, derived from the app's own middleware (generators v0.7).
//!
//! The generator derives an input's authorization from the middleware of every route that
//! reaches it. Laravel's `auth` is one way; an app's own middleware that authenticates the caller
//! (an API key, a signed token) is another, and the generator proves it from the PHP:
//!
//! 1. every route that reaches the input runs a middleware that qualifies;
//! 2. its `handle()` is translated in full (a stand-in can't be relied on);
//! 3. `handle()` ends with the only `return $next($request);`, and before it, on the one path
//!    that reaches it:
//!    - at least one guard refuses the request with 401 or 403 (`if (...) { abort(401, ..); }`,
//!      `abort_if(.., 403)`, `abort_unless(.., 401)`), in `handle()` itself or in a method of the
//!      class (its app parents or traits) it calls as a statement, followed into nested calls;
//!    - after the first guard, a statement records who the request is for on the request
//!      (`$request->attributes->set(..)`) or starts the tenant it is for
//!      (`tenancy()->initialize(..)`);
//!
//!    and no other statement returns or calls `$next`, so no path reaches the handler around
//!    the guards.
//!
//! A proved input is `derived`: its `authorize` lets the request through only when one of those
//! middleware did, and the report lists the proof (each guard's and record's `file:line`, and the
//! middleware file's SHA-256: the derivation is redone on every run, so a changed file is read
//! again). `anyone` is never derived.
//!
//! What isn't proved becomes an entry of the review list (`review.rs`): what was found, why it
//! isn't a proof, the decision a human may approve, and what the code owner can change in the PHP
//! so the generator proves it.

use serde::Serialize;

use crate::facts::Facts;
use crate::php::{self, Expr, FunctionLike, Stmt};

/// The proof that a middleware authenticates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Evidence {
    pub class: String,
    pub file: String,
    pub sha256: String,
    /// The guards refusing with 401/403, `file:line`.
    pub guards: Vec<String>,
    /// Where the caller is recorded on the request, `file:line`.
    pub records: Vec<String>,
}

/// What the generator found in a middleware.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Finding {
    Proved(Evidence),
    NotProved {
        class: String,
        file: String,
        /// What is there (guards and records found before the proof failed).
        guards: Vec<String>,
        records: Vec<String>,
        /// Why it isn't a proof, with `file:line` when it points at a statement.
        why: String,
        /// What the code owner can change so the generator proves it.
        fix: String,
    },
}

impl Finding {
    pub fn class(&self) -> &str {
        match self {
            Finding::Proved(e) => &e.class,
            Finding::NotProved { class, .. } => class,
        }
    }

    /// One line for the review list.
    pub fn describe(&self) -> String {
        match self {
            Finding::Proved(e) => format!(
                "`{}` authenticates: refuses with 401/403 at {} and records the caller at {}",
                e.class,
                e.guards.join(", "),
                e.records.join(", ")
            ),
            Finding::NotProved {
                class,
                guards,
                records,
                why,
                ..
            } => {
                let mut s = format!("`{class}` isn't proved to authenticate: {why}");
                if !guards.is_empty() {
                    s.push_str(&format!(" (guards found at {})", guards.join(", ")));
                }
                if !records.is_empty() {
                    s.push_str(&format!(" (caller recorded at {})", records.join(", ")));
                }
                s
            }
        }
    }
}

/// Reads a middleware class and proves (or not) that it authenticates. `translated`: its
/// `handle()` is translated in full.
pub fn middleware(facts: &Facts, class: &str, translated: bool) -> Finding {
    let not = |file: &str, guards: Vec<String>, records: Vec<String>, why: String, fix: &str| {
        Finding::NotProved {
            class: class.to_owned(),
            file: file.to_owned(),
            guards,
            records,
            why,
            fix: fix.to_owned(),
        }
    };
    let Some((file, handle)) = method(facts, class, "handle") else {
        return not(
            "",
            Vec::new(),
            Vec::new(),
            "its `handle()` isn't in the app's code".to_owned(),
            "Keep the middleware's `handle()` in the app (or one of its app parents or traits).",
        );
    };
    let next = handle
        .params
        .get(1)
        .map(|p| p.name.clone())
        .unwrap_or_default();
    let mut found = Found::default();
    let resolve = |m: &str| method(facts, class, m);
    if let Err((why, fix)) = gate(&resolve, &file, &handle.body, &next, &mut found, 0) {
        return not(&file, found.guards, found.records, why, fix);
    }
    if found.guards.is_empty() {
        return not(
            &file,
            found.guards,
            found.records,
            format!(
                "no statement before `return ${next}($request)` refuses the request with 401 or 403 ({file}:{})",
                handle.line
            ),
            "Refuse a request that doesn't authenticate with `abort(401, ..)` (or 403) in `handle()`, or in a method of the class it calls, before `return $next($request)`.",
        );
    }
    if found.records.is_empty() {
        return not(
            &file,
            found.guards,
            found.records,
            format!(
                "nothing after the guards records who the request is for ({file}:{})",
                handle.line
            ),
            "After the checks, record the caller on the request (`$request->attributes->set('client', $client)`) or start its tenant (`tenancy()->initialize($tenant)`).",
        );
    }
    if !translated {
        return not(
            &file,
            found.guards,
            found.records,
            "its `handle()` isn't translated in full, so the generated app can't rely on it (its unit lists the gaps)".to_owned(),
            "Nothing to change in the PHP for the proof itself: the middleware's translation gaps (its unit in the report) must close first.",
        );
    }
    Finding::Proved(Evidence {
        class: class.to_owned(),
        sha256: crate::decisions::file_sha256(&facts.app_dir, &file).unwrap_or_default(),
        file,
        guards: found.guards,
        records: found.records,
    })
}

#[derive(Default)]
struct Found {
    guards: Vec<String>,
    records: Vec<String>,
}

type Why = (String, &'static str);

/// Walks the one path of `body` (`handle()` or a method it calls): guards, records, and nothing
/// that returns or runs `$next` early.
fn gate(
    resolve: &dyn Fn(&str) -> Option<(String, FunctionLike)>,
    file: &str,
    body: &[Stmt],
    next: &str,
    found: &mut Found,
    depth: usize,
) -> Result<(), Why> {
    let (stmts, last) = if depth == 0 {
        match body.split_last() {
            Some((Stmt::Return(_, Some(Expr::VarCall(v, args))), rest))
                if v == next && args.len() == 1 =>
            {
                (rest, true)
            }
            _ => {
                return Err((
                    format!(
                        "`handle()` doesn't end with `return ${next}($request);` ({file}:{})",
                        body.last().map_or(0, Stmt::line)
                    ),
                    "End `handle()` with `return $next($request);`, the only statement that runs `$next`.",
                ));
            }
        }
    } else {
        // A method it calls may end with a `return` of its result.
        match body.split_last() {
            Some((Stmt::Return(..), rest)) => (rest, false),
            _ => (body, false),
        }
    };
    let _ = last;
    for s in stmts {
        if let Some(line) = early_exit(s, next) {
            return Err((
                format!("a path returns or runs `$next` before the checks end ({file}:{line})"),
                "Make every path that doesn't authenticate end with `abort(401)`/`abort(403)`; only the last statement may return `$next($request)`.",
            ));
        }
        if let Some(line) = guard(s) {
            found.guards.push(format!("{file}:{line}"));
            continue;
        }
        if let Stmt::Expr(line, e) = s {
            if !found.guards.is_empty() && records_identity(e) {
                found.records.push(format!("{file}:{line}"));
                continue;
            }
            // A check in one of the class's own methods (`$this->authenticate($request)`,
            // `$client = $this->resolve($request)`), followed.
            let call = match e {
                Expr::Assign { value, .. } => &**value,
                other => other,
            };
            if let Expr::MethodCall {
                object, method: m, ..
            } = call
                && php::is_this(object)
                && depth < 4
                && let Some((mfile, f)) = resolve(m)
            {
                gate(resolve, &mfile, &f.body, next, found, depth + 1)?;
            }
        }
    }
    Ok(())
}

/// A statement that returns or runs `$next`, anywhere inside it: its line.
fn early_exit(s: &Stmt, next: &str) -> Option<u32> {
    let mut hit = None;
    walk(s, &mut |st| {
        if let Stmt::Return(line, _) = st {
            hit.get_or_insert(*line);
        }
    });
    php::visit_stmt(s, &mut |e| {
        if matches!(e, Expr::VarCall(v, _) if v == next) {
            hit.get_or_insert(s.line());
        }
    });
    hit
}

fn walk(s: &Stmt, f: &mut dyn FnMut(&Stmt)) {
    f(s);
    match s {
        Stmt::If {
            branches,
            otherwise,
            ..
        } => {
            for (_, b) in branches {
                for x in b {
                    walk(x, f);
                }
            }
            for x in otherwise.iter().flatten() {
                walk(x, f);
            }
        }
        Stmt::Foreach { body, .. } | Stmt::While { body, .. } => {
            for x in body {
                walk(x, f);
            }
        }
        Stmt::Try {
            body,
            catches,
            finally,
            ..
        } => {
            for x in body {
                walk(x, f);
            }
            for c in catches {
                for x in &c.body {
                    walk(x, f);
                }
            }
            for x in finally.iter().flatten() {
                walk(x, f);
            }
        }
        _ => {}
    }
}

/// `if (...) { abort(401|403, ..); }` without `else`, or `abort_if(.., 401|403, ..)` /
/// `abort_unless(.., 401|403, ..)`: its line.
fn guard(s: &Stmt) -> Option<u32> {
    match s {
        Stmt::If {
            line,
            branches,
            otherwise: None,
        } if branches.len() == 1 => match branches[0].1.as_slice() {
            [Stmt::Expr(_, Expr::Call(name, args))] if name == "abort" => {
                auth_status(args.first().map(|a| &a.value)).then_some(*line)
            }
            _ => None,
        },
        Stmt::Expr(line, Expr::Call(name, args))
            if name == "abort_if" || name == "abort_unless" =>
        {
            auth_status(args.get(1).map(|a| &a.value)).then_some(*line)
        }
        _ => None,
    }
}

fn auth_status(e: Option<&Expr>) -> bool {
    matches!(e, Some(Expr::Int(401 | 403)))
}

/// `$request->attributes->set(..)` or `tenancy()->initialize(..)`.
fn records_identity(e: &Expr) -> bool {
    let Expr::MethodCall { object, method, .. } = e else {
        return false;
    };
    match (&**object, method.as_str()) {
        (Expr::Prop { name, .. }, "set") => name == "attributes",
        (Expr::Call(f, args), "initialize") => f == "tenancy" && args.is_empty(),
        _ => false,
    }
}

/// A method of `class`: its own, an app parent's or a trait's. (file, method)
fn method(facts: &Facts, class: &str, name: &str) -> Option<(String, FunctionLike)> {
    let mut owner = class.to_owned();
    for _ in 0..8 {
        let (file, parsed) = facts.class(&owner)?;
        let c = parsed.class(&owner)?;
        if let Some(m) = c.method(name) {
            return Some((file, m.clone()));
        }
        for t in &c.traits {
            let t = t.trim_start_matches('\\');
            if let Some((tfile, tparsed)) = facts.class(t)
                && let Some(m) = tparsed.class(t).and_then(|tc| tc.method(name))
            {
                return Some((tfile, m.clone()));
            }
        }
        let parent = c.extends.clone()?;
        let parent = parent.trim_start_matches('\\');
        if !(parent.starts_with("App\\") || parent.starts_with("Modules\\")) {
            return None;
        }
        owner = parent.to_owned();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(src: &str, name: &str) -> Vec<Stmt> {
        let f = php::parse(src.as_bytes());
        let c = &f.classes[0];
        c.methods
            .iter()
            .find(|m| m.name == name)
            .unwrap()
            .body
            .clone()
    }

    fn walk_gate(src: &str) -> Result<(Vec<String>, Vec<String>), String> {
        let mut found = Found::default();
        // The class's own methods, from the same source.
        let parsed = php::parse(src.as_bytes());
        let resolve = |m: &str| {
            parsed.classes[0]
                .method(m)
                .map(|f| ("app/M.php".to_owned(), f.clone()))
        };
        gate(
            &resolve,
            "app/M.php",
            &body(src, "handle"),
            "next",
            &mut found,
            0,
        )
        .map_err(|(why, _)| why)?;
        Ok((found.guards, found.records))
    }

    #[test]
    fn a_guarded_middleware_that_records_the_caller_is_proved() {
        let (guards, records) = walk_gate(
            "<?php class M { public function handle($request, $next) {\n$k = $request->header('X');\nif (! $k) { abort(401, 'no'); }\n$c = C::find($k);\nif (! $c) { abort(403); }\n$request->attributes->set('c', $c);\nreturn $next($request);\n} }",
        )
        .expect("a gate");
        assert_eq!(guards, vec!["app/M.php:3", "app/M.php:5"]);
        assert_eq!(records, vec!["app/M.php:6"]);
    }

    #[test]
    fn a_path_around_the_guards_is_not_a_proof() {
        let early = walk_gate(
            "<?php class M { public function handle($request, $next) {\nif ($request->is('open')) { return $next($request); }\nif (! $request->header('X')) { abort(401); }\n$request->attributes->set('c', 1);\nreturn $next($request);\n} }",
        );
        assert!(early.unwrap_err().contains("app/M.php:2"));
        // A 404 doesn't authenticate; nothing recorded isn't a caller.
        let (guards, _) = walk_gate(
            "<?php class M { public function handle($request, $next) {\nif (! $request->header('X')) { abort(404); }\n$request->attributes->set('c', 1);\nreturn $next($request);\n} }",
        )
        .unwrap();
        assert!(guards.is_empty());
        let (_, records) = walk_gate(
            "<?php class M { public function handle($request, $next) {\nif (! $request->header('X')) { abort(401); }\nreturn $next($request);\n} }",
        )
        .unwrap();
        assert!(records.is_empty());
    }

    #[test]
    fn a_check_in_a_method_of_the_class_is_followed() {
        let (guards, records) = walk_gate(
            "<?php class M {
public function handle($request, $next) {
$this->authenticate($request);
return $next($request);
}
private function authenticate($request): void {
$c = C::find($request->header('X'));
abort_unless($c !== null, 401);
$request->attributes->set('c', $c);
}
}",
        )
        .expect("a gate");
        assert_eq!(guards, vec!["app/M.php:8"]);
        assert_eq!(records, vec!["app/M.php:9"]);
    }
}
