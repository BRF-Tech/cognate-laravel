//! Validated inputs: an inline `$request->validate([...])` becomes a `#[laravel::input]`
//! struct. Who may submit it comes from the route's middleware; when it can't be derived, the
//! struct denies and the question goes to `needs_decision`. `anyone` is never a default.

use std::collections::BTreeSet;

use crate::facts::Facts;
use crate::ir::{self, Authorization, InputType, Presence, Rule};
use crate::names;
use crate::php::{self, BinOp, Expr};

/// Shared by both validators and both Eloquent writers. Keep the alternatives
/// disjoint: PHP reads slashes month-first and dots or dashes day-first.
pub const CALENDAR_PATTERN: &str = concat!(
    r"(?i)^(?:(?P<weekday>mon(?:day)?|tue(?:sday)?|wed(?:nesday)?|thu(?:rsday)?|fri(?:day)?|sat(?:urday)?|sun(?:day)?),? +)?",
    r"(?:(?P<ymd>[0-9]{4}-[0-9]{1,2}-[0-9]{1,2}|[0-9]{4}/[0-9]{1,2}/[0-9]{1,2}|[0-9]{8})",
    r"|(?P<mdy>[0-9]{1,2}/[0-9]{1,2}/[0-9]{4})",
    r"|(?P<dmy>[0-9]{1,2}\.[0-9]{1,2}\.[0-9]{4}|[0-9]{1,2}-[0-9]{1,2}-[0-9]{4})",
    r"|(?P<day>[0-9]{1,2}) +(?P<month>[a-z]{3,9}) +(?P<year>[0-9]{4})",
    r"|(?P<first>[a-z]{3,9}) +(?P<dom>[0-9]{1,2}),? +(?P<yyyy>[0-9]{4}))",
    r"(?:(?:T| +)(?P<hour>[0-9]{1,2}):(?P<minute>[0-9]{2})(?::(?P<second>[0-9]{2})(?P<fraction>\.[0-9]{1,9})?)?(?: *(?P<ampm>am|pm))?)?",
    r"(?: *(?P<zone>Z|UTC|[+-][0-9]{2}(?::?[0-9]{2})?))?\z",
);

/// One `validate()` call found in a body.
#[derive(Debug, Clone)]
pub struct ValidateCall {
    pub line: u32,
    pub rules: Expr,
    pub messages: Option<Expr>,
    pub attributes: Option<Expr>,
    /// The variable the result is assigned to (`$data = $request->validate(...)`).
    pub assigned_to: Option<String>,
}

/// Every `$request->validate([...])` / `request()->validate([...])` in a body, in order.
pub fn validate_calls(body: &[php::Stmt]) -> Vec<ValidateCall> {
    let mut out = Vec::new();
    collect_validate_calls(body, &mut out);
    out
}

/// A `$request->validate([...]);` whose result nothing takes, as one a variable of its own takes.
pub fn name_validated(body: &mut [php::Stmt]) {
    fn walk(body: &mut [php::Stmt], n: &mut usize) {
        for s in body {
            match s {
                php::Stmt::If {
                    branches,
                    otherwise,
                    ..
                } => {
                    for (_, b) in branches {
                        walk(b, n);
                    }
                    if let Some(o) = otherwise {
                        walk(o, n);
                    }
                }
                php::Stmt::Expr(_, value) if matches!(&*value, Expr::MethodCall { object, method, .. } if method == "validate" && is_request(object)) =>
                {
                    let call = std::mem::replace(value, Expr::Null);
                    *value = Expr::Assign {
                        op: php::AssignOp::Assign,
                        target: Box::new(Expr::Var(format!("_cognate_valid{n}"))),
                        value: Box::new(call),
                    };
                    *n += 1;
                }
                _ => {}
            }
        }
    }
    walk(body, &mut 0);
}

/// The statements of a block, nested blocks flattened: a `validate()` inside an `if` is found at
/// its own statement's line.
fn collect_validate_calls(body: &[php::Stmt], out: &mut Vec<ValidateCall>) {
    for s in body {
        match s {
            php::Stmt::If {
                branches,
                otherwise,
                ..
            } => {
                for (_, b) in branches {
                    collect_validate_calls(b, out);
                }
                if let Some(o) = otherwise {
                    collect_validate_calls(o, out);
                }
                continue;
            }
            php::Stmt::Foreach { body, .. } | php::Stmt::While { body, .. } => {
                collect_validate_calls(body, out);
                continue;
            }
            php::Stmt::Try {
                body,
                catches,
                finally,
                ..
            } => {
                collect_validate_calls(body, out);
                for c in catches {
                    collect_validate_calls(&c.body, out);
                }
                if let Some(f) = finally {
                    collect_validate_calls(f, out);
                }
                continue;
            }
            _ => {}
        }
        collect_validate_call(s, out);
    }
}

fn collect_validate_call(s: &php::Stmt, out: &mut Vec<ValidateCall>) {
    {
        let line = s.line();
        let mut assigned: Option<(String, *const Expr)> = None;
        if let php::Stmt::Expr(_, Expr::Assign { target, value, .. }) = s
            && let Expr::Var(v) = &**target
        {
            assigned = Some((v.clone(), &**value as *const Expr));
        }
        php::visit_stmt(s, &mut |e| {
            if let Expr::MethodCall {
                object,
                method,
                args,
                ..
            } = e
                && method == "validate"
                && is_request(object)
                && let Some(rules) = Expr::positional(args, 0)
            {
                let assigned_to = assigned
                    .as_ref()
                    .filter(|(_, p)| std::ptr::eq(*p, e))
                    .map(|(v, _)| v.clone());
                out.push(ValidateCall {
                    line,
                    rules: rules.clone(),
                    messages: Expr::positional(args, 1).cloned(),
                    attributes: Expr::positional(args, 2).cloned(),
                    assigned_to,
                });
            }
        });
    }
}

const CURRENT_PASSWORD: &str = "current_password";

/// Whether `e` is a `validate([...])` with a `current_password` rule on the default guard.
pub fn asks_password(e: &Expr) -> bool {
    let mut asked = false;
    if !matches!(e, Expr::MethodCall { method, .. } if method == "validate") {
        return false;
    }
    each_rules(&mut e.clone(), &mut |rules| {
        asked |= match rules {
            Expr::Str(s) => s.split('|').any(|r| r == CURRENT_PASSWORD),
            Expr::Array(list) => list
                .iter()
                .any(|r| matches!(&r.value, Expr::Str(s) if s == CURRENT_PASSWORD)),
            _ => false,
        };
    });
    asked
}

/// Gives the `current_password` rules of a `validate([...])` the hash they compare with, the way
/// a `unique` rule gets the row it leaves out.
pub fn give_password(e: &mut Expr, hash: &Expr) {
    let with_hash = |rule: &str| {
        Expr::Binary(
            BinOp::Concat,
            Box::new(Expr::Str(format!("{rule},"))),
            Box::new(hash.clone()),
        )
    };
    each_rules(e, &mut |rules| match rules {
        Expr::Str(s) if s.split('|').any(|r| r == CURRENT_PASSWORD) => {
            let list = s
                .split('|')
                .filter(|r| !r.is_empty())
                .map(|r| php::ArrayItem {
                    key: None,
                    value: if r == CURRENT_PASSWORD {
                        with_hash(r)
                    } else {
                        Expr::Str(r.to_owned())
                    },
                    spread: false,
                })
                .collect();
            *rules = Expr::Array(list);
        }
        Expr::Array(list) => {
            for r in list {
                if matches!(&r.value, Expr::Str(s) if s == CURRENT_PASSWORD) {
                    r.value = with_hash(CURRENT_PASSWORD);
                }
            }
        }
        _ => {}
    });
}

/// Each field's rules of a `validate([...])`.
fn each_rules(e: &mut Expr, f: &mut dyn FnMut(&mut Expr)) {
    if let Expr::MethodCall {
        object,
        method,
        args,
        ..
    } = e
        && method == "validate"
        && is_request(object)
        && let Some(php::Arg {
            value: Expr::Array(items),
            ..
        }) = args.first_mut()
    {
        for item in items {
            f(&mut item.value);
        }
    }
}

/// `$request`, `$this->request`, `request()`.
pub fn is_request(e: &Expr) -> bool {
    match e {
        Expr::Var(v) => v == "request",
        Expr::Call(name, args) => name == "request" && args.is_empty(),
        _ => false,
    }
}

/// The input struct for one validate call, or why it can't be generated.
pub fn input(
    name: String,
    php: String,
    source: String,
    call: &ValidateCall,
    auth: Authorization,
    facts: &Facts,
) -> Result<ir::Input, String> {
    let Expr::Array(items) = &call.rules else {
        return Err("the rules aren't an array literal".to_owned());
    };
    let mut fields = Vec::new();
    let mut untranslated = Vec::new();
    let mut taken = BTreeSet::new();
    let mut php_rules = ir::PhpRules::default();
    php_rules.messages = texts(call.messages.as_ref(), "messages", &mut php_rules.unread);
    php_rules.attributes = texts(
        call.attributes.as_ref(),
        "attributes",
        &mut php_rules.unread,
    );
    for item in items {
        let Some(Expr::Str(key)) = &item.key else {
            return Err("a rule key that isn't a string literal".to_owned());
        };
        let raw = ir::PhpField {
            key: key.clone(),
            rules: raw_rules(&item.value, facts, &mut php_rules.ignored),
        };
        // A key given twice: its first place and its last rules, as in a PHP array.
        match php_rules.fields.iter_mut().find(|f| f.key == *key) {
            Some(first) => *first = raw,
            None => php_rules.fields.push(raw),
        }
        // The generated validator reads a nested key itself; the input struct has no field for it.
        if key.contains(['.', '*']) {
            continue;
        }
        let rules: Vec<String> = match &item.value {
            Expr::Str(s) => s
                .split('|')
                .map(str::to_owned)
                .filter(|s| !s.is_empty())
                .collect(),
            Expr::Array(list) => {
                let mut out = Vec::new();
                for r in list {
                    match &r.value {
                        Expr::Str(s) => out.push(s.clone()),
                        other => untranslated
                            .push(format!("`{key}`: a rule object ({})", describe(other))),
                    }
                }
                out
            }
            // `'required|unique:posts,slug,'.$post->id`.
            Expr::Binary(BinOp::Concat, ..) => raw_texts(&php_rules, key),
            other => {
                untranslated.push(format!("`{key}`: rules given as {}", describe(other)));
                continue;
            }
        };
        let field = field(key, &rules, &mut untranslated);
        let fname = names::unique(names::ident(key), &mut taken);
        fields.push(ir::InputField {
            key: (fname != *key).then(|| key.clone()),
            name: fname,
            ..field
        });
    }
    let untranslated = unanswered(&php_rules);
    Ok(ir::Input {
        name,
        php,
        source,
        fields,
        auth,
        untranslated,
        rules: php_rules,
    })
}

/// The rules the generated validator runs (`templates/laravel-rust/rules.rs`, and the Go target's);
/// any other answers 501 where PHP would run it.
const ANSWERED: &[&str] = &[
    "accepted",
    "accepted_if",
    "after",
    "after_or_equal",
    "alpha",
    "alpha_dash",
    "alpha_num",
    "array",
    "ascii",
    "bail",
    "before",
    "before_or_equal",
    "between",
    "bool",
    "boolean",
    "confirmed",
    "date",
    "date_equals",
    "date_format",
    "decimal",
    "declined",
    "declined_if",
    "different",
    "digits",
    "digits_between",
    "distinct",
    "doesnt_end_with",
    "doesnt_start_with",
    "email",
    "ends_with",
    "exists",
    "file",
    "filled",
    "gt",
    "gte",
    "hex_color",
    "image",
    "in",
    "int",
    "integer",
    "ip",
    "ipv4",
    "ipv6",
    "json",
    "list",
    "lowercase",
    "lt",
    "lte",
    "mac_address",
    "max",
    "max_digits",
    "min",
    "min_digits",
    "multiple_of",
    "not_in",
    "not_regex",
    "nullable",
    "numeric",
    "present",
    "prohibited",
    "regex",
    "required",
    "required_if",
    "required_unless",
    "required_with",
    "required_with_all",
    "required_without",
    "required_without_all",
    "same",
    "size",
    "sometimes",
    "starts_with",
    "string",
    "timezone",
    "ulid",
    "unique",
    "uppercase",
    "url",
    "uuid",
];

/// What of a call's rules answers 501 when a request reaches it, for the report.
fn unanswered(rules: &ir::PhpRules) -> Vec<String> {
    let mut out: Vec<String> = rules.unread.iter().cloned().collect();
    for f in &rules.fields {
        if f.key.starts_with('*') {
            out.push(format!(
                "`{}`: a key that starts with `*` answers 501",
                f.key
            ));
            continue;
        }
        for rule in &f.rules {
            match rule {
                ir::PhpRule::Enum { .. } | ir::PhpRule::Ignoring { .. } => {}
                ir::PhpRule::Unread(what) => {
                    out.push(format!("`{}`: a rule object ({what})", f.key));
                }
                ir::PhpRule::Text(text) => {
                    let name = text.split(':').next().unwrap_or_default().trim();
                    if name == "date" {
                        out.push(format!(
                            "`{}`: `date` reads calendar dates, English month names and ISO timestamps. Other strtotime forms can answer 501",
                            f.key
                        ));
                    } else if !name.is_empty() && !ANSWERED.contains(&name) {
                        out.push(format!("`{}`: `{text}`", f.key));
                    }
                }
            }
        }
    }
    out
}

/// The texts of `key`'s rules, a `unique` one without the row it leaves out.
fn raw_texts(rules: &ir::PhpRules, key: &str) -> Vec<String> {
    let rules = rules.fields.iter().find(|f| f.key == key);
    rules
        .into_iter()
        .flat_map(|f| &f.rules)
        .filter_map(|r| match r {
            ir::PhpRule::Text(rule) | ir::PhpRule::Ignoring { rule, .. } => Some(rule.clone()),
            _ => None,
        })
        .collect()
}

/// A field's rules as PHP reads them: `a|b`, or the items of an array.
fn raw_rules(value: &Expr, facts: &Facts, ignored: &mut Vec<Expr>) -> Vec<ir::PhpRule> {
    let mut one = |e: &Expr| match e {
        Expr::Str(s) => ir::PhpRule::Text(s.clone()),
        other => object_rule(other, facts, ignored)
            .unwrap_or_else(|| ir::PhpRule::Unread(describe(other))),
    };
    match value {
        Expr::Str(s) => s
            .split('|')
            .filter(|s| !s.is_empty())
            .map(|s| ir::PhpRule::Text(s.to_owned()))
            .collect(),
        Expr::Array(list) => list.iter().map(|r| one(&r.value)).collect(),
        // `'required|unique:posts,slug,'.$post->id`: the last rule alone is computed.
        Expr::Binary(BinOp::Concat, head, _) if matches!(&**head, Expr::Str(_)) => {
            let Expr::Str(text) = &**head else {
                unreachable!()
            };
            let mut rules: Vec<&str> = text.split('|').filter(|s| !s.is_empty()).collect();
            let last = rules.pop().unwrap_or_default().to_owned();
            let mut computed = value.clone();
            if let Expr::Binary(_, head, _) = &mut computed {
                **head = Expr::Str(last);
            }
            let mut out: Vec<ir::PhpRule> = rules
                .into_iter()
                .map(|s| ir::PhpRule::Text(s.to_owned()))
                .collect();
            out.push(one(&computed));
            out
        }
        other => vec![one(other)],
    }
}

/// A rule object, or a `unique` text with a computed row to leave out, as the validator runs it.
fn object_rule(e: &Expr, facts: &Facts, ignored: &mut Vec<Expr>) -> Option<ir::PhpRule> {
    match e {
        Expr::Binary(BinOp::Concat, head, id) => {
            let Expr::Str(rule) = &**head else {
                return None;
            };
            let rule = rule.strip_suffix(',')?;
            if rule == CURRENT_PASSWORD {
                ignored.push((**id).clone());
                return Some(ir::PhpRule::Ignoring {
                    rule: rule.to_owned(),
                    column: String::new(),
                    at: ignored.len() - 1,
                });
            }
            let args = rule.strip_prefix("unique:")?;
            if args.split(',').count() != 2 || args.contains('"') {
                return None;
            }
            ignored.push((**id).clone());
            Some(ir::PhpRule::Ignoring {
                rule: rule.to_owned(),
                column: "id".to_owned(),
                at: ignored.len() - 1,
            })
        }
        Expr::StaticCall {
            class,
            method,
            args,
            ..
        } if class == RULE => {
            let list = || {
                let items: Vec<&Expr> = match args.as_slice() {
                    args if !args.iter().all(php::Arg::plain) => return None,
                    [only] => match &only.value {
                        Expr::Array(items) => items.iter().map(|i| &i.value).collect(),
                        other => vec![other],
                    },
                    all => all.iter().map(|a| &a.value).collect(),
                };
                items
                    .into_iter()
                    .map(|v| match v {
                        Expr::Str(s) => Some(format!("\"{}\"", s.replace('"', "\"\""))),
                        Expr::Int(i) => Some(format!("\"{i}\"")),
                        _ => None,
                    })
                    .collect::<Option<Vec<_>>>()
            };
            match method.as_str() {
                "in" => Some(ir::PhpRule::Text(format!("in:{}", list()?.join(",")))),
                "notIn" => Some(ir::PhpRule::Text(format!("not_in:{}", list()?.join(",")))),
                "enum" => enum_rule(Expr::positional(args, 0)?, facts),
                "unique" | "exists" => {
                    let table = match Expr::positional(args, 0)? {
                        Expr::ClassName(class) => {
                            // A model on a connection of its own is looked up there.
                            let model = facts.models.iter().find(|m| m.class == *class)?;
                            // One that names the default connection is looked up as the others are.
                            let named =
                                |class: &str| crate::models::own_connection(facts, class).is_some();
                            if crate::models::pinned(facts, class)
                                || facts.models.iter().any(|m| {
                                    m.connection != model.connection
                                        && !named(class)
                                        && !named(&m.class)
                                })
                            {
                                return None;
                            }
                            model.table.clone()
                        }
                        Expr::Str(table) => table.clone(),
                        _ => return None,
                    };
                    let column = match Expr::positional(args, 1) {
                        None => String::new(),
                        Some(Expr::Str(column)) => format!(",{column}"),
                        Some(_) => return None,
                    };
                    let text = format!("{method}:{table}{column}");
                    (!text.contains(['"', '\\', '.'])).then_some(ir::PhpRule::Text(text))
                }
                _ => None,
            }
        }
        // `Rule::unique('posts')->ignore($post)`.
        Expr::MethodCall {
            object,
            method,
            args,
            ..
        } if method == "ignore" => {
            let ir::PhpRule::Text(rule) = object_rule(object, facts, ignored)? else {
                return None;
            };
            let column = match Expr::positional(args, 1) {
                None => "id".to_owned(),
                Some(Expr::Str(column)) => column.clone(),
                Some(_) => return None,
            };
            if !rule.starts_with("unique:") {
                return None;
            }
            // A model's column is the row to leave out, which only the call knows for a model.
            let value = Expr::positional(args, 0)?.clone();
            ignored.push(if args.len() > 1 {
                Expr::Call(
                    IGNORED_BY.to_owned(),
                    [value, Expr::Str(column.clone())]
                        .into_iter()
                        .map(|value| php::Arg {
                            name: None,
                            value,
                            spread: false,
                        })
                        .collect(),
                )
            } else {
                value
            });
            Some(ir::PhpRule::Ignoring {
                rule,
                column,
                at: ignored.len() - 1,
            })
        }
        Expr::New { class, args, .. } if class == ENUM => {
            enum_rule(Expr::positional(args, 0)?, facts)
        }
        _ => None,
    }
}

/// `ignore($value, 'column')` among a call's ignored values: its value and column.
pub(crate) const IGNORED_BY: &str = "cognate-internal: ignored by a column";

const RULE: &str = "Illuminate\\Validation\\Rule";
const ENUM: &str = "Illuminate\\Validation\\Rules\\Enum";

fn enum_rule(class: &Expr, facts: &Facts) -> Option<ir::PhpRule> {
    let Expr::ClassName(class) = class else {
        return None;
    };
    let (_, file) = facts.class(class)?;
    let class = file.class(class)?;
    let whole = match class.backing.as_deref()? {
        "int" => true,
        "string" => false,
        _ => return None,
    };
    let values = class
        .cases
        .iter()
        .map(|(_, value)| match value {
            Some(Expr::Str(s)) if !whole => Some(s.clone()),
            Some(Expr::Int(i)) if whole => Some(i.to_string()),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    Some(ir::PhpRule::Enum { values, whole })
}

/// `validate()`'s messages or attribute names: a literal array of text, in PHP's order.
fn texts(e: Option<&Expr>, what: &str, unread: &mut Option<String>) -> Vec<(String, String)> {
    let Some(e) = e else {
        return Vec::new();
    };
    let list = match e {
        Expr::Array(items) => items
            .iter()
            .map(|i| match (&i.key, &i.value) {
                (Some(Expr::Str(k)), Expr::Str(v)) => Some((k.clone(), v.clone())),
                _ => None,
            })
            .collect::<Option<Vec<_>>>(),
        _ => None,
    };
    list.unwrap_or_else(|| {
        *unread = Some(format!("validate()'s {what} aren't an array of text"));
        Vec::new()
    })
}

/// A rule object's class: the framework's by its short name, which the validators know, any other
/// in full (an app may have a `Password` of its own).
fn rule_class(class: &str) -> &str {
    let class = class.trim_start_matches('\\');
    if class.starts_with("Illuminate\\") {
        names::basename(class)
    } else {
        class
    }
}

fn describe(e: &Expr) -> String {
    match e {
        Expr::New { class, .. } => format!("new {}", rule_class(class)),
        Expr::StaticCall { class, method, .. } => format!("{}::{method}()", rule_class(class)),
        Expr::Closure(_) => "a closure".to_owned(),
        Expr::Var(v) => format!("${v}"),
        _ => "an expression".to_owned(),
    }
}

fn field(key: &str, rules: &[String], untranslated: &mut Vec<String>) -> ir::InputField {
    let names: Vec<(&str, Option<&str>)> = rules
        .iter()
        .map(|r| match r.split_once(':') {
            Some((n, a)) => (n.trim(), Some(a)),
            None => (r.trim(), None),
        })
        .collect();
    let has = |n: &str| names.iter().any(|(r, _)| *r == n);
    let ty = if has("integer") || has("int") {
        InputType::Int
    } else if has("numeric") || has("decimal") {
        InputType::Float
    } else if has("boolean") || has("bool") {
        InputType::Bool
    } else if has("array") || has("list") {
        InputType::List
    } else if has("file") || has("image") || has("mimes") || has("mimetypes") {
        InputType::File
    } else {
        InputType::Text
    };
    let presence = match (has("required"), has("nullable"), has("sometimes")) {
        (true, true, _) => Presence::PresentNullable,
        // `sometimes|required`: given when it is sent, and the request may leave it out.
        (true, false, false) => Presence::Required,
        (false, true, _) => Presence::Nullable,
        (_, false, _) => Presence::Sometimes,
    };
    let mut out = Vec::new();
    let num = |a: Option<&str>| a.and_then(|a| a.trim().parse::<f64>().ok());
    let int = |a: Option<&str>| a.and_then(|a| a.trim().parse::<u64>().ok());
    let list = |a: Option<&str>| -> Vec<String> {
        a.map(|a| {
            a.split(',')
                .map(|s| s.trim().trim_matches('"').to_owned())
                .collect()
        })
        .unwrap_or_default()
    };
    for (rule, arg) in names {
        let r = match (rule, ty.clone()) {
            ("required", _) => Some(Rule::Required),
            (
                "nullable" | "sometimes" | "string" | "integer" | "int" | "numeric" | "boolean"
                | "bool" | "array" | "file",
                _,
            ) => None,
            ("bail", _) => Some(Rule::Bail),
            ("present", _) => Some(Rule::Present),
            ("filled", _) => Some(Rule::Filled),
            ("max", InputType::Text) => int(arg).map(Rule::MaxLength),
            ("min", InputType::Text) => int(arg).map(Rule::MinLength),
            ("max", InputType::Int | InputType::Float) => num(arg).map(Rule::MaxValue),
            ("min", InputType::Int | InputType::Float) => num(arg).map(Rule::MinValue),
            ("max", InputType::List) => int(arg).map(Rule::MaxItems),
            ("min", InputType::List) => int(arg).map(Rule::MinItems),
            ("max", InputType::File) => int(arg).map(Rule::MaxSizeKb),
            ("between", InputType::Int | InputType::Float) => {
                let v = list(arg);
                match (
                    v.first().and_then(|a| a.parse().ok()),
                    v.get(1).and_then(|a| a.parse().ok()),
                ) {
                    (Some(a), Some(b)) => Some(Rule::Between(a, b)),
                    _ => None,
                }
            }
            ("between", InputType::Text) => {
                let v = list(arg);
                match (
                    v.first().and_then(|a| a.parse().ok()),
                    v.get(1).and_then(|a| a.parse().ok()),
                ) {
                    (Some(a), Some(b)) => {
                        out.push(Rule::MinLength(a));
                        Some(Rule::MaxLength(b))
                    }
                    _ => None,
                }
            }
            ("in", _) => Some(Rule::OneOf(list(arg))),
            ("not_in", _) => Some(Rule::NotOneOf(list(arg))),
            ("email", _) => {
                if arg.is_some() {
                    untranslated.push(format!(
                        "`{key}`: email validation modes ({})",
                        arg.unwrap_or_default()
                    ));
                }
                Some(Rule::Email)
            }
            ("url", _) if arg.is_none() => Some(Rule::Url),
            ("uuid", _) if arg.is_none() => Some(Rule::Uuid),
            ("ulid", _) => Some(Rule::Ulid),
            ("ip", _) => Some(Rule::Ip),
            ("ipv4", _) => Some(Rule::Ipv4),
            ("ipv6", _) => Some(Rule::Ipv6),
            ("json", _) => Some(Rule::Json),
            ("alpha", _) => Some(if arg == Some("ascii") {
                Rule::Ascii
            } else {
                Rule::Alpha
            })
            .inspect(|_| {
                if arg == Some("ascii") {
                    out.push(Rule::Alpha);
                }
            }),
            ("alpha_num", _) => Some(Rule::AlphaNum),
            ("alpha_dash", _) => Some(Rule::AlphaDash),
            ("ascii", _) => Some(Rule::Ascii),
            ("lowercase", _) => Some(Rule::Lowercase),
            ("uppercase", _) => Some(Rule::Uppercase),
            ("hex_color", _) => Some(Rule::HexColor),
            ("mac_address", _) => Some(Rule::MacAddress),
            ("timezone", _) if arg.is_none() => Some(Rule::Timezone),
            ("date", _) => {
                untranslated.push(format!(
                    "PHP's `date` rule for `{key}` uses `strtotime()` and accepts formats beyond YYYY-MM-DD. The generator cannot reproduce the full set of accepted dates."
                ));
                Some(Rule::Date)
            }
            ("date_format", _) => arg.and_then(php_date_format).map(Rule::DateFormat),
            ("regex", _) => arg.and_then(php_regex).map(Rule::Regex),
            ("not_regex", _) => arg.and_then(php_regex).map(Rule::NotRegex),
            ("confirmed", _) if arg.is_none() => Some(Rule::Confirmed),
            ("same", _) => arg.map(|a| Rule::Same(names::ident(a))),
            ("different", _) => arg.map(|a| Rule::Different(names::ident(a))),
            ("accepted", _) if arg.is_none() => Some(Rule::Accepted),
            ("declined", _) if arg.is_none() => Some(Rule::Declined),
            ("digits", _) => int(arg).map(Rule::Digits),
            ("digits_between", _) => {
                let v = list(arg);
                match (
                    v.first().and_then(|a| a.parse().ok()),
                    v.get(1).and_then(|a| a.parse().ok()),
                ) {
                    (Some(a), Some(b)) => Some(Rule::DigitsBetween(a, b)),
                    _ => None,
                }
            }
            ("starts_with", _) => Some(Rule::StartsWith(list(arg))),
            ("ends_with", _) => Some(Rule::EndsWith(list(arg))),
            ("gt", _) => arg.map(|a| Rule::Gt(names::ident(a))),
            ("gte", _) => arg.map(|a| Rule::Gte(names::ident(a))),
            ("lt", _) => arg.map(|a| Rule::Lt(names::ident(a))),
            ("lte", _) => arg.map(|a| Rule::Lte(names::ident(a))),
            ("after", _) if arg == Some("today") => Some(Rule::AfterToday),
            ("after_or_equal", _) if arg == Some("today") => Some(Rule::TodayOrAfter),
            ("before", _) if arg == Some("today") => Some(Rule::BeforeToday),
            ("before_or_equal", _) if arg == Some("today") => Some(Rule::TodayOrBefore),
            ("after", _) if arg.is_some_and(is_field) => arg.map(|a| Rule::After(names::ident(a))),
            ("after_or_equal", _) if arg.is_some_and(is_field) => {
                arg.map(|a| Rule::AfterOrEqual(names::ident(a)))
            }
            ("before", _) if arg.is_some_and(is_field) => {
                arg.map(|a| Rule::Before(names::ident(a)))
            }
            ("before_or_equal", _) if arg.is_some_and(is_field) => {
                arg.map(|a| Rule::BeforeOrEqual(names::ident(a)))
            }
            ("distinct", InputType::List) => Some(Rule::Distinct),
            ("exists", _) => table_rule(arg, key).map(|(t, c)| Rule::Exists(t, c)),
            ("unique", _) => {
                let parts = list(arg);
                if parts.len() > 2 {
                    untranslated.push(format!(
                        "`{key}`: unique with an ignored row ({})",
                        arg.unwrap_or_default()
                    ));
                    None
                } else {
                    table_rule(arg, key).map(|(t, c)| Rule::Unique(t, c))
                }
            }
            _ => None,
        };
        match r {
            Some(r) => out.push(r),
            None if matches!(
                rule,
                "nullable"
                    | "sometimes"
                    | "string"
                    | "integer"
                    | "int"
                    | "numeric"
                    | "boolean"
                    | "bool"
                    | "array"
                    | "file"
            ) => {}
            None => untranslated.push(format!(
                "`{key}`: `{}{}`",
                rule,
                arg.map(|a| format!(":{a}")).unwrap_or_default()
            )),
        }
    }
    ir::InputField {
        name: String::new(),
        key: None,
        ty,
        presence,
        rules: out,
    }
}

fn is_field(a: &str) -> bool {
    !a.is_empty()
        && a.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !["today", "tomorrow", "yesterday", "now"].contains(&a)
        && !a.chars().next().is_some_and(|c| c.is_ascii_digit())
}

/// `exists:table,column` / `unique:connection.table` -> (table, column).
fn table_rule(arg: Option<&str>, key: &str) -> Option<(String, String)> {
    let mut parts = arg?.split(',');
    let table = parts.next()?.trim();
    if table.contains('.') || table.contains('\\') {
        return None;
    }
    let column = parts
        .next()
        .map(str::trim)
        .filter(|c| !c.is_empty() && *c != "NULL")
        .unwrap_or(key);
    Some((table.to_owned(), column.to_owned()))
}

/// A PHP `regex:/.../flags` pattern as a Rust regex, if the regex crate accepts it.
fn php_regex(arg: &str) -> Option<String> {
    let delim = arg.chars().next()?;
    if delim.is_alphanumeric() || delim == '\\' {
        return None;
    }
    let close = match delim {
        '(' => ')',
        '{' => '}',
        '[' => ']',
        '<' => '>',
        d => d,
    };
    let end = arg.rfind(close)?;
    if end == 0 {
        return None;
    }
    let body = &arg[delim.len_utf8()..end];
    let flags = &arg[end + close.len_utf8()..];
    let mut inline = String::new();
    for f in flags.chars() {
        match f {
            'i' | 'm' | 's' | 'x' => inline.push(f),
            'u' | 'D' => {}
            _ => return None,
        }
    }
    let pattern = if inline.is_empty() {
        body.to_owned()
    } else {
        format!("(?{inline}){body}")
    };
    regex::Regex::new(&pattern).ok().map(|_| pattern)
}

/// PHP `date_format:Y-m-d` -> strftime `%Y-%m-%d`.
fn php_date_format(arg: &str) -> Option<String> {
    let mut out = String::new();
    for c in arg.chars() {
        out.push_str(match c {
            'Y' => "%Y",
            'y' => "%y",
            'm' => "%m",
            'd' => "%d",
            'H' => "%H",
            'i' => "%M",
            's' => "%S",
            'j' => "%-d",
            'n' => "%-m",
            'G' => "%-H",
            'D' => "%a",
            'M' => "%b",
            'A' => "%p",
            'P' => "%:z",
            'O' => "%z",
            '-' | '/' | ':' | ' ' | '.' | ',' | 'T' => {
                out.push(c);
                continue;
            }
            _ => return None,
        });
    }
    Some(out)
}

/// Who may submit the input, from the middleware of the routes that reach the method.
pub fn authorization(routes: &[(String, Vec<String>)]) -> Authorization {
    let mut kinds = BTreeSet::new();
    let mut derived = Vec::new();
    for (label, middleware) in routes {
        let auth: Vec<&String> = middleware
            .iter()
            .filter(|m| {
                let m = m.as_str();
                m == "auth"
                    || m.starts_with("auth:")
                    || m.ends_with("\\Authenticate")
                    || m.contains("Middleware\\Authenticate:")
            })
            .collect();
        let can: Vec<&String> = middleware
            .iter()
            .filter(|m| m.starts_with("can:") || m.contains("Middleware\\Authorize:"))
            .collect();
        if !can.is_empty() {
            kinds.insert("policy");
            derived.push(format!(
                "{label}: {}",
                can.iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        } else if !auth.is_empty() {
            kinds.insert("authenticated");
            derived.push(format!(
                "{label}: {}",
                auth.iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        } else {
            kinds.insert("none");
        }
    }
    let labels: Vec<String> = routes.iter().map(|(l, _)| l.clone()).collect();
    match (kinds.len(), kinds.iter().next().copied()) {
        (1, Some("authenticated")) => Authorization::Authenticated {
            derived_from: derived,
        },
        (1, Some("policy")) => Authorization::Policy {
            derived_from: derived,
        },
        _ => {
            let guest = routes.iter().any(|(_, m)| {
                m.iter()
                    .any(|m| m == "guest" || m.ends_with("RedirectIfAuthenticated"))
            });
            let hint = if guest {
                "the route runs `guest`: a sign-up or login form; `anyone` is likely, but a human decides".to_owned()
            } else if routes.is_empty() {
                "no route reaches this method".to_owned()
            } else if kinds.len() > 1 {
                "the routes that reach this method disagree (some require a login, some don't)"
                    .to_owned()
            } else {
                let custom: BTreeSet<&str> = routes
                    .iter()
                    .flat_map(|(_, m)| m.iter())
                    .filter(|m| !matches!(m.as_str(), "web" | "api"))
                    .map(String::as_str)
                    .collect();
                if custom.is_empty() {
                    "no authentication middleware on the route; the method may check access itself"
                        .to_owned()
                } else {
                    format!(
                        "no authentication middleware; the route runs {}, which may authenticate in its own way",
                        custom.into_iter().collect::<Vec<_>>().join(", ")
                    )
                }
            };
            Authorization::Undecided {
                routes: labels,
                hint,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_rules() {
        let mut u = Vec::new();
        let f = field(
            "count",
            &[
                "nullable".into(),
                "integer".into(),
                "min:1".into(),
                "max:1000".into(),
            ],
            &mut u,
        );
        assert_eq!(f.ty, InputType::Int);
        assert_eq!(f.presence, Presence::Nullable);
        assert_eq!(f.rules, [Rule::MinValue(1.0), Rule::MaxValue(1000.0)]);
        let f = field(
            "ref",
            &["required".into(), "string".into(), "max:64".into()],
            &mut u,
        );
        assert_eq!(f.rules, [Rule::Required, Rule::MaxLength(64)]);
        assert_eq!(f.presence, Presence::Required);
        // `validated()` has no such key when the request didn't send it.
        let rules = ["sometimes".into(), "required".into(), "string".into()];
        assert_eq!(field("ref", &rules, &mut u).presence, Presence::Sometimes);
        let f = field("mode", &["nullable".into(), "in:demo,live".into()], &mut u);
        assert_eq!(f.rules, [Rule::OneOf(vec!["demo".into(), "live".into()])]);
        assert!(u.is_empty());
        assert_eq!(php_regex("/^[a-z]+$/i").as_deref(), Some("(?i)^[a-z]+$"));
        assert_eq!(php_regex("/(?<=a)b/"), None);
        assert_eq!(
            php_date_format("Y-m-d H:i").as_deref(),
            Some("%Y-%m-%d %H:%M")
        );
    }

    #[test]
    fn authorization_is_never_anyone_by_default() {
        let a = authorization(&[("POST notes".into(), vec!["web".into(), "auth".into()])]);
        assert!(matches!(a, Authorization::Authenticated { .. }));
        let a = authorization(&[(
            "POST api/tickets".into(),
            vec!["api".into(), "App\\Http\\Middleware\\Key".into()],
        )]);
        assert!(matches!(a, Authorization::Undecided { .. }));
        let a = authorization(&[
            ("POST a".into(), vec!["auth".into()]),
            ("POST b".into(), vec!["web".into()]),
        ]);
        assert!(matches!(a, Authorization::Undecided { .. }));
    }
}
