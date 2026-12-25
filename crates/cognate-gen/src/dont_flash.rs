//! The input the app never keeps in the session: Laravel's three passwords and what the app adds with
//! `$exceptions->dontFlash([..])` or an exception handler's own `$dontFlash`. PHP leaves it out of the
//! old input of a refused form (`Handler::invalid()`, `Arr::except`).
//!
//! The names are read from the code, so only a list written out in a statement every start runs is
//! known. Where the code may add another name the answer is an error, and
//! [`crate::http_settings`] answers 501 on the routes with a session: a refused form there could
//! keep a value the app says never to keep.

use crate::csrf::{chain, string_list};
use crate::facts::Facts;
use crate::ir::DONT_FLASH;
use crate::middleware_calls::{BOOTSTRAP, all_statements, given_to, hides, may_leave};
use crate::php::{Arg, Expr, Stmt, visit_stmt};

const HANDLER: &str = "Illuminate\\Foundation\\Exceptions\\Handler";

/// The app's own names, Laravel's left out; or where the code may add one that can't be read.
pub fn read(facts: &Facts) -> Result<Vec<String>, String> {
    let mut own: Vec<String> = Vec::new();
    for rel in facts.app_php_files() {
        if rel.starts_with("resources/views/") || rel.starts_with("bootstrap/cache/") {
            continue;
        }
        let Ok(source) = std::fs::read(facts.app_dir.join(&rel)) else {
            continue;
        };
        let source = String::from_utf8_lossy(&source).to_ascii_lowercase();
        let written = source.matches("dontflash").count();
        if written == 0 {
            continue;
        }
        let Some(file) = facts.parse(&rel) else {
            return Err(format!(
                "{rel}: `dontFlash` in a file the parser can't read"
            ));
        };

        let mut seen = 0;
        let mut calls = Vec::new();
        for s in all_statements(&file) {
            visit_stmt(s, &mut |e| match e {
                Expr::MethodCall { method, .. } | Expr::StaticCall { method, .. }
                    if method.eq_ignore_ascii_case("dontFlash") =>
                {
                    seen += 1;
                    calls.push(s.line());
                }
                Expr::Prop { name, .. } | Expr::StaticProp { name, .. } if name == "dontFlash" => {
                    seen += 1;
                    calls.push(s.line());
                }
                _ => {}
            });
        }
        let sure = if rel == BOOTSTRAP {
            sure(&file.statements)
        } else {
            Vec::new()
        };
        if calls.len() != sure.len() {
            let line = calls.first().copied().unwrap_or_default();
            return Err(format!(
                "{rel}:{line}: `dontFlash` outside the plain statements of `withExceptions()` in {BOOTSTRAP}"
            ));
        }
        for (line, args) in &sure {
            let Some(names) = names(args) else {
                return Err(format!(
                    "{rel}:{line}: `dontFlash()` with something other than the names written out"
                ));
            };
            own.extend(names);
        }

        for class in &file.classes {
            let Some(property) = class.properties.iter().find(|p| p.name == "dontFlash") else {
                continue;
            };
            seen += 1;
            let at = format!("{rel}:{}", property.line);
            let Some(names) = property.default.as_ref().and_then(string_list) else {
                return Err(format!(
                    "{at}: a `$dontFlash` that isn't a list of names written out"
                ));
            };
            // A property takes the place of Laravel's own list, and the generated app always leaves
            // out the three passwords.
            if let Some(kept) = DONT_FLASH
                .iter()
                .find(|name| !names.iter().any(|n| n == *name))
            {
                return Err(format!(
                    "{at}: a `$dontFlash` without `{kept}`, which PHP then keeps and the generated app doesn't"
                ));
            }
            if names.iter().all(|n| DONT_FLASH.contains(&n.as_str())) {
                continue;
            }
            let extends = class.extends.as_deref().map(|c| c.trim_start_matches('\\'));
            if extends != Some(HANDLER) || !bound(facts, &class.fqn) {
                return Err(format!(
                    "{at}: `$dontFlash` of a class {BOOTSTRAP} doesn't name as the app's exception handler"
                ));
            }
            own.extend(names);
        }
        if written > seen && all_statements(&file).any(hides) {
            return Err(format!(
                "{rel}: `dontFlash` in code the generator can't read"
            ));
        }
    }
    let mut out: Vec<String> = Vec::new();
    for name in own {
        if !DONT_FLASH.contains(&name.as_str()) && !out.contains(&name) {
            out.push(name);
        }
    }
    Ok(out)
}

/// Whether `bootstrap/app.php` names the class.
fn bound(facts: &Facts, class: &str) -> bool {
    let Some(file) = facts.parse(BOOTSTRAP) else {
        return false;
    };
    let mut found = false;
    for s in all_statements(&file) {
        visit_stmt(s, &mut |e| {
            found |= matches!(e, Expr::ClassName(c) | Expr::Str(c)
                if c.trim_start_matches('\\').eq_ignore_ascii_case(class));
        });
    }
    found
}

/// The `dontFlash()` calls every start makes: statements of the `withExceptions()` closures with none
/// before them that can leave early.
fn sure(statements: &[Stmt]) -> Vec<(u32, Vec<Arg>)> {
    let mut out = Vec::new();
    for s in statements {
        if let Stmt::Expr(_, e) | Stmt::Return(_, Some(e)) = s {
            for closure in given_to(e, "withExceptions") {
                let Expr::Closure(f) = closure else {
                    continue;
                };
                let Some(param) = f.params.first() else {
                    continue;
                };
                for b in &f.body {
                    if let Stmt::Expr(line, e) | Stmt::Return(line, Some(e)) = b {
                        let calls = chain(e, &param.name).unwrap_or_default();
                        out.extend(
                            calls
                                .into_iter()
                                .filter(|(method, _)| method.eq_ignore_ascii_case("dontFlash"))
                                .map(|(_, args)| (*line, args)),
                        );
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

/// The names one call gives: `'pin'` or `['pin', 'card.cvc']`.
fn names(args: &[Arg]) -> Option<Vec<String>> {
    match args {
        [only] if !only.spread => match &only.value {
            Expr::Str(one) => Some(vec![one.clone()]),
            list => string_list(list),
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(files: &[(&str, &str)]) -> Result<Vec<String>, String> {
        let dir = tempfile::tempdir().unwrap();
        for (rel, source) in files {
            let path = dir.path().join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, source).unwrap();
        }
        std::fs::write(
            dir.path().join("composer.json"),
            r#"{"autoload": {"psr-4": {"App\\": "app/"}}}"#,
        )
        .unwrap();
        let path = dir.path().join("php-facts.json");
        std::fs::write(
            &path,
            r#"{"schema":"cognate.php-facts/1","laravel":{"routes":[]}}"#,
        )
        .unwrap();
        read(&Facts::load(dir.path(), &path, None).unwrap())
    }

    fn bootstrap(code: &str) -> Result<Vec<String>, String> {
        let file = format!(
            "<?php\nreturn app()->withExceptions(function ($exceptions) {{\n    {code}\n}})->create();"
        );
        found(&[(BOOTSTRAP, &file)])
    }

    fn handler(list: &str, bound: &str) -> Result<Vec<String>, String> {
        let class = format!(
            "<?php\nnamespace App\\Exceptions;\nuse Illuminate\\Foundation\\Exceptions\\Handler as Base;\nclass Handler extends Base {{\n    protected $dontFlash = {list};\n}}"
        );
        let app = format!(
            "<?php\n$app = new App();\n$app->singleton('handler', {bound}::class);\nreturn $app;"
        );
        found(&[("app/Exceptions/Handler.php", &class), (BOOTSTRAP, &app)])
    }

    #[test]
    fn a_list_written_out_is_read() {
        assert_eq!(bootstrap("//"), Ok(vec![]));
        for (code, want) in [
            ("$exceptions->dontFlash('pin');", vec!["pin"]),
            (
                "$exceptions->dontFlash(['pin', 'card.cvc', 'password']);",
                vec!["pin", "card.cvc"],
            ),
            (
                "$exceptions->dontReport([X::class])->dontFlash(attributes: ['pin']);\n    $exceptions->dontFlash('pin', );\n    $exceptions->dontFlash('iban');",
                vec!["pin", "iban"],
            ),
        ] {
            assert_eq!(bootstrap(code).unwrap(), want, "{code}");
        }
        let short =
            "<?php\nreturn app()->withExceptions(fn ($e) => $e->dontFlash(['pin']))->create();";
        assert_eq!(found(&[(BOOTSTRAP, short)]).unwrap(), ["pin"]);
    }

    #[test]
    fn a_list_that_may_be_another_one_is_an_error() {
        for code in [
            "$exceptions->dontFlash(config('app.private'));",
            "$exceptions->dontFlash(['pin', $name]);",
            "$exceptions->dontFlash([...$names]);",
            "$exceptions->dontFlash(...$names);",
            "if (env('SHOP')) { $exceptions->dontFlash('pin'); }",
            "if (env('SHOP')) { return; }\n    $exceptions->dontFlash('pin');",
            "switch (env('SHOP')) { case 1: $exceptions->dontFlash('pin'); }",
        ] {
            assert!(bootstrap(code).is_err(), "{code}");
        }
        let provider = "<?php\nnamespace App\\Providers;\nclass P { public function boot($handler) { $handler->dontFlash('pin'); } }";
        assert!(found(&[("app/Providers/P.php", provider)]).is_err());
    }

    #[test]
    fn an_exception_handlers_own_list_is_read() {
        const LARAVELS: &str = "['current_password', 'password', 'password_confirmation']";
        const OWN: &str = "['current_password', 'password', 'password_confirmation', 'pin']";
        assert_eq!(handler(LARAVELS, "\\Other"), Ok(vec![]));
        assert_eq!(handler(OWN, "\\App\\Exceptions\\Handler").unwrap(), ["pin"]);
        // Nothing says PHP uses the class.
        assert!(handler(OWN, "\\Other").is_err());
        // PHP keeps the passwords then.
        assert!(handler("['pin']", "\\App\\Exceptions\\Handler").is_err());
        assert!(handler("self::PRIVATE", "\\App\\Exceptions\\Handler").is_err());
    }
}
