//! No generated route reaches a policy ability: the shared check of both targets' golden tests.
//! A policy ability whose body isn't translated isn't written to fail closed (the Rust target's
//! denies, `false`), so no route may call one yet: every `can:` middleware is a stand-in whose
//! `handle()` isn't translated (it answers 501), and the generated code calls no ability.

use std::collections::BTreeMap;

use cognate_gen::ir::{App, MiddlewareRef};

/// The precondition the check guards, in its failure message.
pub const PRECONDITION: &str = "an untranslated policy ability must fail closed (501) before any route may call one; today Rust's emits `false`";

/// Laravel's policy-check middleware: the `can` alias or its class.
fn policy_middleware(m: &str) -> bool {
    m == "can" || m.starts_with("can:") || m.contains("Illuminate\\Auth\\Middleware\\Authorize")
}

/// The IR both targets render: every generated route whose PHP middleware checks a policy runs a
/// stand-in for that middleware whose `handle()` isn't translated (both targets answer 501 from
/// it), and no stand-in of a policy-check middleware is translated.
pub fn check_ir(app: &str, facts: &cognate_gen::facts::Facts, ir: &App) -> Vec<String> {
    let mut bad = Vec::new();
    let policy_stub = |path: &str| {
        let module = path.split("::").next().unwrap_or(path);
        ir.middleware
            .iter()
            .any(|s| s.module == module && policy_middleware(&s.php_class))
    };
    for s in &ir.middleware {
        if policy_middleware(&s.php_class) && s.body.is_some() {
            bad.push(format!(
                "{app}: the policy-check middleware `{}` is translated ({PRECONDITION})",
                s.php_class
            ));
        }
    }
    for r in &facts.routes {
        let checks = r
            .middleware
            .iter()
            .chain(r.middleware_expanded.iter().flatten())
            .any(|m| policy_middleware(m));
        if !checks {
            continue;
        }
        let generated = ir
            .routes
            .web
            .iter()
            .chain(&ir.routes.api)
            .chain(&ir.routes.plain)
            .find(|g| {
                g.php_uri == r.uri
                    && g.domain == r.domain
                    && g.methods.iter().any(|m| r.methods.contains(m))
            });
        let Some(g) = generated else {
            continue;
        };
        let stand_in = g
            .middleware
            .iter()
            .any(|m| matches!(m, MiddlewareRef::Stub(p) if policy_stub(p)));
        if !stand_in {
            bad.push(format!(
                "{app}: {} {} checks a policy, but no stand-in of its policy-check middleware runs ({PRECONDITION})",
                r.methods.join("|"),
                r.uri
            ));
        }
    }
    bad
}

/// The app's policy classes, by their generated and their PHP names.
pub fn policy_names(ir: &App) -> Vec<String> {
    ir.policies
        .iter()
        .flat_map(|p| {
            let base = p.php_class.rsplit('\\').next().unwrap_or(&p.php_class);
            [p.name.clone(), base.to_owned()]
        })
        .collect()
}

/// Only the generated query validator calls the form request's own authorization
/// hook. Keep checking the rest of the function and every other authorize call.
fn request_guard(path: &str, text: &str) -> Option<usize> {
    if path != "src/http/php_input.rs" {
        return None;
    }
    let mut body = text
        .lines()
        .enumerate()
        .skip_while(|(_, line)| *line != "pub async fn validate<T>(")
        .take_while(|(_, line)| *line != "}");
    body.find(|(_, line)| {
        line.trim()
            == "T: serde::de::DeserializeOwned + laravel::validation::ValidatesRequest + Send,"
    })?;
    let (at, _) = body.find(|(_, line)| line.trim() == "if !T::authorize(request).await? {")?;
    let (_, refusal) = body.next()?;
    (refusal.trim() == r#"return Err(laravel::abort_with(403, "This action is unauthorized."));"#)
        .then_some(at)
}

/// The generated code: outside the policies' own files, no line that isn't a comment names a
/// policy class or calls a gate or an ability (`->can()`, `authorize()`, `Gate::`), in either
/// target's spelling.
pub fn check_code(app: &str, files: &BTreeMap<String, String>, names: &[String]) -> Vec<String> {
    let calls = [
        ".can(",
        ".cannot(",
        ".authorize(",
        ".Can(",
        ".Cannot(",
        ".Authorize(",
        "policies::",
        "gate::",
        "Gate::allows",
        "Gate::denies",
        "Gate::authorize",
        "Gate::check",
        "Gate::inspect",
        "Gate.Allows",
        "Gate.Denies",
        "Gate.Authorize",
        "Gate.Check",
        "Gate.Inspect",
    ];
    let mut bad = Vec::new();
    for (path, text) in files {
        let code = path.ends_with(".rs") || path.ends_with(".go");
        if !code || path.contains("policies/") {
            continue;
        }
        let guard = request_guard(path, text);
        for (i, line) in text.lines().enumerate() {
            let t = line.trim_start();
            if t.starts_with("//") {
                continue;
            }
            let word = |w: &str| {
                t.match_indices(w).any(|(at, _)| {
                    let before = t[..at].chars().next_back();
                    let after = t[at + w.len()..].chars().next();
                    !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
                        && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
                })
            };
            let call = calls
                .iter()
                .find(|c| t.contains(*c))
                .map(|c| (*c).to_owned());
            // `authorize(` called, not a form request's own `fn authorize(` / `func (..) Authorize(`.
            let authorize = ["authorize(", "Authorize("].iter().any(|a| {
                t.match_indices(a).any(|(at, _)| {
                    let before = t[..at].trim_end();
                    let ident = t[..at].chars().next_back();
                    Some(i) != guard
                        && !before.ends_with("fn")
                        && !before.ends_with(')')
                        && !ident.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.')
                })
            });
            let name = names.iter().find(|n| word(n)).cloned();
            if let Some(what) = call
                .or(name)
                .or_else(|| authorize.then(|| "authorize(".to_owned()))
            {
                bad.push(format!(
                    "{app}: {path}:{} calls a policy ability (`{what}`): {PRECONDITION}",
                    i + 1
                ));
            }
        }
    }
    bad
}

#[test]
fn only_the_generated_form_request_guard_is_exempt() {
    let path = "src/http/php_input.rs";
    let input = r#"pub async fn validate<T>(
    request: &mut Request,
) -> laravel::Result<T>
where
    T: serde::de::DeserializeOwned + laravel::validation::ValidatesRequest + Send,
{
    if !T::authorize(request).await? {
        return Err(laravel::abort_with(403, "This action is unauthorized."));
    }
}"#;
    let count = |path: &str, code: &str| {
        let files = BTreeMap::from([(path.to_owned(), code.to_owned())]);
        check_code("probe", &files, &[]).len()
    };
    assert_eq!(count(path, input), 0);
    assert_eq!(count("src/http/handlers/x.rs", input), 1);
    assert_eq!(count(path, &input.replace("ValidatesRequest", "Policy")), 1);
    assert_eq!(count(path, &input.replace("403", "200")), 1);
    for call in [
        "Gate::authorize(request)",
        "request.authorize(user, ability)",
        "authorize(request, ability)",
        "T::authorize(request).await?",
    ] {
        let code = input.replace("\n}", &format!("\n    {call};\n}}"));
        assert_eq!(count(path, &code), 1, "{call}");
    }
}
