//! The Go printer of Cognate's services tree (`cognate_gen::php_ir`) over `app/phprt`, PHP's
//! value semantics (`templates/laravel-go/phprt/`): the application services' modules
//! (`services/<namespace>.go`, one Go package `services`).
//!
//! Go has no expression blocks and no `?`, which Cognate's Rust printer composes inside
//! expressions. A PHP throwable is therefore a panic carrying `*php.Exception`, raised where
//! PHP can throw (a runtime function whose `RtFn::throws()` is true, an app method, `throw`),
//! and recovered only where the generated code enters the services (`phprt.Catch`); each node
//! prints as one Go expression, a block-valued one (`?:`, `match`, `??`, `?->`) as a function
//! literal called in place, so PHP's evaluation order and laziness hold.
//!
//! A construct this printer doesn't render makes its method (or constructor) fail closed: the
//! body raises `Cognate\NotTranslated`, and the unit gets a gap naming it.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use cognate_gen::ir::ServiceModule;
use cognate_gen::php_ir::{
    self, ArithOp, Backing, BitOp, Block, Booted, ClassBody, ClassItem, ClassKind, ClassRef,
    Closure, CmpOp, ConstKind, ConstValue, Constructor, CtorBody, DefaultLit, EnumItem, Expr,
    ExprKind, FallOff, FieldInit, FloatFn, ListTarget, LogicOp, LoopVar, Match, Member, Method,
    MethodBody, OptBase, OptRead, PhpConst, Place, Receiver, RtFn, ScalarLit, Signature, Stmt,
    StructItem, Throw, TraitItem, Ty,
};

use crate::golang::{self, local, pascal, quote};

/// A construct the printer doesn't render: the method fails closed.
pub(super) type R<T> = Result<T, String>;

fn no<T>(what: impl Into<String>) -> R<T> {
    Err(what.into())
}

/// A rendered module: its Go file and, per method that fails closed, why.
pub(super) struct Module {
    pub code: String,
    /// `(PHP class, member or "__construct", construct)`.
    pub gaps: Vec<(String, String, String)>,
    /// `(PHP class, member)` of each member written as a stub or left out, named as
    /// `php_ir::member_key` names it (a method, the constructor, the providers' singleton): its
    /// translated counts don't run.
    pub stubbed: BTreeSet<(String, String)>,
}

// ---------------------------------------------------------------------------------------------
// Names and types
// ---------------------------------------------------------------------------------------------

/// A variable (its PHP name, or a name the translation binds).
pub(super) fn var(name: &str) -> String {
    local(&golang::snake(name))
}

/// A property's Go field: `F_` and the analysis's identifier (never a method's name).
fn field(m: &Member) -> String {
    format!("F_{}", m.name)
}

/// A method's Go name.
fn method(m: &Member) -> String {
    pascal(&m.name)
}

/// An interface method's Go name: `I_` and the identifier (each implementing class gets a
/// method of that name that calls its own).
fn iface_method(m: &Member) -> String {
    format!("I_{}", m.name)
}

/// A static method or a class-level function: `Class_Method`.
fn static_fn(c: &ClassRef, name: &str) -> String {
    format!("{}_{}", c.name, pascal(name))
}

/// An enum case's constant.
fn case_const(c: &ClassRef, case: &str) -> String {
    format!("{}_{}", c.name, pascal(case))
}

/// The Go type of a value of type `t`: objects as pointers (an interface as itself, an enum's
/// case as a value), `?T` as a pointer.
pub(super) fn go_ty(t: &Ty) -> R<String> {
    go_ty_in(t, "")
}

/// `go_ty` with the services' names prefixed by `pkg`.
pub(super) fn go_ty_in(t: &Ty, pkg: &str) -> R<String> {
    Ok(match t {
        Ty::Int => "int64".to_owned(),
        Ty::Float => "float64".to_owned(),
        Ty::Str => "string".to_owned(),
        Ty::Bool => "bool".to_owned(),
        Ty::Value | Ty::Null => "phprt.Value".to_owned(),
        Ty::Void | Ty::Never => return no("a value of no type"),
        Ty::Obj(c) => match c.kind {
            ClassKind::Interface | ClassKind::Enum => format!("{pkg}{}", c.name),
            ClassKind::Class => format!("*{pkg}{}", c.name),
            ClassKind::Unknown => "phprt.Value".to_owned(),
        },
        Ty::Opt(inner) => match &**inner {
            Ty::Obj(c) if matches!(c.kind, ClassKind::Interface | ClassKind::Class) => {
                go_ty_in(inner, pkg)?
            }
            Ty::Value | Ty::Null => "phprt.Value".to_owned(),
            other => format!("*{}", go_ty_in(other, pkg)?),
        },
    })
}

/// `code` in parentheses, unless they already enclose all of it (gofmt drops a doubled pair).
fn paren(code: String) -> String {
    let b = code.as_bytes();
    if b.first() == Some(&b'(') && b.last() == Some(&b')') {
        let mut depth = 0i32;
        let mut in_str = false;
        let mut escaped = false;
        let mut closes_early = false;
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
                        closes_early = true;
                    }
                }
                _ => {}
            }
        }
        if !closes_early {
            return code;
        }
    }
    format!("({code})")
}

/// `code` without the parentheses that enclose all of it (repeatedly).
fn unwrap_parens(mut code: String) -> String {
    // paren() leaves exactly the code one pair encloses as it is (`(a) && (b)` is not).
    while code.len() > 2 && paren(code.clone()) == code {
        code = code[1..code.len() - 1].to_owned();
    }
    code
}

/// The class of an object type or of a nullable one.
fn obj_of(t: &Ty) -> Option<&ClassRef> {
    match t {
        Ty::Obj(c) => Some(c),
        Ty::Opt(inner) => match &**inner {
            Ty::Obj(c) => Some(c),
            _ => None,
        },
        _ => None,
    }
}

/// Whether a value of type `t` is held as a pointer or an interface that is nil for null.
fn nil_is_none(t: &Ty) -> bool {
    match t {
        Ty::Opt(inner) => !matches!(&**inner, Ty::Value | Ty::Null),
        _ => false,
    }
}

/// The zero of a type (a variable declared before its first assignment).
fn zero(t: &Ty) -> R<String> {
    Ok(match t {
        Ty::Int => "int64(0)".to_owned(),
        Ty::Float => "float64(0)".to_owned(),
        Ty::Bool => "false".to_owned(),
        Ty::Str => "\"\"".to_owned(),
        Ty::Obj(c) if c.kind == ClassKind::Enum => format!("{}(0)", c.name),
        _ => "nil".to_owned(),
    })
}

fn float_lit(f: f64) -> String {
    if f.is_nan() {
        return "math.NaN()".to_owned();
    }
    if f.is_infinite() {
        return if f > 0.0 {
            "math.Inf(1)".to_owned()
        } else {
            "math.Inf(-1)".to_owned()
        };
    }
    format!("float64({f:?})")
}

// ---------------------------------------------------------------------------------------------
// The printer
// ---------------------------------------------------------------------------------------------

/// Prints trees; collects the imports the code needs.
pub(super) struct P {
    pub imports: BTreeSet<String>,
    /// Inside a constructor: `return;` returns the object being built.
    ctor: bool,
    tmp: usize,
    pub(super) depth: usize,
    /// The services package's prefix (`services.` in a handler's island, "" in the package).
    pkg: String,
    /// The variables holding the left sides of the `?:` being printed, innermost last
    /// (`ExprKind::Bound` reads the last).
    bound: Vec<String>,
    /// `(PHP class, method or "__construct")` of each member written as a stub or left out.
    stubbed: BTreeSet<(String, String)>,
}

impl P {
    pub(super) fn new() -> Self {
        let mut imports = BTreeSet::new();
        imports.insert("app/phprt".to_owned());
        Self {
            imports,
            ctor: false,
            tmp: 0,
            depth: 1,
            pkg: String::new(),
            bound: Vec::new(),
            stubbed: BTreeSet::new(),
        }
    }

    /// A printer for an island inside a handler (`package handlers`): the services' names
    /// qualified, its lines at `depth`.
    pub(super) fn island(depth: usize) -> Self {
        let mut p = Self::new();
        p.pkg = "services.".to_owned();
        p.depth = depth;
        p
    }

    /// A name of the services package, as this code names it.
    fn q(&mut self, name: &str) -> String {
        if !self.pkg.is_empty() {
            self.uses("app/services");
        }
        format!("{}{name}", self.pkg)
    }

    /// The Go type of `t` as this code names it.
    pub(super) fn t(&mut self, t: &Ty) -> R<String> {
        let go = go_ty_in(t, &self.pkg)?;
        if !self.pkg.is_empty() && go.contains(&self.pkg) {
            self.uses("app/services");
        }
        Ok(go)
    }

    fn sf(&mut self, c: &ClassRef, name: &str) -> String {
        let f = static_fn(c, name);
        self.q(&f)
    }

    fn cc(&mut self, c: &ClassRef, case: &str) -> String {
        let k = case_const(c, case);
        self.q(&k)
    }

    fn uses(&mut self, path: &str) {
        self.imports.insert(path.to_owned());
    }

    fn temp(&mut self, base: &str) -> String {
        self.tmp += 1;
        format!("cognate_go{base}{}", self.tmp)
    }

    fn ind(&self) -> String {
        "\t".repeat(self.depth)
    }

    // -- conversions

    /// `code` (of type `t`) as PHP's untyped value.
    fn value_of(&mut self, code: String, t: &Ty) -> String {
        match t {
            Ty::Void | Ty::Never => "nil".to_owned(),
            Ty::Opt(inner) if nil_is_none(t) && !matches!(&**inner, Ty::Obj(_)) => {
                format!("phprt.OptValue({code})")
            }
            Ty::Opt(inner) if matches!(&**inner, Ty::Obj(c) if c.kind == ClassKind::Enum) => {
                format!("phprt.OptValue({code})")
            }
            Ty::Opt(_) => format!("phprt.NilValue({code})"),
            _ => code,
        }
    }

    /// PHP's untyped value into a slot of type `t`.
    fn slot_of(&mut self, code: String, t: &Ty, strict: bool) -> R<String> {
        let f = |n: &str| {
            if strict {
                format!("phprt.Expect{n}")
            } else {
                format!("phprt.Coerce{n}")
            }
        };
        Ok(match t {
            Ty::Int => format!("{}({code})", f("Int")),
            Ty::Float => format!("{}({code})", f("Float")),
            Ty::Str => format!("{}({code})", f("Str")),
            Ty::Bool => format!("{}({code})", f("Bool")),
            Ty::Value | Ty::Null => code,
            Ty::Void | Ty::Never => return no("a value into a slot of no type"),
            Ty::Obj(c) if c.kind == ClassKind::Unknown => code,
            Ty::Obj(c) => format!("phprt.ExpectObj[{}]({code}, {})", self.t(t)?, quote(&c.fqn)),
            Ty::Opt(inner) => match &**inner {
                Ty::Value | Ty::Null => code,
                Ty::Obj(c) if c.kind != ClassKind::Enum && c.kind != ClassKind::Unknown => {
                    format!(
                        "phprt.ExpectNilable[{}]({code}, {})",
                        self.t(inner)?,
                        quote(&c.fqn)
                    )
                }
                _ => {
                    let conv = self.slot_of("cognate_goV".to_owned(), inner, strict)?;
                    let inner_go = self.t(inner)?;
                    let outer = self.ind();
                    let inner = "\t".repeat(self.depth + 1);
                    format!(
                        "phprt.ExpectOpt({code}, func(cognate_goV phprt.Value) {inner_go} {{\n{inner}return {conv}\n{outer}}})"
                    )
                }
            },
        })
    }

    /// A copy of the value `x` names (a place): an object is cloned, PHP's arrays and strings
    /// are values already (arrays are never changed in place).
    fn owned(&mut self, x: &Expr, code: String) -> String {
        if !x.is_place() {
            return code;
        }
        match obj_of(&x.ty) {
            Some(c) if c.kind == ClassKind::Class => format!("{code}.CognateGoClone()"),
            Some(c) if c.kind == ClassKind::Interface => {
                let name = self.q(&c.name);
                format!("phprt.CloneAs[{name}]({code})")
            }
            _ => code,
        }
    }

    /// PHP's bool conversion of `code` (of `x`).
    fn truthy(&mut self, x: &Expr, code: String) -> String {
        match &x.ty {
            Ty::Bool | Ty::Never => code,
            Ty::Int => format!("({code} != 0)"),
            Ty::Float => format!("phprt.ToBool({code})"),
            Ty::Str | Ty::Value => format!("phprt.ToBool({code})"),
            Ty::Null | Ty::Void => "false".to_owned(),
            Ty::Obj(_) => "true".to_owned(),
            Ty::Opt(inner) => match &**inner {
                Ty::Obj(c) if c.kind != ClassKind::Enum => format!("({code} != nil)"),
                _ => {
                    let v = self.value_of(code, &x.ty);
                    format!("phprt.ToBool({v})")
                }
            },
        }
    }

    /// PHP's string conversion of `code` (of `x`).
    fn str_code(&mut self, x: &Expr, code: String) -> R<String> {
        Ok(match &x.ty {
            Ty::Str | Ty::Never => code,
            Ty::Int => format!("phprt.IntToStr({code})"),
            Ty::Float => format!("phprt.FloatToStr({code})"),
            Ty::Bool => format!("phprt.BoolToStr({code})"),
            Ty::Null | Ty::Void => "\"\"".to_owned(),
            Ty::Value => format!("phprt.ToStr({code})"),
            Ty::Opt(_) => {
                let v = self.value_of(code, &x.ty);
                format!("phprt.ToStr({v})")
            }
            Ty::Obj(c) => return no(format!("an object as a string ({})", c.fqn)),
        })
    }

    // -- expressions

    fn exprs(&mut self, args: &[Expr]) -> R<Vec<String>> {
        args.iter().map(|a| self.expr(a)).collect()
    }

    /// An island's statements (a handler's), at this printer's depth.
    pub(super) fn island_block(&mut self, b: &Block) -> R<String> {
        self.block(b, &Ty::Void)
    }

    /// An expression.
    pub(super) fn expr(&mut self, e: &Expr) -> R<String> {
        Ok(match &e.kind {
            ExprKind::Str(s) => quote(s),
            ExprKind::Int(i) | ExprKind::RawInt(i) => format!("int64({i})"),
            ExprKind::Float(f) => {
                if !f.is_finite() {
                    self.uses("math");
                }
                float_lit(*f)
            }
            ExprKind::Bool(b) => b.to_string(),
            ExprKind::Null => "nil".to_owned(),
            ExprKind::Const(c) => {
                if !matches!(
                    c,
                    PhpConst::FloatEpsilon | PhpConst::MtRandMt19937 | PhpConst::MtRandPhp
                ) {
                    self.uses("math");
                }
                match c {
                    PhpConst::IntMax => "int64(math.MaxInt64)",
                    PhpConst::IntMin => "int64(math.MinInt64)",
                    PhpConst::FloatEpsilon => "float64(2.220446049250313e-16)",
                    PhpConst::FloatMax => "float64(math.MaxFloat64)",
                    PhpConst::Pi => "float64(math.Pi)",
                    PhpConst::MtRandMt19937 => "int64(0)",
                    PhpConst::MtRandPhp => "int64(1)",
                }
                .to_owned()
            }
            ExprKind::Var(n) => var(n),
            ExprKind::This => "this".to_owned(),
            ExprKind::Prop { object, field: f } => {
                format!("{}.{}", self.expr(object)?, field(f))
            }
            ExprKind::NonNull(x) => {
                let code = self.expr(x)?;
                match &e.ty {
                    Ty::Obj(c) if c.kind != ClassKind::Enum => code,
                    Ty::Value | Ty::Null => code,
                    _ => format!("(*{code})"),
                }
            }
            ExprKind::EnumCase { class, case } => self.cc(class, case),
            ExprKind::EnumValue(x) => format!("{}.Value()", self.expr(x)?),
            ExprKind::ClassConst { class, name, kind } => match kind {
                ConstKind::Str | ConstKind::Scalar => self.q(&format!("{}_{name}", class.name)),
                ConstKind::Array => format!("{}()", self.sf(class, &format!("const_{name}"))),
            },
            ExprKind::Owned(x) => {
                let code = self.expr(x)?;
                self.owned(x, code)
            }
            ExprKind::Cloned(x) => {
                let code = self.expr(x)?;
                match &x.ty {
                    Ty::Obj(c) if c.kind == ClassKind::Class => format!("{code}.CognateGoClone()"),
                    _ => code,
                }
            }
            ExprKind::Widen(x) => format!("float64({})", self.expr(x)?),
            ExprKind::SomeOf(x) => {
                let code = self.expr(x)?;
                match &x.ty {
                    Ty::Obj(c) if c.kind != ClassKind::Enum => code,
                    _ => format!("phprt.Some({code})"),
                }
            }
            ExprKind::Upcast(x) => {
                let code = self.expr(x)?;
                format!("{}({code})", self.t(&e.ty)?)
            }
            ExprKind::ToValue { x, .. } => {
                let code = self.expr(x)?;
                self.value_of(code, &x.ty)
            }
            ExprKind::FromValue { x, strict } => {
                let code = self.expr(x)?;
                self.slot_of(code, &e.ty, *strict)?
            }
            ExprKind::Truthy(x) => {
                let code = self.expr(x)?;
                self.truthy(x, code)
            }
            ExprKind::ToStr(x) => {
                let code = self.expr(x)?;
                self.str_code(x, code)?
            }
            ExprKind::Ref { x, .. } | ExprKind::DerefRef(x) => self.expr(x)?,
            ExprKind::OptRef(x) => match &x.ty {
                Ty::Null => "nil".to_owned(),
                _ => self.expr(x)?,
            },
            ExprKind::IntValue(x) => self.expr(x)?,
            ExprKind::Not(x) => format!("!{}", paren(self.expr(x)?)),
            ExprKind::Logic { op, a, b } => {
                let (a, b) = (self.expr(a)?, self.expr(b)?);
                match op {
                    LogicOp::And => format!("({a} && {b})"),
                    LogicOp::Or => format!("({a} || {b})"),
                    LogicOp::Xor => format!("({a} != {b})"),
                }
            }
            // As calls: gofmt drops the blanks of `+`, `*`, `&` .. inside some call arguments
            // and not others; a call prints the same everywhere.
            ExprKind::FloatArith { op, a, b } => {
                let f = match op {
                    ArithOp::Add => "FAdd",
                    ArithOp::Sub => "FSub",
                    ArithOp::Mul => "FMul",
                };
                format!("phprt.{f}({}, {})", self.expr(a)?, self.expr(b)?)
            }
            ExprKind::Cmp { op, a, b } => {
                let sym = match op {
                    CmpOp::Eq => "==",
                    CmpOp::Lt => "<",
                    CmpOp::Le => "<=",
                    CmpOp::Gt => ">",
                    CmpOp::Ge => ">=",
                };
                format!("({} {sym} {})", self.expr(a)?, self.expr(b)?)
            }
            ExprKind::Bit { op, a, b } => {
                let f = match op {
                    BitOp::And => "BitAnd",
                    BitOp::Or => "BitOr",
                    BitOp::Xor => "BitXor",
                };
                format!("phprt.{f}({}, {})", self.expr(a)?, self.expr(b)?)
            }
            ExprKind::FloatNeg(x) => format!("(-{})", self.expr(x)?),
            ExprKind::BitNot(x) => format!("(^{})", self.expr(x)?),
            ExprKind::IntFrom(x) => {
                let code = self.expr(x)?;
                if x.ty == Ty::Bool {
                    format!("phprt.BoolToInt({code})")
                } else {
                    format!("int64({code})")
                }
            }
            ExprKind::FloatMath { f, x } => {
                self.uses("math");
                let name = match f {
                    FloatFn::Abs => "Abs",
                    FloatFn::Floor => "Floor",
                    FloatFn::Ceil => "Ceil",
                };
                format!("math.{name}({})", self.expr(x)?)
            }
            ExprKind::IsNone(x) | ExprKind::ValueIsNull(x) => {
                format!("({} == nil)", self.expr(x)?)
            }
            ExprKind::IsInstance { value, class } => {
                let t = self.t(&Ty::Obj(class.clone()))?;
                format!("phprt.IsInstance[{t}]({})", self.expr(value)?)
            }
            ExprKind::Rt { f, args } => self.rt(*f, args)?,
            ExprKind::ArrayLit(items) => {
                let mut code = "phprt.NewArray()".to_owned();
                for (k, v) in items {
                    match k {
                        Some(k) => {
                            let k = self.expr(k)?;
                            let v = self.expr(v)?;
                            let _ = write!(code, ".Put({k}, {v})");
                        }
                        None => {
                            let v = self.expr(v)?;
                            let _ = write!(code, ".Push({v})");
                        }
                    }
                }
                code
            }
            ExprKind::Closure(c) => self.closure(c)?,
            ExprKind::New { class, args } => {
                let args = self.exprs(args)?;
                let f = self.q(&format!("New{}", class.name));
                format!("{f}({})", with_rt(&args))
            }
            ExprKind::StaticCall {
                class,
                method: m,
                args,
            } => {
                let args = self.exprs(args)?;
                format!("{}({})", self.sf(class, &m.name), with_rt(&args))
            }
            ExprKind::MethodCall {
                object,
                method: m,
                args,
            } => {
                let o = self.expr(object)?;
                let args = self.exprs(args)?;
                let name = match &object.ty {
                    Ty::Obj(c) if c.kind == ClassKind::Interface => iface_method(m),
                    _ => method(m),
                };
                format!("{o}.{name}({})", with_rt(&args))
            }
            ExprKind::NullsafeCall {
                object,
                method: m,
                args,
                ret,
            } => {
                let o = self.expr(object)?;
                let name = match &object.ty {
                    Ty::Opt(inner) if matches!(&**inner, Ty::Obj(c) if c.kind == ClassKind::Interface) => {
                        iface_method(m)
                    }
                    _ => method(m),
                };
                let wrap = match ret {
                    Ty::Void | Ty::Value | Ty::Null | Ty::Opt(_) => false,
                    Ty::Obj(c) => c.kind == ClassKind::Enum,
                    _ => true,
                };
                let go = if *ret == Ty::Void {
                    String::new()
                } else {
                    format!(" {}", self.t(&e.ty)?)
                };
                let outer = self.ind();
                self.depth += 1;
                let body = (|| -> R<String> {
                    let mut out = String::new();
                    self.line(&mut out, &format!("cognate_goO := {o}"));
                    if *ret == Ty::Void {
                        self.line(&mut out, "if cognate_goO != nil {");
                        self.depth += 1;
                        let args = self.exprs(args);
                        self.depth -= 1;
                        let args = args?;
                        self.depth += 1;
                        self.line(&mut out, &format!("cognate_goO.{name}({})", with_rt(&args)));
                        self.depth -= 1;
                        self.line(&mut out, "}");
                    } else {
                        self.line(&mut out, "if cognate_goO == nil {");
                        self.depth += 1;
                        self.line(&mut out, "return nil");
                        self.depth -= 1;
                        self.line(&mut out, "}");
                        let args = self.exprs(args)?;
                        let call = format!("cognate_goO.{name}({})", with_rt(&args));
                        if wrap {
                            self.line(&mut out, &format!("return phprt.Some({call})"));
                        } else {
                            self.line(&mut out, &format!("return {call}"));
                        }
                    }
                    Ok(out)
                })();
                self.depth -= 1;
                format!("func(){go} {{\n{}{outer}}}()", body?)
            }
            ExprKind::EnumFrom {
                class,
                value,
                try_from,
            } => {
                let v = self.expr(value)?;
                if *try_from {
                    format!("{}({v})", self.sf(class, "try_from"))
                } else {
                    format!("{}({v})", self.sf(class, "from"))
                }
            }
            ExprKind::Ternary {
                cond,
                then,
                otherwise,
            } => {
                let go = self.t(&e.ty)?;
                self.iife(&go, |p| {
                    let mut out = String::new();
                    let c = unwrap_parens(p.expr(cond)?);
                    p.line(&mut out, &format!("if {c} {{"));
                    p.depth += 1;
                    let a = p.branch(then);
                    p.depth -= 1;
                    out.push_str(&a?);
                    p.line(&mut out, "}");
                    out.push_str(&p.branch(otherwise)?);
                    Ok(out)
                })?
            }
            // `$a ?: $b` with a left side read once: held in a variable that the condition
            // and the value read (`Bound`); `$b` only when it is falsy.
            ExprKind::Elvis {
                value,
                cond,
                then,
                otherwise,
            } => {
                let go = self.t(&e.ty)?;
                let held = self.t(&value.ty)?;
                self.iife(&go, |p| {
                    let mut out = String::new();
                    let v = p.expr(value)?;
                    let name = p.temp("E");
                    p.line(&mut out, &format!("var {name} {held} = {v}"));
                    p.bound.push(name);
                    let arms = p.elvis_arms(&mut out, cond, then, otherwise);
                    p.bound.pop();
                    arms?;
                    Ok(out)
                })?
            }
            ExprKind::Bound => match self.bound.last() {
                Some(name) => name.clone(),
                None => return Err("a `?:` value read outside its `?:`".to_owned()),
            },
            ExprKind::Match(m) => self.match_code(m, &e.ty)?,
            ExprKind::Coalesce { left, default } => {
                let go = self.t(&e.ty)?;
                self.iife(&go, |p| {
                    let mut out = String::new();
                    let l = p.opt_read(left)?;
                    p.line(
                        &mut out,
                        &format!("if cognate_goV, cognate_goOK := {l}; cognate_goOK {{"),
                    );
                    p.depth += 1;
                    p.line(&mut out, "return cognate_goV");
                    p.depth -= 1;
                    p.line(&mut out, "}");
                    out.push_str(&p.branch(default)?);
                    Ok(out)
                })?
            }
            ExprKind::Isset(items) => {
                let mut parts = Vec::new();
                for o in items {
                    parts.push(format!("phprt.Has({})", self.opt_read(o)?));
                }
                if parts.len() == 1 {
                    parts.remove(0)
                } else {
                    format!("({})", parts.join(" && "))
                }
            }
            ExprKind::Empty(o) => format!("!phprt.TruthyOpt({})", self.opt_read(o)?),
            ExprKind::Throw(t) => self.iife("phprt.Value", |p| {
                let raise = p.throw_code(t)?;
                let mut out = String::new();
                p.line(&mut out, &raise);
                Ok(out)
            })?,
            ExprKind::IncDec { pre, assign, read } => {
                let go = self.t(&e.ty)?;
                let pre = *pre;
                self.iife(&go, |p| {
                    let mut out = String::new();
                    if pre {
                        out.push_str(&p.stmt(assign)?);
                        let x = p.expr(read)?;
                        p.line(&mut out, &format!("return {x}"));
                    } else {
                        let x = p.expr(read)?;
                        p.line(&mut out, &format!("cognate_goWas := {x}"));
                        out.push_str(&p.stmt(assign)?);
                        p.line(&mut out, "return cognate_goWas");
                    }
                    Ok(out)
                })?
            }
            ExprKind::ContainerBuild(c) => {
                let go = self.t(&e.ty)?;
                self.iife(&go, |p| {
                    let name = p.expr(&c.name)?;
                    let mut makes = Vec::new();
                    for (_, class) in &c.arms {
                        let new = p.q(&format!("New{}", class.name));
                        makes.push(format!("return {new}({})", with_rt(&[])));
                    }
                    let classes: Vec<&str> =
                        c.arms.iter().map(|(_, class)| class.fqn.as_str()).collect();
                    let mut out = String::new();
                    for line in container_switch(&name, &classes, &makes) {
                        p.line(&mut out, &line);
                    }
                    Ok(out)
                })?
            }
            ExprKind::ArrExcept { array, keys } => {
                let a = self.expr(array)?;
                let keys: Vec<String> = keys.iter().map(|k| quote(k)).collect();
                format!("phprt.ArrExcept({a}, {})", keys.join(", "))
            }
            ExprKind::Scoped { x, .. } => self.expr(x)?,
            ExprKind::Hole => return no("a typing pass's value"),
        })
    }

    /// A branch of a block-valued expression, as statements that return its value (a `throw`
    /// as a panic).
    fn branch(&mut self, e: &Expr) -> R<String> {
        let code = if let ExprKind::Throw(t) = &e.kind {
            self.throw_code(t)?
        } else {
            format!("return {}", self.expr(e)?)
        };
        let mut out = String::new();
        self.line(&mut out, &code);
        Ok(out)
    }

    /// The rest of a `?:`: its condition, then the held value or the other side.
    fn elvis_arms(
        &mut self,
        out: &mut String,
        cond: &Expr,
        then: &Expr,
        otherwise: &Expr,
    ) -> R<()> {
        let c = unwrap_parens(self.expr(cond)?);
        self.line(out, &format!("if {c} {{"));
        self.depth += 1;
        let a = self.branch(then);
        self.depth -= 1;
        out.push_str(&a?);
        self.line(out, "}");
        out.push_str(&self.branch(otherwise)?);
        Ok(())
    }

    /// A function literal called in place: `func() T {`, the body's lines one level in, `}()`.
    fn iife(&mut self, go: &str, body: impl FnOnce(&mut Self) -> R<String>) -> R<String> {
        let outer = self.ind();
        self.depth += 1;
        let b = body(self);
        self.depth -= 1;
        Ok(format!("func() {go} {{\n{}{outer}}}()", b?))
    }

    /// `panic(..)` of a `throw`.
    fn throw_code(&mut self, t: &Throw) -> R<String> {
        let msg = match &t.message {
            Some(m) => self.expr(m)?,
            None => "\"\"".to_owned(),
        };
        Ok(format!("panic(phprt.Thrown({}, {msg}))", quote(&t.class)))
    }

    fn match_code(&mut self, m: &Match, ty: &Ty) -> R<String> {
        let go = self.t(ty)?;
        self.iife(&go, |p| {
            let mut out = String::new();
            let subject = p.expr(&m.subject)?;
            p.line(&mut out, &format!("cognate_goM := {subject}"));
            p.line(&mut out, "_ = cognate_goM");
            for (conds, value) in &m.arms {
                let mut c = Vec::new();
                for x in conds {
                    c.push(format!("phprt.Identical(cognate_goM, {})", p.expr(x)?));
                }
                p.line(&mut out, &format!("if {} {{", c.join(" || ")));
                p.depth += 1;
                let v = p.branch(value);
                p.depth -= 1;
                out.push_str(&v?);
                p.line(&mut out, "}");
            }
            match &m.default {
                Some(d) => out.push_str(&p.branch(d)?),
                None => p.line(&mut out, "panic(phprt.UnhandledMatch(cognate_goM))"),
            }
            Ok(out)
        })
    }

    /// A value that may be missing or null: a Go call giving `(phprt.Value, bool)`.
    fn opt_read(&mut self, o: &OptRead) -> R<String> {
        Ok(match o {
            OptRead::Index { base, key } => {
                let b = match &**base {
                    OptBase::Nested(inner) => format!("phprt.Opt1({})", self.opt_read(inner)?),
                    OptBase::Value(e) => self.expr(e)?,
                };
                format!("phprt.GetOpt({b}, {})", self.expr(key)?)
            }
            OptRead::Value {
                x,
                null_is_missing: true,
            } => format!("phprt.NotNull({})", self.expr(x)?),
            OptRead::Value {
                x,
                null_is_missing: false,
            } => format!("phprt.Present({})", self.expr(x)?),
        })
    }

    /// A callback over untyped values.
    fn closure(&mut self, c: &Closure) -> R<String> {
        let ret = if c.body.ty == Ty::Bool {
            "bool"
        } else {
            "phprt.Value"
        };
        let p = var(&c.param);
        let outer = self.ind();
        self.depth += 1;
        let body = (|| -> R<String> {
            let mut out = String::new();
            if c.param_ty != Ty::Value {
                let conv = self.slot_of("cognate_goArg".to_owned(), &c.param_ty, c.strict)?;
                self.line(&mut out, &format!("{p} := {conv}"));
            }
            let b = self.expr(&c.body)?;
            self.line(&mut out, &format!("return {b}"));
            Ok(out)
        })();
        self.depth -= 1;
        let arg = if c.param_ty == Ty::Value {
            p
        } else {
            "cognate_goArg".to_owned()
        };
        Ok(format!(
            "func({arg} phprt.Value) {ret} {{\n{}{outer}}}",
            body?
        ))
    }

    /// A runtime function call.
    fn rt(&mut self, f: RtFn, args: &[Option<Expr>]) -> R<String> {
        let mut given = Vec::new();
        for a in args {
            given.push(match a {
                Some(e) => Some(self.expr(e)?),
                None => None,
            });
        }
        let arg = |i: usize| -> R<String> {
            match given.get(i) {
                Some(Some(c)) => Ok(c.clone()),
                _ => no(format!("`{}` without its argument {i}", f.name())),
            }
        };
        let opt = |i: usize| -> String {
            match given.get(i) {
                Some(Some(c)) => format!("phprt.Some({c})"),
                _ => "nil".to_owned(),
            }
        };
        let all = |from: usize| -> String {
            given
                .iter()
                .skip(from)
                .map(|g| g.clone().unwrap_or_else(|| "nil".to_owned()))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let one = |name: &str| -> R<String> { Ok(format!("phprt.{name}({})", arg(0)?)) };
        let two =
            |name: &str| -> R<String> { Ok(format!("phprt.{name}({}, {})", arg(0)?, arg(1)?)) };
        Ok(match f {
            RtFn::Strlen => one("Strlen")?,
            RtFn::Substr => format!("phprt.Substr({}, {}, {})", arg(0)?, arg(1)?, opt(2)),
            RtFn::Strtoupper => one("Strtoupper")?,
            RtFn::Strtolower => one("Strtolower")?,
            RtFn::Ucfirst => one("Ucfirst")?,
            RtFn::Bin2hex => one("Bin2hex")?,
            RtFn::Hexdec => one("Hexdec")?,
            RtFn::Dechex => one("Dechex")?,
            RtFn::JsonDecodeAssoc => one("JsonDecodeAssoc")?,
            RtFn::Trim => format!("phprt.Trim({}, {})", arg(0)?, opt(1)),
            RtFn::Rtrim => format!("phprt.Rtrim({}, {})", arg(0)?, opt(1)),
            RtFn::Ltrim => format!("phprt.Ltrim({}, {})", arg(0)?, opt(1)),
            RtFn::Strtr => format!("phprt.Strtr({}, {}, {})", arg(0)?, arg(1)?, arg(2)?),
            RtFn::StrReplace => {
                format!("phprt.StrReplace({}, {}, {})", arg(0)?, arg(1)?, arg(2)?)
            }
            RtFn::StrContains => two("StrContains")?,
            RtFn::StrStartsWith => two("StrStartsWith")?,
            RtFn::StrEndsWith => two("StrEndsWith")?,
            RtFn::StrPad => format!(
                "phprt.StrPad({}, {}, {}, {})",
                arg(0)?,
                arg(1)?,
                arg(2)?,
                arg(3)?
            ),
            RtFn::StrRepeat => two("StrRepeat")?,
            RtFn::Implode => two("Implode")?,
            RtFn::Explode => format!("phprt.Explode({}, {}, {})", arg(0)?, arg(1)?, opt(2)),
            RtFn::JsonEncode => two("JsonEncode")?,
            RtFn::Concat => format!("phprt.Concat({})", all(0)),
            RtFn::IntToStr => one("IntToStr")?,
            RtFn::FloatToStr => one("FloatToStr")?,
            RtFn::BoolToStr => one("BoolToStr")?,
            RtFn::ToStr => one("ToStr")?,
            RtFn::Count => one("Count")?,
            RtFn::ArrayValues => one("ArrayValues")?,
            RtFn::ArrayKeys => one("ArrayKeys")?,
            RtFn::ArraySum => one("ArraySum")?,
            RtFn::ArrayFlip => one("ArrayFlip")?,
            RtFn::ArrayDiffKey => format!("phprt.ArrayDiffKey({})", all(0)),
            RtFn::ArrayFill => format!("phprt.ArrayFill({}, {}, {})", arg(0)?, arg(1)?, arg(2)?),
            RtFn::InArray => format!("phprt.InArray({}, {}, {})", arg(0)?, arg(1)?, arg(2)?),
            RtFn::ArrayKeyExists => two("ArrayKeyExists")?,
            RtFn::ArrayIsList => one("ArrayIsList")?,
            RtFn::ArrayMerge => format!("phprt.ArrayMerge({})", all(0)),
            RtFn::ArrayMap => two("ArrayMap")?,
            RtFn::ArrayFilter => two("ArrayFilter")?,
            RtFn::ArrayFilterTruthy => one("ArrayFilterTruthy")?,
            RtFn::IsArray => one("IsArray")?,
            RtFn::IsInt => one("IsInt")?,
            RtFn::IsString => one("IsString")?,
            RtFn::IsNumeric => one("IsNumeric")?,
            RtFn::Get => two("Get")?,
            RtFn::ToArray => one("ToArray")?,
            RtFn::IntAdd => two("IntAdd")?,
            RtFn::IntSub => two("IntSub")?,
            RtFn::IntMul => two("IntMul")?,
            RtFn::IntMod => two("IntMod")?,
            RtFn::Intdiv => two("Intdiv")?,
            RtFn::Add => two("Add")?,
            RtFn::Sub => two("Sub")?,
            RtFn::Mul => two("Mul")?,
            RtFn::Div => two("Div")?,
            RtFn::Fdiv => two("Fdiv")?,
            RtFn::Modulo => two("Modulo")?,
            RtFn::Pow => two("Pow")?,
            RtFn::Neg => one("Neg")?,
            RtFn::Shl => two("Shl")?,
            RtFn::Shr => two("Shr")?,
            RtFn::Round => two("Round")?,
            RtFn::RoundValue => two("RoundValue")?,
            RtFn::Abs => one("Abs")?,
            RtFn::Min => format!("phprt.Min({})", all(0)),
            RtFn::Max => format!("phprt.Max({})", all(0)),
            RtFn::FloatToInt => one("FloatToInt")?,
            RtFn::ToInt => one("ToInt")?,
            RtFn::ToFloat => one("ToFloat")?,
            RtFn::Compare => format!("int64(phprt.Compare({}, {}))", arg(0)?, arg(1)?),
            RtFn::Lt => two("Lt")?,
            RtFn::Le => two("Le")?,
            RtFn::Gt => two("Gt")?,
            RtFn::Ge => two("Ge")?,
            RtFn::Identical => two("Identical")?,
            RtFn::LooseEq => two("LooseEq")?,
            RtFn::Config => format!("phprt.Config(rt, {}, {})", arg(0)?, arg(1)?),
            RtFn::Hash => format!("phprt.Hash({}, {}, {})", arg(0)?, arg(1)?, arg(2)?),
            RtFn::HashHmac => format!(
                "phprt.HashHmac({}, {}, {}, {})",
                arg(0)?,
                arg(1)?,
                arg(2)?,
                arg(3)?
            ),
            RtFn::HashEquals => two("HashEquals")?,
            RtFn::Base64Encode => one("Base64Encode")?,
            RtFn::Base64Decode => two("Base64Decode")?,
            RtFn::MtSrand => two("MtSrand")?,
            RtFn::MtRand => "phprt.MtRand()".to_owned(),
            RtFn::MtRandRange => two("MtRandRange")?,
            RtFn::MtGetrandmax => "phprt.MtGetrandmax()".to_owned(),
            RtFn::RandomInt => two("RandomInt")?,
            RtFn::RandomBytes => one("RandomBytes")?,
            RtFn::Time => "phprt.Time()".to_owned(),
            RtFn::NowTimestamp => "phprt.NowTimestamp(rt)".to_owned(),
            RtFn::Sprintf => format!("phprt.Sprintf({})", all(0)),
            other => return no(format!("the runtime function `{}`", other.name())),
        })
    }

    // -- statements

    fn line(&self, out: &mut String, text: &str) {
        let _ = writeln!(out, "{}{text}", self.ind());
    }

    fn stmts(&mut self, list: &[Stmt]) -> R<String> {
        let mut out = String::new();
        for s in list {
            out.push_str(&self.stmt(s)?);
        }
        Ok(out)
    }

    fn block_of(&mut self, list: &[Stmt]) -> R<String> {
        self.depth += 1;
        let r = self.stmts(list);
        self.depth -= 1;
        r
    }

    fn place(&mut self, p: &Place) -> String {
        match p {
            Place::Var(n) => var(n),
            Place::Prop(m) => format!("this.{}", field(m)),
        }
    }

    fn keys(&mut self, keys: &[Option<Expr>]) -> R<String> {
        let mut out = Vec::new();
        for k in keys {
            out.push(match k {
                Some(k) => self.expr(k)?,
                None => "phprt.AppendKey".to_owned(),
            });
        }
        Ok(format!("[]phprt.Value{{{}}}", out.join(", ")))
    }

    /// A statement, with its line ends.
    fn stmt(&mut self, s: &Stmt) -> R<String> {
        let mut out = String::new();
        match s {
            Stmt::Let { var: v, value, .. } => {
                let code = self.expr(value)?;
                let name = var(v);
                let go = self.t(&value.ty)?;
                self.line(&mut out, &format!("var {name} {go} = {code}"));
                self.line(&mut out, &format!("_ = {name}"));
            }
            Stmt::Assign { var: v, value } => {
                let code = self.expr(value)?;
                self.line(&mut out, &format!("{} = {code}", var(v)));
            }
            Stmt::SetProp { field: f, value } => {
                let code = self.expr(value)?;
                self.line(&mut out, &format!("this.{} = {code}", field(f)));
            }
            Stmt::SetPath { place, keys, value } => {
                let p = self.place(place);
                let k = self.keys(keys)?;
                let v = self.expr(value)?;
                self.line(&mut out, &format!("{p} = phprt.SetPath({p}, {k}, {v})"));
            }
            Stmt::List { value, items } => {
                let list = self.temp("List");
                let code = self.expr(value)?;
                self.line(&mut out, &format!("{list} := {code}"));
                for (i, item) in items.iter().enumerate() {
                    let key = match &item.key {
                        Some(k) => self.expr(k)?,
                        None => format!("int64({i})"),
                    };
                    let tmp = self.temp("Item");
                    self.line(&mut out, &format!("{tmp} := phprt.Get({list}, {key})"));
                    match &item.target {
                        ListTarget::Path { place, keys } => {
                            let p = self.place(place);
                            let k = self.keys(keys)?;
                            self.line(&mut out, &format!("{p} = phprt.SetPath({p}, {k}, {tmp})"));
                        }
                        ListTarget::Var {
                            var: v,
                            ty,
                            strict,
                            declare,
                        } => {
                            let conv = self.slot_of(tmp.clone(), ty, *strict)?;
                            let name = var(v);
                            if *declare {
                                let go = self.t(ty)?;
                                self.line(&mut out, &format!("var {name} {go} = {conv}"));
                                self.line(&mut out, &format!("_ = {name}"));
                            } else {
                                self.line(&mut out, &format!("{name} = {conv}"));
                            }
                        }
                    }
                }
            }
            Stmt::Unset { place, key } => {
                let p = self.place(place);
                let k = self.expr(key)?;
                self.line(&mut out, &format!("{p} = phprt.Unset({p}, {k})"));
            }
            Stmt::If {
                branches,
                otherwise,
            } => {
                for (i, (cond, body)) in branches.iter().enumerate() {
                    // gofmt drops the parentheses around a whole condition.
                    let c = unwrap_parens(self.expr(cond)?);
                    let b = self.block_of(body)?;
                    if i == 0 {
                        self.line(&mut out, &format!("if {c} {{"));
                    } else {
                        // `} else if` continues the line the previous branch closed.
                        out.truncate(out.trim_end_matches('\n').len());
                        out.push_str(&format!(" else if {c} {{\n"));
                    }
                    out.push_str(&b);
                    self.line(&mut out, "}");
                }
                if let Some(o) = otherwise {
                    let b = self.block_of(o)?;
                    out.truncate(out.trim_end_matches('\n').len());
                    out.push_str(" else {\n");
                    out.push_str(&b);
                    self.line(&mut out, "}");
                }
            }
            Stmt::Foreach {
                subject,
                key,
                value,
                body,
            } => {
                let s = self.expr(subject)?;
                let e = self.temp("E");
                self.line(
                    &mut out,
                    &format!("for _, {e} := range phprt.Entries({s}) {{"),
                );
                self.depth += 1;
                for (lv, part) in [(key, "Key"), (value, "Value")] {
                    match lv {
                        LoopVar::Discard => {}
                        LoopVar::Bind(n) => {
                            let n = var(n);
                            self.line(&mut out, &format!("{n} := {e}.{part}"));
                            self.line(&mut out, &format!("_ = {n}"));
                        }
                        LoopVar::Existing(n) => {
                            self.line(&mut out, &format!("{} = {e}.{part}", var(n)));
                        }
                    }
                }
                let b = self.stmts(body);
                self.depth -= 1;
                out.push_str(&b?);
                self.line(&mut out, "}");
            }
            Stmt::While { cond, body } => {
                let c = unwrap_parens(self.expr(cond)?);
                let b = self.block_of(body)?;
                if c == "true" {
                    self.line(&mut out, "for {");
                } else {
                    self.line(&mut out, &format!("for {c} {{"));
                }
                out.push_str(&b);
                self.line(&mut out, "}");
            }
            Stmt::Break => self.line(&mut out, "break"),
            Stmt::Continue => self.line(&mut out, "continue"),
            Stmt::Return(None) => {
                if self.ctor {
                    self.line(&mut out, "return this");
                } else {
                    self.line(&mut out, "return");
                }
            }
            Stmt::Return(Some(v)) => {
                let code = self.expr(v)?;
                self.line(&mut out, &format!("return {code}"));
            }
            Stmt::Throw(t) => {
                let code = self.throw_code(t)?;
                self.line(&mut out, &code);
            }
            Stmt::Expr(e) => {
                let code = self.expr(e)?;
                if matches!(e.ty, Ty::Void) {
                    self.line(&mut out, &code);
                } else {
                    self.line(&mut out, &format!("_ = {code}"));
                }
            }
        }
        Ok(out)
    }

    /// A function body: the variables declared at its top, the statements, and what falling
    /// off the end gives.
    fn block(&mut self, b: &Block, ret: &Ty) -> R<String> {
        let mut out = String::new();
        for (name, ty) in &b.hoisted {
            let n = var(name);
            let go = self.t(ty)?;
            self.line(&mut out, &format!("var {n} {go}"));
            self.line(&mut out, &format!("_ = {n}"));
        }
        out.push_str(&self.stmts(&b.stmts)?);
        match &b.fall_off {
            Some(FallOff::Nothing) | None if matches!(ret, Ty::Void) => {
                if self.ctor {
                    self.line(&mut out, "return this");
                }
            }
            // A method without a declared return type: null.
            Some(FallOff::Null(_)) => self.line(&mut out, "return nil"),
            // A declared return type: PHP's TypeError, with PHP's message.
            Some(FallOff::TypeError(message)) => {
                self.line(
                    &mut out,
                    &format!("panic(phprt.Thrown(\"TypeError\", {}))", quote(message)),
                );
            }
            Some(FallOff::Never(method)) => {
                self.line(
                    &mut out,
                    &format!("panic(phprt.NeverReturned({}))", quote(method)),
                );
            }
            _ => {
                if !terminates(&b.stmts) {
                    self.line(
                        &mut out,
                        "panic(\"cognate-go: unreachable: PHP returns on every path\")",
                    );
                }
            }
        }
        Ok(out)
    }
}

/// Whether the statements end every path (Go's terminating statements).
fn terminates(stmts: &[Stmt]) -> bool {
    match stmts.last() {
        Some(Stmt::Return(_) | Stmt::Throw(_)) => true,
        Some(Stmt::If {
            branches,
            otherwise: Some(o),
        }) => branches.iter().all(|(_, b)| terminates(b)) && terminates(o),
        Some(Stmt::While { cond, body }) => {
            matches!(cond.kind, ExprKind::Bool(true)) && !breaks(body)
        }
        _ => false,
    }
}

/// Whether a loop body breaks out of the loop (not out of an inner one).
fn breaks(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::Break => true,
        Stmt::If {
            branches,
            otherwise,
        } => branches.iter().any(|(_, b)| breaks(b)) || otherwise.as_deref().is_some_and(breaks),
        _ => false,
    })
}

// ---------------------------------------------------------------------------------------------
// Classes
// ---------------------------------------------------------------------------------------------

/// A translated function's parameters: the request it runs for (`rt`, phprt.Rt: config()'s
/// replayed keys, Carbon::now()'s clock; nil for none) first, then PHP's.
fn params(sig: &Signature) -> R<String> {
    let mut out = vec!["rt *phprt.Rt".to_owned()];
    for p in &sig.params {
        out.push(format!("{} {}", var(&p.var), go_ty(&p.ty)?));
    }
    Ok(out.join(", "))
}

fn ret(sig: &Signature) -> R<String> {
    Ok(match &sig.ret {
        Ty::Void | Ty::Never => String::new(),
        t => format!(" {}", go_ty(t)?),
    })
}

fn not_translated(what: &str) -> String {
    format!("\tpanic(phprt.Untranslated({}))\n", quote(what))
}

/// The lines that build the class the computed name `name` names (`phprt.ContainerClass`): `makes`
/// has the statement of each class.
pub(super) fn container_switch(name: &str, classes: &[&str], makes: &[String]) -> Vec<String> {
    let mut args = vec![name.to_owned()];
    args.extend(classes.iter().map(|c| quote(c)));
    let mut out = vec![format!(
        "switch phprt.ContainerClass({}) {{",
        args.join(", ")
    )];
    for (i, make) in makes.iter().enumerate() {
        out.push(format!("case {i}:"));
        out.push(format!("\t{make}"));
    }
    out.push("}".to_owned());
    out.push("panic(\"unreachable\")".to_owned());
    out
}

/// A call's arguments: the request (`rt`) first, then PHP's.
fn with_rt(args: &[String]) -> String {
    std::iter::once("rt")
        .chain(args.iter().map(String::as_str))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A services module as Go: its classes and the container singletons the providers fill.
pub(super) fn module(header: &str, m: &ServiceModule) -> Module {
    let mut p = P::new();
    let mut gaps = Vec::new();
    let mut body = String::new();
    for item in &m.items {
        body.push_str(&class_code(&mut p, item, &mut gaps));
    }
    for b in &m.booted {
        match booted_code(&mut p, b) {
            Ok(code) => body.push_str(&code),
            Err(why) => {
                p.stubbed
                    .insert((b.class.fqn.clone(), php_ir::BOOTED.to_owned()));
                gaps.push((
                    b.class.fqn.clone(),
                    "cognate_booted".to_owned(),
                    why.clone(),
                ));
                let _ = write!(
                    body,
                    "\n// {} is the container singleton the providers fill; cognate-go: not rendered ({why}).\nfunc {}(rt *phprt.Rt) *{} {{\n{}}}\n",
                    static_fn(&b.class, "cognate_booted"),
                    static_fn(&b.class, "cognate_booted"),
                    b.class.name,
                    not_translated(&format!("{} (the providers' singleton)", b.class.fqn))
                );
            }
        }
    }
    let mut code = format!(
        "{header}\n// The application services of `{}` ({}), translated.\n\npackage services\n\n",
        m.module,
        m.php_classes.join(", ")
    );
    code.push_str(&golang::imports(&p.imports));
    code.push_str(&body);
    Module {
        code,
        gaps,
        stubbed: p.stubbed,
    }
}

fn doc(item: &ClassItem, what: &str) -> String {
    let mut text = format!(
        "{} is PHP's `{}` ({}:{}).",
        item.class.name, item.class.fqn, item.file, item.line
    );
    if !what.is_empty() {
        text.push(' ');
        text.push_str(what);
    }
    golang::comment(&text, "")
}

fn class_code(p: &mut P, item: &ClassItem, gaps: &mut Vec<(String, String, String)>) -> String {
    match &item.body {
        ClassBody::Trait(t) => trait_code(p, item, t, gaps),
        ClassBody::Enum(e) => enum_code(p, item, e, gaps),
        ClassBody::Struct(st) => struct_code(p, item, st, gaps),
    }
}

fn trait_code(
    _p: &mut P,
    item: &ClassItem,
    t: &TraitItem,
    gaps: &mut Vec<(String, String, String)>,
) -> String {
    let mut s = format!(
        "\n{}type {} interface {{\n\tphprt.Object\n",
        doc(item, "An interface."),
        item.class.name
    );
    for (m, sig) in &t.methods {
        match (params(sig), ret(sig)) {
            (Ok(ps), Ok(r)) => {
                let _ = writeln!(s, "\t{}({ps}){r}", iface_method(m));
            }
            (Err(why), _) | (_, Err(why)) => {
                gaps.push((item.class.fqn.clone(), m.php.clone(), why));
            }
        }
    }
    s.push_str("}\n");
    s
}

fn enum_code(
    p: &mut P,
    item: &ClassItem,
    e: &EnumItem,
    gaps: &mut Vec<(String, String, String)>,
) -> String {
    let c = &item.class;
    let n = &c.name;
    let mut s = format!("\n{}type {n} int\n\nconst (\n", doc(item, "An enum."));
    for (i, (case, _)) in e.cases.iter().enumerate() {
        if i == 0 {
            let _ = writeln!(s, "\t{} {n} = iota", case_const(c, case));
        } else {
            let _ = writeln!(s, "\t{}", case_const(c, case));
        }
    }
    s.push_str(")\n");
    let list: Vec<String> = e.cases.iter().map(|(k, _)| case_const(c, k)).collect();
    let _ = write!(
        s,
        "\n// {n}_Cases is `{n}::cases()`.\nfunc {n}_Cases() []{n} {{\n\treturn []{n}{{{}}}\n}}\n",
        list.join(", ")
    );
    let _ = write!(
        s,
        "\n// CaseName is the case's PHP name.\nfunc (this {n}) CaseName() string {{\n\tswitch this {{\n"
    );
    for (case, _) in &e.cases {
        let _ = writeln!(
            s,
            "\tcase {}:\n\t\treturn {}",
            case_const(c, case),
            quote(case)
        );
    }
    s.push_str("\t}\n\n\treturn \"\"\n}\n");
    if let Some(b) = e.backing {
        let go = match b {
            Backing::Int => "int64",
            Backing::Str => "string",
        };
        let _ = write!(
            s,
            "\n// Value is `->value`.\nfunc (this {n}) Value() {go} {{\n\tswitch this {{\n"
        );
        for (case, v) in &e.cases {
            let lit = match v {
                Some(ScalarLit::Int(i)) => format!("int64({i})"),
                Some(ScalarLit::Str(t)) => quote(t),
                _ => {
                    if go == "string" {
                        "\"\"".to_owned()
                    } else {
                        "int64(0)".to_owned()
                    }
                }
            };
            let _ = writeln!(s, "\tcase {}:\n\t\treturn {lit}", case_const(c, case));
        }
        let fallback = if go == "string" { "\"\"" } else { "0" };
        let _ = write!(s, "\t}}\n\n\treturn {fallback}\n}}\n");
        let _ = write!(
            s,
            "\n// {n}_TryFrom is `{n}::tryFrom($value)`.\nfunc {n}_TryFrom(v phprt.Value) *{n} {{\n\tfor _, c := range {n}_Cases() {{\n\t\tif phprt.Identical(c.Value(), v) {{\n\t\t\treturn &c\n\t\t}}\n\t}}\n\n\treturn nil\n}}\n\n// {n}_From is `{n}::from($value)`.\nfunc {n}_From(v phprt.Value) {n} {{\n\tc := {n}_TryFrom(v)\n\tif c == nil {{\n\t\tpanic(phprt.Thrown(\"ValueError\", phprt.Debug(v)+{}))\n\t}}\n\n\treturn *c\n}}\n",
            quote(&format!(" is not a valid backing value for enum {}", c.fqn))
        );
    }
    let props = if e.backing.is_some() {
        "\n\ta = a.Put(\"value\", this.Value())"
    } else {
        ""
    };
    let _ = write!(
        s,
        "\n// ClassName is the PHP class.\nfunc (this {n}) ClassName() string {{\n\treturn {}\n}}\n\n// PublicProps are the case's name and value.\nfunc (this {n}) PublicProps() *phprt.Array {{\n\ta := phprt.NewArray().Put(\"name\", this.CaseName()){props}\n\n\treturn a\n}}\n\n// CloneValue is the case itself.\nfunc (this {n}) CloneValue() phprt.Value {{\n\treturn this\n}}\n",
        quote(&c.fqn)
    );
    for m in &e.methods {
        s.push_str(&method_code(p, item, m, true, gaps));
    }
    s
}

fn struct_code(
    p: &mut P,
    item: &ClassItem,
    st: &StructItem,
    gaps: &mut Vec<(String, String, String)>,
) -> String {
    let c = &item.class;
    let n = &c.name;
    let mut s = format!("\n{}", doc(item, ""));
    let mut rows = Vec::new();
    for f in &st.fields {
        match go_ty(&f.ty) {
            Ok(t) => rows.push(vec![field(&f.member), t]),
            Err(why) => {
                gaps.push((c.fqn.clone(), f.member.php.clone(), why));
                rows.push(vec![field(&f.member), "phprt.Value".to_owned()]);
            }
        }
    }
    if rows.is_empty() {
        let _ = writeln!(s, "type {n} struct{{}}");
    } else {
        let _ = writeln!(s, "type {n} struct {{");
        s.push_str(&golang::align(&rows, "\t"));
        s.push_str("}\n");
    }
    // Constants.
    for k in &st.consts {
        let name = format!("{n}_{}", k.name);
        match &k.value {
            ConstValue::Scalar { lit, neg } => {
                let neg = if *neg { "-" } else { "" };
                let v = match lit {
                    ScalarLit::Int(i) => format!("int64({neg}{i})"),
                    ScalarLit::Float(f) => format!("float64({neg}{f:?})"),
                    ScalarLit::Bool(b) => b.to_string(),
                    ScalarLit::Str(t) => quote(t),
                };
                let _ = write!(
                    s,
                    "\n// {name} is `{}::{}`.\nconst {name} = {v}\n",
                    c.fqn, k.name
                );
            }
            ConstValue::Array(e) => {
                let f = static_fn(c, &format!("const_{}", k.name));
                match p.expr(e) {
                    Ok(code) => {
                        let _ = write!(
                            s,
                            "\n// {f} is `{}::{}`.\nfunc {f}() phprt.Value {{\n\treturn {code}\n}}\n",
                            c.fqn, k.name
                        );
                    }
                    Err(why) => {
                        gaps.push((c.fqn.clone(), k.name.clone(), why));
                        let _ = write!(
                            s,
                            "\n// {f} is `{}::{}`.\nfunc {f}() phprt.Value {{\n{}}}\n",
                            c.fqn,
                            k.name,
                            not_translated(&format!("{}::{}", c.fqn, k.name))
                        );
                    }
                }
            }
        }
    }
    s.push_str(&ctor_code(p, item, st, &st.ctor, gaps));
    for m in &st.methods {
        s.push_str(&method_code(p, item, m, false, gaps));
    }
    // Interfaces: each implemented method under the interface's name.
    for i in &st.impls {
        for m in &i.methods {
            let (ps, r) = match (params(&m.sig), ret(&m.sig)) {
                (Ok(ps), Ok(r)) => (ps, r),
                (Err(why), _) | (_, Err(why)) => {
                    gaps.push((c.fqn.clone(), m.method.php.clone(), why));
                    continue;
                }
            };
            let args: Vec<String> = m.args.iter().map(|a| var(a)).collect();
            let call = format!("this.{}({})", method(&m.method), with_rt(&args));
            let body = if r.is_empty() {
                call
            } else {
                format!("return {call}")
            };
            let _ = write!(
                s,
                "\n// {} is `{}::{}` for `{}`.\nfunc (this *{n}) {}({ps}){r} {{\n\t{body}\n}}\n",
                iface_method(&m.iface_method),
                c.fqn,
                m.method.php,
                i.iface.fqn,
                iface_method(&m.iface_method)
            );
        }
    }
    // The untyped view of the object, its copy.
    let mut props = String::new();
    for f in st.fields.iter().filter(|f| f.public) {
        let v = p.value_of(format!("this.{}", field(&f.member)), &f.ty);
        let _ = write!(props, ".Put({}, {v})", quote(&f.member.php));
    }
    let mut clones = String::new();
    for f in &st.fields {
        match obj_of(&f.ty) {
            Some(k) if k.kind == ClassKind::Class => {
                let _ = writeln!(clones, "\tc.{0} = c.{0}.CognateGoClone()", field(&f.member));
            }
            Some(k) if k.kind == ClassKind::Interface => {
                let _ = writeln!(
                    clones,
                    "\tc.{0} = phprt.CloneAs[{1}](c.{0})",
                    field(&f.member),
                    k.name
                );
            }
            _ => {}
        }
    }
    let _ = write!(
        s,
        "\n// ClassName is the PHP class.\nfunc (this *{n}) ClassName() string {{\n\treturn {}\n}}\n\n// PublicProps are the public properties in declaration order.\nfunc (this *{n}) PublicProps() *phprt.Array {{\n\treturn phprt.NewArray(){props}\n}}\n\n// CloneValue is a copy of the object.\nfunc (this *{n}) CloneValue() phprt.Value {{\n\treturn this.CognateGoClone()\n}}\n\n// CognateGoClone is a copy of the object (PHP's value copy of a translated object).\nfunc (this *{n}) CognateGoClone() *{n} {{\n\tif this == nil {{\n\t\treturn nil\n\t}}\n\tc := *this\n{clones}\n\treturn &c\n}}\n",
        quote(&c.fqn)
    );
    s
}

fn ctor_code(
    p: &mut P,
    item: &ClassItem,
    st: &StructItem,
    ctor: &Constructor,
    gaps: &mut Vec<(String, String, String)>,
) -> String {
    let c = &item.class;
    let n = &c.name;
    let head = |ps: &str| {
        format!(
            "\n// New{n} is PHP's `new {}(...)`{}.\nfunc New{n}({ps}) *{n} {{\n",
            c.fqn.rsplit('\\').next().unwrap_or(&c.fqn),
            ctor.decl_line
                .map(|l| format!(" ({}:{l})", item.file))
                .unwrap_or_default()
        )
    };
    let ps = match params(&ctor.sig) {
        Ok(ps) => ps,
        Err(why) => {
            p.stubbed.insert((c.fqn.clone(), "__construct".to_owned()));
            gaps.push((c.fqn.clone(), "__construct".to_owned(), why));
            return format!(
                "{}{}}}\n",
                head(""),
                not_translated(&format!("{}::__construct", c.fqn))
            );
        }
    };
    let rendered = (|| -> R<String> {
        match &ctor.body {
            CtorBody::NotTranslated { .. } => no("a constructor Cognate didn't translate"),
            CtorBody::Translated {
                fields, block: b, ..
            } => {
                let mut inits = Vec::new();
                for (f, init) in fields {
                    let ty = st
                        .fields
                        .iter()
                        .find(|x| x.member == *f)
                        .map(|x| x.ty.clone())
                        .unwrap_or(Ty::Value);
                    inits.push(format!("{}: {}", field(f), field_init(p, init, &ty)?));
                }
                p.ctor = true;
                p.depth = 1;
                let body = p.block(b, &Ty::Void);
                p.ctor = false;
                let body = body?;
                let mut s = format!("\tthis := &{n}{{{}}}\n\t_ = this\n", inits.join(", "));
                s.push_str(&body);
                if !body.trim_end().ends_with("return this") {
                    s.push_str("\n\treturn this\n");
                }
                Ok(s)
            }
        }
    })();
    match rendered {
        Ok(body) => format!("{}{body}}}\n", head(&ps)),
        Err(why) => {
            p.stubbed.insert((c.fqn.clone(), "__construct".to_owned()));
            if !matches!(ctor.body, CtorBody::NotTranslated { .. }) {
                gaps.push((c.fqn.clone(), "__construct".to_owned(), why));
            }
            format!(
                "{}{}}}\n",
                head(&ps),
                not_translated(&format!("{}::__construct", c.fqn))
            )
        }
    }
}

/// A field's initial value in a constructor.
fn field_init(p: &mut P, init: &FieldInit, ty: &Ty) -> R<String> {
    Ok(match init {
        FieldInit::Param { var: v, ty } => {
            let name = var(v);
            match obj_of(ty) {
                Some(c) if c.kind == ClassKind::Class => format!("{name}.CognateGoClone()"),
                _ => name,
            }
        }
        FieldInit::Expr(e) => p.expr(e)?,
        FieldInit::Zero(t) => zero(t)?,
        FieldInit::Null | FieldInit::NoneOpt => "nil".to_owned(),
        FieldInit::Default => zero(ty)?,
    })
}

fn method_code(
    p: &mut P,
    item: &ClassItem,
    m: &Method,
    is_enum: bool,
    gaps: &mut Vec<(String, String, String)>,
) -> String {
    let c = &item.class;
    let is_static = m.sig.receiver == Receiver::Static;
    let (ps, r) = match (params(&m.sig), ret(&m.sig)) {
        (Ok(ps), Ok(r)) => (ps, r),
        (Err(why), _) | (_, Err(why)) => {
            p.stubbed.insert((c.fqn.clone(), m.member.php.clone()));
            gaps.push((c.fqn.clone(), m.member.php.clone(), why));
            return String::new();
        }
    };
    let name = if is_static {
        static_fn(c, &m.member.name)
    } else {
        method(&m.member)
    };
    let recv = if is_static {
        String::new()
    } else if is_enum {
        format!("(this {}) ", c.name)
    } else {
        format!("(this *{}) ", c.name)
    };
    let head = format!(
        "\n// {name} is PHP's `{}{}{}()` ({}:{}).\nfunc {recv}{name}({ps}){r} {{\n",
        c.fqn,
        if is_static { "::" } else { "->" },
        m.member.php,
        m.file,
        m.line
    );
    let what = format!("{}::{}", c.fqn, m.member.php);
    match &m.body {
        MethodBody::Abstract => format!(
            "{head}\tpanic(phprt.Thrown(\"Error\", {}))\n}}\n",
            quote(&format!("Cannot call abstract method {what}()"))
        ),
        MethodBody::NotTranslated { .. } => format!("{head}{}}}\n", not_translated(&what)),
        MethodBody::Translated { block: b, .. } => {
            p.depth = 1;
            match p.block(b, &m.sig.ret) {
                Ok(body) => format!("{head}{body}}}\n"),
                Err(why) => {
                    p.stubbed.insert((c.fqn.clone(), m.member.php.clone()));
                    gaps.push((c.fqn.clone(), m.member.php.clone(), why));
                    format!("{head}{}}}\n", not_translated(&what))
                }
            }
        }
    }
}

/// `Class_CognateBooted()`: a new object, then the providers' calls on it, in PHP's order.
fn booted_code(p: &mut P, b: &Booted) -> R<String> {
    let f = static_fn(&b.class, "cognate_booted");
    let mut s = format!(
        "\n// {f} is the `{}` container singleton as the app's service providers leave it: a new\n// object, then each provider's calls on it in PHP's order.\nfunc {f}(rt *phprt.Rt) *{} {{\n",
        b.class.fqn, b.class.name
    );
    let new = p.expr(&b.new)?;
    let _ = writeln!(s, "\tcognate_booted := {new}");
    for call in &b.calls {
        let code = p.expr(call)?;
        if call.ty == Ty::Void {
            let _ = writeln!(s, "\t{code}");
        } else {
            let _ = writeln!(s, "\t_ = {code}");
        }
    }
    s.push_str("\n\treturn cognate_booted\n}\n");
    Ok(s)
}

/// `phprt/config_app.go`: the configuration the services read with `config()`, as the PHP
/// app's config files set it (`ir::App.php_config`), environment values read when first used.
pub(super) fn config_app(
    header: &str,
    values: &[(String, cognate_gen::ir::PhpConfigValue)],
) -> String {
    use cognate_gen::ir::PhpConfigValue;
    enum Node {
        Leaf(String),
        Map(Vec<(String, Node)>),
    }
    fn push(tree: &mut Vec<(String, Node)>, path: &[&str], value: String) {
        let Some((first, rest)) = path.split_first() else {
            return;
        };
        if rest.is_empty() {
            tree.push(((*first).to_owned(), Node::Leaf(value)));
            return;
        }
        if !tree
            .iter()
            .any(|(k, n)| k == first && matches!(n, Node::Map(_)))
        {
            tree.push(((*first).to_owned(), Node::Map(Vec::new())));
        }
        if let Some((_, Node::Map(inner))) = tree
            .iter_mut()
            .find(|(k, n)| k == first && matches!(n, Node::Map(_)))
        {
            push(inner, rest, value);
        }
    }
    fn render(tree: &[(String, Node)]) -> String {
        let mut s = "NewArray()".to_owned();
        for (k, n) in tree {
            let v = match n {
                Node::Leaf(v) => v.clone(),
                Node::Map(inner) => render(inner),
            };
            let _ = write!(s, ".Put({}, {v})", quote(k));
        }
        s
    }
    let mut tree: Vec<(String, Node)> = Vec::new();
    for (key, value) in values {
        let path: Vec<&str> = key.split('.').collect();
        if path.len() < 2 {
            continue;
        }
        let v = match value {
            PhpConfigValue::Env { name, default } => {
                format!("Env({}, {})", quote(name), php_literal(default))
            }
            PhpConfigValue::Literal(v) => php_literal(v),
            PhpConfigValue::Missing => "nil".to_owned(),
        };
        push(&mut tree, &path, v);
    }
    let mut s = format!(
        "{header}\npackage phprt\n\nfunc init() {{\n\tBuildConfig = buildAppConfig\n}}\n\n// buildAppConfig is the configuration the services read with config(), as the PHP app's\n// config/*.php sets it.\nfunc buildAppConfig() *Array {{\n\tc := NewArray()\n"
    );
    for (k, n) in &tree {
        let v = match n {
            Node::Leaf(v) => v.clone(),
            Node::Map(inner) => render(inner),
        };
        let _ = writeln!(s, "\tc = c.Put({}, {v})", quote(k));
    }
    s.push_str("\n\treturn c\n}\n");
    s
}

/// A config file's PHP value as a phprt value (inside package phprt).
fn php_literal(v: &cognate_gen::ir::PhpLiteral) -> String {
    use cognate_gen::ir::{PhpCast, PhpLiteral};
    match v {
        PhpLiteral::Null => "nil".to_owned(),
        PhpLiteral::Bool(b) => b.to_string(),
        PhpLiteral::Int(i) => format!("int64({i})"),
        PhpLiteral::Float(f) => format!("float64({f:?})"),
        PhpLiteral::Str(s) => quote(s),
        PhpLiteral::List(items) => format!(
            "List({})",
            items.iter().map(php_literal).collect::<Vec<_>>().join(", ")
        ),
        PhpLiteral::Env { name, default } => {
            format!("Env({}, {})", quote(name), php_literal(default))
        }
        PhpLiteral::Cast(cast, inner) => {
            let value = php_literal(inner);
            match cast {
                PhpCast::Int => format!("ToInt({value})"),
                PhpCast::Float => format!("ToFloat({value})"),
                PhpCast::Bool => format!("ToBool({value})"),
            }
        }
    }
}

/// A parameter's PHP default, as Go.
pub(super) fn default_lit(d: &DefaultLit) -> String {
    match d {
        DefaultLit::Int(i) => format!("int64({i})"),
        DefaultLit::Float(f) => float_lit(*f),
        DefaultLit::Bool(b) => b.to_string(),
        DefaultLit::Null => "nil".to_owned(),
        DefaultLit::Str(s) => quote(s),
        DefaultLit::EmptyArray => "phprt.NewArray()".to_owned(),
    }
}
