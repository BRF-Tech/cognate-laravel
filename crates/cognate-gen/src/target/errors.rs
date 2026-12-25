//! The app's `withExceptions` callbacks ([`crate::error_ir`]) in `src/errors.rs`: `render`, which
//! asks the `render` callbacks in order (`render_0`, `render_1`, ..), and `should_render_json`.

use std::fmt::Write as _;

use crate::error_ir::{
    JsonWhenFn, MapItem, MatchPat, RExpr, RExprKind, RPart, RStmt, RenderCallback, RequestFn, ValTy,
};
use crate::names::string_literal as lit;

/// `render` and the callbacks it asks.
pub fn render(callbacks: &[RenderCallback]) -> String {
    let mut s = String::from(
        "/// The app's `withExceptions` render callbacks (`bootstrap/app.php`), translated, in\n/// order: the first answer wins, `None` leaves Laravel Rust's own rendering.\npub fn render(e: &Exception, request: &Request) -> Option<Response> {\n",
    );
    for (i, _) in callbacks.iter().enumerate() {
        let _ = writeln!(
            s,
            "    if let Some(response) = render_{i}(e, request) {{\n        return Some(response);\n    }}"
        );
    }
    s.push_str("    None\n}\n");
    for (i, callback) in callbacks.iter().enumerate() {
        let _ = write!(s, "\n{}", render_fn(i, callback));
    }
    s
}

/// `fn render_<i>`: one callback.
fn render_fn(i: usize, callback: &RenderCallback) -> String {
    let mut s = format!("fn render_{i}(e: &Exception, request: &Request) -> Option<Response> {{\n");
    if callback.lang {
        s.push_str("    let locale = crate::lang::locale(request);\n    let _ = &locale;\n");
    }
    s.push_str("    let _ = request;\n");
    if let Some(class) = &callback.only {
        let _ = writeln!(
            s,
            "    if !e.is({}) {{\n        return None;\n    }}",
            lit(class)
        );
    }
    s.push_str(&block(&callback.body, "    "));
    if callback.falls_off {
        s.push_str("    None\n");
    }
    s.push_str("}\n");
    s
}

/// `should_render_json`: the `shouldRenderJsonWhen` callback.
pub fn should_render_json(callback: &JsonWhenFn) -> String {
    let code = expr(&callback.value);
    // `(a || b)` as the block's value is `unused_parens`.
    let code = match code.strip_prefix('(').and_then(|c| c.strip_suffix(')')) {
        Some(inner) if parens_balance(inner) => inner.to_owned(),
        _ => code,
    };
    let mut s = String::from(
        "/// `Handler::shouldReturnJson` (Laravel 13.45 `Foundation/Exceptions/Handler.php:925-930`):\n/// the app's `shouldRenderJsonWhen` callback (bootstrap/app.php), translated.\npub fn should_render_json(e: &Exception, request: &Request) -> bool {\n    let _ = (e, request);\n",
    );
    if callback.lang && code.contains("locale.") {
        s.push_str("    let locale = error_locale(request);\n");
    }
    let _ = write!(s, "    {code}\n}}\n");
    s
}

fn block(stmts: &[RStmt], ind: &str) -> String {
    stmts.iter().map(|st| stmt(st, ind)).collect()
}

fn stmt(st: &RStmt, ind: &str) -> String {
    match st {
        RStmt::ReturnNone => format!("{ind}return None;\n"),
        RStmt::ReturnJson { data, status } => {
            let status = match status {
                Some(status) => expr(status),
                None => "200".to_owned(),
            };
            format!("{ind}return Some(json(&{}, {status}));\n", expr(data))
        }
        RStmt::If {
            branches,
            otherwise,
        } => {
            let inner = format!("{ind}    ");
            let mut s = String::new();
            for (i, (cond, body)) in branches.iter().enumerate() {
                let kw = if i == 0 {
                    format!("{ind}if")
                } else {
                    " else if".to_owned()
                };
                let _ = write!(s, "{kw} {} {{\n{}{ind}}}", expr(cond), block(body, &inner));
            }
            if let Some(o) = otherwise {
                let _ = write!(s, " else {{\n{}{ind}}}", block(o, &inner));
            }
            s.push('\n');
            s
        }
        RStmt::Let { var, value } => format!("{ind}let {} = {};\n", rust_var(var), expr(value)),
        RStmt::Destructure {
            vars,
            arms,
            default,
            ..
        } => {
            let mut s = format!(
                "{ind}let ({}) = ",
                vars.iter()
                    .map(|n| rust_var(n))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            let tuple = |row: &[RExpr]| {
                let parts: Vec<String> = row.iter().map(expr).collect();
                format!("({})", parts.join(", "))
            };
            for (i, (conds, row)) in arms.iter().enumerate() {
                let kw = if i == 0 { "if" } else { " else if" };
                let c: Vec<String> = conds.iter().map(expr).collect();
                let _ = write!(
                    s,
                    "{kw} {} {{\n{ind}    {}\n{ind}}}",
                    c.join(" || "),
                    tuple(row)
                );
            }
            let _ = writeln!(s, " else {{\n{ind}    {}\n{ind}}};", tuple(default));
            s
        }
    }
}

fn expr(x: &RExpr) -> String {
    match &x.kind {
        RExprKind::Str(s) => format!("{}.to_owned()", lit(s)),
        RExprKind::Int(i) => format!("{i}i64"),
        RExprKind::Bool(b) => b.to_string(),
        RExprKind::Null => "serde_json::Value::Null".to_owned(),
        RExprKind::Var(n) => format!("{}.clone()", rust_var(n)),
        RExprKind::Interp(parts) => {
            let mut fmt = String::new();
            let mut args = Vec::new();
            for p in parts {
                match p {
                    RPart::Lit(s) => fmt.push_str(&s.replace('{', "{{").replace('}', "}}")),
                    RPart::Value(v) => {
                        fmt.push_str("{}");
                        args.push(expr(v));
                    }
                }
            }
            format!("format!({}, {})", lit(&fmt), args.join(", "))
        }
        RExprKind::Not(c) => format!("!({})", expr(c)),
        RExprKind::Ternary {
            cond,
            then,
            otherwise,
        } => format!(
            "if {} {{ {} }} else {{ {} }}",
            expr(cond),
            expr(then),
            expr(otherwise)
        ),
        RExprKind::Elvis { value, otherwise } => format!(
            "{{ let v = {}; if truthy(&v) {{ v }} else {{ {} }} }}",
            expr(value),
            expr(otherwise)
        ),
        RExprKind::List(items) if items.is_empty() => {
            "serde_json::Value::Array(Vec::new())".to_owned()
        }
        RExprKind::List(items) => {
            let parts: Vec<String> = items.iter().map(expr).collect();
            format!("serde_json::Value::Array(vec![{}])", parts.join(", "))
        }
        RExprKind::Map(items) => {
            let mut s = String::from("{ let mut m = serde_json::Map::new(); ");
            for it in items {
                match it {
                    MapItem::Spread(c) => {
                        let _ = write!(s, "spread(&mut m, {}); ", expr(c));
                    }
                    MapItem::Entry(key, c) => {
                        let _ = write!(s, "m.insert({}.to_owned(), {}); ", lit(key), expr(c));
                    }
                }
            }
            s.push_str("serde_json::Value::Object(m) }");
            s
        }
        RExprKind::Match {
            subject,
            arms,
            default,
        } => {
            let sub = expr(subject);
            let sub = if subject.ty == ValTy::Str {
                format!("{sub}.as_str()")
            } else {
                sub
            };
            let mut s = format!("match {sub} {{ ");
            for (pats, c) in arms {
                let pats: Vec<String> = pats
                    .iter()
                    .map(|p| match p {
                        MatchPat::Int(i) => i.to_string(),
                        MatchPat::Str(s) => lit(s),
                    })
                    .collect();
                let _ = write!(s, "{} => {}, ", pats.join(" | "), expr(c));
            }
            let _ = write!(s, "_ => {} }}", expr(default));
            s
        }
        RExprKind::Arrow { lets, body } => {
            let mut l = String::new();
            for (name, c) in lets {
                let _ = write!(l, "let {} = {}; ", rust_var(name), expr(c));
            }
            format!("{{ {l}{} }}", expr(body))
        }
        RExprKind::Trans(k) => format!("locale.trans(&{}, &[], None)", expr(k)),
        RExprKind::TransJson(k) => format!("locale.trans_json(&{}, &[], None)", expr(k)),
        RExprKind::AppDebug => "app_debug()".to_owned(),
        RExprKind::LangHas(k) => format!("locale.has(&{})", expr(k)),
        RExprKind::RequestIs(patterns) => {
            let pats: Vec<String> = patterns.iter().map(|p| lit(p)).collect();
            format!("request_is(request, &[{}])", pats.join(", "))
        }
        // Laravel 13.45 `Http/Concerns/InteractsWithContentTypes.php:24-39` and
        // `Http/Request.php:299-312`, in src/errors.rs.
        RExprKind::Request(f) => format!(
            "{}(request)",
            match f {
                RequestFn::ExpectsJson => "expects_json",
                RequestFn::WantsJson => "wants_json",
                RequestFn::Ajax => "is_ajax",
                RequestFn::Pjax => "is_pjax",
            }
        ),
        RExprKind::ExcMessage => "e.message.clone()".to_owned(),
        RExprKind::ExcStatus => "e.status_code()".to_owned(),
        RExprKind::ExcCode => "0i64".to_owned(),
        RExprKind::ExcErrors => "e.errors.clone()".to_owned(),
        RExprKind::ExcProp { prop, int: true } => format!("e.prop_int({})", lit(prop)),
        RExprKind::ExcProp { prop, int: false } => format!("e.prop_str({})", lit(prop)),
        RExprKind::ExcIs(class) => format!("e.is({})", lit(class)),
        RExprKind::Logic { and, a, b } => format!(
            "({} {} {})",
            expr(a),
            if *and { "&&" } else { "||" },
            expr(b)
        ),
        RExprKind::Cmp { eq, a, b } => format!(
            "({} {} {})",
            expr(a),
            if *eq { "==" } else { "!=" },
            expr(b)
        ),
        RExprKind::Concat(a, b) => format!("format!(\"{{}}{{}}\", {}, {})", expr(a), expr(b)),
        RExprKind::ToJson(v) if v.ty == ValTy::Null => "serde_json::Value::Null".to_owned(),
        RExprKind::ToJson(v) => format!("serde_json::Value::from({})", expr(v)),
        RExprKind::Truthy(v) => format!("truthy(&{})", expr(v)),
    }
}

fn rust_var(name: &str) -> String {
    format!("v_{}", crate::names::snake(name))
}

/// Every `(` closes in order (outside string literals): `a) || (b` doesn't.
fn parens_balance(code: &str) -> bool {
    let mut depth = 0i32;
    let mut in_str = false;
    let mut escaped = false;
    for c in code.chars() {
        if in_str {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn x(kind: RExprKind, ty: ValTy) -> RExpr {
        RExpr { kind, ty }
    }

    fn b(kind: RExprKind, ty: ValTy) -> Box<RExpr> {
        Box::new(x(kind, ty))
    }

    fn var(name: &str, ty: ValTy) -> RExpr {
        x(RExprKind::Var(name.to_owned()), ty)
    }

    fn text(s: &str) -> RExpr {
        x(RExprKind::Str(s.to_owned()), ValTy::Str)
    }

    #[test]
    fn a_render_callback_prints_its_statements_in_order() {
        let label = RStmt::Let {
            var: "label".to_owned(),
            value: x(
                RExprKind::Elvis {
                    value: b(RExprKind::ExcMessage, ValTy::Str),
                    otherwise: Box::new(text("none")),
                },
                ValTy::Str,
            ),
        };
        let code = RStmt::Let {
            var: "codeName".to_owned(),
            value: x(
                RExprKind::Match {
                    subject: Box::new(var("label", ValTy::Str)),
                    arms: vec![(
                        vec![MatchPat::Str("a".to_owned()), MatchPat::Str("b".to_owned())],
                        x(RExprKind::Int(1), ValTy::Int),
                    )],
                    default: b(RExprKind::Int(2), ValTy::Int),
                },
                ValTy::Int,
            ),
        };
        let check = RStmt::If {
            branches: vec![
                (
                    x(
                        RExprKind::Not(b(
                            RExprKind::Truthy(Box::new(var("label", ValTy::Str))),
                            ValTy::Bool,
                        )),
                        ValTy::Bool,
                    ),
                    vec![RStmt::ReturnNone],
                ),
                (
                    x(
                        RExprKind::Cmp {
                            eq: false,
                            a: Box::new(var("codeName", ValTy::Int)),
                            b: b(RExprKind::Int(2), ValTy::Int),
                        },
                        ValTy::Bool,
                    ),
                    vec![RStmt::ReturnNone],
                ),
            ],
            otherwise: Some(vec![RStmt::Let {
                var: "joined".to_owned(),
                value: x(
                    RExprKind::Concat(Box::new(text("a")), b(RExprKind::Int(1), ValTy::Int)),
                    ValTy::Str,
                ),
            }]),
        };
        let answer = RStmt::ReturnJson {
            data: x(
                RExprKind::Map(vec![
                    MapItem::Entry(
                        "text".to_owned(),
                        x(
                            RExprKind::ToJson(b(
                                RExprKind::Interp(vec![
                                    RPart::Lit("{x} ".to_owned()),
                                    RPart::Value(var("label", ValTy::Str)),
                                ]),
                                ValTy::Str,
                            )),
                            ValTy::Json,
                        ),
                    ),
                    MapItem::Entry(
                        "gone".to_owned(),
                        x(
                            RExprKind::ToJson(Box::new(var("nothing", ValTy::Null))),
                            ValTy::Json,
                        ),
                    ),
                    MapItem::Spread(x(RExprKind::List(Vec::new()), ValTy::Json)),
                ]),
                ValTy::Json,
            ),
            status: None,
        };
        let callback = RenderCallback {
            only: Some("Gone".to_owned()),
            lang: false,
            body: vec![label, code, check, answer],
            falls_off: true,
        };
        assert_eq!(
            render_fn(3, &callback),
            r#"fn render_3(e: &Exception, request: &Request) -> Option<Response> {
    let _ = request;
    if !e.is("Gone") {
        return None;
    }
    let v_label = { let v = e.message.clone(); if truthy(&v) { v } else { "none".to_owned() } };
    let v_code_name = match v_label.clone().as_str() { "a" | "b" => 1i64, _ => 2i64 };
    if !(truthy(&v_label.clone())) {
        return None;
    } else if (v_code_name.clone() != 2i64) {
        return None;
    } else {
        let v_joined = format!("{}{}", "a".to_owned(), 1i64);
    }
    return Some(json(&{ let mut m = serde_json::Map::new(); m.insert("text".to_owned(), serde_json::Value::from(format!("{{x}} {}", v_label.clone()))); m.insert("gone".to_owned(), serde_json::Value::Null); spread(&mut m, serde_json::Value::Array(Vec::new())); serde_json::Value::Object(m) }, 200));
    None
}
"#
        );
    }

    #[test]
    fn should_render_json_drops_the_outer_parentheses_and_reads_the_locale_when_it_translates() {
        let callback = JsonWhenFn {
            lang: true,
            value: x(
                RExprKind::Logic {
                    and: false,
                    a: b(RExprKind::LangHas(Box::new(text("x"))), ValTy::Bool),
                    b: b(RExprKind::Request(RequestFn::Ajax), ValTy::Bool),
                },
                ValTy::Bool,
            ),
        };
        let printed = should_render_json(&callback);
        assert!(
            printed.ends_with(
                "    let _ = (e, request);\n    let locale = error_locale(request);\n    locale.has(&\"x\".to_owned()) || is_ajax(request)\n}\n"
            ),
            "{printed}"
        );
    }
}
