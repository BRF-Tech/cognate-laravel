//! Route files that decide a route or its middleware by configuration: `->middleware(config(..))`,
//! a route inside `if (env(..))`. php-facts has the routes as they were where it ran, like
//! `php artisan route:cache`, and the generator takes them as they are. The report names each such
//! line with what was collected, so a reader can tell whether it is what production has.

use crate::facts::Facts;
use crate::php::{Expr, FunctionLike, Stmt, visit_expr, visit_stmt};

/// One warning for each line that depends on the configuration.
pub fn notes(facts: &Facts) -> Vec<String> {
    let mut out = Vec::new();
    for rel in facts.app_php_files() {
        if !(rel.starts_with("routes/") || rel.contains("/routes/")) || rel.ends_with("console.php")
        {
            continue;
        }
        let Some(file) = facts.parse(&rel) else {
            continue;
        };
        let mut lines = Vec::new();
        walk(&file.statements, &mut Vec::new(), &mut lines);
        for (line, uri) in lines {
            let collected: Vec<String> = facts
                .routes
                .iter()
                .filter(|r| uri.as_deref().is_some_and(|u| ends_with(&r.uri, u)))
                .map(|r| format!("{} runs [{}]", r.label(), r.middleware.join(", ")))
                .collect();
            let collected = if collected.is_empty() {
                "see the routes in php-facts".to_owned()
            } else {
                collected.join("; ")
            };
            let note = format!(
                "{rel}:{line}: the configuration decides a route or its middleware here, and the generated app keeps what php-facts collected ({collected}). Run php-facts with production's configuration"
            );
            if !out.contains(&note) {
                out.push(note);
            }
        }
    }
    out
}

/// Whether the route `uri` can be the one a file writes as `tail`, under some prefix.
fn ends_with(uri: &str, tail: &str) -> bool {
    let (uri, tail) = (uri.trim_matches('/'), tail.trim_matches('/'));
    uri == tail || (!tail.is_empty() && uri.ends_with(&format!("/{tail}")))
}

/// The statements that register routes; the bodies of closure routes aren't among them.
/// `known` are the variables the configuration decides.
fn walk(body: &[Stmt], known: &mut Vec<String>, out: &mut Vec<(u32, Option<String>)>) {
    for s in body {
        let line = s.line();
        match s {
            Stmt::Expr(_, Expr::Assign { target, value, .. }) => {
                if let Expr::Var(v) = &**target
                    && depends(value, known)
                {
                    known.push(v.clone());
                }
                registration(value, line, known, out);
            }
            Stmt::Expr(_, e) | Stmt::Return(_, Some(e)) => registration(e, line, known, out),
            Stmt::If { branches, .. } => {
                let mut routes = false;
                visit_stmt(s, &mut |e| {
                    routes |= matches!(e, Expr::StaticCall { class, .. } if route(class));
                });
                if routes && branches.iter().any(|(cond, _)| depends(cond, known)) {
                    out.push((line, None));
                }
            }
            Stmt::Foreach { subject, body, .. } => {
                if depends(subject, known) {
                    out.push((line, None));
                }
                walk(body, known, out);
            }
            _ => {}
        }
    }
}

/// `Route::get(..)->middleware(..)`, and the groups inside it.
fn registration(
    e: &Expr,
    line: u32,
    known: &mut Vec<String>,
    out: &mut Vec<(u32, Option<String>)>,
) {
    let (mut at, mut found, mut uri) = (e, false, None);
    let mut groups: Vec<&FunctionLike> = Vec::new();
    loop {
        let (object, method, args) = match at {
            Expr::MethodCall {
                object,
                method,
                args,
                ..
            } => (Some(object), method, args),
            Expr::StaticCall {
                class,
                method,
                args,
            } if route(class) => (None, method, args),
            // A condition around the registration: `config('x') && Route::get(..)`.
            Expr::Binary(..) | Expr::Ternary { .. } => {
                let mut routes = false;
                visit_expr(at, &mut |e| {
                    routes |= matches!(e, Expr::StaticCall { class, .. } if route(class));
                });
                if routes && depends(at, known) {
                    out.push((line, None));
                }
                return;
            }
            _ => return,
        };
        for a in args {
            match &a.value {
                Expr::Closure(f) if method == "group" => groups.push(f),
                Expr::Closure(_) => {}
                value => found |= depends(value, known),
            }
        }
        match object {
            Some(object) => at = object,
            None => {
                if method != "group" && method != "middleware" {
                    uri = args.iter().find_map(|a| a.value.as_str());
                }
                break;
            }
        }
    }
    if found {
        out.push((line, uri.map(str::to_owned)));
    }
    for f in groups {
        walk(&f.body, known, out);
    }
}

fn route(class: &str) -> bool {
    class.rsplit('\\').next() == Some("Route")
}

/// Whether the configuration or the environment decides an expression.
fn depends(e: &Expr, known: &[String]) -> bool {
    let mut found = false;
    visit_expr(e, &mut |e| {
        found |= match e {
            Expr::Call(name, _) => matches!(name.as_str(), "env" | "config" | "getenv"),
            Expr::StaticCall { class, method, .. } => match class.rsplit('\\').next() {
                Some("Config" | "Env") => true,
                Some("App") => asks_environment(method),
                _ => false,
            },
            Expr::MethodCall { method, .. } => asks_environment(method),
            Expr::Var(v) => known.contains(v),
            _ => false,
        };
    });
    found
}

fn asks_environment(method: &str) -> bool {
    matches!(method, "environment" | "isLocal" | "isProduction")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_route_the_configuration_decides_is_named_with_its_line() {
        let of = |code: &str| {
            let dir = tempfile::tempdir().unwrap();
            std::fs::create_dir_all(dir.path().join("routes")).unwrap();
            std::fs::write(dir.path().join("composer.json"), "{}").unwrap();
            let source = format!("<?php\nuse Illuminate\\Support\\Facades\\Route;\n{code}");
            std::fs::write(dir.path().join("routes/web.php"), source).unwrap();
            let path = dir.path().join("php-facts.json");
            std::fs::write(
                &path,
                r#"{"schema":"cognate.php-facts/1","laravel":{"routes":[{"method":"GET","uri":"docks/piers","action":"Closure","middleware":["web","auth"]}]}}"#,
            )
            .unwrap();
            notes(&Facts::load(dir.path(), &path, None).unwrap())
        };
        let one = of(
            "Route::prefix('docks')->group(function () {\n Route::get('piers', 'X')->middleware(config('docks.login') ? 'auth' : 'guest');\n});",
        );
        assert_eq!(one.len(), 1, "{one:?}");
        assert!(one[0].starts_with("routes/web.php:4: "), "{one:?}");
        assert!(one[0].contains("runs [web, auth]"), "{one:?}");
        for code in [
            "if (env('DOCKS')) { Route::get('piers', 'X'); }",
            "if (app()->environment('local')) { Route::get('piers', 'X'); }",
            "if (\\Illuminate\\Support\\Facades\\App::environment('local')) { Route::get('piers', 'X'); }",
            "$login = config('docks.login');\nRoute::middleware($login)->group(function () {});",
            "foreach (config('docks.all') as $d) { Route::get($d, 'X'); }",
            "config('docks.open') && Route::get('piers', 'X');",
            "Route::get(config('docks.path'), 'X');",
        ] {
            assert_eq!(of(code).len(), 1, "{code}");
        }
        for code in [
            "Route::get('piers', 'X')->middleware(['web', 'auth']);",
            "Route::get('piers', function () { return env('X') ? config('a') : 1; })->name('piers');",
            "if (env('X')) { logger('on'); }",
            "$x = config('a');\nRoute::get('piers', 'X');",
        ] {
            assert!(of(code).is_empty(), "{code}");
        }
    }
}
