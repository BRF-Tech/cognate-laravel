//! A plain-data view of PHP source, converted from mago-syntax's tree: classes and their
//! members, enums, closures, top-level statements, and function bodies as statements and
//! expressions the generators and the body translator can match on. Names are resolved through
//! the file's namespace and `use` imports. Purely syntactic: no PHP runs.

use std::collections::HashMap;

use mago_allocator::LocalArena;
use mago_database::file::FileId;
use mago_span::HasSpan;
use mago_syntax::cst::*;
use mago_syntax::parser::parse_file_content;

/// A PHP expression.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Null,
    /// `"a{$b}c"` as parts: literal strings and expressions.
    Interp(Vec<Expr>),
    Array(Vec<ArrayItem>),
    /// A variable, without its `$`.
    Var(String),
    /// `Foo::class`, resolved.
    ClassName(String),
    /// `Foo::BAR` (class resolved; `self`/`static`/`parent` kept as written).
    ClassConst(String, String),
    /// A global constant such as `FILTER_VALIDATE_BOOL` or `PHP_EOL`.
    Const(String),
    /// A function call: the unqualified, lower-cased name.
    Call(String, Vec<Arg>),
    /// A call whose callee is a variable (`$next($request)`, `$f(...)`): a closure parameter, or a
    /// variable function (dynamic PHP).
    VarCall(String, Vec<Arg>),
    MethodCall {
        object: Box<Expr>,
        method: String,
        args: Vec<Arg>,
        nullsafe: bool,
    },
    StaticCall {
        class: String,
        method: String,
        args: Vec<Arg>,
    },
    /// `$class::method(...)`: a static call on the class a variable names (dynamic PHP, unless
    /// the variable runs over a list of class constants the generator can unroll).
    VarStaticCall {
        var: String,
        method: String,
        args: Vec<Arg>,
    },
    Prop {
        object: Box<Expr>,
        name: String,
        nullsafe: bool,
    },
    StaticProp {
        class: String,
        name: String,
    },
    /// `$a['x']`; `None` is `$a[]`.
    Index(Box<Expr>, Option<Box<Expr>>),
    New {
        class: String,
        args: Vec<Arg>,
    },
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Unary(UnOp, Box<Expr>),
    Assign {
        op: AssignOp,
        target: Box<Expr>,
        value: Box<Expr>,
    },
    Ternary {
        cond: Box<Expr>,
        then: Option<Box<Expr>>,
        otherwise: Box<Expr>,
    },
    Closure(Box<FunctionLike>),
    Isset(Vec<Expr>),
    Empty(Box<Expr>),
    Match {
        subject: Box<Expr>,
        arms: Vec<MatchArm>,
    },
    Throw(Box<Expr>),
    /// Something the converter doesn't model, by kind (`yield`, `clone`, `list`, `$$x`, ...).
    Unsupported(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ArrayItem {
    pub key: Option<Expr>,
    pub value: Expr,
    pub spread: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Arg {
    pub name: Option<String>,
    pub value: Expr,
    pub spread: bool,
}

/// A PHP attribute (`#[Name(..)]`) on a class, method, function, closure, property or
/// parameter: its name, resolved through the file's namespace and `use` imports, and its
/// arguments. A partial-application placeholder argument is `Expr::Unsupported`.
#[derive(Debug, Clone, PartialEq)]
pub struct Attr {
    pub name: String,
    pub args: Vec<Arg>,
    pub line: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MatchArm {
    /// `None` for `default`.
    pub conditions: Option<Vec<Expr>>,
    pub value: Expr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    Concat,
    Coalesce,
    Eq,
    NotEq,
    Identical,
    NotIdentical,
    Lt,
    Le,
    Gt,
    Ge,
    Spaceship,
    And,
    Or,
    Xor,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Instanceof,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Not,
    Neg,
    Plus,
    BitNot,
    /// `@expr`
    Silence,
    Reference,
    PreInc,
    PreDec,
    PostInc,
    PostDec,
    CastInt,
    CastFloat,
    CastString,
    CastBool,
    CastArray,
    CastObject,
    CastOther,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignOp {
    Assign,
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Pow,
    Concat,
    Coalesce,
    Other,
}

/// A statement, with the line it starts on.
#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    Expr(u32, Expr),
    Return(u32, Option<Expr>),
    If {
        line: u32,
        branches: Vec<(Expr, Vec<Stmt>)>,
        otherwise: Option<Vec<Stmt>>,
    },
    Foreach {
        line: u32,
        subject: Expr,
        key: Option<Expr>,
        value: Expr,
        body: Vec<Stmt>,
    },
    While {
        line: u32,
        cond: Expr,
        body: Vec<Stmt>,
    },
    Try {
        line: u32,
        body: Vec<Stmt>,
        catches: Vec<Catch>,
        finally: Option<Vec<Stmt>>,
    },
    Echo(u32, Vec<Expr>),
    /// `break;` / `break 1;` of the innermost loop (other levels are `Unsupported`).
    Break(u32),
    /// `continue;` / `continue 1;` of the innermost loop (other levels are `Unsupported`).
    Continue(u32),
    Unset(u32, Vec<Expr>),
    /// Something the converter doesn't model (`switch`, `for`, `goto`, `global`, ...).
    Unsupported(u32, String),
}

impl Stmt {
    pub fn line(&self) -> u32 {
        match self {
            Stmt::Expr(l, _)
            | Stmt::Return(l, _)
            | Stmt::Echo(l, _)
            | Stmt::Break(l)
            | Stmt::Continue(l)
            | Stmt::Unset(l, _)
            | Stmt::Unsupported(l, _) => *l,
            Stmt::If { line, .. }
            | Stmt::Foreach { line, .. }
            | Stmt::While { line, .. }
            | Stmt::Try { line, .. } => *line,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Catch {
    pub classes: Vec<String>,
    pub var: Option<String>,
    pub body: Vec<Stmt>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub name: String,
    /// The type hint: a resolved class name, or a scalar keyword (`int`, `string`, ...).
    pub hint: Option<String>,
    /// It has a type hint `hint` doesn't name: a union or an intersection.
    pub union: bool,
    pub nullable: bool,
    pub default: Option<Expr>,
    pub variadic: bool,
    pub by_ref: bool,
    /// A constructor-promoted parameter (`public readonly int $x`).
    pub promoted: Option<Visibility>,
    pub readonly: bool,
    /// The docblock right before the parameter (`/** @var list<int> */`).
    pub doc: Option<String>,
    /// Its attributes (`#[SensitiveParameter]`, `#[CurrentUser]`).
    pub attributes: Vec<Attr>,
}

/// A method, function, closure or arrow function.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionLike {
    pub name: String,
    pub line: u32,
    pub end_line: u32,
    pub params: Vec<Param>,
    pub returns: Option<String>,
    /// The body; an arrow function's is one `return`.
    pub body: Vec<Stmt>,
    pub is_static: bool,
    pub visibility: Visibility,
    /// Closure `use (...)` variables.
    pub uses: Vec<String>,
    pub arrow: bool,
    /// The docblock right before it.
    pub doc: Option<String>,
    /// An abstract method (or an interface's): it has no body.
    pub is_abstract: bool,
    /// Its attributes (`#[Initialize]`, `#[Override]`).
    pub attributes: Vec<Attr>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Visibility {
    #[default]
    Public,
    Protected,
    Private,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Property {
    pub name: String,
    pub is_static: bool,
    pub default: Option<Expr>,
    pub hint: Option<String>,
    pub nullable: bool,
    pub readonly: bool,
    pub visibility: Visibility,
    pub doc: Option<String>,
    pub line: u32,
    /// Its attributes.
    pub attributes: Vec<Attr>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Class {
    pub fqn: String,
    pub line: u32,
    pub kind: ClassKind,
    pub extends: Option<String>,
    pub implements: Vec<String>,
    pub traits: Vec<String>,
    /// The names its `use T { method as name; }` give a trait's methods.
    pub trait_aliases: Vec<String>,
    pub constants: Vec<(String, Expr)>,
    pub properties: Vec<Property>,
    pub methods: Vec<FunctionLike>,
    /// Enum cases: name and backing value.
    pub cases: Vec<(String, Option<Expr>)>,
    /// An enum's backing type (`string` or `int`).
    pub backing: Option<String>,
    /// `final`, `abstract`, `readonly`.
    pub modifiers: Vec<String>,
    /// Constants declared `private` or `protected`.
    pub hidden_constants: Vec<String>,
    /// Interfaces an interface extends.
    pub parents: Vec<String>,
    /// Interfaces an enum implements (`implements` is a class's: an enum's cases aren't among the
    /// objects the generated code holds as an interface's).
    pub enum_implements: Vec<String>,
    pub doc: Option<String>,
    /// The class's own attributes (`#[Hidden([..])]`, `#[ObservedBy(..)]`), in source order.
    pub attributes: Vec<Attr>,
    /// Its hooked properties (PHP 8.4 `public array $x { get => .. }`), by name: their values
    /// aren't read, so they aren't among `properties`.
    pub hooked: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassKind {
    Class,
    Trait,
    Interface,
    Enum,
}

impl Class {
    pub fn method(&self, name: &str) -> Option<&FunctionLike> {
        self.methods
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case(name))
    }

    pub fn property(&self, name: &str) -> Option<&Property> {
        self.properties.iter().find(|p| p.name == name)
    }
}

/// One parsed file.
#[derive(Debug, Clone, Default)]
pub struct File {
    pub classes: Vec<Class>,
    pub functions: Vec<FunctionLike>,
    /// Statements outside classes and functions, in order (route files, config files).
    pub statements: Vec<Stmt>,
    pub parse_errors: usize,
    /// The first of them in the source: its line and what the parser says.
    pub first_error: Option<(u32, String)>,
    /// `declare(strict_types=1)`.
    pub strict_types: bool,
}

impl File {
    pub fn class(&self, fqn: &str) -> Option<&Class> {
        self.classes
            .iter()
            .find(|c| c.fqn.eq_ignore_ascii_case(fqn))
    }

    /// The value of the file's top-level `return` (a config file's array).
    pub fn returned(&self) -> Option<&Expr> {
        self.statements.iter().find_map(|s| match s {
            Stmt::Return(_, Some(e)) => Some(e),
            _ => None,
        })
    }

    /// Every closure and arrow function in the file's top-level statements, nested ones too.
    pub fn closures(&self) -> Vec<&FunctionLike> {
        let mut found = Vec::new();
        for s in &self.statements {
            collect_closures_stmt(s, &mut found);
        }
        found
    }
}

fn collect_closures_stmt<'a>(s: &'a Stmt, out: &mut Vec<&'a FunctionLike>) {
    for_each_expr_in_stmt(s, &mut |e| collect_closures_expr(e, out));
}

fn collect_closures_expr<'a>(e: &'a Expr, out: &mut Vec<&'a FunctionLike>) {
    if let Expr::Closure(f) = e {
        out.push(f);
        for s in &f.body {
            collect_closures_stmt(s, out);
        }
        return;
    }
    for_each_child(e, &mut |c| collect_closures_expr(c, out));
}

/// Calls `f` on every expression directly inside `s` (not recursing into expressions).
pub fn for_each_expr_in_stmt<'a>(s: &'a Stmt, f: &mut dyn FnMut(&'a Expr)) {
    match s {
        Stmt::Expr(_, e) => f(e),
        Stmt::Return(_, e) => {
            if let Some(e) = e {
                f(e)
            }
        }
        Stmt::If {
            branches,
            otherwise,
            ..
        } => {
            for (c, b) in branches {
                f(c);
                for s in b {
                    for_each_expr_in_stmt(s, f);
                }
            }
            if let Some(b) = otherwise {
                for s in b {
                    for_each_expr_in_stmt(s, f);
                }
            }
        }
        Stmt::Foreach {
            subject,
            key,
            value,
            body,
            ..
        } => {
            f(subject);
            if let Some(k) = key {
                f(k);
            }
            f(value);
            for s in body {
                for_each_expr_in_stmt(s, f);
            }
        }
        Stmt::While { cond, body, .. } => {
            f(cond);
            for s in body {
                for_each_expr_in_stmt(s, f);
            }
        }
        Stmt::Try {
            body,
            catches,
            finally,
            ..
        } => {
            for s in body {
                for_each_expr_in_stmt(s, f);
            }
            for c in catches {
                for s in &c.body {
                    for_each_expr_in_stmt(s, f);
                }
            }
            if let Some(b) = finally {
                for s in b {
                    for_each_expr_in_stmt(s, f);
                }
            }
        }
        Stmt::Echo(_, es) | Stmt::Unset(_, es) => {
            for e in es {
                f(e)
            }
        }
        Stmt::Break(_) | Stmt::Continue(_) | Stmt::Unsupported(..) => {}
    }
}

/// Calls `f` on each direct child expression of `e` (closure bodies excluded).
pub fn for_each_child<'a>(e: &'a Expr, f: &mut dyn FnMut(&'a Expr)) {
    let args = |args: &'a [Arg], f: &mut dyn FnMut(&'a Expr)| {
        for a in args {
            f(&a.value);
        }
    };
    match e {
        Expr::Interp(parts) | Expr::Isset(parts) => parts.iter().for_each(f),
        Expr::Array(items) => {
            for i in items {
                if let Some(k) = &i.key {
                    f(k);
                }
                f(&i.value);
            }
        }
        Expr::Call(_, a)
        | Expr::VarCall(_, a)
        | Expr::StaticCall { args: a, .. }
        | Expr::VarStaticCall { args: a, .. }
        | Expr::New { args: a, .. } => args(a, f),
        Expr::MethodCall {
            object, args: a, ..
        } => {
            f(object);
            args(a, f);
        }
        Expr::Prop { object, .. } => f(object),
        Expr::Index(a, i) => {
            f(a);
            if let Some(i) = i {
                f(i);
            }
        }
        Expr::Binary(_, l, r) => {
            f(l);
            f(r);
        }
        Expr::Unary(_, x) | Expr::Empty(x) | Expr::Throw(x) => f(x),
        Expr::Assign { target, value, .. } => {
            f(target);
            f(value);
        }
        Expr::Ternary {
            cond,
            then,
            otherwise,
        } => {
            f(cond);
            if let Some(t) = then {
                f(t);
            }
            f(otherwise);
        }
        Expr::Match { subject, arms } => {
            f(subject);
            for arm in arms {
                if let Some(cs) = &arm.conditions {
                    cs.iter().for_each(&mut *f);
                }
                f(&arm.value);
            }
        }
        Expr::Str(_)
        | Expr::Int(_)
        | Expr::Float(_)
        | Expr::Bool(_)
        | Expr::Null
        | Expr::Var(_)
        | Expr::ClassName(_)
        | Expr::ClassConst(..)
        | Expr::Const(_)
        | Expr::StaticProp { .. }
        | Expr::Closure(_)
        | Expr::Unsupported(_) => {}
    }
}

/// Rewrites every expression in a statement, recursively and outermost first, closures' bodies
/// included: `f` may replace the node it is given (its new children are visited then).
pub fn rewrite_stmt(s: &mut Stmt, f: &mut dyn FnMut(&mut Expr)) {
    match s {
        Stmt::Expr(_, e) => rewrite_expr(e, f),
        Stmt::Return(_, e) => {
            if let Some(e) = e {
                rewrite_expr(e, f)
            }
        }
        Stmt::If {
            branches,
            otherwise,
            ..
        } => {
            for (c, b) in branches {
                rewrite_expr(c, f);
                for s in b {
                    rewrite_stmt(s, f);
                }
            }
            if let Some(b) = otherwise {
                for s in b {
                    rewrite_stmt(s, f);
                }
            }
        }
        Stmt::Foreach {
            subject,
            key,
            value,
            body,
            ..
        } => {
            rewrite_expr(subject, f);
            if let Some(k) = key {
                rewrite_expr(k, f);
            }
            rewrite_expr(value, f);
            for s in body {
                rewrite_stmt(s, f);
            }
        }
        Stmt::While { cond, body, .. } => {
            rewrite_expr(cond, f);
            for s in body {
                rewrite_stmt(s, f);
            }
        }
        Stmt::Try {
            body,
            catches,
            finally,
            ..
        } => {
            for s in body {
                rewrite_stmt(s, f);
            }
            for c in catches {
                for s in &mut c.body {
                    rewrite_stmt(s, f);
                }
            }
            if let Some(b) = finally {
                for s in b {
                    rewrite_stmt(s, f);
                }
            }
        }
        Stmt::Echo(_, es) | Stmt::Unset(_, es) => {
            for e in es {
                rewrite_expr(e, f)
            }
        }
        Stmt::Break(_) | Stmt::Continue(_) | Stmt::Unsupported(..) => {}
    }
}

/// [`rewrite_stmt`] for an expression.
pub fn rewrite_expr(e: &mut Expr, f: &mut dyn FnMut(&mut Expr)) {
    f(e);
    let args = |args: &mut [Arg], f: &mut dyn FnMut(&mut Expr)| {
        for a in args {
            rewrite_expr(&mut a.value, f);
        }
    };
    match e {
        Expr::Interp(parts) | Expr::Isset(parts) => {
            for p in parts {
                rewrite_expr(p, f);
            }
        }
        Expr::Array(items) => {
            for i in items {
                if let Some(k) = &mut i.key {
                    rewrite_expr(k, f);
                }
                rewrite_expr(&mut i.value, f);
            }
        }
        Expr::Call(_, a)
        | Expr::VarCall(_, a)
        | Expr::StaticCall { args: a, .. }
        | Expr::VarStaticCall { args: a, .. }
        | Expr::New { args: a, .. } => args(a, f),
        Expr::MethodCall {
            object, args: a, ..
        } => {
            rewrite_expr(object, f);
            args(a, f);
        }
        Expr::Prop { object, .. } => rewrite_expr(object, f),
        Expr::Index(a, i) => {
            rewrite_expr(a, f);
            if let Some(i) = i {
                rewrite_expr(i, f);
            }
        }
        Expr::Binary(_, l, r) => {
            rewrite_expr(l, f);
            rewrite_expr(r, f);
        }
        Expr::Unary(_, x) | Expr::Empty(x) | Expr::Throw(x) => rewrite_expr(x, f),
        Expr::Assign { target, value, .. } => {
            rewrite_expr(target, f);
            rewrite_expr(value, f);
        }
        Expr::Ternary {
            cond,
            then,
            otherwise,
        } => {
            rewrite_expr(cond, f);
            if let Some(t) = then {
                rewrite_expr(t, f);
            }
            rewrite_expr(otherwise, f);
        }
        Expr::Match { subject, arms } => {
            rewrite_expr(subject, f);
            for arm in arms {
                if let Some(cs) = &mut arm.conditions {
                    for c in cs {
                        rewrite_expr(c, f);
                    }
                }
                rewrite_expr(&mut arm.value, f);
            }
        }
        Expr::Closure(c) => {
            for s in &mut c.body {
                rewrite_stmt(s, f);
            }
        }
        Expr::Str(_)
        | Expr::Int(_)
        | Expr::Float(_)
        | Expr::Bool(_)
        | Expr::Null
        | Expr::Var(_)
        | Expr::ClassName(_)
        | Expr::ClassConst(..)
        | Expr::Const(_)
        | Expr::StaticProp { .. }
        | Expr::Unsupported(_) => {}
    }
}

/// Visits every expression in a statement, recursively, closures' bodies included.
pub fn visit_stmt(s: &Stmt, f: &mut dyn FnMut(&Expr)) {
    for_each_expr_in_stmt(s, &mut |e| visit_expr(e, f));
}

pub fn visit_expr(e: &Expr, f: &mut dyn FnMut(&Expr)) {
    f(e);
    if let Expr::Closure(c) = e {
        for s in &c.body {
            visit_stmt(s, f);
        }
        return;
    }
    for_each_child(e, &mut |c| visit_expr(c, f));
}

/// What stands for a named or spread argument.
pub(crate) static NAMED: std::sync::LazyLock<Expr> = std::sync::LazyLock::new(|| {
    Expr::Unsupported("a call with named or spread arguments".to_owned())
});

impl Arg {
    /// An argument in its place: it has no name, and isn't spread.
    pub fn plain(&self) -> bool {
        self.name.is_none() && !self.spread
    }
}

impl Expr {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Expr::Str(s) => Some(s),
            _ => None,
        }
    }

    /// Positional argument `i` of a call. Every argument of a call that names or spreads one is
    /// `NAMED`, and of a call with one nobody reads the mark `php_args` put on it: neither is
    /// translated, nor taken for an argument that isn't there.
    pub fn positional(args: &[Arg], i: usize) -> Option<&Expr> {
        if crate::php_args::refused(args).is_some() {
            return args.first().map(|a| &a.value);
        }
        if !args.iter().all(Arg::plain) {
            return Some(std::sync::LazyLock::force(&NAMED));
        }
        args.get(i).map(|a| &a.value)
    }
}

/// An array literal as PHP builds it: a key written twice keeps its first place and has its last
/// value. Not translated where the value it loses may do something.
fn array_literal(items: Vec<ArrayItem>) -> Expr {
    let mut places: HashMap<String, usize> = HashMap::new();
    let mut next = 0;
    // The keys after a spread array aren't known here, nor the next number after a computed key.
    let mut known = true;
    let mut counted = true;
    let mut out: Vec<ArrayItem> = Vec::new();
    for item in items {
        known &= !item.spread;
        let key = match &item.key {
            _ if !known => None,
            None if !counted => None,
            None => Some(next.to_string()),
            Some(Expr::Str(k)) => Some(k.clone()),
            Some(Expr::Int(k)) => Some(k.to_string()),
            Some(Expr::Bool(k)) => Some(i64::from(*k).to_string()),
            Some(Expr::Null) => Some(String::new()),
            Some(_) => None,
        };
        let Some(key) = key else {
            counted = false;
            out.push(item);
            continue;
        };
        if let Ok(n) = key.parse::<i64>()
            && n.to_string() == key
            && n >= next
        {
            next = n.saturating_add(1);
        }
        match places.get(&key) {
            // The later value is evaluated at the first one's place: nothing between may see it.
            Some(&at)
                if still(&out[at].value)
                    && (still(&item.value) || out[at..].iter().all(|i| still(&i.value))) =>
            {
                out[at].value = item.value;
            }
            Some(_) => {
                return Expr::Unsupported("an array literal that writes a key twice".to_owned());
            }
            None => {
                places.insert(key, out.len());
                out.push(item);
            }
        }
    }
    Expr::Array(out)
}

/// Whether evaluating `e` does nothing.
fn still(e: &Expr) -> bool {
    matches!(
        e,
        Expr::Str(_)
            | Expr::Int(_)
            | Expr::Float(_)
            | Expr::Bool(_)
            | Expr::Null
            | Expr::Var(_)
            | Expr::ClassName(_)
    )
}

fn visibility<'a, 'b: 'a>(mut modifiers: impl Iterator<Item = &'a Modifier<'b>>) -> Visibility {
    let mut v = Visibility::Public;
    for m in modifiers.by_ref() {
        match m {
            Modifier::Private(_) => v = Visibility::Private,
            Modifier::Protected(_) => v = Visibility::Protected,
            _ => {}
        }
    }
    v
}

/// The level of `break n;` / `continue n;`: none written is 1. PHP accepts only a positive integer
/// literal there (anything else is a compile error since PHP 5.4); `None` for anything else.
fn loop_level(level: Option<&Expression<'_>>) -> Option<u64> {
    match level {
        None => Some(1),
        Some(Expression::Literal(Literal::Integer(i))) => i.value,
        _ => None,
    }
}

/// Puts `step` in front of every `continue` of the loop whose body `body` is (not one of an inner
/// loop). `false` when a `continue` sits inside a `try`.
fn step_before_continue(body: &mut Vec<Stmt>, step: &[Stmt]) -> bool {
    let mut i = 0;
    while i < body.len() {
        match &mut body[i] {
            Stmt::Continue(_) => {
                for (k, st) in step.iter().enumerate() {
                    body.insert(i + k, st.clone());
                }
                i += step.len();
            }
            Stmt::If {
                branches,
                otherwise,
                ..
            } => {
                for (_, b) in branches.iter_mut() {
                    if !step_before_continue(b, step) {
                        return false;
                    }
                }
                if let Some(o) = otherwise
                    && !step_before_continue(o, step)
                {
                    return false;
                }
            }
            t @ Stmt::Try { .. } if continues(t) => return false,
            _ => {}
        }
        i += 1;
    }
    true
}

/// Whether a `switch` case's last statement leaves it without falling into the next case.
fn leaves_case(s: &Stmt) -> bool {
    match s {
        Stmt::Return(..) | Stmt::Expr(_, Expr::Throw(_)) => true,
        Stmt::Unsupported(_, what) => what == OUTER_BREAK || what == OUTER_CONTINUE,
        _ => false,
    }
}

/// Whether a statement of a `switch` case holds a `break` of the `switch` (not one of a loop
/// inside the case).
fn breaks_switch(s: &Stmt) -> bool {
    match s {
        Stmt::Break(_) => true,
        Stmt::If {
            branches,
            otherwise,
            ..
        } => {
            branches.iter().any(|(_, b)| b.iter().any(breaks_switch))
                || otherwise.iter().flatten().any(breaks_switch)
        }
        Stmt::Try {
            body,
            catches,
            finally,
            ..
        } => {
            body.iter().any(breaks_switch)
                || catches.iter().any(|c| c.body.iter().any(breaks_switch))
                || finally.iter().flatten().any(breaks_switch)
        }
        _ => false,
    }
}

/// A rewritten `switch` case's `break 2` / `continue 2`: the jumps of the loop around it.
fn lower_outer_jumps(body: &mut [Stmt]) {
    for s in body.iter_mut() {
        match s {
            Stmt::Unsupported(line, what) if what == OUTER_BREAK => *s = Stmt::Break(*line),
            Stmt::Unsupported(line, what) if what == OUTER_CONTINUE => *s = Stmt::Continue(*line),
            Stmt::If {
                branches,
                otherwise,
                ..
            } => {
                for (_, b) in branches.iter_mut() {
                    lower_outer_jumps(b);
                }
                if let Some(o) = otherwise {
                    lower_outer_jumps(o);
                }
            }
            Stmt::Try {
                body,
                catches,
                finally,
                ..
            } => {
                lower_outer_jumps(body);
                for c in catches.iter_mut() {
                    lower_outer_jumps(&mut c.body);
                }
                if let Some(f) = finally {
                    lower_outer_jumps(f);
                }
            }
            _ => {}
        }
    }
}

/// Whether a statement has a `continue` for the loop around it (not one of an inner loop).
fn continues(s: &Stmt) -> bool {
    match s {
        Stmt::Continue(_) => true,
        Stmt::If {
            branches,
            otherwise,
            ..
        } => {
            branches.iter().any(|(_, b)| b.iter().any(continues))
                || otherwise.iter().flatten().any(continues)
        }
        Stmt::Try {
            body,
            catches,
            finally,
            ..
        } => {
            body.iter().any(continues)
                || catches.iter().any(|c| c.body.iter().any(continues))
                || finally.iter().flatten().any(continues)
        }
        _ => false,
    }
}

/// Parses PHP source. Never fails: what the parser couldn't read is counted in `parse_errors`
/// and left out (`Facts::parse` keeps such a file from being translated, `crate::unparsed`).
pub fn parse(source: &[u8]) -> File {
    let arena = LocalArena::new();
    let program = parse_file_content(&arena, FileId::zero(), source);
    let mut c = Converter::new(source);
    for t in program.trivia.iter() {
        if t.kind == TriviaKind::DocBlockComment {
            c.docs.push((t.span.end.offset, text(t.value)));
        }
    }
    let mut file = File {
        parse_errors: program.errors.len(),
        first_error: program
            .errors
            .iter()
            .map(|e| {
                let message = e.to_string();
                let words: Vec<&str> = message.split_whitespace().collect();
                (c.line(e.span()), words.join(" "))
            })
            .min_by_key(|(line, _)| *line),
        strict_types: strict_types(source),
        ..File::default()
    };
    for statement in program.statements.iter() {
        c.top_statement(statement, &mut file);
    }
    file
}

/// Whether the file declares `strict_types=1` (before its first statement, as PHP requires).
fn strict_types(source: &[u8]) -> bool {
    let text = String::from_utf8_lossy(&source[..source.len().min(4096)]);
    let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    compact.contains("declare(strict_types=1)")
}

struct Converter {
    /// Docblocks: (end offset, text).
    docs: Vec<(u32, String)>,
    source: Vec<u8>,
    line_starts: Vec<u32>,
    namespace: Option<String>,
    uses: HashMap<String, String>,
    /// The class being converted, for `self`/`static`.
    class: Option<String>,
    /// The loops and `switch`es around the statement being converted, innermost last: what a
    /// `break n` / `continue n` leaves (v0.12). A function body starts with none.
    jumps: Vec<Frame>,
}

/// A construct `break` / `continue` can leave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Frame {
    Loop,
    Switch,
}

/// Inside a `switch` being rewritten: `break 2` / `continue 2` of the loop around it, which
/// become that loop's `break` / `continue` once the `switch` is an `if` chain. The rewrite
/// replaces them; a `switch` it can't rewrite is unsupported as a whole, so they never leave it.
const OUTER_BREAK: &str = "cognate-internal: break of the loop around a switch";
const OUTER_CONTINUE: &str = "cognate-internal: continue of the loop around a switch";

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

impl Converter {
    fn new(source: &[u8]) -> Self {
        let mut line_starts = vec![0u32];
        for (i, b) in source.iter().enumerate() {
            if *b == b'\n' {
                line_starts.push(i as u32 + 1);
            }
        }
        Self {
            docs: Vec::new(),
            source: source.to_vec(),
            line_starts,
            namespace: None,
            uses: HashMap::new(),
            class: None,
            jumps: Vec::new(),
        }
    }

    /// The docblock that ends right before `offset` (only whitespace between).
    fn doc_before(&self, offset: u32) -> Option<String> {
        let i = self.docs.partition_point(|(end, _)| *end <= offset);
        let (end, doc) = self.docs.get(i.checked_sub(1)?)?;
        let gap = self.source.get(*end as usize..offset as usize)?;
        gap.iter().all(u8::is_ascii_whitespace).then(|| doc.clone())
    }

    fn line(&self, span: impl HasSpan) -> u32 {
        let offset = span.span().start.offset;
        match self.line_starts.binary_search(&offset) {
            Ok(i) => i as u32 + 1,
            Err(i) => i as u32,
        }
    }

    fn end_line(&self, span: impl HasSpan) -> u32 {
        let offset = span.span().end.offset;
        match self.line_starts.binary_search(&offset) {
            Ok(i) => i as u32 + 1,
            Err(i) => i as u32,
        }
    }

    fn resolve(&self, raw: &str) -> String {
        if let Some(stripped) = raw.strip_prefix('\\') {
            return stripped.to_owned();
        }
        let lower = raw.to_ascii_lowercase();
        if matches!(lower.as_str(), "self" | "static" | "parent") {
            return match (&self.class, lower.as_str()) {
                (Some(class), "self" | "static") => class.clone(),
                _ => lower,
            };
        }
        let (first, rest) = match raw.split_once('\\') {
            Some((first, rest)) => (first, Some(rest)),
            None => (raw, None),
        };
        if let Some(fqn) = self.uses.get(&first.to_ascii_lowercase()) {
            return match rest {
                Some(rest) => format!("{fqn}\\{rest}"),
                None => fqn.clone(),
            };
        }
        match &self.namespace {
            Some(ns) if !ns.is_empty() => format!("{ns}\\{raw}"),
            _ => raw.to_owned(),
        }
    }

    fn top_statement(&mut self, statement: &Statement<'_>, file: &mut File) {
        match statement {
            Statement::Namespace(namespace) => {
                self.namespace = Some(
                    namespace
                        .name
                        .as_ref()
                        .map(|n| text(n.value()))
                        .unwrap_or_default(),
                );
                self.uses.clear();
                let statements: Vec<&Statement<'_>> = match &namespace.body {
                    NamespaceBody::Implicit(body) => body.statements.iter().collect(),
                    NamespaceBody::BraceDelimited(block) => block.statements.iter().collect(),
                };
                for s in statements {
                    self.top_statement(s, file);
                }
            }
            Statement::Use(r#use) => self.record_use(r#use),
            Statement::Class(class) => {
                let fqn = self.qualify(&text(class.name.value));
                let line = self.line(class.name.span);
                let mut out = self.class_like(fqn, line, ClassKind::Class, &class.members);
                out.doc = self.doc_before(class.span().start.offset);
                out.attributes = self.attrs(&class.attribute_lists);
                for m in class.modifiers.iter() {
                    match m {
                        Modifier::Final(_) => out.modifiers.push("final".to_owned()),
                        Modifier::Abstract(_) => out.modifiers.push("abstract".to_owned()),
                        Modifier::Readonly(_) => out.modifiers.push("readonly".to_owned()),
                        _ => {}
                    }
                }
                out.extends = class
                    .extends
                    .as_ref()
                    .and_then(|e| e.types.iter().next())
                    .map(|t| self.resolve(&text(t.value())));
                out.implements = class
                    .implements
                    .as_ref()
                    .map(|i| {
                        i.types
                            .iter()
                            .map(|t| self.resolve(&text(t.value())))
                            .collect()
                    })
                    .unwrap_or_default();
                file.classes.push(out);
            }
            Statement::Trait(t) => {
                let fqn = self.qualify(&text(t.name.value));
                let line = self.line(t.name.span);
                let mut out = self.class_like(fqn, line, ClassKind::Trait, &t.members);
                out.attributes = self.attrs(&t.attribute_lists);
                file.classes.push(out);
            }
            Statement::Interface(i) => {
                let fqn = self.qualify(&text(i.name.value));
                let line = self.line(i.name.span);
                let mut out = self.class_like(fqn, line, ClassKind::Interface, &i.members);
                out.doc = self.doc_before(i.span().start.offset);
                out.attributes = self.attrs(&i.attribute_lists);
                out.parents = i
                    .extends
                    .as_ref()
                    .map(|e| {
                        e.types
                            .iter()
                            .map(|t| self.resolve(&text(t.value())))
                            .collect()
                    })
                    .unwrap_or_default();
                file.classes.push(out);
            }
            Statement::Enum(e) => {
                let fqn = self.qualify(&text(e.name.value));
                let line = self.line(e.name.span);
                let mut out = self.class_like(fqn, line, ClassKind::Enum, &e.members);
                out.attributes = self.attrs(&e.attribute_lists);
                out.backing = e
                    .backing_type_hint
                    .as_ref()
                    .and_then(|b| self.hint(&b.hint).0);
                out.enum_implements = e
                    .implements
                    .as_ref()
                    .map(|i| {
                        i.types
                            .iter()
                            .map(|t| self.resolve(&text(t.value())))
                            .collect()
                    })
                    .unwrap_or_default();
                file.classes.push(out);
            }
            Statement::Function(function) => {
                let f = self.function(
                    text(function.name.value),
                    function.span(),
                    &function.parameter_list,
                    function.return_type_hint.as_ref(),
                    &function.body.statements.iter().collect::<Vec<_>>(),
                );
                let mut f = f;
                f.attributes = self.attrs(&function.attribute_lists);
                file.functions.push(f);
            }
            Statement::OpeningTag(_)
            | Statement::ClosingTag(_)
            | Statement::Declare(_)
            | Statement::Noop(_)
            | Statement::Inline(_) => {}
            other => {
                let s = self.statement(other);
                file.statements.extend(s);
            }
        }
    }

    fn qualify(&self, name: &str) -> String {
        match &self.namespace {
            Some(ns) if !ns.is_empty() => format!("{ns}\\{name}"),
            _ => name.to_owned(),
        }
    }

    fn record_use(&mut self, r#use: &Use<'_>) {
        let add = |this: &mut Self, prefix: Option<&str>, item: &UseItem<'_>| {
            let name = text(item.name.value());
            let name = name.trim_start_matches('\\');
            let fqn = match prefix {
                Some(prefix) => format!(
                    "{}\\{name}",
                    prefix.trim_start_matches('\\').trim_end_matches('\\')
                ),
                None => name.to_owned(),
            };
            let alias = match &item.alias {
                Some(alias) => text(alias.identifier.value),
                None => fqn.rsplit('\\').next().unwrap_or(&fqn).to_owned(),
            };
            this.uses.insert(alias.to_ascii_lowercase(), fqn);
        };
        match &r#use.items {
            UseItems::Sequence(sequence) => {
                for item in sequence.items.iter() {
                    add(self, None, item);
                }
            }
            UseItems::TypedSequence(_) | UseItems::TypedList(_) => {}
            UseItems::MixedList(list) => {
                let prefix = text(list.namespace.value());
                for item in list.items.iter() {
                    if item.r#type.is_none() {
                        add(self, Some(&prefix), &item.item);
                    }
                }
            }
        }
    }

    fn class_like(
        &mut self,
        fqn: String,
        line: u32,
        kind: ClassKind,
        members: &Sequence<'_, ClassLikeMember<'_>>,
    ) -> Class {
        let previous = self.class.replace(fqn.clone());
        let mut out = Class {
            fqn,
            line,
            kind,
            extends: None,
            implements: Vec::new(),
            enum_implements: Vec::new(),
            traits: Vec::new(),
            trait_aliases: Vec::new(),
            constants: Vec::new(),
            properties: Vec::new(),
            methods: Vec::new(),
            cases: Vec::new(),
            backing: None,
            modifiers: Vec::new(),
            hidden_constants: Vec::new(),
            parents: Vec::new(),
            doc: None,
            attributes: Vec::new(),
            hooked: Vec::new(),
        };
        for member in members.iter() {
            match member {
                ClassLikeMember::TraitUse(t) => {
                    for name in t.trait_names.iter() {
                        out.traits.push(self.resolve(&text(name.value())));
                    }
                    if let TraitUseSpecification::Concrete(s) = &t.specification {
                        for a in s.adaptations.iter() {
                            if let TraitUseAdaptation::Alias(a) = a
                                && let Some(name) = &a.alias
                            {
                                out.trait_aliases.push(text(name.value));
                            }
                        }
                    }
                }
                ClassLikeMember::Constant(c) => {
                    let hidden = c
                        .modifiers
                        .iter()
                        .any(|m| matches!(m, Modifier::Private(_) | Modifier::Protected(_)));
                    for item in c.items.iter() {
                        out.constants
                            .push((text(item.name.value), self.expr(item.value)));
                        if hidden {
                            out.hidden_constants.push(text(item.name.value));
                        }
                    }
                }
                ClassLikeMember::Property(mago_syntax::cst::Property::Plain(p)) => {
                    let is_static = p.modifiers.iter().any(|m| matches!(m, Modifier::Static(_)));
                    let (hint, nullable) = p
                        .hint
                        .as_ref()
                        .map(|h| self.hint(h))
                        .unwrap_or((None, false));
                    let readonly = p
                        .modifiers
                        .iter()
                        .any(|m| matches!(m, Modifier::Readonly(_)));
                    let visibility = visibility(p.modifiers.iter());
                    let doc = self.doc_before(p.span().start.offset);
                    let line = self.line(p.span());
                    let attributes = self.attrs(&p.attribute_lists);
                    for item in p.items.iter() {
                        let (name, default) = match item {
                            PropertyItem::Abstract(a) => (text(a.variable.name), None),
                            PropertyItem::Concrete(c) => {
                                (text(c.variable.name), Some(self.expr(c.value)))
                            }
                        };
                        out.properties.push(Property {
                            name: name.trim_start_matches('$').to_owned(),
                            is_static,
                            default,
                            hint: hint.clone(),
                            nullable,
                            readonly,
                            visibility,
                            doc: doc.clone(),
                            line,
                            attributes: attributes.clone(),
                        });
                    }
                }
                ClassLikeMember::Property(mago_syntax::cst::Property::Hooked(h)) => {
                    let name = match &h.item {
                        PropertyItem::Abstract(a) => text(a.variable.name),
                        PropertyItem::Concrete(c) => text(c.variable.name),
                    };
                    out.hooked.push(name.trim_start_matches('$').to_owned());
                }
                ClassLikeMember::EnumCase(case) => match &case.item {
                    EnumCaseItem::Unit(u) => out.cases.push((text(u.name.value), None)),
                    EnumCaseItem::Backed(b) => out
                        .cases
                        .push((text(b.name.value), Some(self.expr(b.value)))),
                },
                ClassLikeMember::Method(method) => {
                    let body: Vec<&Statement<'_>> = match &method.body {
                        MethodBody::Concrete(block) => block.statements.iter().collect(),
                        MethodBody::Abstract(_) => Vec::new(),
                    };
                    let mut f = self.function(
                        text(method.name.value),
                        method.span(),
                        &method.parameter_list,
                        method.return_type_hint.as_ref(),
                        &body,
                    );
                    f.line = self.line(method.name.span);
                    f.doc = self.doc_before(method.span().start.offset);
                    f.is_abstract = matches!(method.body, MethodBody::Abstract(_));
                    f.attributes = self.attrs(&method.attribute_lists);
                    f.is_static = method
                        .modifiers
                        .iter()
                        .any(|m| matches!(m, Modifier::Static(_)));
                    f.visibility = if method
                        .modifiers
                        .iter()
                        .any(|m| matches!(m, Modifier::Private(_)))
                    {
                        Visibility::Private
                    } else if method
                        .modifiers
                        .iter()
                        .any(|m| matches!(m, Modifier::Protected(_)))
                    {
                        Visibility::Protected
                    } else {
                        Visibility::Public
                    };
                    out.methods.push(f);
                }
            }
        }
        self.class = previous;
        out
    }

    /// A hint as `(name, nullable)`: a resolved class or a scalar keyword. Unions other than
    /// `T|null` and intersections give `None`.
    fn hint(&self, hint: &Hint<'_>) -> (Option<String>, bool) {
        match hint {
            Hint::Identifier(id) => (Some(self.resolve(&text(id.value()))), false),
            Hint::Nullable(n) => (self.hint(n.hint).0, true),
            Hint::Parenthesized(p) => self.hint(p.hint),
            Hint::Union(u) => {
                let (l, r) = (self.hint(u.left), self.hint(u.right));
                match (&l.0, &r.0) {
                    (Some(a), Some(b)) if b == "null" => (Some(a.clone()), true),
                    (Some(a), Some(b)) if a == "null" => (Some(b.clone()), true),
                    _ => (None, l.1 || r.1),
                }
            }
            Hint::Null(_) => (Some("null".to_owned()), true),
            Hint::Array(_) => (Some("array".to_owned()), false),
            Hint::Callable(_) => (Some("callable".to_owned()), false),
            Hint::Static(_) | Hint::Self_(_) => (self.class.clone(), false),
            Hint::Void(_) => (Some("void".to_owned()), false),
            Hint::Never(_) => (Some("never".to_owned()), false),
            Hint::Float(_) => (Some("float".to_owned()), false),
            Hint::Bool(_) => (Some("bool".to_owned()), false),
            Hint::Integer(_) => (Some("int".to_owned()), false),
            Hint::String(_) => (Some("string".to_owned()), false),
            Hint::Object(_) => (Some("object".to_owned()), false),
            Hint::Mixed(_) => (Some("mixed".to_owned()), false),
            Hint::Iterable(_) => (Some("iterable".to_owned()), false),
            Hint::True(_) | Hint::False(_) => (Some("bool".to_owned()), false),
            _ => (None, false),
        }
    }

    fn return_hint(&self, hint: &FunctionLikeReturnTypeHint<'_>) -> Option<String> {
        let (name, nullable) = self.hint(&hint.hint);
        name.map(|name| if nullable { format!("?{name}") } else { name })
    }

    fn function(
        &mut self,
        name: String,
        span: mago_span::Span,
        params: &FunctionLikeParameterList<'_>,
        returns: Option<&FunctionLikeReturnTypeHint<'_>>,
        body: &[&Statement<'_>],
    ) -> FunctionLike {
        let params = self.params(params);
        let returns = returns.and_then(|r| self.return_hint(r));
        let jumps = std::mem::take(&mut self.jumps);
        let mut stmts = Vec::new();
        for s in body {
            stmts.extend(self.statement(s));
        }
        self.jumps = jumps;
        FunctionLike {
            name,
            line: self.line(span),
            end_line: self.end_line(span),
            params,
            returns,
            body: stmts,
            is_static: false,
            visibility: Visibility::Public,
            uses: Vec::new(),
            arrow: false,
            doc: None,
            is_abstract: false,
            attributes: Vec::new(),
        }
    }

    fn params(&mut self, list: &FunctionLikeParameterList<'_>) -> Vec<Param> {
        list.parameters
            .iter()
            .map(|p| {
                let (hint, nullable) = p
                    .hint
                    .as_ref()
                    .map(|h| self.hint(h))
                    .unwrap_or((None, false));
                let promoted = (!p.modifiers.is_empty()).then(|| visibility(p.modifiers.iter()));
                Param {
                    name: text(p.variable.name).trim_start_matches('$').to_owned(),
                    union: p.hint.is_some() && hint.is_none(),
                    hint,
                    nullable,
                    default: p.default_value.as_ref().map(|d| self.expr(d.value)),
                    variadic: p.ellipsis.is_some(),
                    by_ref: p.ampersand.is_some(),
                    promoted,
                    readonly: p
                        .modifiers
                        .iter()
                        .any(|m| matches!(m, Modifier::Readonly(_))),
                    doc: self.doc_before(p.span().start.offset),
                    attributes: self.attrs(&p.attribute_lists),
                }
            })
            .collect()
    }

    fn block(&mut self, statement: &Statement<'_>) -> Vec<Stmt> {
        match statement {
            Statement::Block(block) => block
                .statements
                .iter()
                .flat_map(|s| self.statement(s))
                .collect(),
            other => self.statement(other),
        }
    }

    fn statements(&mut self, seq: &Sequence<'_, Statement<'_>>) -> Vec<Stmt> {
        seq.iter().flat_map(|s| self.statement(s)).collect()
    }

    fn statement(&mut self, statement: &Statement<'_>) -> Vec<Stmt> {
        let line = self.line(statement.span());
        let one = |s: Stmt| vec![s];
        match statement {
            Statement::Expression(e) => one(Stmt::Expr(line, self.expr(e.expression))),
            Statement::Return(r) => one(Stmt::Return(line, r.value.map(|v| self.expr(v)))),
            Statement::Block(block) => self.statements(&block.statements),
            Statement::If(r#if) => {
                let mut branches = Vec::new();
                let mut otherwise = None;
                match &r#if.body {
                    IfBody::Statement(body) => {
                        branches.push((self.expr(r#if.condition), self.block(body.statement)));
                        for clause in body.else_if_clauses.iter() {
                            branches
                                .push((self.expr(clause.condition), self.block(clause.statement)));
                        }
                        if let Some(e) = &body.else_clause {
                            otherwise = Some(self.block(e.statement));
                        }
                    }
                    IfBody::ColonDelimited(body) => {
                        branches
                            .push((self.expr(r#if.condition), self.statements(&body.statements)));
                        for clause in body.else_if_clauses.iter() {
                            branches.push((
                                self.expr(clause.condition),
                                self.statements(&clause.statements),
                            ));
                        }
                        if let Some(e) = &body.else_clause {
                            otherwise = Some(self.statements(&e.statements));
                        }
                    }
                }
                one(Stmt::If {
                    line,
                    branches,
                    otherwise,
                })
            }
            Statement::Foreach(f) => {
                let (key, value) = match &f.target {
                    ForeachTarget::Value(v) => (None, self.expr(v.value)),
                    ForeachTarget::KeyValue(kv) => (Some(self.expr(kv.key)), self.expr(kv.value)),
                };
                self.jumps.push(Frame::Loop);
                let body = match &f.body {
                    ForeachBody::Statement(s) => self.block(s),
                    ForeachBody::ColonDelimited(b) => self.statements(&b.statements),
                };
                self.jumps.pop();
                one(Stmt::Foreach {
                    line,
                    subject: self.expr(f.expression),
                    key,
                    value,
                    body,
                })
            }
            Statement::While(w) => {
                self.jumps.push(Frame::Loop);
                let body = match &w.body {
                    WhileBody::Statement(s) => self.block(s),
                    WhileBody::ColonDelimited(b) => self.statements(&b.statements),
                };
                self.jumps.pop();
                one(Stmt::While {
                    line,
                    cond: self.expr(w.condition),
                    body,
                })
            }
            Statement::Try(t) => {
                let body = self.statements(&t.block.statements);
                let catches = t
                    .catch_clauses
                    .iter()
                    .map(|c| {
                        let mut classes = Vec::new();
                        self.hint_classes(&c.hint, &mut classes);
                        Catch {
                            classes,
                            var: c
                                .variable
                                .as_ref()
                                .map(|v| text(v.name).trim_start_matches('$').to_owned()),
                            body: self.statements(&c.block.statements),
                        }
                    })
                    .collect();
                let finally = t
                    .finally_clause
                    .as_ref()
                    .map(|f| self.statements(&f.block.statements));
                one(Stmt::Try {
                    line,
                    body,
                    catches,
                    finally,
                })
            }
            Statement::Echo(e) => one(Stmt::Echo(
                line,
                e.values.iter().map(|v| self.expr(v)).collect(),
            )),
            Statement::Unset(u) => one(Stmt::Unset(
                line,
                u.values.iter().map(|v| self.expr(v)).collect(),
            )),
            Statement::Break(b) => one(self.jump(line, "break", b.level)),
            Statement::Continue(c) => one(self.jump(line, "continue", c.level)),
            Statement::Noop(_)
            | Statement::OpeningTag(_)
            | Statement::ClosingTag(_)
            | Statement::Declare(_) => Vec::new(),
            Statement::Use(u) => {
                self.record_use(u);
                Vec::new()
            }
            Statement::For(f) => self.for_loop(line, f),
            Statement::DoWhile(_) => one(Stmt::Unsupported(line, "do-while".to_owned())),
            Statement::Switch(sw) => one(self.switch(line, sw)),
            Statement::Global(_) => one(Stmt::Unsupported(line, "global".to_owned())),
            Statement::Static(_) => one(Stmt::Unsupported(line, "static variable".to_owned())),
            Statement::Goto(_) | Statement::Label(_) => {
                one(Stmt::Unsupported(line, "goto".to_owned()))
            }
            Statement::Inline(_) | Statement::EchoTag(_) => {
                one(Stmt::Unsupported(line, "inline HTML".to_owned()))
            }
            Statement::Class(_)
            | Statement::Interface(_)
            | Statement::Trait(_)
            | Statement::Enum(_) => one(Stmt::Unsupported(
                line,
                "nested class declaration".to_owned(),
            )),
            Statement::Function(_) => one(Stmt::Unsupported(
                line,
                "nested function declaration".to_owned(),
            )),
            Statement::Constant(_) => one(Stmt::Unsupported(line, "const".to_owned())),
            Statement::HaltCompiler(_) => Vec::new(),
            Statement::Namespace(_) => one(Stmt::Unsupported(line, "namespace".to_owned())),
            _ => one(Stmt::Unsupported(line, "statement".to_owned())),
        }
    }

    /// `break n;` / `continue n;` by what it leaves (the frames around it). A level-1 jump of a
    /// loop is `Stmt::Break` / `Stmt::Continue`. In a `switch` case (v0.12): `break` leaves the
    /// `switch` (`Stmt::Break`, which [`Self::switch`] removes or rejects); `continue` there acts
    /// like `break` in PHP and stays unsupported; `break 2` / `continue 2` leave the loop right
    /// around the `switch` (markers the rewrite turns into that loop's jump). Any other level is
    /// unsupported (`Stmt::Break` / `Stmt::Continue` can't say it).
    fn jump(&self, line: u32, keyword: &str, level: Option<&Expression<'_>>) -> Stmt {
        let plain = if keyword == "break" {
            Stmt::Break(line)
        } else {
            Stmt::Continue(line)
        };
        let n = loop_level(level);
        let innermost = self.jumps.last().copied();
        match (n, innermost) {
            // No frame recorded (a statement converted on its own): as before v0.12.
            (Some(1), None | Some(Frame::Loop)) => plain,
            (Some(1), Some(Frame::Switch)) if keyword == "break" => plain,
            (Some(1), Some(Frame::Switch)) => Stmt::Unsupported(
                line,
                "continue in a switch (PHP: it acts like break)".to_owned(),
            ),
            (Some(2), Some(Frame::Switch))
                if self.jumps.len() >= 2 && self.jumps[self.jumps.len() - 2] == Frame::Loop =>
            {
                Stmt::Unsupported(
                    line,
                    if keyword == "break" {
                        OUTER_BREAK
                    } else {
                        OUTER_CONTINUE
                    }
                    .to_owned(),
                )
            }
            _ => Stmt::Unsupported(line, format!("{keyword} with a level other than 1")),
        }
    }

    /// `switch ($var) { case A: ..; break; ... default: .. }` as an `if` chain (v0.12): each
    /// group of labels with a body is `$var == A || $var == B` (PHP's loose comparison, in the
    /// cases' order), the `default` group the `else`. Exact when the subject is a variable (PHP
    /// reads it once; the chain reads it per label), no non-empty case falls through into the
    /// next (each ends with `break`, `return`, `throw`, `continue 2` or `break 2`), a `break` sits
    /// only at a case's end, and `default` has its own body. Otherwise the `switch` is
    /// unsupported as a whole.
    fn switch(&mut self, line: u32, sw: &Switch<'_>) -> Stmt {
        let subject = self.expr(sw.expression);
        if !matches!(subject, Expr::Var(_)) {
            return Stmt::Unsupported(line, "switch on a value that isn't a variable".to_owned());
        }
        self.jumps.push(Frame::Switch);
        let cases: Vec<(Option<Expr>, Vec<Stmt>)> = sw
            .body
            .cases()
            .iter()
            .map(|c| match c {
                SwitchCase::Expression(c) => (
                    Some(self.expr(c.expression)),
                    self.statements(&c.statements),
                ),
                SwitchCase::Default(d) => (None, self.statements(&d.statements)),
            })
            .collect();
        self.jumps.pop();
        let unsupported = |why: &str| Stmt::Unsupported(line, format!("switch: {why}"));
        // Labels gathered until a case with statements: one group.
        let mut groups: Vec<(Vec<Option<Expr>>, Vec<Stmt>)> = Vec::new();
        let mut labels: Vec<Option<Expr>> = Vec::new();
        for (label, body) in cases {
            labels.push(label);
            if !body.is_empty() {
                groups.push((std::mem::take(&mut labels), body));
            }
        }
        if !labels.is_empty() {
            groups.push((labels, Vec::new()));
        }
        let last = groups.len().saturating_sub(1);
        let mut branches = Vec::new();
        let mut otherwise = None;
        for (i, (labels, mut body)) in groups.into_iter().enumerate() {
            if matches!(body.last(), Some(Stmt::Break(_))) {
                body.pop();
            } else if i != last && !body.last().is_some_and(leaves_case) {
                return unsupported("a case that falls through into the next");
            }
            if body.iter().any(breaks_switch) {
                return unsupported("a break before the end of its case");
            }
            lower_outer_jumps(&mut body);
            if labels.iter().any(Option::is_none) {
                if labels.len() > 1 {
                    return unsupported("default sharing a body with a case");
                }
                otherwise = Some(body);
                continue;
            }
            let mut cond: Option<Expr> = None;
            for label in labels.into_iter().flatten() {
                let test = Expr::Binary(BinOp::Eq, Box::new(subject.clone()), Box::new(label));
                cond = Some(match cond {
                    None => test,
                    Some(c) => Expr::Binary(BinOp::Or, Box::new(c), Box::new(test)),
                });
            }
            if let Some(c) = cond {
                branches.push((c, body));
            }
        }
        if branches.is_empty() {
            return match otherwise {
                Some(body) => Stmt::If {
                    line,
                    branches: vec![(Expr::Bool(true), body)],
                    otherwise: None,
                },
                None => Stmt::Expr(line, subject),
            };
        }
        Stmt::If {
            line,
            branches,
            otherwise,
        }
    }

    /// `for (init; cond; step) body` as `init; while (cond) { body; step; }`. A `continue` of the
    /// loop runs `step` before the next test in PHP, so `step` is copied in front of each one
    /// (v0.12; the copies count as expressions of the body). A `continue` inside a `try` stays
    /// unsupported (`step` would run inside the `try`, its `catch` and before its `finally`), and
    /// so does more than one condition.
    fn for_loop(&mut self, line: u32, f: &For<'_>) -> Vec<Stmt> {
        self.jumps.push(Frame::Loop);
        let body = match &f.body {
            ForBody::Statement(s) => self.block(s),
            ForBody::ColonDelimited(b) => self.statements(&b.statements),
        };
        self.jumps.pop();
        if f.conditions.len() > 1 {
            return vec![Stmt::Unsupported(
                line,
                "for with several conditions".to_owned(),
            )];
        }
        let step: Vec<Stmt> = f
            .increments
            .iter()
            .map(|e| Stmt::Expr(line, self.expr(e)))
            .collect();
        let mut body = body;
        if body.iter().any(continues) && !step_before_continue(&mut body, &step) {
            return vec![Stmt::Unsupported(
                line,
                "for with a continue inside a try".to_owned(),
            )];
        }
        let mut out: Vec<Stmt> = f
            .initializations
            .iter()
            .map(|e| Stmt::Expr(line, self.expr(e)))
            .collect();
        let cond = f
            .conditions
            .iter()
            .next()
            .map(|e| self.expr(e))
            .unwrap_or(Expr::Bool(true));
        body.extend(step);
        out.push(Stmt::While { line, cond, body });
        out
    }

    fn hint_classes(&self, hint: &Hint<'_>, out: &mut Vec<String>) {
        match hint {
            Hint::Union(u) => {
                self.hint_classes(u.left, out);
                self.hint_classes(u.right, out);
            }
            Hint::Identifier(id) => out.push(self.resolve(&text(id.value()))),
            _ => {}
        }
    }

    fn args(&mut self, list: &ArgumentList<'_>) -> Vec<Arg> {
        list.arguments
            .iter()
            .map(|a| match a {
                Argument::Positional(p) => Arg {
                    name: None,
                    value: self.expr(p.value),
                    spread: p.ellipsis.is_some(),
                },
                Argument::Named(n) => Arg {
                    name: Some(text(n.name.value)),
                    value: self.expr(n.value),
                    spread: false,
                },
            })
            .collect()
    }

    /// The attributes of a declaration, in source order (`Attr`).
    fn attrs(&mut self, lists: &Sequence<'_, AttributeList<'_>>) -> Vec<Attr> {
        let mut out = Vec::new();
        for list in lists.iter() {
            for a in list.attributes.iter() {
                let mut args = Vec::new();
                if let Some(l) = &a.argument_list {
                    for p in l.arguments.iter() {
                        args.push(match p {
                            PartialArgument::Positional(p) => Arg {
                                name: None,
                                value: self.expr(p.value),
                                spread: p.ellipsis.is_some(),
                            },
                            PartialArgument::Named(n) => Arg {
                                name: Some(text(n.name.value)),
                                value: self.expr(n.value),
                                spread: false,
                            },
                            _ => Arg {
                                name: None,
                                value: Expr::Unsupported("argument placeholder".to_owned()),
                                spread: false,
                            },
                        });
                    }
                }
                out.push(Attr {
                    name: self.resolve(&text(a.name.value())),
                    args,
                    line: self.line(a.span()),
                });
            }
        }
        out
    }

    fn class_ref(&self, e: &Expression<'_>) -> Option<String> {
        match e {
            Expression::Identifier(id) => Some(self.resolve(&text(id.value()))),
            Expression::Self_(_) | Expression::Static(_) => self.class.clone(),
            Expression::Parent(_) => Some("parent".to_owned()),
            _ => None,
        }
    }

    fn member(&mut self, selector: &ClassLikeMemberSelector<'_>) -> Option<String> {
        match selector {
            ClassLikeMemberSelector::Identifier(id) => Some(text(id.value)),
            _ => None,
        }
    }

    fn array_items(
        &mut self,
        elements: &TokenSeparatedSequence<'_, ArrayElement<'_>>,
    ) -> Vec<ArrayItem> {
        let mut items = Vec::new();
        for element in elements.iter() {
            match element {
                ArrayElement::KeyValue(kv) => items.push(ArrayItem {
                    key: Some(self.expr(kv.key)),
                    value: self.expr(kv.value),
                    spread: false,
                }),
                ArrayElement::Value(v) => items.push(ArrayItem {
                    key: None,
                    value: self.expr(v.value),
                    spread: false,
                }),
                ArrayElement::Variadic(v) => items.push(ArrayItem {
                    key: None,
                    value: self.expr(v.value),
                    spread: true,
                }),
                ArrayElement::Missing(_) => {}
            }
        }
        items
    }

    fn string_parts(&mut self, parts: &Sequence<'_, StringPart<'_>>) -> Expr {
        let mut out = Vec::new();
        for part in parts.iter() {
            match part {
                StringPart::Literal(l) => {
                    let s = l.value.map(text).unwrap_or_else(|| text(l.raw));
                    out.push(Expr::Str(s));
                }
                StringPart::Expression(e) => out.push(self.expr(e)),
                StringPart::BracedExpression(b) => out.push(self.expr(b.expression)),
            }
        }
        Expr::Interp(out)
    }

    fn expr(&mut self, e: &Expression<'_>) -> Expr {
        match e {
            Expression::Literal(Literal::String(s)) => {
                Expr::Str(s.value.map(text).unwrap_or_else(|| text(s.raw)))
            }
            Expression::Literal(Literal::Integer(i)) => match i.value {
                Some(v) if v <= i64::MAX as u64 => Expr::Int(v as i64),
                _ => Expr::Unsupported("integer literal out of range".to_owned()),
            },
            Expression::Literal(Literal::Float(f)) => Expr::Float(f.value.into_inner()),
            Expression::Literal(Literal::True(_)) => Expr::Bool(true),
            Expression::Literal(Literal::False(_)) => Expr::Bool(false),
            Expression::Literal(Literal::Null(_)) => Expr::Null,
            Expression::CompositeString(CompositeString::Interpolated(s)) => {
                self.string_parts(&s.parts)
            }
            Expression::CompositeString(CompositeString::Document(d)) => {
                self.string_parts(&d.parts)
            }
            Expression::CompositeString(CompositeString::ShellExecute(_)) => {
                Expr::Unsupported("shell-exec backticks".to_owned())
            }
            Expression::Parenthesized(p) => self.expr(p.expression),
            Expression::Array(a) => array_literal(self.array_items(&a.elements)),
            Expression::LegacyArray(a) => array_literal(self.array_items(&a.elements)),
            Expression::Variable(Variable::Direct(v)) => {
                let name = text(v.name);
                let name = name.trim_start_matches('$');
                Expr::Var(name.to_owned())
            }
            Expression::Variable(_) => Expr::Unsupported("variable variable".to_owned()),
            Expression::ConstantAccess(c) => {
                let name = text(c.name.value());
                Expr::Const(name.trim_start_matches('\\').to_owned())
            }
            Expression::Identifier(id) => {
                Expr::Const(text(id.value()).trim_start_matches('\\').to_owned())
            }
            Expression::Call(Call::Function(call)) => {
                let args = self.args(&call.argument_list);
                match call.function {
                    Expression::Identifier(id) => {
                        let raw = text(id.value());
                        let name = raw.rsplit('\\').next().unwrap_or(&raw).to_ascii_lowercase();
                        let args = crate::php_args::placed(&name, args);
                        Expr::Call(name, args)
                    }
                    Expression::Variable(Variable::Direct(v)) => {
                        let name = text(v.name);
                        Expr::VarCall(name.trim_start_matches('$').to_owned(), args)
                    }
                    _ => Expr::Unsupported("dynamic function call".to_owned()),
                }
            }
            Expression::Call(Call::Method(call)) => match self.member(&call.method) {
                Some(method) => Expr::MethodCall {
                    object: Box::new(self.expr(call.object)),
                    method,
                    args: self.args(&call.argument_list),
                    nullsafe: false,
                },
                None => Expr::Unsupported("dynamic method call".to_owned()),
            },
            Expression::Call(Call::NullSafeMethod(call)) => match self.member(&call.method) {
                Some(method) => Expr::MethodCall {
                    object: Box::new(self.expr(call.object)),
                    method,
                    args: self.args(&call.argument_list),
                    nullsafe: true,
                },
                None => Expr::Unsupported("dynamic method call".to_owned()),
            },
            Expression::Call(Call::StaticMethod(call)) => {
                match (self.class_ref(call.class), self.member(&call.method)) {
                    (Some(class), Some(method)) => Expr::StaticCall {
                        class,
                        method,
                        args: self.args(&call.argument_list),
                    },
                    (None, Some(method)) => match call.class {
                        Expression::Variable(Variable::Direct(v)) => Expr::VarStaticCall {
                            var: text(v.name).trim_start_matches('$').to_owned(),
                            method,
                            args: self.args(&call.argument_list),
                        },
                        _ => Expr::Unsupported("dynamic static call".to_owned()),
                    },
                    _ => Expr::Unsupported("dynamic static call".to_owned()),
                }
            }
            Expression::Access(Access::Property(a)) => match self.member(&a.property) {
                Some(name) => Expr::Prop {
                    object: Box::new(self.expr(a.object)),
                    name,
                    nullsafe: false,
                },
                None => Expr::Unsupported("dynamic property".to_owned()),
            },
            Expression::Access(Access::NullSafeProperty(a)) => match self.member(&a.property) {
                Some(name) => Expr::Prop {
                    object: Box::new(self.expr(a.object)),
                    name,
                    nullsafe: true,
                },
                None => Expr::Unsupported("dynamic property".to_owned()),
            },
            Expression::Access(Access::StaticProperty(a)) => {
                match (self.class_ref(a.class), &a.property) {
                    (Some(class), Variable::Direct(v)) => Expr::StaticProp {
                        class,
                        name: text(v.name).trim_start_matches('$').to_owned(),
                    },
                    _ => Expr::Unsupported("dynamic static property".to_owned()),
                }
            }
            Expression::Access(Access::ClassConstant(a)) => {
                let constant = match &a.constant {
                    ClassLikeConstantSelector::Identifier(id) => Some(text(id.value)),
                    _ => None,
                };
                match (self.class_ref(a.class), constant) {
                    (Some(class), Some(c)) if c.eq_ignore_ascii_case("class") => {
                        Expr::ClassName(class)
                    }
                    (Some(class), Some(c)) => Expr::ClassConst(class, c),
                    // `$object::class` is `get_class($object)` (PHP 8): the object's class, and a
                    // `TypeError` for anything that isn't an object, either way.
                    (None, Some(c)) if c.eq_ignore_ascii_case("class") => match a.class {
                        Expression::Variable(Variable::Direct(v)) => Expr::Call(
                            "get_class".to_owned(),
                            vec![Arg {
                                name: None,
                                value: Expr::Var(text(v.name).trim_start_matches('$').to_owned()),
                                spread: false,
                            }],
                        ),
                        _ => Expr::Unsupported("dynamic class constant".to_owned()),
                    },
                    _ => Expr::Unsupported("dynamic class constant".to_owned()),
                }
            }
            Expression::ArrayAccess(a) => Expr::Index(
                Box::new(self.expr(a.array)),
                Some(Box::new(self.expr(a.index))),
            ),
            Expression::ArrayAppend(a) => Expr::Index(Box::new(self.expr(a.array)), None),
            Expression::Instantiation(i) => match self.class_ref(i.class) {
                Some(class) => Expr::New {
                    class,
                    args: i
                        .argument_list
                        .as_ref()
                        .map(|a| self.args(a))
                        .unwrap_or_default(),
                },
                None if matches!(i.class, Expression::AnonymousClass(_)) => {
                    Expr::Unsupported("anonymous class".to_owned())
                }
                None => Expr::Unsupported("dynamic new".to_owned()),
            },
            Expression::Binary(b) => {
                let op = match &b.operator {
                    BinaryOperator::Addition(_) => BinOp::Add,
                    BinaryOperator::Subtraction(_) => BinOp::Sub,
                    BinaryOperator::Multiplication(_) => BinOp::Mul,
                    BinaryOperator::Division(_) => BinOp::Div,
                    BinaryOperator::Modulo(_) => BinOp::Mod,
                    BinaryOperator::Exponentiation(_) => BinOp::Pow,
                    BinaryOperator::BitwiseAnd(_) => BinOp::BitAnd,
                    BinaryOperator::BitwiseOr(_) => BinOp::BitOr,
                    BinaryOperator::BitwiseXor(_) => BinOp::BitXor,
                    BinaryOperator::LeftShift(_) => BinOp::Shl,
                    BinaryOperator::RightShift(_) => BinOp::Shr,
                    BinaryOperator::NullCoalesce(_) => BinOp::Coalesce,
                    BinaryOperator::Equal(_) => BinOp::Eq,
                    BinaryOperator::NotEqual(_) | BinaryOperator::AngledNotEqual(_) => BinOp::NotEq,
                    BinaryOperator::Identical(_) => BinOp::Identical,
                    BinaryOperator::NotIdentical(_) => BinOp::NotIdentical,
                    BinaryOperator::LessThan(_) => BinOp::Lt,
                    BinaryOperator::LessThanOrEqual(_) => BinOp::Le,
                    BinaryOperator::GreaterThan(_) => BinOp::Gt,
                    BinaryOperator::GreaterThanOrEqual(_) => BinOp::Ge,
                    BinaryOperator::Spaceship(_) => BinOp::Spaceship,
                    BinaryOperator::StringConcat(_) => BinOp::Concat,
                    BinaryOperator::Instanceof(_) => BinOp::Instanceof,
                    BinaryOperator::And(_) | BinaryOperator::LowAnd(_) => BinOp::And,
                    BinaryOperator::Or(_) | BinaryOperator::LowOr(_) => BinOp::Or,
                    BinaryOperator::LowXor(_) => BinOp::Xor,
                };
                let rhs = if op == BinOp::Instanceof {
                    match self.class_ref(b.rhs) {
                        Some(c) => Expr::ClassName(c),
                        None => self.expr(b.rhs),
                    }
                } else {
                    self.expr(b.rhs)
                };
                Expr::Binary(op, Box::new(self.expr(b.lhs)), Box::new(rhs))
            }
            Expression::UnaryPrefix(u) => {
                let op =
                    match &u.operator {
                        UnaryPrefixOperator::ErrorControl(_) => UnOp::Silence,
                        UnaryPrefixOperator::Reference(_) => UnOp::Reference,
                        UnaryPrefixOperator::ArrayCast(..) => UnOp::CastArray,
                        UnaryPrefixOperator::BoolCast(..)
                        | UnaryPrefixOperator::BooleanCast(..) => UnOp::CastBool,
                        UnaryPrefixOperator::DoubleCast(..)
                        | UnaryPrefixOperator::RealCast(..)
                        | UnaryPrefixOperator::FloatCast(..) => UnOp::CastFloat,
                        UnaryPrefixOperator::IntCast(..) | UnaryPrefixOperator::IntegerCast(..) => {
                            UnOp::CastInt
                        }
                        UnaryPrefixOperator::ObjectCast(..) => UnOp::CastObject,
                        UnaryPrefixOperator::StringCast(..)
                        | UnaryPrefixOperator::BinaryCast(..) => UnOp::CastString,
                        UnaryPrefixOperator::UnsetCast(..) | UnaryPrefixOperator::VoidCast(..) => {
                            UnOp::CastOther
                        }
                        UnaryPrefixOperator::BitwiseNot(_) => UnOp::BitNot,
                        UnaryPrefixOperator::Not(_) => UnOp::Not,
                        UnaryPrefixOperator::PreIncrement(_) => UnOp::PreInc,
                        UnaryPrefixOperator::PreDecrement(_) => UnOp::PreDec,
                        UnaryPrefixOperator::Plus(_) => UnOp::Plus,
                        UnaryPrefixOperator::Negation(_) => UnOp::Neg,
                    };
                let operand = self.expr(u.operand);
                match (op, &operand) {
                    (UnOp::Neg, Expr::Int(i)) => Expr::Int(-i),
                    (UnOp::Neg, Expr::Float(f)) => Expr::Float(-f),
                    _ => Expr::Unary(op, Box::new(operand)),
                }
            }
            Expression::UnaryPostfix(u) => {
                let op = match u.operator {
                    UnaryPostfixOperator::PostIncrement(_) => UnOp::PostInc,
                    UnaryPostfixOperator::PostDecrement(_) => UnOp::PostDec,
                };
                Expr::Unary(op, Box::new(self.expr(u.operand)))
            }
            Expression::Assignment(a) => {
                let op = match a.operator {
                    AssignmentOperator::Assign(_) => AssignOp::Assign,
                    AssignmentOperator::Addition(_) => AssignOp::Add,
                    AssignmentOperator::Subtraction(_) => AssignOp::Sub,
                    AssignmentOperator::Multiplication(_) => AssignOp::Mul,
                    AssignmentOperator::Division(_) => AssignOp::Div,
                    AssignmentOperator::Modulo(_) => AssignOp::Mod,
                    AssignmentOperator::Exponentiation(_) => AssignOp::Pow,
                    AssignmentOperator::Concat(_) => AssignOp::Concat,
                    AssignmentOperator::Coalesce(_) => AssignOp::Coalesce,
                    _ => AssignOp::Other,
                };
                Expr::Assign {
                    op,
                    target: Box::new(self.expr(a.lhs)),
                    value: Box::new(self.expr(a.rhs)),
                }
            }
            Expression::Conditional(c) => Expr::Ternary {
                cond: Box::new(self.expr(c.condition)),
                then: c.then.map(|t| Box::new(self.expr(t))),
                otherwise: Box::new(self.expr(c.r#else)),
            },
            Expression::Closure(c) => {
                let mut f = self.function(
                    "{closure}".to_owned(),
                    c.span(),
                    &c.parameter_list,
                    c.return_type_hint.as_ref(),
                    &c.body.statements.iter().collect::<Vec<_>>(),
                );
                f.is_static = c.r#static.is_some();
                f.attributes = self.attrs(&c.attribute_lists);
                f.uses = c
                    .use_clause
                    .as_ref()
                    .map(|u| {
                        u.variables
                            .iter()
                            .map(|v| text(v.variable.name).trim_start_matches('$').to_owned())
                            .collect()
                    })
                    .unwrap_or_default();
                Expr::Closure(Box::new(f))
            }
            Expression::ArrowFunction(a) => {
                let params = self.params(&a.parameter_list);
                let returns = a
                    .return_type_hint
                    .as_ref()
                    .and_then(|r| self.return_hint(r));
                let line = self.line(a.span());
                let jumps = std::mem::take(&mut self.jumps);
                let body = vec![Stmt::Return(
                    self.line(a.expression.span()),
                    Some(self.expr(a.expression)),
                )];
                self.jumps = jumps;
                Expr::Closure(Box::new(FunctionLike {
                    name: "{closure}".to_owned(),
                    line,
                    end_line: self.end_line(a.span()),
                    params,
                    returns,
                    body,
                    is_static: a.r#static.is_some(),
                    visibility: Visibility::Public,
                    uses: Vec::new(),
                    arrow: true,
                    doc: None,
                    is_abstract: false,
                    attributes: self.attrs(&a.attribute_lists),
                }))
            }
            Expression::Construct(Construct::Isset(i)) => {
                Expr::Isset(i.values.iter().map(|v| self.expr(v)).collect())
            }
            Expression::Construct(Construct::Empty(e)) => Expr::Empty(Box::new(self.expr(e.value))),
            Expression::Construct(Construct::Exit(_) | Construct::Die(_)) => {
                Expr::Unsupported("exit".to_owned())
            }
            Expression::Construct(Construct::Eval(_)) => Expr::Unsupported("eval".to_owned()),
            Expression::Construct(Construct::Print(p)) => Expr::Call(
                "print".to_owned(),
                vec![Arg {
                    name: None,
                    value: self.expr(p.value),
                    spread: false,
                }],
            ),
            Expression::Construct(_) => Expr::Unsupported("include/require".to_owned()),
            Expression::Match(m) => {
                let subject = Box::new(self.expr(m.expression));
                let arms = m
                    .arms
                    .iter()
                    .map(|arm| match arm {
                        mago_syntax::cst::MatchArm::Expression(a) => MatchArm {
                            conditions: Some(a.conditions.iter().map(|c| self.expr(c)).collect()),
                            value: self.expr(a.expression),
                        },
                        mago_syntax::cst::MatchArm::Default(d) => MatchArm {
                            conditions: None,
                            value: self.expr(d.expression),
                        },
                    })
                    .collect();
                Expr::Match { subject, arms }
            }
            Expression::Throw(t) => Expr::Throw(Box::new(self.expr(t.exception))),
            Expression::Static(_) | Expression::Self_(_) => match &self.class {
                Some(c) => Expr::ClassName(c.clone()),
                None => Expr::Unsupported("self outside a class".to_owned()),
            },
            Expression::Parent(_) => Expr::Unsupported("parent".to_owned()),
            // `__DIR__` and `__FILE__` (v0.11): a provider's view path is built from them
            // (`view_ns.rs`); the other magic constants aren't read yet.
            Expression::MagicConstant(MagicConstant::Directory(_)) => {
                Expr::Const("__DIR__".to_owned())
            }
            Expression::MagicConstant(MagicConstant::File(_)) => Expr::Const("__FILE__".to_owned()),
            Expression::MagicConstant(_) => Expr::Unsupported("magic constant".to_owned()),
            Expression::Clone(_) => Expr::Unsupported("clone".to_owned()),
            Expression::Yield(_) => Expr::Unsupported("yield".to_owned()),
            Expression::List(_) => Expr::Unsupported("list() destructuring".to_owned()),
            Expression::AnonymousClass(_) => Expr::Unsupported("anonymous class".to_owned()),
            Expression::PartialApplication(_) => {
                Expr::Unsupported("first-class callable".to_owned())
            }
            Expression::Pipe(_) => Expr::Unsupported("pipe operator".to_owned()),
            Expression::Error(_) => Expr::Unsupported("parse error".to_owned()),
            _ => Expr::Unsupported("expression".to_owned()),
        }
    }
}

/// A file's source, read lossily, with `$this` normalised: `Var("this")`.
pub fn is_this(e: &Expr) -> bool {
    matches!(e, Expr::Var(v) if v == "this")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every attribute is kept where it stands (class, method, property, parameter, function,
    /// closure), its name resolved through the file's `use` imports and namespace and its
    /// arguments converted; a hooked property is kept by name.
    #[test]
    fn keeps_attributes_where_they_stand() {
        let file = parse(
            br#"<?php
namespace App\Models;
use Illuminate\Database\Eloquent\Attributes\Hidden;
use Illuminate\Database\Eloquent\Attributes as A;
use Illuminate\Database\Eloquent\Model;
#[Hidden(['password', 'token']), A\Table(keyType: 'string')]
#[Audited]
class Coat extends Model {
    #[\Override]
    protected function casts(): array { return []; }
    #[A\Initialize]
    public function prime(#[\SensitiveParameter] string $secret): void {}
    #[Marked(1)]
    protected $guarded = [];
    public array $visible {
        get => ['id'];
    }
}
#[Pure]
function helper() { return fn (#[Tagged('x')] $v) => $v; }
"#,
        );
        assert_eq!(file.parse_errors, 0);
        let coat = file.class("App\\Models\\Coat").unwrap();
        let names = |attrs: &[Attr]| attrs.iter().map(|a| a.name.clone()).collect::<Vec<_>>();
        assert_eq!(
            names(&coat.attributes),
            [
                "Illuminate\\Database\\Eloquent\\Attributes\\Hidden",
                "Illuminate\\Database\\Eloquent\\Attributes\\Table",
                "App\\Models\\Audited",
            ]
        );
        let Expr::Array(items) = &coat.attributes[0].args[0].value else {
            panic!("{:?}", coat.attributes[0].args)
        };
        assert_eq!(items.len(), 2);
        assert_eq!(coat.attributes[1].args[0].name.as_deref(), Some("keyType"));
        assert_eq!(
            coat.attributes[1].args[0].value,
            Expr::Str("string".to_owned())
        );
        assert_eq!(
            names(&coat.method("casts").unwrap().attributes),
            ["Override"]
        );
        let prime = coat.method("prime").unwrap();
        assert_eq!(
            names(&prime.attributes),
            ["Illuminate\\Database\\Eloquent\\Attributes\\Initialize"]
        );
        assert_eq!(names(&prime.params[0].attributes), ["SensitiveParameter"]);
        let guarded = coat
            .properties
            .iter()
            .find(|p| p.name == "guarded")
            .unwrap();
        assert_eq!(names(&guarded.attributes), ["App\\Models\\Marked"]);
        assert_eq!(coat.hooked, ["visible"]);
        assert!(coat.properties.iter().all(|p| p.name != "visible"));
        let helper = file.functions.iter().find(|f| f.name == "helper").unwrap();
        assert_eq!(names(&helper.attributes), ["App\\Models\\Pure"]);
        let Some(Stmt::Return(_, Some(Expr::Closure(arrow)))) = helper.body.first() else {
            panic!("{:?}", helper.body)
        };
        assert_eq!(names(&arrow.params[0].attributes), ["App\\Models\\Tagged"]);
    }

    #[test]
    fn converts_a_controller() {
        let file = parse(
            br#"<?php
namespace App\Http\Controllers;
use App\Models\Note;
use Illuminate\Http\Request;
class NoteController extends Controller {
    public function store(Request $request, Note $note): JsonResponse {
        $data = $request->validate(['title' => 'required|max:100']);
        return response()->json(['data' => $note, 'ok' => true], 201);
    }
    private static function x() { return fn () => self::class; }
}"#,
        );
        assert_eq!(file.parse_errors, 0);
        let class = file
            .class("App\\Http\\Controllers\\NoteController")
            .unwrap();
        assert_eq!(
            class.extends.as_deref(),
            Some("App\\Http\\Controllers\\Controller")
        );
        let store = class.method("store").unwrap();
        assert_eq!(
            store.params[0].hint.as_deref(),
            Some("Illuminate\\Http\\Request")
        );
        assert_eq!(store.params[1].hint.as_deref(), Some("App\\Models\\Note"));
        assert_eq!(store.body.len(), 2);
        let Stmt::Return(_, Some(Expr::MethodCall { method, args, .. })) = &store.body[1] else {
            panic!("{:?}", store.body[1])
        };
        assert_eq!(method, "json");
        assert_eq!(args[1].value, Expr::Int(201));
        let x = class.method("x").unwrap();
        assert!(x.is_static);
        assert_eq!(x.visibility, Visibility::Private);
    }

    /// A key written twice is one entry: the first one's place, the last one's value.
    #[test]
    fn a_key_written_twice_is_one_entry() {
        let of = |list: &str| {
            let source = format!("<?php\nreturn {list};\n");
            let file = parse(source.as_bytes());
            match &file.statements[0] {
                Stmt::Return(_, Some(e)) => e.clone(),
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(
            of("['a' => 1, 'b' => 2, 'a' => 3]"),
            of("['a' => 3, 'b' => 2]")
        );
        assert_eq!(of("['x', 0 => 'y']"), of("['y']"));
        assert_eq!(
            of("['x', '0' => 'y', 5 => 'z', 'w']"),
            of("['y', 5 => 'z', 'w']")
        );
        assert!(matches!(
            of("['a' => next_one(), 'a' => 3]"),
            Expr::Unsupported(_)
        ));
        assert!(matches!(
            of("['a' => 1, 'b' => next_one(), 'a' => next_one()]"),
            Expr::Unsupported(_)
        ));
    }

    #[test]
    fn closures_and_returns() {
        let file = parse(
            b"<?php\nuse Illuminate\\Support\\Facades\\Route;\nRoute::get('/', fn () => ['app' => 'x']);\nreturn ['a' => env('A', 1)];\n",
        );
        let closures = file.closures();
        assert_eq!(closures.len(), 1);
        assert_eq!(closures[0].line, 3);
        let Some(Expr::Array(items)) = file.returned() else {
            panic!()
        };
        assert_eq!(items[0].key, Some(Expr::Str("a".into())));
    }

    /// `continue 2` / `break 2` leave the outer loop: kept as a plain `continue` they would jump to
    /// the inner one, so only level 1 (written or not) becomes a jump.
    #[test]
    fn loop_jumps_keep_their_level() {
        let file = parse(
            br#"<?php
namespace App\Support;
class Shelf {
    public function walk(array $rows): int {
        $n = 0;
        foreach ($rows as $row) {
            foreach ($row as $cell) {
                if ($cell === null) { continue 2; }
                if ($cell === false) { break 2; }
                if ($cell === 0) { continue 1; }
                if ($cell === '') { break 1; }
                if ($cell === 1) { continue; }
                $n++;
            }
            if ($n > 9) { break; }
        }
        return $n;
    }
}"#,
        );
        assert_eq!(file.parse_errors, 0);
        let walk = file
            .class("App\\Support\\Shelf")
            .unwrap()
            .method("walk")
            .unwrap();
        let Stmt::Foreach { body: outer, .. } = &walk.body[1] else {
            panic!("{:?}", walk.body[1])
        };
        let Stmt::Foreach { body: inner, .. } = &outer[0] else {
            panic!("{:?}", outer[0])
        };
        let jump = |s: &Stmt| -> Stmt {
            let Stmt::If { branches, .. } = s else {
                panic!("{s:?}")
            };
            branches[0].1[0].clone()
        };
        assert_eq!(
            jump(&inner[0]),
            Stmt::Unsupported(8, "continue with a level other than 1".to_owned())
        );
        assert_eq!(
            jump(&inner[1]),
            Stmt::Unsupported(9, "break with a level other than 1".to_owned())
        );
        assert_eq!(jump(&inner[2]), Stmt::Continue(10));
        assert_eq!(jump(&inner[3]), Stmt::Break(11));
        assert_eq!(jump(&inner[4]), Stmt::Continue(12));
        assert_eq!(jump(&outer[1]), Stmt::Break(15));
        assert!(!continues(&outer[0]));
    }

    #[test]
    fn a_switch_becomes_an_if_chain() {
        let file = parse(
            br#"<?php
namespace App\Support;
class Tally {
    public function count(array $marks): int {
        $n = 0;
        foreach ($marks as $mark) {
            switch ($mark) {
                case 'a':
                case 'b':
                    $n += 2;
                    break;
                case 'skip':
                    continue 2;
                case 'stop':
                    break 2;
                default:
                    $n++;
            }
            $n *= 1;
        }
        switch ($n) {
            case 1:
                $n = 5;
            case 2:
                $n = 6;
                break;
        }
        foreach ($marks as $mark) {
            switch ($mark) {
                case 'x':
                    if ($n > 1) { break; }
                    $n--;
                    break;
                case 'y':
                    continue;
            }
        }
        return $n;
    }
}"#,
        );
        assert_eq!(file.parse_errors, 0);
        let count = file
            .class("App\\Support\\Tally")
            .unwrap()
            .method("count")
            .unwrap();
        let Stmt::Foreach { body, .. } = &count.body[1] else {
            panic!("{:?}", count.body[1])
        };
        let Stmt::If {
            branches,
            otherwise,
            ..
        } = &body[0]
        else {
            panic!("{:?}", body[0])
        };
        assert_eq!(branches.len(), 3);
        let var = || Box::new(Expr::Var("mark".to_owned()));
        let is = |v: &str| Expr::Binary(BinOp::Eq, var(), Box::new(Expr::Str(v.to_owned())));
        assert_eq!(
            branches[0].0,
            Expr::Binary(BinOp::Or, Box::new(is("a")), Box::new(is("b")))
        );
        assert_eq!(branches[0].1.len(), 1);
        assert_eq!(branches[1], (is("skip"), vec![Stmt::Continue(13)]));
        assert_eq!(branches[2], (is("stop"), vec![Stmt::Break(15)]));
        assert_eq!(otherwise.as_ref().map(Vec::len), Some(1));
        // A case that falls through into the next stays unsupported.
        assert_eq!(
            count.body[2],
            Stmt::Unsupported(
                21,
                "switch: a case that falls through into the next".to_owned()
            )
        );
        // A `break` before the end of a case, a `continue` acting on the switch.
        let Stmt::Foreach { body, .. } = &count.body[3] else {
            panic!("{:?}", count.body[3])
        };
        assert!(
            matches!(&body[0], Stmt::Unsupported(_, w) if w.starts_with("switch: ")),
            "{:?}",
            body[0]
        );
        assert!(!format!("{count:?}").contains("cognate-internal"));
    }

    #[test]
    fn a_for_with_continue_steps_before_it() {
        let file = parse(
            br#"<?php
namespace App\Support;
class Rows {
    public function odd(int $n): int {
        $sum = 0;
        for ($i = 0; $i < $n; $i++) {
            if ($i % 2 === 0) {
                continue;
            }
            $sum += $i;
        }
        for ($j = 0; $j < $n; $j++) {
            try {
                continue;
            } finally {
                $sum--;
            }
        }
        return $sum;
    }
}"#,
        );
        assert_eq!(file.parse_errors, 0);
        let odd = file
            .class("App\\Support\\Rows")
            .unwrap()
            .method("odd")
            .unwrap();
        let Stmt::While { body, .. } = &odd.body[2] else {
            panic!("{:?}", odd.body[2])
        };
        let Stmt::If { branches, .. } = &body[0] else {
            panic!("{:?}", body[0])
        };
        assert!(
            matches!(
                branches[0].1.as_slice(),
                [
                    Stmt::Expr(_, Expr::Unary(UnOp::PostInc, _)),
                    Stmt::Continue(8)
                ]
            ),
            "{:?}",
            branches[0].1
        );
        assert!(matches!(
            body.last(),
            Some(Stmt::Expr(_, Expr::Unary(UnOp::PostInc, _)))
        ));
        assert_eq!(
            odd.body[3],
            Stmt::Unsupported(12, "for with a continue inside a try".to_owned())
        );
    }
}
