//! The app's `withExceptions` callbacks (`cognate_gen::error_ir`, R2c) as Go in
//! `php/error_callbacks.go`: `renderCallbacks`, which asks the `render` callbacks in order
//! (Laravel's `renderViaCallbacks`, before its own rendering: `php.Render` calls it with the
//! PHP view of the error), and `shouldRenderJSONWhen`.
//!
//! A callback's values are PHP's of a few types (`ValTy`): text, integers, booleans, arrays and
//! null. Its expressions have no side effects, so each prints as one Go expression, a choice
//! (`?:`, `?:` of text, `match`) through a generic helper that evaluates its arms eagerly.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt::Write as _;

use cognate_gen::error_ir::{
    JsonWhenFn, MapItem, MatchPat, RExpr, RExprKind, RPart, RStmt, RenderCallback, RequestFn, ValTy,
};

use crate::golang::{self, quote};

fn go_ty(t: ValTy) -> &'static str {
    match t {
        ValTy::Int => "int64",
        ValTy::Str => "string",
        ValTy::Bool => "bool",
        ValTy::Json | ValTy::Null => "any",
    }
}

thread_local! {
    /// The indentation of the statement whose expression is being printed: a func literal
    /// (an arrow function) prints over lines, as gofmt does, its body one level deeper.
    static DEPTH: Cell<usize> = const { Cell::new(1) };
}

/// `f` with the statement indentation at `depth`.
fn at<T>(depth: usize, f: impl FnOnce() -> T) -> T {
    let old = DEPTH.replace(depth);
    let out = f();
    DEPTH.set(old);
    out
}

/// `code` without the parentheses that enclose all of it (gofmt drops them around a whole
/// `if` condition).
fn unwrap_parens(mut code: String) -> String {
    while code.len() > 2 && paren(code.clone()) == code {
        code = code[1..code.len() - 1].to_owned();
    }
    code
}

fn var(name: &str) -> String {
    format!("v_{}", golang::snake(name))
}

/// `code` in parentheses unless they already enclose all of it.
fn paren(code: String) -> String {
    let b = code.as_bytes();
    if b.first() == Some(&b'(') && b.last() == Some(&b')') {
        let mut depth = 0i32;
        let mut in_str = false;
        let mut escaped = false;
        let mut early = false;
        for (i, &c) in b.iter().enumerate() {
            if in_str {
                if escaped {
                    escaped = false;
                } else if c == b'\\' {
                    escaped = true;
                } else if c == b'"' {
                    in_str = false;
                }
                continue;
            }
            match c {
                b'"' => in_str = true,
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 && i + 1 != b.len() {
                        early = true;
                    }
                }
                _ => {}
            }
        }
        if !early {
            return code;
        }
    }
    format!("({code})")
}

/// A value as text (PHP's string conversion of text and integers).
fn text(x: &RExpr) -> String {
    let code = expr(x);
    if x.ty == ValTy::Str {
        code
    } else {
        format!("Str({code})")
    }
}

fn expr(x: &RExpr) -> String {
    match &x.kind {
        RExprKind::Str(s) => quote(s),
        RExprKind::Int(i) => format!("int64({i})"),
        RExprKind::Bool(b) => b.to_string(),
        RExprKind::Null => "nil".to_owned(),
        RExprKind::Var(n) => var(n),
        RExprKind::Interp(parts) => {
            let p: Vec<String> = parts
                .iter()
                .map(|p| match p {
                    RPart::Lit(s) => quote(s),
                    RPart::Value(v) => text(v),
                })
                .collect();
            format!("Cat({})", p.join(", "))
        }
        RExprKind::Not(c) => format!("!{}", paren(expr(c))),
        RExprKind::Ternary {
            cond,
            then,
            otherwise,
        } => format!(
            "Ternary[{}]({}, {}, {})",
            go_ty(x.ty),
            expr(cond),
            expr(then),
            expr(otherwise)
        ),
        RExprKind::Elvis { value, otherwise } => format!(
            "Elvis[{}]({}, {})",
            go_ty(x.ty),
            expr(value),
            expr(otherwise)
        ),
        RExprKind::List(items) => {
            let p: Vec<String> = items.iter().map(expr).collect();
            format!("[]any{{{}}}", p.join(", "))
        }
        RExprKind::Map(items) => {
            let p: Vec<String> = items
                .iter()
                .map(|it| match it {
                    MapItem::Spread(c) => expr(c),
                    MapItem::Entry(k, c) => {
                        format!("Pair{{Key: {}, Value: {}}}", quote(k), expr(c))
                    }
                })
                .collect();
            format!("MapLit({})", p.join(", "))
        }
        RExprKind::Match {
            subject,
            arms,
            default,
        } => {
            let k = go_ty(subject.ty);
            let t = go_ty(x.ty);
            let mut parts = vec![expr(subject), expr(default)];
            for (pats, c) in arms {
                let keys: Vec<String> = pats
                    .iter()
                    .map(|p| match p {
                        MatchPat::Int(i) => format!("int64({i})"),
                        MatchPat::Str(s) => quote(s),
                    })
                    .collect();
                parts.push(format!(
                    "Case[{k}, {t}]{{Keys: []{k}{{{}}}, Value: {}}}",
                    keys.join(", "),
                    expr(c)
                ));
            }
            format!("Pick[{k}, {t}]({})", parts.join(", "))
        }
        RExprKind::Arrow { lets, body } => {
            let params: Vec<String> = lets
                .iter()
                .map(|(n, c)| format!("{} {}", var(n), go_ty(c.ty)))
                .collect();
            let args: Vec<String> = lets.iter().map(|(_, c)| expr(c)).collect();
            let depth = DEPTH.get();
            let body = at(depth + 1, || expr(body));
            format!(
                "func({}) {} {{\n{}return {}\n{}}}({})",
                params.join(", "),
                go_ty(x.ty),
                "\t".repeat(depth + 1),
                body,
                "\t".repeat(depth),
                args.join(", ")
            )
        }
        RExprKind::Trans(k) => format!("TransText(r, {}, nil, \"\")", text(k)),
        RExprKind::TransJson(k) => format!("Trans(r, {}, nil, \"\")", text(k)),
        RExprKind::AppDebug => "AppDebug".to_owned(),
        RExprKind::LangHas(k) => format!("LangHas(r, {})", text(k)),
        RExprKind::RequestIs(patterns) => {
            let p: Vec<String> = patterns.iter().map(|s| quote(s)).collect();
            format!("RequestIs(r, {})", p.join(", "))
        }
        RExprKind::Request(f) => format!(
            "{}(r)",
            match f {
                RequestFn::ExpectsJson => "ExpectsJSON",
                RequestFn::WantsJson => "WantsJSON",
                RequestFn::Ajax => "IsAjax",
                RequestFn::Pjax => "IsPjax",
            }
        ),
        RExprKind::ExcMessage => "e.Message".to_owned(),
        RExprKind::ExcStatus => "int64(e.StatusCode())".to_owned(),
        RExprKind::ExcCode => "int64(0)".to_owned(),
        RExprKind::ExcErrors => "any(e.Errors)".to_owned(),
        RExprKind::ExcProp { prop, int: true } => format!("e.PropInt({})", quote(prop)),
        RExprKind::ExcProp { prop, int: false } => format!("e.PropStr({})", quote(prop)),
        RExprKind::ExcIs(class) => format!("e.InstanceOf({})", quote(class)),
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
        RExprKind::Concat(a, b) => format!("Cat({}, {})", text(a), text(b)),
        RExprKind::ToJson(v) if v.ty == ValTy::Null => "nil".to_owned(),
        RExprKind::ToJson(v) => expr(v),
        RExprKind::Truthy(v) => format!("Truthy({})", expr(v)),
    }
}

/// The variables a callback assigns, with their Go types (declared at its top: PHP's
/// variables live in the whole function).
fn variables(stmts: &[RStmt], out: &mut Vec<(String, ValTy)>) {
    let note = |name: &str, ty: ValTy, out: &mut Vec<(String, ValTy)>| match out
        .iter_mut()
        .find(|(n, _)| n == name)
    {
        Some((_, t)) if *t != ty => *t = ValTy::Json,
        Some(_) => {}
        None => out.push((name.to_owned(), ty)),
    };
    for st in stmts {
        match st {
            RStmt::Let { var, value } => note(var, value.ty, out),
            RStmt::Destructure { vars, types, .. } => {
                for (v, t) in vars.iter().zip(types) {
                    note(v, *t, out);
                }
            }
            RStmt::If {
                branches,
                otherwise,
            } => {
                for (_, b) in branches {
                    variables(b, out);
                }
                if let Some(o) = otherwise {
                    variables(o, out);
                }
            }
            RStmt::ReturnNone | RStmt::ReturnJson { .. } => {}
        }
    }
}

fn terminates(stmts: &[RStmt]) -> bool {
    match stmts.last() {
        Some(RStmt::ReturnNone | RStmt::ReturnJson { .. }) => true,
        Some(RStmt::If {
            branches,
            otherwise: Some(o),
        }) => branches.iter().all(|(_, b)| terminates(b)) && terminates(o),
        _ => false,
    }
}

fn block(stmts: &[RStmt], depth: usize, types: &BTreeMap<String, ValTy>) -> String {
    stmts.iter().map(|st| stmt(st, depth, types)).collect()
}

/// A value assigned to a variable of type `to`.
fn into(x: &RExpr, to: ValTy) -> String {
    let code = expr(x);
    if go_ty(to) == "any" && go_ty(x.ty) != "any" {
        format!("any({code})")
    } else {
        code
    }
}

fn stmt(st: &RStmt, depth: usize, types: &BTreeMap<String, ValTy>) -> String {
    at(depth, || stmt_at(st, depth, types))
}

fn stmt_at(st: &RStmt, depth: usize, types: &BTreeMap<String, ValTy>) -> String {
    let ind = "\t".repeat(depth);
    match st {
        RStmt::ReturnNone => format!("{ind}return nil\n"),
        RStmt::ReturnJson { data, status } => {
            let status = match status {
                Some(s) => format!("int({})", expr(s)),
                None => "200".to_owned(),
            };
            format!("{ind}return JSONResponse({}, {status})\n", expr(data))
        }
        RStmt::If {
            branches,
            otherwise,
        } => {
            let mut s = String::new();
            for (i, (cond, body)) in branches.iter().enumerate() {
                let c = unwrap_parens(expr(cond));
                if i == 0 {
                    let _ = writeln!(s, "{ind}if {c} {{");
                } else {
                    s.truncate(s.trim_end_matches('\n').len());
                    let _ = writeln!(s, " else if {c} {{");
                }
                s.push_str(&block(body, depth + 1, types));
                let _ = writeln!(s, "{ind}}}");
            }
            if let Some(o) = otherwise {
                s.truncate(s.trim_end_matches('\n').len());
                s.push_str(" else {\n");
                s.push_str(&block(o, depth + 1, types));
                let _ = writeln!(s, "{ind}}}");
            }
            s
        }
        RStmt::Let { var: v, value } => {
            let to = types.get(v).copied().unwrap_or(value.ty);
            format!("{ind}{} = {}\n", var(v), into(value, to))
        }
        RStmt::Destructure {
            vars,
            arms,
            default,
            ..
        } => {
            let names: Vec<String> = vars.iter().map(|n| var(n)).collect();
            let row = |values: &[RExpr], depth: usize| -> String {
                at(depth, || {
                    values
                        .iter()
                        .zip(vars)
                        .map(|(x, v)| into(x, types.get(v).copied().unwrap_or(x.ty)))
                        .collect::<Vec<_>>()
                        .join(", ")
                })
            };
            let mut s = String::new();
            for (i, (conds, values)) in arms.iter().enumerate() {
                let c: Vec<String> = conds.iter().map(expr).collect();
                let c = if c.len() == 1 {
                    unwrap_parens(c.join(""))
                } else {
                    c.join(" || ")
                };
                if i == 0 {
                    let _ = writeln!(s, "{ind}if {c} {{");
                } else {
                    s.truncate(s.trim_end_matches('\n').len());
                    let _ = writeln!(s, " else if {c} {{");
                }
                let _ = writeln!(
                    s,
                    "{ind}\t{} = {}",
                    names.join(", "),
                    row(values, depth + 1)
                );
                let _ = writeln!(s, "{ind}}}");
            }
            if arms.is_empty() {
                let _ = writeln!(s, "{ind}{} = {}", names.join(", "), row(default, depth));
            } else {
                s.truncate(s.trim_end_matches('\n').len());
                s.push_str(" else {\n");
                let _ = writeln!(
                    s,
                    "{ind}\t{} = {}",
                    names.join(", "),
                    row(default, depth + 1)
                );
                let _ = writeln!(s, "{ind}}}");
            }
            s
        }
    }
}

/// `php/error_callbacks.go`.
pub(super) fn file(
    header: &str,
    render: Option<&[RenderCallback]>,
    json_when: Option<&JsonWhenFn>,
) -> String {
    let mut s = format!(
        "{header}\npackage php\n\nimport (\n\t\"go.laravel.com/web\"\n)\n\nfunc init() {{\n"
    );
    if render.is_some() {
        s.push_str("\tRenderCallback = renderCallbacks\n");
    }
    if json_when.is_some() {
        s.push_str("\tShouldRenderJSON = shouldRenderJSONWhen\n");
    }
    s.push_str("}\n");
    if let Some(callbacks) = render {
        s.push_str("\n// renderCallbacks are the app's withExceptions render callbacks (bootstrap/app.php), in\n// order: the first answer wins; nil leaves the error to Laravel's rendering.\nfunc renderCallbacks(r *web.Request, e *Exception) *web.Response {\n");
        for i in 0..callbacks.len() {
            let _ = writeln!(
                s,
                "\tif res := renderCallback{i}(r, e); res != nil {{\n\t\treturn res\n\t}}"
            );
        }
        s.push_str("\n\treturn nil\n}\n");
        for (i, c) in callbacks.iter().enumerate() {
            let mut vars = Vec::new();
            variables(&c.body, &mut vars);
            let types: BTreeMap<String, ValTy> = vars.iter().cloned().collect();
            let _ = write!(
                s,
                "\n// renderCallback{i} is the app's render callback number {i}{}.\nfunc renderCallback{i}(r *web.Request, e *Exception) *web.Response {{\n\t_ = r\n",
                c.only
                    .as_ref()
                    .map(|o| format!(" (for `{o}`)"))
                    .unwrap_or_default()
            );
            if let Some(class) = &c.only {
                let _ = writeln!(
                    s,
                    "\tif !e.InstanceOf({}) {{\n\t\treturn nil\n\t}}",
                    quote(class)
                );
            }
            for (n, t) in &vars {
                let _ = writeln!(s, "\tvar {} {}\n\t_ = {}", var(n), go_ty(*t), var(n));
            }
            s.push_str(&block(&c.body, 1, &types));
            if !terminates(&c.body) {
                s.push_str("\n\treturn nil\n");
            }
            s.push_str("}\n");
        }
    }
    if let Some(j) = json_when {
        let _ = write!(
            s,
            "\n// shouldRenderJSONWhen is the app's shouldRenderJsonWhen callback (bootstrap/app.php).\nfunc shouldRenderJSONWhen(r *web.Request, e *Exception) bool {{\n\t_ = e\n\n\treturn {}\n}}\n",
            at(1, || expr(&j.value))
        );
    }
    s
}
