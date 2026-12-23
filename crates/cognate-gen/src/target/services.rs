//! The Rust printer of the services tree ([`crate::php_ir`]) over `php_rt`, PHP's value
//! semantics (`templates/laravel-rust/php_rt.rs`): the application services' modules
//! (`src/services/<namespace>.rs`) and the islands inside handlers, commands and jobs.
//!
//! Each node prints as the services rules wrote it before they built a tree (generators R2), so
//! the generated code is the same byte for byte. A few decisions are about Rust syntax or the
//! borrow checker only and look at the printed text: parentheses around a whole value
//! ([`unparen`]), the arguments of a call that lends an object mutably ([`call_code`]),
//! `while (true)`. An element write whose value or keys read the array it writes
//! ([`Stmt::SetPath`]) reads them first, then borrows the array ([`Expr::touches`]).
//!
//! In a services module the services' classes and the interfaces' helpers are in scope (`use
//! super::*`); an island names them by their paths ([`Ctx::module`]).

use std::fmt::Write as _;

use crate::ir::ServiceModule;
use crate::names;
use crate::php_ir::{
    ApiParam, ArithOp, Backing, BitOp, Block, Booted, ClassBody, ClassItem, ClassKind, ClassRef,
    Closure, CmpOp, ConstKind, ConstValue, Constructor, ContainerBuild, CtorBody, DefaultLit,
    EnumItem, Expr, ExprKind, FallOff, FieldInit, FloatFn, ListTarget, LogicOp, LoopVar, Match,
    Method, MethodBody, OptBase, OptRead, PhpConst, Place, Receiver, RtFn, ScalarLit, Signature,
    Stmt, StructItem, Throw, TraitItem, Ty,
};
use crate::report::{Gap, GapClass};

/// Where a tree is printed.
#[derive(Debug, Clone, Copy)]
pub struct Ctx<'a> {
    /// The module the code is in: a class of the same module is named by its identifier, any
    /// other by its path. None: an island, where every class is named by its path.
    pub module: Option<&'a str>,
    /// Inside a constructor: `$this` is the object being built (`this`), not the receiver
    /// (`self`).
    pub ctor: bool,
}

// ---------------------------------------------------------------------------------------------
// Names and types
// ---------------------------------------------------------------------------------------------

/// `crate::services::<module>::<Name>`.
pub fn class_path(c: &ClassRef) -> String {
    format!("crate::services::{}::{}", c.module, c.name)
}

/// How code in `ctx` names class `c`.
fn path(c: &ClassRef, ctx: Ctx<'_>) -> String {
    if ctx.module == Some(c.module.as_str()) {
        c.name.clone()
    } else {
        class_path(c)
    }
}

/// An interface's helper `prefix_<trait>`: `dyn_` (an untyped value into the trait object) or
/// `box_` (a borrowed trait object into an owned one).
fn iface_fn(prefix: &str, c: &ClassRef) -> String {
    let name = if c.kind == ClassKind::Unknown {
        "unknown"
    } else {
        c.name.as_str()
    };
    format!("{prefix}_{}", names::snake(name))
}

/// How code at `ctx` names a class whatever its module: a services module by its identifier
/// (`use super::*` brings every module's classes and helpers), an island by its path (a handler
/// module imports none of them).
fn class_in(c: &ClassRef, ctx: Ctx<'_>) -> String {
    if ctx.module.is_some() {
        c.name.clone()
    } else {
        class_path(c)
    }
}

/// An interface's helper ([`iface_fn`]) as code at `ctx` names it (see [`class_in`]).
fn iface_fn_in(prefix: &str, c: &ClassRef, ctx: Ctx<'_>) -> String {
    if ctx.module.is_some() {
        iface_fn(prefix, c)
    } else {
        format!("crate::services::{}::{}", c.module, iface_fn(prefix, c))
    }
}

/// The Rust type of `t` as code at `ctx` names it (see [`class_in`]).
fn ty_in(t: &Ty, ctx: Ctx<'_>) -> String {
    match t {
        Ty::Obj(c) if c.kind == ClassKind::Interface => format!("Box<dyn {}>", class_in(c, ctx)),
        Ty::Obj(c) if c.kind == ClassKind::Unknown => rust_ty(t),
        Ty::Obj(c) => class_in(c, ctx),
        Ty::Opt(inner) => format!("Option<{}>", ty_in(inner, ctx)),
        _ => rust_ty(t),
    }
}

/// A float literal.
pub fn float_lit(f: f64) -> String {
    if f.is_nan() {
        return "f64::NAN".to_owned();
    }
    if f.is_infinite() {
        return if f > 0.0 {
            "f64::INFINITY"
        } else {
            "f64::NEG_INFINITY"
        }
        .to_owned();
    }
    let s = format!("{f:?}");
    format!("{s}_f64")
}

/// The Rust type of a value of type `t` held in a field, a local or a return.
pub fn rust_ty(t: &Ty) -> String {
    match t {
        Ty::Int => "i64".to_owned(),
        Ty::Float => "f64".to_owned(),
        Ty::Str => "php_rt::Str".to_owned(),
        Ty::Bool => "bool".to_owned(),
        Ty::Value | Ty::Null => "php_rt::Value".to_owned(),
        Ty::Void | Ty::Never => "()".to_owned(),
        Ty::Obj(c) if c.kind == ClassKind::Interface => format!("Box<dyn {}>", c.name),
        Ty::Obj(c) if c.kind == ClassKind::Unknown => "php_rt::Value".to_owned(),
        Ty::Obj(c) => c.name.clone(),
        Ty::Opt(inner) => format!("Option<{}>", rust_ty(inner)),
    }
}

/// The Rust type of a parameter of type `t`: objects by reference (mutable when their class's
/// methods change them), an interface as a trait object.
pub fn param_ty(t: &Ty) -> String {
    match t {
        Ty::Obj(c) if c.kind == ClassKind::Interface => {
            format!("{}dyn {}", if c.mutable { "&mut " } else { "&" }, c.name)
        }
        Ty::Obj(c) if c.kind == ClassKind::Enum => rust_ty(t),
        Ty::Obj(c) => format!("{}{}", if c.mutable { "&mut " } else { "&" }, rust_ty(t)),
        Ty::Opt(inner) if matches!(&**inner, Ty::Obj(c) if c.kind != ClassKind::Enum) => {
            format!("Option<{}>", param_ty(inner))
        }
        other => rust_ty(other),
    }
}

/// The zero of a type (a variable declared before its first assignment).
pub fn zero(t: &Ty) -> String {
    match t {
        Ty::Int => "0".to_owned(),
        Ty::Float => "0.0".to_owned(),
        Ty::Bool => "false".to_owned(),
        Ty::Str => "php_rt::Str::default()".to_owned(),
        Ty::Opt(_) => "None".to_owned(),
        _ => "php_rt::Value::Null".to_owned(),
    }
}

// ---------------------------------------------------------------------------------------------
// Conversions
// ---------------------------------------------------------------------------------------------

/// `code` of type `t` as a `php_rt::Value`; `place`: `code` names a field or variable (cloned).
pub fn to_value_code(code: &str, t: &Ty, place: bool) -> String {
    let owned = |c: &str| {
        if place {
            format!("{c}.clone()")
        } else {
            c.to_owned()
        }
    };
    match t {
        Ty::Int | Ty::Float | Ty::Bool => format!("php_rt::Value::from({code})"),
        Ty::Str => format!("php_rt::Value::Str({})", owned(code)),
        Ty::Value | Ty::Null => owned(code),
        Ty::Void | Ty::Never => "php_rt::Value::Null".to_owned(),
        Ty::Obj(c) if c.kind == ClassKind::Interface => format!("{code}.clone_value()"),
        Ty::Obj(_) => format!("php_rt::Value::object({})", owned(code)),
        Ty::Opt(inner) => {
            let v = to_value_code("v", inner, false);
            let src = if place {
                format!("{code}.clone()")
            } else {
                code.to_owned()
            };
            format!("match {src} {{ Some(v) => {v}, None => php_rt::Value::Null }}")
        }
    }
}

/// A `php_rt::Value` into a slot of type `t` (strict or coercive typing), in code at `ctx`.
fn from_value_code(code: &str, t: &Ty, strict: bool, ctx: Ctx<'_>) -> String {
    let f = |n: &str| {
        if strict {
            format!("php_rt::expect_{n}")
        } else {
            format!("php_rt::coerce_{n}")
        }
    };
    match t {
        Ty::Int => format!("{}({code})?", f("int")),
        Ty::Float => format!("{}({code})?", f("float")),
        Ty::Str => format!("{}({code})?", f("str")),
        Ty::Bool => format!("{}({code})?", f("bool")),
        Ty::Value | Ty::Null => code.to_owned(),
        Ty::Void | Ty::Never => format!("{{ let _ = {code}; }}"),
        Ty::Obj(c) if c.kind == ClassKind::Interface => {
            format!("{}(&{code})?", iface_fn_in("dyn", c, ctx))
        }
        Ty::Obj(_) => format!("php_rt::expect_obj::<{}>(&{code})?", ty_in(t, ctx)),
        Ty::Opt(inner) => {
            let conv = from_value_code("v", inner, strict, ctx);
            format!(
                "php_rt::expect_opt({code}, |v| Ok({}))?",
                conv.trim_end_matches('?').to_owned() + if conv.ends_with('?') { "?" } else { "" }
            )
        }
    }
}

/// `code` (of `x`) as an owned value: a place is copied, a `Copy` type isn't.
fn owned_code(x: &Expr, code: String, ctx: Ctx<'_>) -> String {
    if !(x.is_place() && matches!(x.ty, Ty::Str | Ty::Value | Ty::Opt(_) | Ty::Obj(_))) {
        return code;
    }
    if let Ty::Obj(c) = &x.ty
        && c.kind == ClassKind::Enum
    {
        return code;
    }
    // A borrowed or boxed trait object: a copy of its object, boxed.
    if let Ty::Obj(c) = &x.ty
        && c.kind == ClassKind::Interface
    {
        return format!("{}(&*{code})", iface_fn_in("box", c, ctx));
    }
    if let Ty::Opt(inner) = &x.ty
        && let Ty::Obj(c) = &**inner
        && c.kind == ClassKind::Interface
    {
        return format!("{code}.as_deref().map({})", iface_fn_in("box", c, ctx));
    }
    format!("{code}.clone()")
}

/// PHP's bool conversion of `code` (of `x`).
fn truthy_code(x: &Expr, code: String, ctx: Ctx<'_>) -> String {
    match &x.ty {
        Ty::Bool | Ty::Never => code,
        Ty::Int => format!("({code} != 0)"),
        Ty::Float => format!("php_rt::float_to_bool({code})?"),
        Ty::Str => format!(
            "php_rt::to_bool(&php_rt::Value::Str({}))?",
            owned_code(x, code, ctx)
        ),
        Ty::Value => format!("php_rt::to_bool(&{code})?"),
        Ty::Null | Ty::Void => "false".to_owned(),
        Ty::Obj(_) => "true".to_owned(),
        Ty::Opt(inner) => match **inner {
            Ty::Obj(_) => format!("{code}.is_some()"),
            _ => format!(
                "php_rt::to_bool(&{})?",
                to_value_code(&code, &x.ty, x.is_place())
            ),
        },
    }
}

/// PHP's string conversion of `code` (of `x`).
fn str_code(x: &Expr, code: String, ctx: Ctx<'_>) -> String {
    match &x.ty {
        Ty::Str => owned_code(x, code, ctx),
        Ty::Int => format!("php_rt::int_to_str({code})"),
        Ty::Float => format!("php_rt::float_to_str({code})?"),
        Ty::Bool => format!("php_rt::bool_to_str({code})"),
        Ty::Null | Ty::Void => "php_rt::Str::default()".to_owned(),
        Ty::Value => format!("php_rt::to_str(&{code})?"),
        Ty::Opt(_) => format!(
            "php_rt::to_str(&{})?",
            to_value_code(&code, &x.ty, x.is_place())
        ),
        Ty::Never => code,
        Ty::Obj(c) => panic!(
            "the services rules don't convert an object to a string: {}",
            c.fqn
        ),
    }
}

// ---------------------------------------------------------------------------------------------
// Expressions
// ---------------------------------------------------------------------------------------------

/// `code` without parentheses that enclose all of it.
pub fn unparen(code: &str) -> String {
    let b = code.as_bytes();
    if b.len() < 2 || b[0] != b'(' || b[b.len() - 1] != b')' {
        return code.to_owned();
    }
    let mut depth = 0i32;
    let mut in_str = false;
    let mut escaped = false;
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
                if depth == 0 && i != b.len() - 1 {
                    return code.to_owned();
                }
            }
            _ => {}
        }
    }
    code[1..code.len() - 1].to_owned()
}

/// `f(args)?`. When an argument is a `&mut` borrow and another one runs code, the arguments are
/// evaluated first, in PHP's order, so the borrow doesn't overlap the call that runs before it
/// (`plate($oven, self::bake($oven))`).
pub fn call_code(f: &str, args: &[String]) -> String {
    let has_mut = args.iter().any(|a| a.starts_with("&mut "));
    let runs = |a: &String| !a.starts_with("&mut ") && a.contains('(');
    if !has_mut || !args.iter().any(runs) {
        return format!("{f}({})?", args.join(", "));
    }
    let mut lets = String::new();
    let mut names = Vec::new();
    for (i, a) in args.iter().enumerate() {
        if runs(a) {
            let _ = write!(lets, "let __a{i} = {a}; ");
            names.push(format!("__a{i}"));
        } else {
            names.push(a.clone());
        }
    }
    format!("{{ {lets}{f}({})? }}", names.join(", "))
}

fn exprs(args: &[Expr], ctx: Ctx<'_>) -> Vec<String> {
    args.iter().map(|a| expr(a, ctx)).collect()
}

fn this(ctx: Ctx<'_>) -> &'static str {
    if ctx.ctor { "this" } else { "self" }
}

/// An expression.
pub fn expr(e: &Expr, ctx: Ctx<'_>) -> String {
    match &e.kind {
        ExprKind::Str(s) => format!("php_rt::Str::from({})", names::string_literal(s)),
        ExprKind::Int(i) => format!("{i}_i64"),
        ExprKind::Float(f) => float_lit(*f),
        ExprKind::Bool(b) => b.to_string(),
        // `null` into a nullable slot is `None`; anywhere else PHP's untyped null.
        ExprKind::Null if matches!(e.ty, Ty::Opt(_)) => "None".to_owned(),
        ExprKind::Null => "php_rt::Value::Null".to_owned(),
        ExprKind::RawInt(i) => i.to_string(),
        ExprKind::Const(c) => match c {
            PhpConst::IntMax => "i64::MAX",
            PhpConst::IntMin => "i64::MIN",
            PhpConst::FloatEpsilon => "f64::EPSILON",
            PhpConst::FloatMax => "f64::MAX",
            PhpConst::Pi => "std::f64::consts::PI",
            PhpConst::MtRandMt19937 => "php_rt::MT_RAND_MT19937",
            PhpConst::MtRandPhp => "php_rt::MT_RAND_PHP",
        }
        .to_owned(),
        ExprKind::Var(n) => names::ident(n),
        ExprKind::This => this(ctx).to_owned(),
        ExprKind::Prop { object, field } => format!("{}.{}", expr(object, ctx), field.name),
        ExprKind::NonNull(x) => {
            let code = expr(x, ctx);
            if matches!(e.ty, Ty::Int | Ty::Float | Ty::Bool) {
                format!("{code}.expect(\"checked against null above\")")
            } else {
                format!("{code}.clone().expect(\"checked against null above\")")
            }
        }
        ExprKind::EnumCase { class, case } => {
            format!("{}::{}", path(class, ctx), names::type_name(case))
        }
        ExprKind::EnumValue(x) => format!("{}.value()", expr(x, ctx)),
        ExprKind::ClassConst { class, name, kind } => match kind {
            ConstKind::Str => {
                format!("php_rt::Str::from({}::{name})", path(class, ctx))
            }
            ConstKind::Scalar => format!("{}::{name}", path(class, ctx)),
            ConstKind::Array => {
                format!("{}::const_{}()?", path(class, ctx), names::snake(name))
            }
        },
        ExprKind::Owned(x) => owned_code(x, expr(x, ctx), ctx),
        ExprKind::Cloned(x) => format!("{}.clone()", expr(x, ctx)),
        ExprKind::Widen(x) => format!("({} as f64)", expr(x, ctx)),
        // `Some(x as f64)`: an int into a `?float` slot, without the widening's parentheses.
        ExprKind::SomeOf(x) => match &x.kind {
            ExprKind::Widen(y) => format!("Some({} as f64)", expr(y, ctx)),
            _ => format!("Some({})", expr(x, ctx)),
        },
        ExprKind::Upcast(x) => format!("Box::new({})", expr(x, ctx)),
        ExprKind::ToValue { x, read_only } => {
            let code = expr(x, ctx);
            if *read_only && matches!(x.ty, Ty::Value | Ty::Null) && x.is_place() {
                code
            } else {
                to_value_code(&code, &x.ty, x.is_place())
            }
        }
        ExprKind::FromValue { x, strict } => from_value_code(&expr(x, ctx), &e.ty, *strict, ctx),
        ExprKind::Truthy(x) => truthy_code(x, expr(x, ctx), ctx),
        ExprKind::ToStr(x) => str_code(x, expr(x, ctx), ctx),
        ExprKind::Ref {
            x,
            mutable,
            reborrow,
        } => {
            let code = expr(x, ctx);
            // An interface property owns a box. Borrow the object inside it,
            // as for an interface parameter already passed by reference.
            if !*reborrow && matches!(&x.ty, Ty::Obj(c) if c.kind == ClassKind::Interface) {
                return format!("&{}*{code}", if *mutable { "mut " } else { "" });
            }
            match (mutable, reborrow) {
                (true, true) => format!("&mut *{code}"),
                (true, false) => format!("&mut {code}"),
                (false, true) => code,
                (false, false) => format!("&{code}"),
            }
        }
        ExprKind::DerefRef(x) => format!("&*{}", expr(x, ctx)),
        ExprKind::OptRef(x) => {
            let iface = matches!(&e.ty, Ty::Opt(inner)
                if matches!(&**inner, Ty::Obj(c) if c.kind == ClassKind::Interface));
            match &x.ty {
                Ty::Null => "None".to_owned(),
                Ty::Obj(c) if c.kind == ClassKind::Interface => {
                    format!("Some(&*{})", expr(x, ctx))
                }
                Ty::Obj(_) => format!("Some(&{})", expr(x, ctx)),
                _ if iface => format!("{}.as_deref()", expr(x, ctx)),
                _ => format!("{}.as_ref()", expr(x, ctx)),
            }
        }
        ExprKind::IntValue(x) => format!("php_rt::Value::Int({})", expr(x, ctx)),
        ExprKind::Not(x) => format!("!{}", expr(x, ctx)),
        ExprKind::Logic { op, a, b } => {
            let sym = match op {
                LogicOp::And => "&&",
                LogicOp::Or => "||",
                LogicOp::Xor => "^",
            };
            format!("({} {sym} {})", expr(a, ctx), expr(b, ctx))
        }
        ExprKind::FloatArith { op, a, b } => {
            let sym = match op {
                ArithOp::Add => "+",
                ArithOp::Sub => "-",
                ArithOp::Mul => "*",
            };
            format!("({} {sym} {})", expr(a, ctx), expr(b, ctx))
        }
        ExprKind::Cmp { op, a, b } => {
            let sym = match op {
                CmpOp::Eq => "==",
                CmpOp::Lt => "<",
                CmpOp::Le => "<=",
                CmpOp::Gt => ">",
                CmpOp::Ge => ">=",
            };
            // `$this` in an enum's method is `&Self`: compared as the case it is.
            let deref = |c: String| {
                if c == "self" { "(*self)".to_owned() } else { c }
            };
            format!("({} {sym} {})", deref(expr(a, ctx)), deref(expr(b, ctx)))
        }
        ExprKind::Bit { op, a, b } => {
            let sym = match op {
                BitOp::And => "&",
                BitOp::Or => "|",
                BitOp::Xor => "^",
            };
            format!("({} {sym} {})", expr(a, ctx), expr(b, ctx))
        }
        ExprKind::FloatNeg(x) => format!("(-{})", expr(x, ctx)),
        ExprKind::BitNot(x) => format!("(!{})", expr(x, ctx)),
        ExprKind::IntFrom(x) => format!("i64::from({})", expr(x, ctx)),
        ExprKind::FloatMath { f, x } => {
            let name = match f {
                FloatFn::Abs => "abs",
                FloatFn::Floor => "floor",
                FloatFn::Ceil => "ceil",
            };
            format!("{}.{name}()", expr(x, ctx))
        }
        ExprKind::IsNone(x) => format!("{}.is_none()", expr(x, ctx)),
        ExprKind::ValueIsNull(x) => format!("{}.is_null()", expr(x, ctx)),
        ExprKind::IsInstance { value, class } => format!(
            "matches!(&{}, php_rt::Value::Object(o) if o.as_any().is::<{}>())",
            expr(value, ctx),
            path(class, ctx)
        ),
        ExprKind::Rt { f, args } => rt_call(*f, args, ctx),
        ExprKind::ArrayLit(items) => {
            if items.is_empty() {
                return "php_rt::Value::empty_array()".to_owned();
            }
            let parts: Vec<String> = items
                .iter()
                .map(|(k, v)| {
                    let k = match k {
                        Some(k) => format!("Some({})", expr(k, ctx)),
                        None => "None".to_owned(),
                    };
                    format!("({k}, {})", expr(v, ctx))
                })
                .collect();
            format!("php_rt::array_lit(vec![{}])?", parts.join(", "))
        }
        ExprKind::Closure(c) => closure_code(c, ctx),
        ExprKind::New { class, args } => {
            call_code(&format!("{}::new", path(class, ctx)), &exprs(args, ctx))
        }
        ExprKind::StaticCall {
            class,
            method,
            args,
        } => call_code(
            &format!("{}::{}", path(class, ctx), method.name),
            &exprs(args, ctx),
        ),
        ExprKind::MethodCall {
            object,
            method,
            args,
        } => call_code(
            &format!("{}.{}", expr(object, ctx), method.name),
            &exprs(args, ctx),
        ),
        ExprKind::NullsafeCall {
            object,
            method,
            args,
            ret,
        } => {
            let call = call_code(&format!("cognate_o.{}", method.name), &exprs(args, ctx));
            let object = expr(object, ctx);
            match ret {
                Ty::Void => format!("{{ if let Some(cognate_o) = &{object} {{ {call}; }} }}"),
                Ty::Value | Ty::Null => format!(
                    "match &{object} {{ Some(cognate_o) => {call}, None => php_rt::Value::Null }}"
                ),
                Ty::Opt(_) => {
                    format!("match &{object} {{ Some(cognate_o) => {call}, None => None }}")
                }
                _ => format!("match &{object} {{ Some(cognate_o) => Some({call}), None => None }}"),
            }
        }
        ExprKind::EnumFrom {
            class,
            value,
            try_from,
        } => {
            if *try_from {
                format!(
                    "{}::try_from_value(&{})",
                    path(class, ctx),
                    expr(value, ctx)
                )
            } else {
                format!("{}::from_value(&{})?", path(class, ctx), expr(value, ctx))
            }
        }
        ExprKind::Ternary {
            cond,
            then,
            otherwise,
        } => format!(
            "(if {} {{ {} }} else {{ {} }})",
            expr(cond, ctx),
            expr(then, ctx),
            expr(otherwise, ctx)
        ),
        ExprKind::Elvis {
            value,
            cond,
            then,
            otherwise,
        } => format!(
            "({{ let __elvis = {}; if {} {{ {} }} else {{ {} }} }})",
            expr(value, ctx),
            expr(cond, ctx),
            expr(then, ctx),
            expr(otherwise, ctx)
        ),
        ExprKind::Bound => "__elvis".to_owned(),
        ExprKind::Match(m) => match_code(m, ctx),
        ExprKind::Coalesce { left, default } => format!(
            "match {} {{ Some(v) => v, None => {} }}",
            opt_read(left, ctx),
            expr(default, ctx)
        ),
        ExprKind::Isset(items) => {
            let parts: Vec<String> = items
                .iter()
                .map(|o| format!("{}.is_some()", opt_read(o, ctx)))
                .collect();
            format!("({})", parts.join(" && "))
        }
        ExprKind::Empty(o) => format!("!php_rt::truthy_opt({})?", opt_read(o, ctx)),
        ExprKind::Throw(t) => format!("{{ {} }}", throw_code(t, ctx)),
        ExprKind::IncDec { pre, assign, read } => {
            let st = stmt(assign, 0, ctx);
            let x = expr(read, ctx);
            if *pre {
                format!("{{ {} {x} }}", st.trim())
            } else {
                format!("{{ let cognate_was = {x}; {} cognate_was }}", st.trim())
            }
        }
        ExprKind::ContainerBuild(c) => container_code(c, ctx),
        ExprKind::ArrExcept { array, keys } => {
            let mut code = format!(
                "{{ let mut __except = php_rt::to_array(&{})?; ",
                expr(array, ctx)
            );
            for k in keys {
                let _ = write!(
                    code,
                    "php_rt::unset(&mut __except, &php_rt::Value::Str(php_rt::Str::from({})))?; ",
                    names::string_literal(k)
                );
            }
            code.push_str("__except }");
            code
        }
        // In an island every class is still named by its path.
        ExprKind::Scoped { module, x } => expr(
            x,
            Ctx {
                module: ctx.module.map(|_| module.as_str()),
                ctor: false,
            },
        ),
        ExprKind::Hole => panic!("a typing pass's value reached the printer"),
    }
}

/// How a runtime function takes an argument.
#[derive(Debug, Clone, Copy)]
enum Pass {
    Val,
    Ref,
    /// An optional argument: `Some(x)` or `None`.
    OptVal,
    /// An optional argument by reference: `Some(&x)` or `None`.
    OptRef,
    /// This argument and every one after it, as a slice.
    Rest,
}

/// The parameters of a runtime function (`php_rt`'s signatures).
fn rt_params(f: RtFn) -> &'static [Pass] {
    use Pass::{OptRef, OptVal, Ref, Rest, Val};
    match f {
        RtFn::Strlen
        | RtFn::Strtoupper
        | RtFn::Strtolower
        | RtFn::Ucfirst
        | RtFn::Bin2hex
        | RtFn::Base64Encode
        | RtFn::Hexdec
        | RtFn::JsonDecodeAssoc
        | RtFn::ToStr
        | RtFn::Count
        | RtFn::ArrayRand
        | RtFn::ArrayValues
        | RtFn::ArrayKeys
        | RtFn::ArraySum
        | RtFn::ArrayFlip
        | RtFn::ArrayIsList
        | RtFn::ArrayFilterTruthy
        | RtFn::IsArray
        | RtFn::IsInt
        | RtFn::IsString
        | RtFn::IsNumeric
        | RtFn::ToArray
        | RtFn::Neg
        | RtFn::Abs
        | RtFn::ToInt
        | RtFn::ToFloat => &[Ref],
        RtFn::Substr => &[Ref, Val, OptVal],
        RtFn::Base64Decode | RtFn::StrRepeat | RtFn::JsonEncode | RtFn::RoundValue => &[Ref, Val],
        RtFn::Trim | RtFn::Rtrim | RtFn::Ltrim => &[Ref, OptRef],
        RtFn::Strtr | RtFn::StrReplace => &[Ref, Ref, Ref],
        RtFn::StrContains
        | RtFn::StrStartsWith
        | RtFn::StrEndsWith
        | RtFn::Implode
        | RtFn::HashEquals
        | RtFn::ArrayKeyExists
        | RtFn::Get
        | RtFn::Add
        | RtFn::Sub
        | RtFn::Mul
        | RtFn::Div
        | RtFn::Modulo
        | RtFn::Pow
        | RtFn::Compare
        | RtFn::Lt
        | RtFn::Le
        | RtFn::Gt
        | RtFn::Ge
        | RtFn::Identical
        | RtFn::LooseEq => &[Ref, Ref],
        RtFn::StrPad => &[Ref, Val, Ref, Val],
        RtFn::Explode => &[Ref, Ref, OptVal],
        RtFn::Sprintf => &[Ref, Rest],
        RtFn::NumberFormat | RtFn::NumberFormatLong => &[Val, Val, Ref, Ref],
        RtFn::NumberFormatValue => &[Ref, Val, Ref, Ref],
        RtFn::Dechex
        | RtFn::IntToStr
        | RtFn::FloatToStr
        | RtFn::BoolToStr
        | RtFn::FloatToInt
        | RtFn::RandomBytes => &[Val],
        RtFn::Hash => &[Ref, Ref, Val],
        RtFn::HashHmac => &[Ref, Ref, Ref, Val],
        RtFn::Concat | RtFn::ArrayDiffKey | RtFn::ArrayMerge | RtFn::Min | RtFn::Max => &[Rest],
        RtFn::ArrayFill => &[Val, Val, Ref],
        RtFn::InArray => &[Ref, Ref, Val],
        RtFn::ArrayMap | RtFn::ArrayFilter | RtFn::Config => &[Ref, Val],
        RtFn::IntAdd
        | RtFn::IntSub
        | RtFn::IntMul
        | RtFn::IntMod
        | RtFn::Intdiv
        | RtFn::Fdiv
        | RtFn::Shl
        | RtFn::Shr
        | RtFn::Round
        | RtFn::MtSrand
        | RtFn::MtRandRange
        | RtFn::RandomInt => &[Val, Val],
        RtFn::MtRand | RtFn::MtGetrandmax | RtFn::Time | RtFn::NowTimestamp => &[],
    }
}

/// `php_rt::<name>(args)`, with `?` when the function throws.
fn rt_call(f: RtFn, args: &[Option<Expr>], ctx: Ctx<'_>) -> String {
    let given = |i: usize| -> String {
        match args.get(i) {
            Some(Some(e)) => expr(e, ctx),
            _ => panic!("`{}` takes an argument at {i}", f.name()),
        }
    };
    let mut parts = Vec::new();
    for (i, p) in rt_params(f).iter().enumerate() {
        match p {
            Pass::Val => parts.push(given(i)),
            Pass::Ref => parts.push(format!("&{}", given(i))),
            Pass::OptVal => parts.push(match args.get(i) {
                Some(Some(e)) => format!("Some({})", expr(e, ctx)),
                _ => "None".to_owned(),
            }),
            Pass::OptRef => parts.push(match args.get(i) {
                Some(Some(e)) => format!("Some(&{})", expr(e, ctx)),
                _ => "None".to_owned(),
            }),
            Pass::Rest => {
                let rest: Vec<String> = args
                    .get(i..)
                    .unwrap_or(&[])
                    .iter()
                    .map(|a| a.as_ref().map(|e| expr(e, ctx)).unwrap_or_default())
                    .collect();
                parts.push(format!("&[{}]", rest.join(", ")));
            }
        }
    }
    format!(
        "php_rt::{}({}){}",
        f.name(),
        parts.join(", "),
        if f.throws() { "?" } else { "" }
    )
}

/// A callback over untyped values.
fn closure_code(c: &Closure, ctx: Ctx<'_>) -> String {
    // A callback may use only a captured object. Still check a typed
    // argument even if its value is never read.
    let pname = if c.body.touches(&Place::Var(c.param.clone())) {
        names::ident(&c.param)
    } else {
        "_".to_owned()
    };
    let (arg, pre) = match &c.param_ty {
        Ty::Value => (pname, String::new()),
        t => (
            "__arg".to_owned(),
            format!(
                "let {pname} = {}; ",
                from_value_code("__arg", t, c.strict, ctx)
            ),
        ),
    };
    format!(
        "|{arg}: php_rt::Value| {{ {pre}Ok({}) }}",
        expr(&c.body, ctx)
    )
}

fn match_code(m: &Match, ctx: Ctx<'_>) -> String {
    let mut code = format!("{{ let __m = {}; ", expr(&m.subject, ctx));
    for (i, (conds, value)) in m.arms.iter().enumerate() {
        let c: Vec<String> = conds
            .iter()
            .map(|c| format!("php_rt::identical(&__m, &{})", expr(c, ctx)))
            .collect();
        let _ = write!(
            code,
            "{}if {} {{ {} }} ",
            if i > 0 { "else " } else { "" },
            c.join(" || "),
            expr(value, ctx)
        );
    }
    let fallback = match &m.default {
        Some(d) => expr(d, ctx),
        None => "return Err(php_rt::unhandled_match(&__m))".to_owned(),
    };
    let _ = write!(code, "else {{ {fallback} }} }}");
    code
}

/// A value that may be missing or null, as `Option<php_rt::Value>`.
fn opt_read(o: &OptRead, ctx: Ctx<'_>) -> String {
    match o {
        OptRead::Index { base, key } => {
            let b = match &**base {
                OptBase::Nested(inner) => format!("{}.unwrap_or_default()", opt_read(inner, ctx)),
                OptBase::Value(e) => expr(e, ctx),
            };
            format!("php_rt::get_opt(&{b}, &{})?", expr(key, ctx))
        }
        OptRead::Value {
            x,
            null_is_missing: true,
        } => format!(
            "Some({}).filter(|v: &php_rt::Value| !v.is_null())",
            expr(x, ctx)
        ),
        OptRead::Value {
            x,
            null_is_missing: false,
        } => format!("Some({})", expr(x, ctx)),
    }
}

/// `return Err(..)` of a `throw`.
pub fn throw_code(t: &Throw, ctx: Ctx<'_>) -> String {
    let msg = match &t.message {
        Some(m) => expr(m, ctx),
        None => "php_rt::Str::default()".to_owned(),
    };
    format!(
        "return Err(php_rt::Throwable::thrown({}, {msg}))",
        names::string_literal(&t.class)
    )
}

fn container_code(c: &ContainerBuild, ctx: Ctx<'_>) -> String {
    let mut arms = String::new();
    for (lower, k) in &c.arms {
        let built = format!("Box::new({}::new()?)", class_in(k, ctx));
        let built = if c.nullable {
            format!("Some({built})")
        } else {
            built
        };
        let _ = writeln!(
            arms,
            "            {} => {built},",
            names::string_literal(lower)
        );
    }
    if !c.others.is_empty() {
        let others: Vec<String> = c
            .others
            .iter()
            .map(|x| names::string_literal(x.as_str()))
            .collect();
        let _ = writeln!(
            arms,
            "            {} => return Err(php_rt::Throwable::type_error(format!({}, cognate_name))),",
            others.join(" | "),
            names::string_literal(&c.type_error)
        );
    }
    let class = expr(&c.name, ctx);
    format!(
        "{{\n            let cognate_class = {class};\n            let cognate_name = cognate_class.to_string_lossy().trim_start_matches('\\\\').to_owned();\n            match cognate_name.to_ascii_lowercase().as_str() {{\n{arms}            _ => return Err(php_rt::Throwable::new(\"Illuminate\\\\Contracts\\\\Container\\\\BindingResolutionException\", format!(\"Target class [{{}}] does not exist.\", cognate_class.to_string_lossy()))),\n            }}\n        }}"
    )
}

// ---------------------------------------------------------------------------------------------
// Statements
// ---------------------------------------------------------------------------------------------

/// Every line of `s` indented one level more.
pub fn indent_block(s: &str) -> String {
    s.lines().map(|l| format!("    {l}\n")).collect::<String>()
}

fn place_code(p: &Place, ctx: Ctx<'_>) -> String {
    match p {
        Place::Var(n) => names::ident(n),
        Place::Prop(m) => format!("{}.{}", this(ctx), m.name),
    }
}

fn keys_code(keys: &[Option<Expr>], ctx: Ctx<'_>) -> String {
    keys.iter()
        .map(|k| match k {
            Some(k) => format!("Some({})", expr(k, ctx)),
            None => "None".to_owned(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Statements at `depth` (four spaces each).
pub fn stmts(list: &[Stmt], depth: usize, ctx: Ctx<'_>) -> String {
    list.iter().map(|s| stmt(s, depth, ctx)).collect()
}

/// A statement at `depth`, with its line ends.
pub fn stmt(s: &Stmt, depth: usize, ctx: Ctx<'_>) -> String {
    let ind = "    ".repeat(depth);
    match s {
        Stmt::Let {
            var,
            mutable,
            value,
        } => format!(
            "{ind}let {}{} = {};\n",
            if *mutable { "mut " } else { "" },
            names::ident(var),
            unparen(&expr(value, ctx))
        ),
        Stmt::Assign { var, value } => format!(
            "{ind}{} = {};\n",
            names::ident(var),
            unparen(&expr(value, ctx))
        ),
        Stmt::SetProp { field, value } => format!(
            "{ind}{}.{} = {};\n",
            this(ctx),
            field.name,
            expr(value, ctx)
        ),
        Stmt::SetPath { place, keys, value } => {
            let reads = value.touches(place) || keys.iter().flatten().any(|k| k.touches(place));
            let place = place_code(place, ctx);
            let keys = keys_code(keys, ctx);
            let v = expr(value, ctx);
            if reads {
                // The value reads the array it is written to: read first, then borrow it to
                // write (`$a['k'] = $a['j'] ?? ..`).
                format!(
                    "{ind}{{\n{ind}    let cognate_keys = [{keys}];\n{ind}    let cognate_value = {v};\n{ind}    php_rt::set_path(&mut {place}, &cognate_keys, cognate_value)?;\n{ind}}}\n"
                )
            } else {
                format!("{ind}php_rt::set_path(&mut {place}, &[{keys}], {v})?;\n")
            }
        }
        Stmt::List { value, items } => {
            let mut out = format!("{ind}let __list = {};\n", expr(value, ctx));
            for (i, item) in items.iter().enumerate() {
                let key = match &item.key {
                    Some(k) => expr(k, ctx),
                    None => format!("php_rt::Value::Int({i})"),
                };
                let tmp = format!("__item{i}");
                let _ = writeln!(out, "{ind}let {tmp} = php_rt::get(&__list, &{key})?;");
                match &item.target {
                    ListTarget::Path { place, keys } => {
                        let _ = writeln!(
                            out,
                            "{ind}php_rt::set_path(&mut {}, &[{}], {tmp})?;",
                            place_code(place, ctx),
                            keys_code(keys, ctx)
                        );
                    }
                    ListTarget::Var {
                        var,
                        ty,
                        strict,
                        declare,
                    } => {
                        let code = from_value_code(&tmp, ty, *strict, ctx);
                        let name = names::ident(var);
                        if *declare {
                            let _ = writeln!(out, "{ind}let mut {name} = {code};");
                        } else {
                            let _ = writeln!(out, "{ind}{name} = {code};");
                        }
                    }
                }
            }
            format!("{ind}{{\n{}{ind}}}\n", indent_block(&out))
        }
        Stmt::Unset { place, key } => format!(
            "{ind}php_rt::unset(&mut {}, &{})?;\n",
            place_code(place, ctx),
            expr(key, ctx)
        ),
        Stmt::If {
            branches,
            otherwise,
        } => {
            let mut out = String::new();
            for (i, (cond, body)) in branches.iter().enumerate() {
                let c = unparen(&expr(cond, ctx));
                let b = stmts(body, depth + 1, ctx);
                if i == 0 {
                    let _ = write!(out, "{ind}if {c} {{\n{b}{ind}}}");
                } else {
                    let _ = write!(out, " else if {c} {{\n{b}{ind}}}");
                }
            }
            if let Some(o) = otherwise {
                let _ = write!(out, " else {{\n{}{ind}}}", stmts(o, depth + 1, ctx));
            }
            out.push('\n');
            out
        }
        Stmt::Foreach {
            subject,
            key,
            value,
            body,
        } => {
            let name = |v: &LoopVar| match v {
                LoopVar::Discard => "_".to_owned(),
                LoopVar::Bind(n) => names::ident(n),
                LoopVar::Existing(n) => format!("__{}", names::ident(n)),
            };
            let (k, v) = (name(key), name(value));
            let mut pre = String::new();
            for lv in [key, value] {
                if let LoopVar::Existing(n) = lv {
                    let n = names::ident(n);
                    let _ = writeln!(pre, "{ind}    {n} = __{n};");
                }
            }
            format!(
                "{ind}for ({k}, {v}) in php_rt::entries(&{})? {{\n{pre}{}{ind}}}\n",
                expr(subject, ctx),
                stmts(body, depth + 1, ctx)
            )
        }
        Stmt::While { cond, body } => {
            let c = unparen(&expr(cond, ctx));
            let b = stmts(body, depth + 1, ctx);
            if c == "true" {
                format!("{ind}loop {{\n{b}{ind}}}\n")
            } else {
                format!("{ind}while {c} {{\n{b}{ind}}}\n")
            }
        }
        Stmt::Break => format!("{ind}break;\n"),
        Stmt::Continue => format!("{ind}continue;\n"),
        Stmt::Return(None) => format!("{ind}return Ok(());\n"),
        Stmt::Return(Some(v)) => format!("{ind}return Ok({});\n", unparen(&expr(v, ctx))),
        Stmt::Throw(t) => format!("{ind}{};\n", throw_code(t, ctx)),
        Stmt::Expr(e) => {
            if matches!(e.ty, Ty::Void) {
                format!("{ind}{};\n", expr(e, ctx))
            } else {
                format!("{ind}let _ = {};\n", expr(e, ctx))
            }
        }
    }
}

/// Find immutable locals that only exist for the effects of their
/// initializer. A typed instanceof can reduce to a constant after the
/// initializer has already been translated. Keep its lifetime and errors.
fn unread_locals(stmts: &[Stmt]) -> std::collections::BTreeSet<String> {
    use std::cell::RefCell;
    use std::collections::BTreeSet;

    fn read(x: &mut Expr, pending: &RefCell<BTreeSet<String>>) {
        if let ExprKind::Var(name) = &x.kind {
            pending.borrow_mut().remove(name);
        }
        x.for_each_child_mut(&mut |s| visit(s, pending), &mut |e| read(e, pending));
    }
    fn visit(s: &mut Stmt, pending: &RefCell<BTreeSet<String>>) {
        s.for_each_child_mut(&mut |s| visit(s, pending), &mut |e| read(e, pending));
    }

    let pending = RefCell::new(BTreeSet::new());
    for stmt in stmts {
        if !pending.borrow().is_empty() {
            visit(&mut stmt.clone(), &pending);
        }
        if let Stmt::Let {
            var,
            mutable: false,
            ..
        } = stmt
        {
            pending.borrow_mut().insert(var.clone());
        }
    }
    pending.into_inner()
}

/// A function body at `depth`: the variables declared at its top, the statements, and what
/// falling off the end returns.
pub fn block(b: &Block, depth: usize, ctx: Ctx<'_>) -> String {
    let ind = "    ".repeat(depth);
    let mut out = String::new();
    for (name, ty) in &b.hoisted {
        // An island's code isn't a function of its own: the lint goes on the `let`.
        if ctx.module.is_none() {
            let _ = writeln!(out, "{ind}#[allow(unused_assignments)]");
        }
        let _ = writeln!(
            out,
            "{ind}let mut {}: {} = {};",
            names::ident(name),
            ty_in(ty, ctx),
            zero(ty)
        );
    }
    if ctx.module.is_some() {
        let unread = unread_locals(&b.stmts);
        for s in &b.stmts {
            out.push_str(&stmt(s, depth, ctx));
            if let Stmt::Let { var, .. } = s
                && unread.contains(var)
            {
                let _ = writeln!(out, "{ind}let _ = &{};", names::ident(var));
            }
        }
    } else {
        out.push_str(&stmts(&b.stmts, depth, ctx));
    }
    match &b.fall_off {
        None => {}
        Some(FallOff::Nothing) => {
            let _ = writeln!(out, "{ind}Ok(())");
        }
        Some(FallOff::Null(ret)) => {
            let _ = writeln!(
                out,
                "{ind}Ok({})",
                if matches!(ret, Ty::Opt(_)) {
                    "None"
                } else {
                    "php_rt::Value::Null"
                }
            );
        }
        Some(FallOff::TypeError(message)) => {
            let _ = writeln!(
                out,
                "{ind}Err(php_rt::Throwable::type_error({}))",
                names::string_literal(message)
            );
        }
        Some(FallOff::Never(method)) => {
            let _ = writeln!(
                out,
                "{ind}Err(php_rt::never_returned({}))",
                names::string_literal(method)
            );
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Classes
// ---------------------------------------------------------------------------------------------

/// A services module (`src/services/<module>.rs`) after its header: its classes, the container
/// singletons the service providers fill, then the interfaces' helpers.
pub fn module_code(m: &ServiceModule) -> String {
    let ctx = Ctx {
        module: Some(m.module.as_str()),
        ctor: false,
    };
    let mut s = String::new();
    for item in &m.items {
        s.push_str(&class_code(item, ctx));
    }
    for b in &m.booted {
        s.push_str(&booted_code(b, ctx));
    }
    for item in &m.items {
        if let ClassBody::Trait(t) = &item.body {
            s.push('\n');
            s.push_str(&trait_helpers(&item.class, t));
        }
    }
    s
}

/// A PHP docblock's text lines as doc comments (its tags left out).
fn doc_lines(s: &mut String, doc: Option<&str>, indent: &str) {
    let Some(doc) = doc else { return };
    for line in doc.lines() {
        let t = line
            .trim()
            .trim_start_matches("/**")
            .trim_end_matches("*/")
            .trim_start_matches('*')
            .trim();
        if t.starts_with('@') {
            continue;
        }
        if !t.is_empty() {
            let _ = writeln!(s, "{indent}/// PHP: {t}");
        }
    }
}

/// The parameters of a signature (`&self, a: i64, b: &Thing`); `with_mut`: the parameters the
/// body reassigns are `mut` bindings.
fn params_code(sig: &Signature, with_mut: bool) -> String {
    let mut params = Vec::new();
    match sig.receiver {
        Receiver::Static => {}
        Receiver::Ref => params.push("&self".to_owned()),
        Receiver::Mut => params.push("&mut self".to_owned()),
    }
    for p in &sig.params {
        let m = if with_mut && p.reassigned { "mut " } else { "" };
        params.push(format!("{m}{}: {}", names::ident(&p.var), param_ty(&p.ty)));
    }
    params.join(", ")
}

/// `fn name(..) -> php_rt::Result<..>`.
pub fn sig_code(name: &str, sig: &Signature) -> String {
    format!(
        "fn {name}({}) -> php_rt::Result<{}>",
        params_code(sig, false),
        rust_ty(&sig.ret)
    )
}

/// `Err(php_rt::Throwable::not_translated(..))`, the body of what isn't translated.
fn not_translated_body(what: &str) -> String {
    format!(
        "        Err(php_rt::Throwable::not_translated({}))\n",
        names::string_literal(what)
    )
}

/// The gaps of an untranslated body, as comments.
fn gap_comment(s: &mut String, gaps: &[Gap]) {
    for g in gaps {
        let evidence = g.evidence.trim_end().replace('\n', " ");
        let _ = writeln!(
            s,
            "    // cognate: {} ({}){}{}{}",
            g.construct,
            match g.class {
                GapClass::NoEquivalent => "a",
                GapClass::ThirdParty => "b",
                GapClass::Dynamic => "c",
                GapClass::NotYet => "not yet",
            },
            g.location
                .as_deref()
                .map(|l| format!(" at {l}"))
                .unwrap_or_default(),
            if evidence.is_empty() { "" } else { ": " },
            evidence
        );
    }
}

fn class_code(item: &ClassItem, ctx: Ctx<'_>) -> String {
    let mut s = String::new();
    let _ = writeln!(
        s,
        "\n// ---------------------------------------------------------------------------------------------\n// {} ({}:{})\n// ---------------------------------------------------------------------------------------------\n",
        item.class.fqn, item.file, item.line
    );
    match &item.body {
        ClassBody::Trait(t) => trait_code(&mut s, item, t),
        ClassBody::Enum(e) => enum_code(&mut s, item, e, ctx),
        ClassBody::Struct(st) => struct_code(&mut s, item, st, ctx),
    }
    s
}

fn trait_code(s: &mut String, item: &ClassItem, t: &TraitItem) {
    doc_lines(s, item.doc.as_deref(), "");
    let _ = writeln!(s, "/// PHP: `interface {}`.", item.class.fqn);
    let _ = writeln!(s, "pub trait {}: php_rt::PhpObject {{", item.class.name);
    for (m, sig) in &t.methods {
        let _ = writeln!(s, "    {};", sig_code(&m.name, sig));
    }
    s.push_str("}\n");
}

/// An interface's helpers: the driver's conversion of an untyped value into the trait object,
/// and the copy of a trait object.
fn trait_helpers(c: &ClassRef, t: &TraitItem) -> String {
    let snake = names::snake(&c.name);
    let mut h = format!(
        "/// An object implementing `{}`, out of an untyped value (the driver's arguments).\n#[allow(dead_code)]\npub fn dyn_{}(v: &php_rt::Value) -> php_rt::Result<Box<dyn {}>> {{\n",
        c.fqn, snake, c.name
    );
    for k in &t.implementors {
        let _ = writeln!(
            h,
            "    if let Ok(o) = php_rt::expect_obj::<{}>(v) {{\n        return Ok(Box::new(o));\n    }}",
            k.name
        );
    }
    let _ = writeln!(
        h,
        "    Err(php_rt::Throwable::type_error(format!(\"must be of type {}, {{}} given\", v.type_name())))\n}}",
        c.fqn.replace('\\', "\\\\")
    );
    // An owned trait object (an interface-typed return, property or local) is a copy of its
    // object: PHP objects are handles, the translated ones are values, and every method of the
    // interface's implementors leaves them unchanged or takes them `&mut`.
    let dyn_fn = format!("dyn_{snake}");
    let _ = writeln!(
        h,
        "\n/// A copy of an object implementing `{fqn}`.\n#[allow(dead_code)]\npub fn box_{snake}(o: &dyn {r}) -> Box<dyn {r}> {{\n    {dyn_fn}(&o.clone_value()).expect(\"a translated implementor\")\n}}\n\nimpl Clone for Box<dyn {r}> {{\n    fn clone(&self) -> Self {{\n        box_{snake}(&**self)\n    }}\n}}\n\nimpl PartialEq for dyn {r} {{\n    fn eq(&self, other: &Self) -> bool {{\n        self.class_name() == other.class_name() && format!(\"{{self:?}}\") == format!(\"{{other:?}}\")\n    }}\n}}",
        fqn = c.fqn,
        r = c.name,
    );
    h
}

fn enum_code(s: &mut String, item: &ClassItem, e: &EnumItem, ctx: Ctx<'_>) {
    let c = &item.class;
    doc_lines(s, item.doc.as_deref(), "");
    let _ = writeln!(s, "/// PHP: `enum {}`.", c.fqn);
    s.push_str("#[derive(Clone, Copy, Debug, PartialEq, Eq)]\n");
    let _ = writeln!(s, "pub enum {} {{", c.name);
    for (name, _) in &e.cases {
        let _ = writeln!(s, "    {},", names::type_name(name));
    }
    s.push_str("}\n\n");
    let _ = writeln!(s, "impl {} {{", c.name);
    let _ = writeln!(
        s,
        "    /// `{}::cases()`.\n    pub fn cases() -> Vec<Self> {{\n        vec![{}]\n    }}",
        names::basename(&c.fqn),
        e.cases
            .iter()
            .map(|(n, _)| format!("Self::{}", names::type_name(n)))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let _ = writeln!(
        s,
        "\n    /// The case's PHP name.\n    pub fn case_name(&self) -> &'static str {{\n        match self {{"
    );
    for (name, _) in &e.cases {
        let _ = writeln!(
            s,
            "            Self::{} => {},",
            names::type_name(name),
            names::string_literal(name)
        );
    }
    s.push_str("        }\n    }\n");
    if let Some(b) = e.backing {
        let ty = match b {
            Backing::Int => "i64",
            Backing::Str => "php_rt::Str",
        };
        let _ = writeln!(
            s,
            "\n    /// `->value`.\n    pub fn value(&self) -> {ty} {{\n        match self {{"
        );
        for (name, v) in &e.cases {
            let lit = match v {
                Some(ScalarLit::Int(i)) => i.to_string(),
                Some(ScalarLit::Str(t)) => {
                    format!("php_rt::Str::from({})", names::string_literal(t))
                }
                _ => "Default::default()".to_owned(),
            };
            let _ = writeln!(s, "            Self::{} => {lit},", names::type_name(name));
        }
        s.push_str("        }\n    }\n");
        let _ = writeln!(
            s,
            "\n    /// `::tryFrom($value)`.\n    pub fn try_from_value(v: &php_rt::Value) -> Option<Self> {{\n        Self::cases().into_iter().find(|c| php_rt::loose_eq(&php_rt::Value::from(c.value()), v) && php_rt::Value::from(c.value()).type_name() == v.type_name())\n    }}\n\n    /// `::from($value)`.\n    pub fn from_value(v: &php_rt::Value) -> php_rt::Result<Self> {{\n        Self::try_from_value(v).ok_or_else(|| php_rt::Throwable::value_error(format!(\"{{:?}} is not a valid backing value for enum {}\", v)))\n    }}",
            c.fqn.replace('\\', "\\\\")
        );
    }
    for m in &e.methods {
        s.push('\n');
        s.push_str(&method_code(item, m, ctx));
    }
    s.push_str("}\n");
    let _ = writeln!(
        s,
        "\nimpl php_rt::PhpObject for {r} {{\n    fn class_name(&self) -> &'static str {{\n        {fqn}\n    }}\n    fn public_props(&self) -> php_rt::Array {{\n        let mut a = php_rt::Array::new();\n        a.insert(php_rt::Key::Str(php_rt::Str::from(\"name\")), php_rt::Value::from(self.case_name()));\n{value}        a\n    }}\n    fn as_any(&self) -> &dyn std::any::Any {{\n        self\n    }}\n    fn clone_value(&self) -> php_rt::Value {{\n        php_rt::Value::object(*self)\n    }}\n    fn enum_case(&self) -> Option<&'static str> {{\n        Some(self.case_name())\n    }}\n}}",
        r = c.name,
        fqn = names::string_literal(&c.fqn),
        value = if e.backing.is_some() {
            "        a.insert(php_rt::Key::Str(php_rt::Str::from(\"value\")), php_rt::Value::from(self.value()));\n"
        } else {
            ""
        }
    );
}

fn struct_code(s: &mut String, item: &ClassItem, st: &StructItem, ctx: Ctx<'_>) {
    let c = &item.class;
    doc_lines(s, item.doc.as_deref(), "");
    let _ = writeln!(s, "/// PHP: `{}`.", c.fqn);
    // Deriving PartialEq on a boxed trait object can move the right operand
    // out of a borrowed struct. Compare those structs through references.
    let explicit_eq = st.fields.iter().any(|f| {
        let ty = match &f.ty {
            Ty::Opt(inner) => &**inner,
            other => other,
        };
        matches!(ty, Ty::Obj(k) if k.kind == ClassKind::Interface)
    });
    if explicit_eq {
        s.push_str("#[derive(Clone, Debug)]\n");
    } else {
        s.push_str("#[derive(Clone, Debug, PartialEq)]\n");
    }
    if st.fields.is_empty() {
        let _ = writeln!(s, "pub struct {};", c.name);
    } else {
        let _ = writeln!(s, "pub struct {} {{", c.name);
        for f in &st.fields {
            let vis = if f.public { "pub " } else { "" };
            let _ = writeln!(s, "    {vis}{}: {},", f.member.name, rust_ty(&f.ty));
        }
        s.push_str("}\n");
    }
    if explicit_eq {
        let comparisons = st
            .fields
            .iter()
            .map(|f| {
                let name = &f.member.name;
                format!("std::cmp::PartialEq::eq(&self.{name}, &other.{name})")
            })
            .collect::<Vec<_>>();
        let _ = writeln!(
            s,
            "\nimpl PartialEq for {} {{\n    fn eq(&self, other: &Self) -> bool {{\n        {}\n    }}\n}}",
            c.name,
            comparisons.join("\n            && ")
        );
    }
    let _ = writeln!(s, "\nimpl {} {{", c.name);
    // Constants.
    for k in &st.consts {
        let vis = if k.public { "pub " } else { "pub(crate) " };
        let name = &k.name;
        match &k.value {
            ConstValue::Scalar { lit, neg } => {
                let neg = if *neg { "-" } else { "" };
                let (ty, v) = match lit {
                    ScalarLit::Int(i) => ("i64", format!("{neg}{i}")),
                    ScalarLit::Float(f) => ("f64", format!("{neg}{}", float_lit(*f))),
                    ScalarLit::Bool(b) => ("bool", b.to_string()),
                    ScalarLit::Str(t) => ("&str", names::string_literal(t)),
                };
                let _ = writeln!(s, "    {vis}const {name}: {ty} = {v};");
            }
            ConstValue::Array(e) => {
                let f = format!("const_{}", names::snake(name));
                let code = expr(e, ctx);
                let _ = writeln!(
                    s,
                    "    /// PHP: `const {name}`.\n    {vis}fn {f}() -> php_rt::Result<php_rt::Value> {{\n        Ok({code})\n    }}"
                );
            }
        }
    }
    s.push_str(&ctor_code(item, &st.ctor, ctx));
    for m in &st.methods {
        s.push('\n');
        s.push_str(&method_code(item, m, ctx));
    }
    s.push_str("}\n");
    // Interfaces.
    for i in &st.impls {
        let _ = writeln!(s, "\nimpl {} for {} {{", i.iface.name, c.name);
        for m in &i.methods {
            let args: Vec<String> = std::iter::once("self".to_owned())
                .chain(m.args.iter().map(|a| names::ident(a.as_str())))
                .collect();
            let _ = writeln!(
                s,
                "    {} {{\n        {}::{}({})\n    }}",
                sig_code(&m.iface_method.name, &m.sig),
                c.name,
                m.method.name,
                args.join(", ")
            );
        }
        s.push_str("}\n");
    }
    // The untyped view of the object.
    let mut props = String::new();
    for f in st.fields.iter().filter(|f| f.public) {
        let _ = writeln!(
            props,
            "        a.insert(php_rt::Key::Str(php_rt::Str::from({})), {});",
            names::string_literal(&f.member.php),
            to_value_code(&format!("self.{}", f.member.name), &f.ty, true)
        );
    }
    let a_decl = if props.is_empty() {
        "let a = php_rt::Array::new();"
    } else {
        "let mut a = php_rt::Array::new();"
    };
    let _ = writeln!(
        s,
        "\nimpl php_rt::PhpObject for {r} {{\n    fn class_name(&self) -> &'static str {{\n        {fqn}\n    }}\n    fn public_props(&self) -> php_rt::Array {{\n        {a_decl}\n{props}        a\n    }}\n    fn as_any(&self) -> &dyn std::any::Any {{\n        self\n    }}\n    fn clone_value(&self) -> php_rt::Value {{\n        php_rt::Value::object(self.clone())\n    }}\n}}",
        r = c.name,
        fqn = names::string_literal(&c.fqn),
    );
}

/// `let _ = a;` or `let _ = (a, b);` for the parameters of a body that doesn't use them.
fn unused_params(s: &mut String, sig: &Signature) {
    let names: Vec<String> = sig.params.iter().map(|p| names::ident(&p.var)).collect();
    match names.as_slice() {
        [] => {}
        [one] => {
            let _ = writeln!(s, "        let _ = {one};");
        }
        many => {
            let _ = writeln!(s, "        let _ = ({});", many.join(", "));
        }
    }
}

fn ctor_code(item: &ClassItem, ctor: &Constructor, ctx: Ctx<'_>) -> String {
    let c = &item.class;
    let ctx = Ctx { ctor: true, ..ctx };
    let mut s = String::new();
    let _ = writeln!(
        s,
        "    /// PHP: `new {}(...)`{}.",
        names::basename(&c.fqn),
        ctor.decl_line
            .map(|l| format!(" ({}:{l})", item.file))
            .unwrap_or_default()
    );
    if ctor.hoisted {
        s.push_str("    #[allow(unused_assignments)]\n");
    }
    let sig = format!(
        "fn new({}) -> php_rt::Result<Self>",
        params_code(&ctor.sig, matches!(ctor.body, CtorBody::Translated { .. }))
    );
    let _ = writeln!(s, "    pub {sig} {{");
    match &ctor.body {
        CtorBody::NotTranslated { gaps } => {
            gap_comment(&mut s, gaps);
            unused_params(&mut s, &ctor.sig);
            s.push_str(&not_translated_body(&format!("{}::__construct", c.fqn)));
            s.push_str("    }\n");
        }
        CtorBody::Translated {
            fields,
            this_mut,
            block: b,
        } => {
            let body = block(b, 2, ctx);
            let init = if fields.is_empty() {
                "Self".to_owned()
            } else {
                let inits: Vec<String> = fields
                    .iter()
                    .map(|(f, init)| format!("{}: {}", f.name, field_init(init, ctx)))
                    .collect();
                format!("Self {{ {} }}", inits.join(", "))
            };
            if body.trim().is_empty() {
                let _ = writeln!(s, "        Ok({init})\n    }}");
            } else {
                let m = if *this_mut { "mut " } else { "" };
                let _ = writeln!(
                    s,
                    "        let {m}this = {init};\n{body}        Ok(this)\n    }}"
                );
            }
        }
    }
    s
}

/// A field's initial value in a constructor.
fn field_init(init: &FieldInit, ctx: Ctx<'_>) -> String {
    match init {
        // A parameter stored into a field: objects passed by reference are copied.
        FieldInit::Param { var, ty } => {
            let name = names::ident(var);
            match ty {
                Ty::Obj(c) if c.kind == ClassKind::Interface => {
                    format!("{}(&*{name})", iface_fn_in("box", c, ctx))
                }
                Ty::Obj(c) if c.kind != ClassKind::Enum => format!("{name}.clone()"),
                Ty::Opt(inner) if matches!(&**inner, Ty::Obj(c) if c.kind != ClassKind::Enum) => {
                    if let Ty::Obj(c) = &**inner
                        && c.kind == ClassKind::Interface
                    {
                        format!("{name}.as_deref().map({})", iface_fn_in("box", c, ctx))
                    } else {
                        format!("{name}.as_deref().cloned()")
                    }
                }
                _ => name,
            }
        }
        FieldInit::Expr(e) => expr(e, ctx),
        FieldInit::Zero(t) => zero(t),
        FieldInit::Null => "php_rt::Value::Null".to_owned(),
        FieldInit::NoneOpt => "None".to_owned(),
        FieldInit::Default => "Default::default()".to_owned(),
    }
}

fn method_code(item: &ClassItem, m: &Method, ctx: Ctx<'_>) -> String {
    let c = &item.class;
    let is_static = m.sig.receiver == Receiver::Static;
    let mut s = String::new();
    doc_lines(&mut s, m.doc.as_deref(), "    ");
    let _ = writeln!(
        s,
        "    /// PHP: `{}{}()` ({}:{}).",
        if is_static { "::" } else { "->" },
        m.member.php,
        m.file,
        m.line
    );
    // A private or protected PHP method is `pub(crate)`: the app's functions translated by the
    // handler rules (`src/app_code.rs`, another module) call it for the same PHP class.
    let vis = if m.public { "pub " } else { "pub(crate) " };
    let sig = sig_code(&m.member.name, &m.sig);
    match &m.body {
        // PHP never calls it here: the class is abstract (it can't be instantiated), and each
        // concrete subclass has the method of its own.
        MethodBody::Abstract => {
            let mut unused = String::new();
            if !is_static {
                unused.push_str("        let _ = self;\n");
            }
            for p in &m.sig.params {
                let _ = writeln!(unused, "        let _ = &{};", names::ident(&p.var));
            }
            let _ = writeln!(
                s,
                "    /// PHP: abstract.\n    {vis}{sig} {{\n{unused}        Err(php_rt::Throwable::new(\"Error\", {}))\n    }}",
                names::string_literal(&format!(
                    "Cannot call abstract method {}::{}()",
                    c.fqn, m.member.php
                ))
            );
        }
        MethodBody::Translated {
            hoisted,
            unused,
            block: b,
        } => {
            if *hoisted {
                s.push_str("    #[allow(unused_assignments)]\n");
            }
            let mut lets = String::new();
            for p in unused {
                let _ = writeln!(lets, "        let _ = &{};", names::ident(p));
            }
            let mut_sig = format!(
                "fn {}({}) -> php_rt::Result<{}>",
                m.member.name,
                params_code(&m.sig, true),
                rust_ty(&m.sig.ret)
            );
            let body = block(b, 2, ctx);
            let _ = writeln!(s, "    {vis}{mut_sig} {{\n{lets}{body}    }}");
        }
        MethodBody::NotTranslated { gaps } => {
            let _ = writeln!(s, "    {vis}{sig} {{");
            gap_comment(&mut s, gaps);
            if !is_static {
                s.push_str("        let _ = self;\n");
            }
            unused_params(&mut s, &m.sig);
            s.push_str(&not_translated_body(&format!(
                "{}::{}",
                c.fqn, m.member.php
            )));
            s.push_str("    }\n");
        }
    }
    s
}

/// `C::cognate_booted()`: a new object, then the providers' calls on it, in PHP's order.
fn booted_code(b: &Booted, ctx: Ctx<'_>) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "\nimpl {} {{", b.class.name);
    let _ = writeln!(
        s,
        "    /// PHP: the `{}` container singleton as the app's service providers leave it: a new object,\n    /// then each provider's calls on it, every `register()` first, then every `boot()`, in the\n    /// order the PHP app registered the providers (php-facts' `laravel.providers`).",
        b.class.fqn
    );
    if !b.docs.is_empty() {
        s.push_str("    ///\n");
        for (provider, file, line, method) in &b.docs {
            let _ = writeln!(
                s,
                "    /// - `{provider}` ({file}:{line}): `->{method}(..)`"
            );
        }
    }
    let _ = writeln!(
        s,
        "    #[allow(dead_code)]\n    pub fn cognate_booted() -> php_rt::Result<Self> {{"
    );
    let m = if b.calls.is_empty() { "" } else { "mut " };
    let _ = writeln!(s, "        let {m}cognate_booted = {};", expr(&b.new, ctx));
    for call in &b.calls {
        let _ = writeln!(s, "        {};", expr(call, ctx));
    }
    s.push_str("        Ok(cognate_booted)\n    }\n}\n");
    s
}

// ---------------------------------------------------------------------------------------------
// The API the equivalence driver calls
// ---------------------------------------------------------------------------------------------

/// The equivalence driver's arms (`services::Api`) of the modules: constructors, static calls,
/// method calls, each in module, class and method order.
pub fn api_arms(modules: &[ServiceModule]) -> (String, String, String) {
    let (mut construct, mut statics, mut calls) = (String::new(), String::new(), String::new());
    for m in modules {
        let ctx = Ctx {
            module: Some(m.module.as_str()),
            ctor: false,
        };
        for item in &m.items {
            let methods = match &item.body {
                ClassBody::Struct(st) => {
                    construct.push_str(&api_construct(item, st.api_construct.as_deref(), ctx));
                    &st.methods
                }
                ClassBody::Enum(e) => &e.methods,
                ClassBody::Trait(_) => continue,
            };
            for method in methods {
                let Some(api) = &method.api else { continue };
                let arm = api_call(item, method, api.as_deref(), ctx);
                if method.sig.receiver == Receiver::Static {
                    statics.push_str(&arm);
                } else {
                    calls.push_str(&arm);
                }
            }
        }
    }
    (construct, statics, calls)
}

/// The driver's arguments: `(prelude, call arguments, write-back)`.
fn api_args(params: &[ApiParam], strict: bool, ctx: Ctx<'_>) -> (String, Vec<String>, String) {
    let mut pre = String::new();
    let mut args = Vec::new();
    let mut back = String::new();
    for p in params {
        let i = p.index;
        let get = format!("args.get({i}).cloned()");
        let value = match &p.default {
            Some(d) => format!("match {get} {{ Some(v) => v, None => {} }}", expr(d, ctx)),
            None => format!(
                "{get}.ok_or_else(|| php_rt::Throwable::new(\"ArgumentCountError\", \"Too few arguments\"))?"
            ),
        };
        let a = format!("a{i}");
        match &p.ty {
            Ty::Obj(k) if k.kind == ClassKind::Interface => {
                let _ = writeln!(
                    pre,
                    "                let {}{a} = crate::services::{}::dyn_{}(&{value})?;",
                    if k.mutable { "mut " } else { "" },
                    k.module,
                    names::snake(&k.name)
                );
                if k.mutable {
                    args.push(format!("&mut *{a}"));
                    let _ = writeln!(
                        back,
                        "                if let Some(slot) = args.get_mut({i}) {{ *slot = {a}.clone_value(); }}"
                    );
                } else {
                    args.push(format!("&*{a}"));
                }
            }
            Ty::Obj(k) if k.kind == ClassKind::Enum => {
                let _ = writeln!(
                    pre,
                    "                let {a} = php_rt::expect_obj::<{}>(&{value})?;",
                    k.name
                );
                args.push(a);
            }
            Ty::Obj(k) => {
                let _ = writeln!(
                    pre,
                    "                let {}{a} = php_rt::expect_obj::<{}>(&{value})?;",
                    if k.mutable { "mut " } else { "" },
                    k.name
                );
                if k.mutable {
                    args.push(format!("&mut {a}"));
                    let _ = writeln!(
                        back,
                        "                if let Some(slot) = args.get_mut({i}) {{ *slot = php_rt::Value::object({a}); }}"
                    );
                } else {
                    args.push(format!("&{a}"));
                }
            }
            other => {
                let conv = from_value_code(&value, other, strict, ctx);
                let _ = writeln!(pre, "                let {a} = {conv};");
                args.push(a);
            }
        }
    }
    (pre, args, back)
}

fn api_construct(item: &ClassItem, params: Option<&[ApiParam]>, ctx: Ctx<'_>) -> String {
    let c = &item.class;
    let key = names::string_literal(&c.fqn);
    match params {
        Some(params) => {
            let (pre, args, back) = api_args(params, item.strict, ctx);
            format!(
                "            {key} => {{\n{pre}                let r = crate::services::{}::{}::new({})?;\n{back}                Ok(php_rt::Value::object(r))\n            }}\n",
                c.module,
                c.name,
                args.join(", ")
            )
        }
        None => format!(
            "            {key} => Err(php_rt::Throwable::not_translated(\"the driver's call of {}::__construct\")),\n",
            c.fqn.replace('\\', "\\\\")
        ),
    }
}

fn api_call(item: &ClassItem, m: &Method, params: Option<&[ApiParam]>, ctx: Ctx<'_>) -> String {
    let c = &item.class;
    let key = format!(
        "({}, {})",
        names::string_literal(&c.fqn),
        names::string_literal(&m.member.php.to_ascii_lowercase())
    );
    let Some(params) = params else {
        return format!(
            "            {key} => Err(php_rt::Throwable::not_translated(\"the driver's call of {}::{}\")),\n",
            c.fqn.replace('\\', "\\\\"),
            m.member.php
        );
    };
    let (pre, args, back) = api_args(params, item.strict, ctx);
    let void = matches!(m.sig.ret, Ty::Void);
    let bind = if void { "" } else { "let r = " };
    let ret = if void {
        "php_rt::Value::Null".to_owned()
    } else {
        to_value_code("r", &m.sig.ret, false)
    };
    if m.sig.receiver == Receiver::Static {
        format!(
            "            {key} => {{\n{pre}                {bind}crate::services::{}::{}::{}({})?;\n{back}                Ok({ret})\n            }}\n",
            c.module,
            c.name,
            m.member.name,
            args.join(", ")
        )
    } else {
        let mutable = m.sig.receiver == Receiver::Mut;
        format!(
            "            {key} => {{\n                let {}this = php_rt::expect_obj::<crate::services::{}::{}>(object)?;\n{pre}                {bind}this.{}({})?;\n{back}{}                Ok({ret})\n            }}\n",
            if mutable { "mut " } else { "" },
            c.module,
            c.name,
            m.member.name,
            args.join(", "),
            if mutable {
                "                *object = php_rt::Value::object(this);\n"
            } else {
                ""
            }
        )
    }
}

// ---------------------------------------------------------------------------------------------
// Islands and the catalog
// ---------------------------------------------------------------------------------------------

/// An island's value (an expression a handler hands the services rules): every class by its
/// path.
pub fn island_value(e: &Expr) -> String {
    expr(
        e,
        Ctx {
            module: None,
            ctor: false,
        },
    )
}

/// An island's statements (run by a closure inside a handler), one level in.
pub fn island_block(b: &Block) -> String {
    block(
        b,
        1,
        Ctx {
            module: None,
            ctor: false,
        },
    )
}

/// A parameter's PHP default, passed where a body's call leaves the argument out.
pub fn default_lit(d: &DefaultLit) -> String {
    match d {
        DefaultLit::Int(i) => i.to_string(),
        DefaultLit::Float(f) => float_lit(*f),
        DefaultLit::Bool(b) => b.to_string(),
        DefaultLit::Null => "None".to_owned(),
        DefaultLit::Str(s) => format!("php_rt::Str::from({})", names::string_literal(s)),
        DefaultLit::EmptyArray => "php_rt::Value::empty_array()".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::php_ir::Member;

    #[test]
    fn a_static_call_finishes_before_the_outer_mutable_borrow() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir(root.join("app")).unwrap();
        std::fs::write(
            root.join("app/Counter.php"),
            r"<?php
            namespace App;
            final class Step {
                public function __construct(public int $n) {}
            }
            final class Counter {
                private int $n = 0;
                public function bump(): int { $this->n++; return $this->n; }
                public static function get(Counter $obj, int $other): mixed {
                    return $obj->n + $other;
                }
                public static function take(Counter $obj, mixed $value): mixed {
                    $obj->bump();
                    return $value;
                }
                public static function sample(Counter $obj, int $other): mixed {
                    return self::take($obj, self::get($obj, $other));
                }
                public static function advance(Counter $obj, Step $step): mixed {
                    return $obj->bump() + $step->n;
                }
                public static function combine(Counter $obj, mixed $v, Step $step): mixed {
                    return [$v, $obj->bump(), $step->n];
                }
                public static function middle(Counter $obj, Step $step): mixed {
                    return self::combine($obj, self::advance($obj, $step), $step);
                }
                public static function pair(Counter $a, mixed $v, Counter $b): mixed {
                    return [$a->bump(), $v, $b->bump()];
                }
                public static function alias(Counter $obj, Step $step): mixed {
                    return self::pair($obj, self::advance($obj, $step), $obj);
                }
            }
            ",
        )
        .unwrap();
        let path = root.join("php-facts.json");
        std::fs::write(
            &path,
            r#"{"schema":"cognate.php-facts/1","laravel":{"routes":[],"models":[]}}"#,
        )
        .unwrap();
        let facts = crate::facts::Facts::load(root, &path, None).unwrap();
        let output = crate::services::analyze(&facts, &std::collections::BTreeSet::new());
        let counter = &output.catalog.classes[r"App\Counter"];
        assert!(counter.mutable);
        assert!(!counter.methods["alias"].translated);
        for name in ["get", "take", "sample", "advance", "combine", "middle"] {
            assert!(counter.methods[name].translated, "{name}");
        }
        assert!(matches!(counter.methods["get"].ret, Ty::Value));
        let code = output.modules.iter().map(module_code).collect::<String>();
        let body = code
            .split_once("fn sample(")
            .unwrap()
            .1
            .split("\n    }")
            .next()
            .unwrap();
        // The inner call returns an owned value. Its borrow ends before take borrows obj.
        let get = body.find("::get(&mut *obj, other)?").unwrap();
        let take = body.find("::take(&mut *obj, ").unwrap();
        assert!(get < take && body[get..take].contains(';'), "{body}");
        let middle = code.split_once("fn middle(").unwrap().1;
        let advance = middle.find("::advance(&mut *obj, step)?").unwrap();
        let combine = middle.find("::combine(&mut *obj, ").unwrap();
        assert!(advance < combine && middle[advance..combine].contains(';'));
    }

    const CTX: Ctx<'static> = Ctx {
        module: None,
        ctor: false,
    };

    fn int(i: i64) -> Expr {
        Expr {
            kind: ExprKind::Int(i),
            ty: Ty::Int,
        }
    }

    #[test]
    #[should_panic(expected = "a typing pass's value reached the printer")]
    fn a_typing_pass_value_is_never_printed() {
        let hole = Expr {
            kind: ExprKind::Hole,
            ty: Ty::Value,
        };
        let _ = expr(&hole, CTX);
    }

    #[test]
    fn a_runtime_call_propagates_what_its_function_throws() {
        let call = |f: RtFn, n: i64| Expr {
            kind: ExprKind::Rt {
                f,
                args: (0..n).map(|i| Some(int(i))).collect(),
            },
            ty: Ty::Int,
        };
        assert!(RtFn::IntAdd.throws() && !RtFn::Dechex.throws());
        assert_eq!(
            expr(&call(RtFn::IntAdd, 2), CTX),
            "php_rt::int_add(0_i64, 1_i64)?"
        );
        assert_eq!(expr(&call(RtFn::Dechex, 1), CTX), "php_rt::dechex(0_i64)");
    }

    fn class(kind: ClassKind, name: &str) -> ClassRef {
        ClassRef {
            fqn: format!("App\\Shapes\\{name}"),
            kind,
            module: "shapes".to_owned(),
            name: name.to_owned(),
            mutable: false,
        }
    }

    fn var(name: &str, ty: Ty) -> Expr {
        Expr {
            kind: ExprKind::Var(name.to_owned()),
            ty,
        }
    }

    const MODULE: Ctx<'static> = Ctx {
        module: Some("shapes"),
        ctor: false,
    };

    #[test]
    fn an_island_names_the_services_classes_and_helpers_by_their_paths() {
        let iface = Ty::Obj(class(ClassKind::Interface, "Shape"));
        let square = Ty::Obj(class(ClassKind::Class, "Square"));
        let copy = Expr {
            kind: ExprKind::Owned(Box::new(var("s", iface.clone()))),
            ty: iface.clone(),
        };
        let checked = Expr {
            kind: ExprKind::FromValue {
                x: Box::new(var("v", Ty::Value)),
                strict: true,
            },
            ty: square.clone(),
        };
        assert_eq!(expr(&copy, MODULE), "box_shape(&*s)");
        assert_eq!(expr(&copy, CTX), "crate::services::shapes::box_shape(&*s)");
        assert_eq!(expr(&checked, MODULE), "php_rt::expect_obj::<Square>(&v)?");
        assert_eq!(
            expr(&checked, CTX),
            "php_rt::expect_obj::<crate::services::shapes::Square>(&v)?"
        );
        // A parameter's default, written for the callee's module, inside an island.
        let scoped = Expr {
            kind: ExprKind::Scoped {
                module: "shapes".to_owned(),
                x: Box::new(checked),
            },
            ty: square,
        };
        assert_eq!(
            expr(&scoped, CTX),
            "php_rt::expect_obj::<crate::services::shapes::Square>(&v)?"
        );
        let island = Block {
            hoisted: vec![("s".to_owned(), Ty::Opt(Box::new(iface)))],
            stmts: Vec::new(),
            fall_off: None,
        };
        assert_eq!(
            island_block(&island),
            "    #[allow(unused_assignments)]\n    let mut s: Option<Box<dyn crate::services::shapes::Shape>> = None;\n"
        );
    }

    #[test]
    fn folding_a_test_keeps_the_initializer_and_its_lifetime() {
        let body = Block {
            hoisted: Vec::new(),
            stmts: vec![
                Stmt::Let {
                    var: "first".into(),
                    mutable: false,
                    value: int(1),
                },
                Stmt::Let {
                    var: "second".into(),
                    mutable: false,
                    value: int(2),
                },
                Stmt::Return(Some(var("first", Ty::Int))),
            ],
            fall_off: None,
        };
        let output = block(
            &body,
            0,
            Ctx {
                module: Some("services"),
                ctor: false,
            },
        );
        assert!(output.contains("let second = "));
        assert!(output.contains("let _ = &second;"));
        assert!(!output.contains("let _ = &first;"));
        let callback = Closure {
            param: "value".into(),
            param_ty: Ty::Value,
            strict: true,
            body: var("captured", Ty::Value),
        };
        assert!(closure_code(&callback, CTX).starts_with("|_: php_rt::Value|"));
    }

    #[test]
    fn an_elvis_evaluates_its_left_side_once() {
        let next = Expr {
            kind: ExprKind::MethodCall {
                object: Box::new(Expr {
                    kind: ExprKind::This,
                    ty: Ty::Obj(class(ClassKind::Class, "Counter")),
                }),
                method: Member {
                    php: "next".to_owned(),
                    name: "next".to_owned(),
                },
                args: Vec::new(),
            },
            ty: Ty::Int,
        };
        let held = || Expr {
            kind: ExprKind::Bound,
            ty: Ty::Int,
        };
        let elvis = Expr {
            kind: ExprKind::Elvis {
                value: Box::new(next),
                cond: Box::new(Expr {
                    kind: ExprKind::Truthy(Box::new(held())),
                    ty: Ty::Bool,
                }),
                then: Box::new(Expr {
                    kind: ExprKind::Owned(Box::new(held())),
                    ty: Ty::Int,
                }),
                otherwise: Box::new(int(7)),
            },
            ty: Ty::Int,
        };
        assert_eq!(
            expr(&elvis, MODULE),
            "({ let __elvis = self.next()?; if (__elvis != 0) { __elvis } else { 7_i64 } })"
        );
    }

    #[test]
    fn falling_off_a_declared_return_type_throws_php_s_type_error() {
        let body = |fall_off| Block {
            hoisted: Vec::new(),
            stmts: Vec::new(),
            fall_off: Some(fall_off),
        };
        assert_eq!(
            block(
                &body(FallOff::TypeError(
                    "App\\Shapes\\Square::side(): Return value must be of type int, none returned"
                        .to_owned()
                )),
                2,
                MODULE
            ),
            "        Err(php_rt::Throwable::type_error(\"App\\\\Shapes\\\\Square::side(): Return value must be of type int, none returned\"))\n"
        );
        assert_eq!(
            block(&body(FallOff::Null(Ty::Value)), 2, MODULE),
            "        Ok(php_rt::Value::Null)\n"
        );
        assert_eq!(
            block(&body(FallOff::Nothing), 2, MODULE),
            "        Ok(())\n"
        );
    }

    #[test]
    fn an_element_write_reads_first_only_when_it_reads_the_array_it_writes() {
        let write = |value: &str| Stmt::SetPath {
            place: Place::Var("out".to_owned()),
            keys: vec![Some(Expr {
                kind: ExprKind::Str("k".to_owned()),
                ty: Ty::Str,
            })],
            value: var(value, Ty::Value),
        };
        // `$outer` isn't `$out`, though its name starts with it.
        assert_eq!(
            stmts(&[write("outer")], 2, MODULE),
            "        php_rt::set_path(&mut out, &[Some(php_rt::Str::from(\"k\"))], outer)?;\n"
        );
        assert_eq!(
            stmts(&[write("out")], 2, MODULE),
            "        {\n            let cognate_keys = [Some(php_rt::Str::from(\"k\"))];\n            let cognate_value = out;\n            php_rt::set_path(&mut out, &cognate_keys, cognate_value)?;\n        }\n"
        );
    }
}
