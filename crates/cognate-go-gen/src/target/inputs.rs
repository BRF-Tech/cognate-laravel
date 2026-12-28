//! Validated inputs (`ir::Input`) as Go: the rules as PHP wrote them (`php.RuleSet`, which runs
//! them as Laravel's Validator does) and `Validate<Name>(r)`, PHP's 422 with its messages or the
//! validated array. Laravel Go's own validation binds typed fields first (an int field rejects
//! text before any rule, `web/validate.go:62-72`), so it isn't used.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use cognate_gen::ir::{App, Authorization, Input, InputModule, PhpRule, PhpRules};

use crate::golang::{self, quote};

/// Whether the runtime answers 501 for the rule and Cognate's analysis doesn't name the gap: a row
/// looked up on a named connection or by a model's class.
fn stops(rule: &str) -> bool {
    rule.split_once(':').is_some_and(|(name, args)| {
        matches!(name, "exists" | "unique")
            && args
                .split(',')
                .next()
                .is_some_and(|table| table.contains(['.', '\\']))
    })
}

fn pairs(list: &[(String, String)]) -> String {
    let rows: Vec<String> = list
        .iter()
        .map(|(key, text)| format!("{{{}, {}}}", quote(key), quote(text)))
        .collect();
    format!("[][2]string{{{}}}", rows.join(", "))
}

/// The variable of an input's rules.
fn rules_name(input: &str) -> String {
    let mut chars = input.chars();
    let first = chars.next().map(|c| c.to_ascii_lowercase());
    first.into_iter().chain(chars).collect::<String>() + "Rules"
}

/// The rules as a `php.RuleSet` literal.
fn rule_set(rules: &PhpRules) -> String {
    let mut s = String::from("php.RuleSet{\n");
    if !rules.fields.is_empty() {
        s.push_str("\tFields: []php.RuleField{\n");
        for field in &rules.fields {
            let mut texts = Vec::new();
            let mut unread = Vec::new();
            let mut enums = Vec::new();
            let mut ignoring = Vec::new();
            for (i, rule) in field.rules.iter().enumerate() {
                match rule {
                    PhpRule::Text(text) => texts.push(quote(text)),
                    PhpRule::Unread(name) => {
                        texts.push(quote(""));
                        unread.push(format!("{i}: {}", quote(name)));
                    }
                    PhpRule::Enum { values, whole } => {
                        texts.push(quote("enum"));
                        let values: Vec<String> = values.iter().map(|v| quote(v)).collect();
                        let whole = if *whole { ", Whole: true" } else { "" };
                        enums.push(format!(
                            "{i}: {{Values: []string{{{}}}{whole}}}",
                            values.join(", ")
                        ));
                    }
                    PhpRule::Ignoring { rule, column, at } => {
                        texts.push(quote(rule));
                        ignoring.push(format!("{i}: {{Column: {}, At: {at}}}", quote(column)));
                    }
                }
            }
            let _ = write!(
                s,
                "\t\t{{Key: {}, Rules: []string{{{}}}",
                quote(&field.key),
                texts.join(", ")
            );
            if !unread.is_empty() {
                let _ = write!(s, ", Unread: map[int]string{{{}}}", unread.join(", "));
            }
            if !enums.is_empty() {
                let _ = write!(s, ", Enums: map[int]php.RuleEnum{{{}}}", enums.join(", "));
            }
            if !ignoring.is_empty() {
                let _ = write!(
                    s,
                    ", Ignoring: map[int]php.RuleIgnoring{{{}}}",
                    ignoring.join(", ")
                );
            }
            s.push_str("},\n");
        }
        s.push_str("\t},\n");
    }
    let mut rest = Vec::new();
    if !rules.messages.is_empty() {
        rest.push(("Messages:", pairs(&rules.messages)));
    }
    if !rules.attributes.is_empty() {
        rest.push(("Attributes:", pairs(&rules.attributes)));
    }
    if let Some(why) = &rules.unread {
        rest.push(("Unread:", quote(why)));
    }
    let width = rest.iter().map(|(name, _)| name.len()).max().unwrap_or(0);
    for (name, value) in rest {
        let _ = writeln!(s, "\t{name:width$} {value},");
    }
    s.push('}');
    s
}

/// The input's rules the runtime stops at.
fn not_run(rules: &PhpRules) -> Vec<String> {
    rules
        .fields
        .iter()
        .flat_map(|f| f.rules.iter().map(move |r| (f, r)))
        .filter_map(|(f, r)| match r {
            PhpRule::Text(text) if stops(text) => Some(format!("rule {text} on `{}`", f.key)),
            _ => None,
        })
        .collect()
}

/// One input's rules, type and validation function.
fn input(i: &Input) -> String {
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
        Authorization::FormRequest { class, authorize } => {
            let _ = match authorize {
                Some(at) => write!(
                    doc,
                    "Who may submit it: `{class}::authorize()` answers ({at}), and the handler asks it before these rules run."
                ),
                None => write!(
                    doc,
                    "Who may submit it: anyone, since `{class}` has no `authorize()`."
                ),
            };
            None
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
    let _ = writeln!(s, "type {} = php.Validated\n", i.name);
    let (param, arg) = if i.rules.ignored.is_empty() {
        ("", "")
    } else {
        (", ignored ...string", ", ignored...")
    };
    let _ = write!(
        s,
        "// Validate{0} validates the request's input as PHP's validate() does.",
        i.name
    );
    if !param.is_empty() {
        s.push_str(" ignored is what its `unique`\n// rules leave out.");
    }
    let _ = writeln!(
        s,
        "\nfunc Validate{0}(r *web.Request{param}) ({0}, error) {{",
        i.name
    );
    match gate.as_deref() {
        Some("true") => {
            s.push_str(
                "\t_ = r\n\n\treturn php.Validated{}, php.HTTP(403, \"This action is unauthorized.\")\n}\n",
            );
            return s;
        }
        Some(cond) => {
            let _ = writeln!(
                s,
                "\tif {cond} {{\n\t\treturn php.Validated{{}}, php.HTTP(403, \"This action is unauthorized.\")\n\t}}\n"
            );
        }
        None => {}
    }
    let _ = write!(
        s,
        "\treturn {0}.Validate(r{arg})\n}}\n\nvar {0} = {1}\n",
        rules_name(&i.name),
        rule_set(&i.rules)
    );
    s
}

/// `Judge<Name>` of each input a route's look at its request runs (`bridgeapp/phproutes.go`).
/// `code`: the module's, without them. An input that refuses every request before its rules run has
/// none there, and nothing to stop at.
pub(super) fn judges(m: &InputModule, app: &App, code: &str) -> String {
    let asked: BTreeSet<&str> = app
        .bridge
        .asks
        .values()
        .filter_map(|asks| asks.validated.as_ref())
        .filter(|asked| asked.module == m.module)
        .map(|asked| asked.name.as_str())
        .collect();
    let mut s = String::new();
    for name in asked {
        let rules = rules_name(name);
        if !code.contains(&format!("\nvar {rules} = ")) {
            let _ = write!(
                s,
                "\n// Judge{name} stops at nothing: Validate{name} refuses every request before its rules run.\nfunc Judge{name}(*web.Request, int) ({name}, bool, error) {{\n\treturn php.Validated{{}}, false, nil\n}}\n"
            );
            continue;
        }
        let _ = write!(
            s,
            "\n// Judge{name} says what Validate{name} stops at (php.RuleSet's Judge).\nfunc Judge{name}(r *web.Request, ignored int) ({name}, bool, error) {{\n\treturn {rules}.Judge(r, ignored)\n}}\n"
        );
    }
    s
}

/// `!php.Passed(r, ...)`: none of these PHP middleware let the request through.
fn passed(classes: &[String]) -> String {
    let list: Vec<String> = classes.iter().map(|c| quote(c)).collect();
    format!("!php.Passed(r, {})", list.join(", "))
}

/// One module of inputs; the inputs rendered (by type name) and what isn't answered, with why: an
/// input that isn't rendered, or a rendered one's rule.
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
        ok.insert(i.name.clone());
        parts.push(input(i));
        // It runs, and stops where PHP runs such a rule.
        failed.extend(
            not_run(&i.rules)
                .into_iter()
                .map(|why| (i.name.clone(), why)),
        );
    }
    let mut s = format!("{header}\n");
    let _ = writeln!(s, "// Inputs validated by `{}`.\n", m.php_class);
    s.push_str("package inputs\n");
    if !parts.is_empty() {
        s.push_str("\nimport (\n\t\"go.laravel.com/web\"\n\n\t\"app/php\"\n)\n");
    }
    for (name, why) in failed.iter().filter(|(name, _)| !ok.contains(name)) {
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
