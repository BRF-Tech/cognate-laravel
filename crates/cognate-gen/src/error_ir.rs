//! The app's `withExceptions` callbacks (`bootstrap/app.php`) as a typed tree (generators R2c):
//! the `render` callbacks, which answer an error with a JSON response or leave it to Laravel's
//! rendering, and the `shouldRenderJsonWhen` callback, which decides between Laravel's HTML error
//! page and JSON. `crate::exceptions` translates them; a target prints them (the Rust target:
//! `render` and `should_render_json` in `src/errors.rs`).
//!
//! The values are PHP's, of the types a callback handles: integers, text, booleans, JSON-like
//! arrays and null. The callbacks read the exception (its message, status, validation errors,
//! an app exception's properties) and the request (Laravel's content negotiation predicates,
//! `is()`).

use serde::Serialize;

/// A value's type in a callback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ValTy {
    Int,
    Str,
    Bool,
    /// An array (a list or a map), as `json_encode` writes it.
    Json,
    Null,
}

/// One `$exceptions->render(function (Throwable $e, Request $request) { .. })`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RenderCallback {
    /// The exception class the callback's parameter declares (none: any throwable): the
    /// callback answers only errors of that class.
    pub only: Option<String>,
    /// The app has language files (the callback may translate, in the request's locale).
    pub lang: bool,
    pub body: Vec<RStmt>,
    /// The body can end without a `return`: then it gives no answer.
    pub falls_off: bool,
}

/// The `shouldRenderJsonWhen(fn (Request $request, Throwable $e) => ..)` callback: one boolean.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct JsonWhenFn {
    /// The app has language files.
    pub lang: bool,
    pub value: RExpr,
}

/// A statement of a render callback.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum RStmt {
    /// `return;` / `return null;`: no answer (Laravel renders the error).
    ReturnNone,
    /// `return response()->json($data, $status)` (no status: 200).
    ReturnJson { data: RExpr, status: Option<RExpr> },
    If {
        branches: Vec<(RExpr, Vec<RStmt>)>,
        otherwise: Option<Vec<RStmt>>,
    },
    /// `$var = <value>`.
    Let { var: String, value: RExpr },
    /// `[$a, $b] = match (true) { cond, .. => [x, y], default => [..] }`: each arm's conditions
    /// (any of them) and its values, the default's values (each in its position's type), and
    /// each position's type.
    Destructure {
        vars: Vec<String>,
        arms: Vec<(Vec<RExpr>, Vec<RExpr>)>,
        default: Vec<RExpr>,
        types: Vec<ValTy>,
    },
}

/// An expression of a callback, with its type.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RExpr {
    pub kind: RExprKind,
    pub ty: ValTy,
}

/// A part of an interpolated string.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum RPart {
    Lit(String),
    Value(RExpr),
}

/// An item of an array with keys.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum MapItem {
    /// `...$array`.
    Spread(RExpr),
    /// `'key' => $value`.
    Entry(String, RExpr),
}

/// A `match` arm's literal condition.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum MatchPat {
    Int(i64),
    Str(String),
}

/// What a request predicate asks (Laravel's content negotiation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum RequestFn {
    ExpectsJson,
    WantsJson,
    Ajax,
    Pjax,
}

/// An expression of a callback.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum RExprKind {
    Str(String),
    Int(i64),
    Bool(bool),
    Null,
    /// A variable the callback assigned.
    Var(String),
    /// `"..{$x}.."` (text and integers).
    Interp(Vec<RPart>),
    /// `!$x` of a boolean.
    Not(Box<RExpr>),
    /// `$c ? $a : $b`, the branches in the result's type.
    Ternary {
        cond: Box<RExpr>,
        then: Box<RExpr>,
        otherwise: Box<RExpr>,
    },
    /// `$a ?: $b` of text: `$a` evaluated once.
    Elvis {
        value: Box<RExpr>,
        otherwise: Box<RExpr>,
    },
    /// `[a, b]`: a list.
    List(Vec<RExpr>),
    /// `['k' => v, ...$x]`: a map.
    Map(Vec<MapItem>),
    /// `match ($subject) { 1, 2 => a, default => b }` on an integer or text.
    Match {
        subject: Box<RExpr>,
        arms: Vec<(Vec<MatchPat>, RExpr)>,
        default: Box<RExpr>,
    },
    /// A call of an arrow function the callback assigned: its parameters bound, its body.
    Arrow {
        lets: Vec<(String, RExpr)>,
        body: Box<RExpr>,
    },
    /// `__($key)` in the request's locale.
    Trans(Box<RExpr>),
    /// The same as an array's value: the line, or the group of lines the key names.
    TransJson(Box<RExpr>),
    /// `config('app.debug')`.
    AppDebug,
    /// `Lang::has($key)` in the request's locale.
    LangHas(Box<RExpr>),
    /// `$request->is('pattern', ..)`.
    RequestIs(Vec<String>),
    /// `$request->expectsJson()`, `wantsJson()`, `ajax()`, `pjax()`.
    Request(RequestFn),
    /// `$e->getMessage()`.
    ExcMessage,
    /// `$e->getStatusCode()`.
    ExcStatus,
    /// `$e->getCode()` (0: the errors Laravel renders carry none).
    ExcCode,
    /// `$e->errors()` of a validation exception.
    ExcErrors,
    /// A getter of an app exception class the callback narrowed to: the property it returns.
    ExcProp {
        prop: String,
        int: bool,
    },
    /// `$e instanceof Class`.
    ExcIs(String),
    /// `&&` / `||` of booleans.
    Logic {
        and: bool,
        a: Box<RExpr>,
        b: Box<RExpr>,
    },
    /// `===` / `==` (`eq`) or `!==` / `!=` of two values of one type.
    Cmp {
        eq: bool,
        a: Box<RExpr>,
        b: Box<RExpr>,
    },
    /// `$a . $b`.
    Concat(Box<RExpr>, Box<RExpr>),
    /// A value as an array element (towards `json_encode`'s value).
    ToJson(Box<RExpr>),
    /// PHP's truthiness of text.
    Truthy(Box<RExpr>),
}
