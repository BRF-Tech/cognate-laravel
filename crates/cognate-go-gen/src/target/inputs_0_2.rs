//! Validated inputs (`ir::Input`) as Go: a struct and `Validate<Name>(r)`, which runs PHP's
//! rules in PHP's order over PHP's merged input (`php.Validator`) and answers PHP's 422 with
//! its messages. Laravel Go's own validation binds typed fields first (an int field rejects
//! text before any rule, `web/validate.go:62-72`), so it isn't used.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use cognate_gen::ir::{Authorization, Input, InputModule, InputType, Presence, Rule};

use crate::golang::{self, pascal, quote};

fn num(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v:?}")
    }
}

fn strings(list: &[String]) -> String {
    list.iter().map(|v| quote(v)).collect::<Vec<_>>().join(", ")
}

/// A rule as a `php` rule value; `Err` names a rule the target doesn't run yet.
fn rule(r: &Rule, key: &str) -> Result<Option<String>, String> {
    Ok(Some(match r {
        Rule::Required | Rule::Present | Rule::Bail => return Ok(None),
        Rule::MinLength(n) | Rule::MinItems(n) => format!("php.MinLength({n})"),
        Rule::MaxLength(n) | Rule::MaxItems(n) => format!("php.MaxLength({n})"),
        Rule::MinValue(v) => format!("php.MinLength({})", num(*v)),
        Rule::MaxValue(v) => format!("php.MaxLength({})", num(*v)),
        Rule::Between(a, b) => format!("php.Between({}, {})", num(*a), num(*b)),
        Rule::OneOf(v) => format!("php.OneOf({})", strings(v)),
        Rule::NotOneOf(v) => format!("php.NotOneOf({})", strings(v)),
        Rule::Email => "php.Email()".to_owned(),
        Rule::Url => "php.URLRule()".to_owned(),
        Rule::Uuid => "php.UUIDRule()".to_owned(),
        Rule::Json => "php.JSONRule()".to_owned(),
        Rule::Alpha => "php.Alpha()".to_owned(),
        Rule::AlphaNum => "php.AlphaNum()".to_owned(),
        Rule::AlphaDash => "php.AlphaDash()".to_owned(),
        Rule::Lowercase => "php.Lowercase()".to_owned(),
        Rule::Uppercase => "php.Uppercase()".to_owned(),
        Rule::Regex(p) => format!("php.Regex({})", quote(p)),
        Rule::NotRegex(p) => format!("php.NotRegex({})", quote(p)),
        Rule::Confirmed => format!("php.Confirmed({})", quote(key)),
        Rule::Accepted => "php.Accepted()".to_owned(),
        Rule::Declined => "php.Declined()".to_owned(),
        Rule::Digits(n) => format!("php.Digits({n})"),
        Rule::StartsWith(v) => format!("php.StartsWith({})", strings(v)),
        Rule::EndsWith(v) => format!("php.EndsWith({})", strings(v)),
        other => return Err(format!("{other:?}")),
    }))
}

fn kind(t: &InputType) -> Option<(&'static str, &'static str)> {
    Some(match t {
        InputType::Text => ("php.KindText", "string"),
        InputType::Int => ("php.KindInt", "int64"),
        InputType::Float => ("php.KindFloat", "float64"),
        InputType::Bool => ("php.KindBool", "bool"),
        InputType::List => ("php.KindList", "[]any"),
        InputType::File => return None,
    })
}

/// One input's struct and validation function; `Err` when a rule or a field type isn't
/// rendered yet (the handlers that take it then fail closed).
fn input(i: &Input) -> Result<String, String> {
    let mut rows = Vec::new();
    let mut body = String::new();
    for f in &i.fields {
        let key = f.key.clone().unwrap_or_else(|| f.name.clone());
        let Some((kind_name, go)) = kind(&f.ty) else {
            return Err(format!("the uploaded file `{key}`"));
        };
        let presence = match f.presence {
            Presence::Required => "php.Required",
            Presence::Nullable => "php.Nullable",
            Presence::Sometimes => "php.Sometimes",
            Presence::PresentNullable => "php.PresentNullable",
        };
        if f.rules.contains(&Rule::Filled) {
            return Err(format!("`filled` on `{key}`"));
        }
        let bail = f.rules.contains(&Rule::Bail);
        let mut rules = Vec::new();
        for r in &f.rules {
            if let Some(code) = rule(r, &key).map_err(|e| format!("rule {e} on `{key}`"))? {
                rules.push(code);
            }
        }
        let field = pascal(&f.name);
        let pointer = f.presence != Presence::Required && go != "[]any";
        rows.push(vec![
            field.clone(),
            if pointer {
                format!("*{go}")
            } else {
                go.to_owned()
            },
        ]);
        let args = if rules.is_empty() {
            String::new()
        } else {
            format!(", {}", rules.join(", "))
        };
        let _ = writeln!(
            body,
            "\tif x, ok := v.Field({}, {kind_name}, {presence}, {bail}{args}).({go}); ok {{",
            quote(&key)
        );
        if pointer {
            let _ = writeln!(body, "\t\tin.{field} = &x");
        } else {
            let _ = writeln!(body, "\t\tin.{field} = x");
        }
        body.push_str("\t}\n");
    }
    let mut s = String::new();
    let mut doc = format!(
        "{} is from `$request->validate([...])` in `{}` ({}).\n\n",
        i.name, i.php, i.source
    );
    let gate = match &i.auth {
        Authorization::Authenticated { derived_from } => {
            let _ = write!(
                doc,
                "Who may submit it: any logged-in user, from the route middleware ({}).",
                derived_from.join("; ")
            );
            Some("!php.LoggedIn(r)".to_owned())
        }
        Authorization::Derived { middleware, .. } if !middleware.is_empty() => {
            let _ = write!(
                doc,
                "Who may submit it: a request one of the app's middleware let through ({}), as Cognate derived from them.",
                middleware.join(", ")
            );
            Some(passed(middleware))
        }
        Authorization::Decided {
            id,
            answer,
            middleware,
            ..
        } if answer == "middleware" && !middleware.is_empty() => {
            let _ = write!(
                doc,
                "Who may submit it: a request one of the app's middleware let through ({}) (decision `{id}`).",
                middleware.join(", ")
            );
            Some(passed(middleware))
        }
        Authorization::Decided { id, answer, .. } if answer == "anyone" => {
            let _ = write!(
                doc,
                "Who may submit it: anyone (decision `{id}`, an explicit answer, never a default)."
            );
            None
        }
        Authorization::Decided { id, answer, .. } if answer == "authenticated" => {
            let _ = write!(
                doc,
                "Who may submit it: any logged-in user (decision `{id}`)."
            );
            Some("!php.LoggedIn(r)".to_owned())
        }
        other => {
            let _ = write!(
                doc,
                "cognate-go: who may submit it isn't settled for the Laravel Go target ({}): it refuses every request (fails closed).",
                match other {
                    Authorization::Policy { .. } => "a policy check in middleware",
                    Authorization::Undecided { .. } => "needs_decision",
                    Authorization::Derived { .. } =>
                        "derived from the app's middleware, but Cognate names none",
                    _ => "a decision left to the route's middleware",
                }
            );
            Some("true".to_owned())
        }
    };
    for u in &i.untranslated {
        let _ = write!(doc, "\n\ncognate-go: rule not translated by Cognate: {u}");
    }
    s.push_str(&golang::comment(&doc, ""));
    let _ = writeln!(s, "type {} struct {{", i.name);
    s.push_str(&golang::align(&rows, "\t"));
    s.push_str("}\n\n");
    let _ = writeln!(
        s,
        "// Validate{0} validates the request's input as PHP's validate() does.\nfunc Validate{0}(r *web.Request) ({0}, error) {{\n\tvar in {0}",
        i.name
    );
    match gate.as_deref() {
        Some("true") => {
            s.push_str(
                "\t_ = r\n\n\treturn in, php.HTTP(403, \"This action is unauthorized.\")\n}\n",
            );
            return Ok(s);
        }
        Some(cond) => {
            let _ = writeln!(
                s,
                "\tif {cond} {{\n\t\treturn in, php.HTTP(403, \"This action is unauthorized.\")\n\t}}"
            );
        }
        None => {}
    }
    s.push_str("\tv := php.NewValidator(r)\n");
    s.push_str(&body);
    s.push_str("\n\treturn in, v.Err()\n}\n");
    Ok(s)
}

/// `!php.Passed(r, ...)`: none of these PHP middleware let the request through.
fn passed(classes: &[String]) -> String {
    let list: Vec<String> = classes.iter().map(|c| quote(c)).collect();
    format!("!php.Passed(r, {})", list.join(", "))
}

/// One module of inputs; the inputs rendered (by struct name) and those that weren't, with why.
pub(super) fn module(
    header: &str,
    m: &InputModule,
    invalid_guard: Option<&str>,
) -> (String, BTreeSet<String>, Vec<(String, String)>) {
    let mut ok = BTreeSet::new();
    let mut failed = Vec::new();
    let mut parts = Vec::new();
    for i in &m.inputs {
        if let Some(why) = invalid_guard
            && (matches!(&i.auth, Authorization::Authenticated { .. })
                || matches!(&i.auth, Authorization::Decided { answer, .. } if answer == "authenticated"))
        {
            failed.push((i.name.clone(), why.to_owned()));
            continue;
        }
        match input(i) {
            Ok(code) => {
                ok.insert(i.name.clone());
                parts.push(code);
            }
            Err(why) => failed.push((i.name.clone(), why)),
        }
    }
    let mut s = format!("{header}\n");
    let _ = writeln!(s, "// Inputs validated by `{}`.\n", m.php_class);
    s.push_str("package inputs\n");
    if !parts.is_empty() {
        s.push_str("\nimport (\n\t\"go.laravel.com/web\"\n\n\t\"app/php\"\n)\n");
    }
    for (name, why) in &failed {
        let _ = write!(
            s,
            "\n// cognate-go: {name} isn't rendered yet ({why}): the handlers that take it answer 501.\n"
        );
    }
    for p in parts {
        s.push('\n');
        s.push_str(&p);
    }
    (s, ok, failed)
}
