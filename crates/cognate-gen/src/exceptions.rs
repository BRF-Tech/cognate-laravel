//! PHP's exceptions: the app's exception classes (what `throw new X(...)` and `X::factory()`
//! raise in translated code) and the app's `withExceptions` render callbacks
//! (`bootstrap/app.php`), translated into the typed tree of [`crate::error_ir`].
//!
//! The render callback is translated by its own small rules: it reads the exception (`instanceof`,
//! `getMessage()`, `getStatusCode()`, `errors()` and the app class's getters), the request
//! (`is()`), the app's language lines (`Lang::has()`, `__()`) and `config('app.debug')`, and
//! answers `response()->json(...)` or `null`. What it can't translate is a gap with file and line,
//! and then the app keeps Laravel Rust's own error rendering.

use std::collections::BTreeMap;

use crate::error_ir::{
    JsonWhenFn, MapItem, MatchPat, RExpr, RExprKind, RPart, RStmt, RenderCallback, RequestFn,
    ValTy as V,
};
use crate::facts::Facts;
use crate::php::{self, BinOp, Expr, FunctionLike, Stmt, UnOp};
use crate::report::{Gap, GapClass, Kind, Status, Unit};

/// PHP's own exception classes an app class may extend, and what each extends.
pub(crate) const BUILTIN: &[(&str, &[&str])] = &[
    ("Exception", &["Exception", "Throwable"]),
    // Laravel's HTTP client (`src/http_client.rs` raises them with these chains).
    (
        "Illuminate\\Http\\Client\\HttpClientException",
        &[
            "Illuminate\\Http\\Client\\HttpClientException",
            "Exception",
            "Throwable",
        ],
    ),
    (
        "Illuminate\\Http\\Client\\ConnectionException",
        &[
            "Illuminate\\Http\\Client\\ConnectionException",
            "Illuminate\\Http\\Client\\HttpClientException",
            "Exception",
            "Throwable",
        ],
    ),
    (
        "Illuminate\\Http\\Client\\StrayRequestException",
        &[
            "Illuminate\\Http\\Client\\StrayRequestException",
            "RuntimeException",
            "Exception",
            "Throwable",
        ],
    ),
    // A failed response `retry()` throws (v0.10).
    (
        "Illuminate\\Http\\Client\\RequestException",
        &[
            "Illuminate\\Http\\Client\\RequestException",
            "Illuminate\\Http\\Client\\HttpClientException",
            "Exception",
            "Throwable",
        ],
    ),
    // What a model method a view calls raises through the view (`src/views.rs` `render`, v0.12).
    (
        "Illuminate\\View\\ViewException",
        &[
            "Illuminate\\View\\ViewException",
            "ErrorException",
            "Exception",
            "Throwable",
        ],
    ),
    (
        "RuntimeException",
        &["RuntimeException", "Exception", "Throwable"],
    ),
    (
        "LogicException",
        &["LogicException", "Exception", "Throwable"],
    ),
    (
        "InvalidArgumentException",
        &[
            "InvalidArgumentException",
            "LogicException",
            "Exception",
            "Throwable",
        ],
    ),
    (
        "DomainException",
        &[
            "DomainException",
            "LogicException",
            "Exception",
            "Throwable",
        ],
    ),
    (
        "UnexpectedValueException",
        &[
            "UnexpectedValueException",
            "RuntimeException",
            "Exception",
            "Throwable",
        ],
    ),
    (
        "OutOfBoundsException",
        &[
            "OutOfBoundsException",
            "RuntimeException",
            "Exception",
            "Throwable",
        ],
    ),
];

/// The framework's exception classes a `catch` may name, with their chains, nearest first
/// (Laravel 13 and Symfony's classes: `Illuminate/Database/Eloquent/ModelNotFoundException.php`,
/// `Illuminate/Database/RecordsNotFoundException.php`, `Illuminate/Database/QueryException.php`,
/// `Symfony/Component/HttpKernel/Exception/HttpException.php` and its `NotFoundHttpException`,
/// `Illuminate/Validation/ValidationException.php`, `Illuminate/Auth/AuthenticationException.php`;
/// `PDOException` is ext/pdo's). Catch-only: `new` of one stays a gap. Only the classes both
/// targets' runtimes raise and tell apart are here (the Go target's `php/errors.go` and
/// `php/models.go`, the Rust target's `errors.rs` and `php.rs`): a model that wasn't found
/// (`findOrFail()`), `abort()`, the database errors they model (an error they don't model is
/// [`FOREIGN_SENSITIVE`]'s case), a failed validation and a missing login. Not here, since no
/// runtime raises them: `UniqueConstraintViolationException`, `MultipleRecordsFoundException`,
/// `AuthorizationException`, `TokenMismatchException`, `AccessDeniedHttpException` and the
/// router's `MethodNotAllowedHttpException` (the Rust runtime has no chain for it).
pub(crate) const FRAMEWORK_CATCHABLE: &[(&str, &[&str])] = &[
    (
        "Illuminate\\Database\\Eloquent\\ModelNotFoundException",
        &[
            "Illuminate\\Database\\Eloquent\\ModelNotFoundException",
            "Illuminate\\Database\\RecordsNotFoundException",
            "RuntimeException",
            "Exception",
            "Throwable",
        ],
    ),
    (
        "Illuminate\\Database\\RecordsNotFoundException",
        &[
            "Illuminate\\Database\\RecordsNotFoundException",
            "RuntimeException",
            "Exception",
            "Throwable",
        ],
    ),
    (
        "Symfony\\Component\\HttpKernel\\Exception\\HttpException",
        &[
            "Symfony\\Component\\HttpKernel\\Exception\\HttpException",
            "Symfony\\Component\\HttpKernel\\Exception\\HttpExceptionInterface",
            "RuntimeException",
            "Exception",
            "Throwable",
        ],
    ),
    (
        "Symfony\\Component\\HttpKernel\\Exception\\NotFoundHttpException",
        &[
            "Symfony\\Component\\HttpKernel\\Exception\\NotFoundHttpException",
            "Symfony\\Component\\HttpKernel\\Exception\\HttpException",
            "Symfony\\Component\\HttpKernel\\Exception\\HttpExceptionInterface",
            "RuntimeException",
            "Exception",
            "Throwable",
        ],
    ),
    (
        "Symfony\\Component\\HttpKernel\\Exception\\HttpExceptionInterface",
        &[
            "Symfony\\Component\\HttpKernel\\Exception\\HttpExceptionInterface",
            "Throwable",
        ],
    ),
    (
        "Illuminate\\Database\\QueryException",
        &[
            "Illuminate\\Database\\QueryException",
            "PDOException",
            "RuntimeException",
            "Exception",
            "Throwable",
        ],
    ),
    (
        "PDOException",
        &["PDOException", "RuntimeException", "Exception", "Throwable"],
    ),
    (
        "Illuminate\\Validation\\ValidationException",
        &[
            "Illuminate\\Validation\\ValidationException",
            "Exception",
            "Throwable",
        ],
    ),
    (
        "Illuminate\\Auth\\AuthenticationException",
        &[
            "Illuminate\\Auth\\AuthenticationException",
            "Exception",
            "Throwable",
        ],
    ),
];

/// The classes whose `catch` takes an error the generated code didn't raise as PHP's (a database
/// error the runtime doesn't model: PHP's `QueryException`) only to answer `501`: PHP would or
/// might catch it there, and the generated code can't tell. `Exception` and `Throwable` catch it
/// as PHP does.
pub(crate) const FOREIGN_SENSITIVE: &[&str] = &[
    "Illuminate\\Database\\QueryException",
    "PDOException",
    "RuntimeException",
];

/// A framework class a `catch` may name: its chain (see [`FRAMEWORK_CATCHABLE`]).
pub fn framework_catchable(class: &str) -> Option<&'static [&'static str]> {
    FRAMEWORK_CATCHABLE
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(class))
        .map(|(_, chain)| *chain)
}

/// An app exception class: its class chain and how its constructor fills it.
#[derive(Debug, Clone)]
pub struct AppException {
    /// The class, its app parents, then PHP's own classes, nearest first.
    pub classes: Vec<String>,
    /// The constructor's parameters: (name, the property it promotes, its PHP type, default).
    pub params: Vec<CtorParam>,
    /// The parameter that becomes the message (`parent::__construct($message)`).
    pub message_param: Option<String>,
    /// The message when a constructor passes a literal up the chain instead
    /// (`parent::__construct('...', 'code', 503)`).
    pub fixed_message: Option<Expr>,
    /// Properties an ancestor's constructor promotes from a literal a descendant's constructor
    /// passed it: (property, literal, its PHP type).
    pub fixed_props: Vec<(String, Expr, String)>,
    /// Getters: method name -> (property, `int` or `string`).
    pub getters: BTreeMap<String, (String, String)>,
    /// Static factories: name -> the `new self(...)` / `new static(...)` they return.
    pub factories: BTreeMap<String, (Vec<php::Param>, Vec<php::Arg>)>,
}

#[derive(Debug, Clone)]
pub struct CtorParam {
    pub name: String,
    pub prop: Option<String>,
    pub hint: String,
    pub default: Option<Expr>,
}

/// The app exception class `fqn` (an app class that extends one of PHP's exceptions, directly or
/// through other app classes), when its constructor is one this generator can follow.
pub fn app_exception(facts: &Facts, fqn: &str) -> Result<AppException, String> {
    let mut chain = Vec::new();
    let mut ctors: Vec<(String, FunctionLike)> = Vec::new();
    let mut getters = BTreeMap::new();
    let mut factories = BTreeMap::new();
    let mut current = fqn.trim_start_matches('\\').to_owned();
    for _ in 0..8 {
        if let Some((_, builtin)) = BUILTIN.iter().find(|(n, _)| *n == current) {
            chain.extend(builtin.iter().map(|s| (*s).to_owned()));
            let ctor = compose_constructors(&ctors)?;
            return Ok(AppException {
                classes: chain,
                params: ctor.params,
                message_param: ctor.message_param,
                fixed_message: ctor.fixed_message,
                fixed_props: ctor.fixed_props,
                getters,
                factories,
            });
        }
        let Some((_, file)) = facts.class(&current) else {
            return Err(format!(
                "`{current}` isn't an app class nor one of PHP's exceptions"
            ));
        };
        let Some(class) = file.class(&current) else {
            return Err(format!("`{current}` wasn't found"));
        };
        if !class.traits.is_empty() || !class.implements.is_empty() {
            return Err(format!("`{current}` uses traits or implements interfaces"));
        }
        chain.push(current.clone());
        for m in &class.methods {
            if m.is_static {
                if let [Stmt::Return(_, Some(Expr::New { class: c, args }))] = m.body.as_slice()
                    && (matches!(c.as_str(), "self" | "static")
                        || c.trim_start_matches('\\') == current)
                {
                    factories
                        .entry(m.name.clone())
                        .or_insert_with(|| (m.params.clone(), args.clone()));
                }
                continue;
            }
            if let [
                Stmt::Return(
                    _,
                    Some(Expr::Prop {
                        object,
                        name,
                        nullsafe: false,
                    }),
                ),
            ] = m.body.as_slice()
                && matches!(&**object, Expr::Var(v) if v == "this")
                && m.params.is_empty()
            {
                let ty = match m.returns.as_deref() {
                    Some("int") => "int",
                    Some("string") => "string",
                    _ => continue,
                };
                getters
                    .entry(m.name.clone())
                    .or_insert_with(|| (name.clone(), ty.to_owned()));
            }
        }
        if let Some(ctor) = class.method("__construct") {
            ctors.push((current.clone(), ctor.clone()));
        }
        match &class.extends {
            Some(parent) => current = parent.trim_start_matches('\\').to_owned(),
            None => return Err(format!("`{fqn}` doesn't extend one of PHP's exceptions")),
        }
    }
    Err(format!("`{fqn}`: the class chain is too deep"))
}

/// What a value of the composed constructor comes from: a parameter of the constructor the
/// caller calls, or a literal an inner constructor passed up the chain.
#[derive(Debug, Clone)]
enum Src {
    Param(String),
    Lit(Expr),
}

struct Composed {
    params: Vec<CtorParam>,
    message_param: Option<String>,
    fixed_message: Option<Expr>,
    fixed_props: Vec<(String, Expr, String)>,
}

/// The constructors of an exception's app classes (nearest first) as one: the caller calls the
/// nearest one; each passes values up with `parent::__construct(..)` (its parameters or
/// literals, by position or name, the parent's defaults for the rest), each promotes its
/// parameters into properties, and the top one's first argument becomes PHP's message
/// (generators v0.10; v0.9 followed only `parent::__construct($message)`).
fn compose_constructors(ctors: &[(String, FunctionLike)]) -> Result<Composed, String> {
    let Some((first_class, first)) = ctors.first() else {
        return Ok(Composed {
            params: vec![CtorParam {
                name: "message".to_owned(),
                prop: None,
                hint: "string".to_owned(),
                default: Some(Expr::Str(String::new())),
            }],
            message_param: Some("message".to_owned()),
            fixed_message: None,
            fixed_props: Vec::new(),
        });
    };
    let mut params: Vec<CtorParam> = first
        .params
        .iter()
        .map(|p| CtorParam {
            name: p.name.clone(),
            prop: p.promoted.map(|_| p.name.clone()),
            hint: p.hint.clone().unwrap_or_default(),
            default: p.default.clone(),
        })
        .collect();
    let mut fixed_props = Vec::new();
    let mut bindings: BTreeMap<String, Src> = first
        .params
        .iter()
        .map(|p| (p.name.clone(), Src::Param(p.name.clone())))
        .collect();
    let mut at = 0;
    let mut class = first_class.clone();
    let mut ctor = first.clone();
    loop {
        let mut up: Option<Vec<php::Arg>> = None;
        for s in &ctor.body {
            match s {
                Stmt::Expr(
                    _,
                    Expr::StaticCall {
                        class: p,
                        method,
                        args,
                    },
                ) if p == "parent" && method == "__construct" && up.is_none() => {
                    up = Some(args.clone());
                }
                _ => {
                    return Err(format!(
                        "`{class}::__construct` does more than promote properties and call its parent"
                    ));
                }
            }
        }
        let Some(args) = up else {
            // No parent call: PHP's message stays "".
            return Ok(Composed {
                params,
                message_param: None,
                fixed_message: None,
                fixed_props,
            });
        };
        let source = |e: &Expr, bindings: &BTreeMap<String, Src>| -> Result<Src, String> {
            match e {
                Expr::Var(v) => bindings
                    .get(v)
                    .cloned()
                    .ok_or_else(|| format!("`${v}` isn't a parameter of `{class}::__construct`")),
                Expr::Str(_) | Expr::Int(_) | Expr::Float(_) | Expr::Bool(_) | Expr::Null => {
                    Ok(Src::Lit(e.clone()))
                }
                Expr::Unary(php::UnOp::Neg, x) if matches!(**x, Expr::Int(_) | Expr::Float(_)) => {
                    Ok(Src::Lit(e.clone()))
                }
                _ => Err(format!(
                    "`{class}::__construct` passes its parent something other than a parameter or a literal"
                )),
            }
        };
        at += 1;
        let Some((parent_class, parent)) = ctors.get(at) else {
            // PHP's own exception: `__construct($message = "", $code = 0, $previous = null)`.
            if args.len() > 1
                || args
                    .iter()
                    .any(|a| a.spread || a.name.as_deref().is_some_and(|n| n != "message"))
            {
                return Err(format!(
                    "`{class}::__construct` passes PHP's exception more than a message"
                ));
            }
            let (message_param, fixed_message) = match args.first() {
                None => (None, None),
                Some(a) => match source(&a.value, &bindings)? {
                    Src::Param(p) => (Some(p), None),
                    Src::Lit(e) => (None, Some(e)),
                },
            };
            return Ok(Composed {
                params,
                message_param,
                fixed_message,
                fixed_props,
            });
        };
        let mut next: BTreeMap<String, Src> = BTreeMap::new();
        for (i, a) in args.iter().enumerate() {
            if a.spread {
                return Err(format!("`{class}::__construct` passes a spread argument"));
            }
            let p = match &a.name {
                Some(n) => parent.params.iter().find(|p| &p.name == n),
                None => parent.params.get(i),
            }
            .ok_or_else(|| format!("`{class}::__construct` passes `{parent_class}::__construct` an argument it doesn't take"))?;
            next.insert(p.name.clone(), source(&a.value, &bindings)?);
        }
        for p in &parent.params {
            if !next.contains_key(&p.name) {
                let d = p.default.clone().ok_or_else(|| {
                    format!("`{class}::__construct` leaves out `{parent_class}::__construct`'s required `${}`", p.name)
                })?;
                next.insert(p.name.clone(), Src::Lit(d));
            }
            if p.promoted.is_some() {
                match next[&p.name].clone() {
                    Src::Lit(e) => {
                        fixed_props.push((p.name.clone(), e, p.hint.clone().unwrap_or_default()))
                    }
                    Src::Param(q) => {
                        let Some(cp) = params.iter_mut().find(|c| c.name == q) else {
                            return Err(format!("`${q}` isn't a parameter of the constructor"));
                        };
                        if cp.prop.is_some() {
                            return Err(format!(
                                "`${q}` fills two properties (`{}` and `{}`)",
                                cp.prop.clone().unwrap_or_default(),
                                p.name
                            ));
                        }
                        cp.prop = Some(p.name.clone());
                    }
                }
            }
        }
        bindings = next;
        class = parent_class.clone();
        ctor = parent.clone();
    }
}

/// A literal argument of an app exception's constructor.
#[derive(Debug, Clone, PartialEq)]
pub enum ExcLit {
    Str(String),
    Int(i64),
}

/// `new X(..)` of one of the app's exceptions: its classes (its own, then its ancestors'), its
/// message (none: empty) and the values of its public properties.
#[derive(Debug, Clone, PartialEq)]
pub struct ExcNew {
    pub classes: Vec<String>,
    pub message: Option<ExcLit>,
    pub props: Vec<(String, ExcLit)>,
}

/// The constructor call `new X(args)` (or a factory's): the exception it builds. `arg` takes one
/// PHP argument of the given PHP type (`string`, `int`) as a literal, or `None`.
pub fn construct(
    e: &AppException,
    args: &[php::Arg],
    arg: &mut dyn FnMut(&Expr, &str) -> Option<ExcLit>,
) -> Result<ExcNew, String> {
    let mut values: BTreeMap<String, ExcLit> = BTreeMap::new();
    for (i, a) in args.iter().enumerate() {
        if a.spread {
            return Err("a spread argument".to_owned());
        }
        let p = match &a.name {
            Some(n) => e.params.iter().find(|p| &p.name == n),
            None => e.params.get(i),
        }
        .ok_or_else(|| "an argument the constructor doesn't take".to_owned())?;
        let code = arg(&a.value, &p.hint).ok_or_else(|| format!("the `${}` argument", p.name))?;
        values.insert(p.name.clone(), code);
    }
    let mut message = match &e.fixed_message {
        Some(m) => Some(arg(m, "string").ok_or_else(|| "the message".to_owned())?),
        None => None,
    };
    let mut props = Vec::new();
    for (prop, value, hint) in &e.fixed_props {
        let code = arg(value, hint).ok_or_else(|| format!("the `{prop}` property"))?;
        props.push((prop.clone(), code));
    }
    for p in &e.params {
        let code = match values.remove(&p.name) {
            Some(c) => c,
            None => {
                let d = p
                    .default
                    .as_ref()
                    .ok_or_else(|| format!("the required `${}` argument is missing", p.name))?;
                arg(d, &p.hint).ok_or_else(|| format!("the default of `${}`", p.name))?
            }
        };
        if e.message_param.as_deref() == Some(p.name.as_str()) {
            message = Some(code.clone());
        }
        if let Some(prop) = &p.prop {
            props.push((prop.clone(), code));
        }
    }
    Ok(ExcNew {
        classes: e.classes.clone(),
        message,
        props,
    })
}

/// What `bootstrap/app.php`'s `withExceptions` became.
#[derive(Debug, Default)]
pub struct Output {
    /// The render callbacks, in order, when every callback was translated.
    pub render: Option<Vec<RenderCallback>>,
    pub units: Vec<Unit>,
    /// `shouldRenderJsonWhen`: Laravel's default, or the app's callback.
    pub json_when: JsonWhen,
    /// Why Laravel's HTML error pages can't follow PHP here: a `withExceptions` statement that
    /// changes how errors render and isn't translated (gaps of the error pages' unit).
    pub pages_blocked: Vec<Gap>,
}

/// `Handler::shouldReturnJson` (Laravel 13.45 `Foundation/Exceptions/Handler.php:925-930`): the
/// app's `shouldRenderJsonWhen` callback, or `$request->expectsJson()`.
#[derive(Debug, Default)]
pub enum JsonWhen {
    /// No callback: `$request->expectsJson()`.
    #[default]
    Default,
    /// The callback, translated.
    Translated(JsonWhenFn),
    /// The callback isn't translated (its gaps are in `pages_blocked`).
    NotTranslated,
}

/// `$exceptions->...()` calls that only change how errors are reported, never how they render
/// (Laravel 13.45 `Foundation/Configuration/Exceptions.php`).
const REPORT_ONLY: &[&str] = &[
    "report",
    "reportable",
    "throttle",
    "level",
    "context",
    "dontReport",
    "dontRetry",
    "dontReportWhen",
    "dontRetryWhen",
    "dontReportDuplicates",
    "stopIgnoring",
    "truncateRequestExceptionsAt",
    "dontTruncateRequestExceptions",
];

/// Translates the app's `withExceptions(function (Exceptions $exceptions) { ... })`.
pub fn analyze(facts: &Facts, lang: bool) -> Output {
    let file = "bootstrap/app.php";
    let Some(parsed) = facts.parse(file) else {
        return Output::default();
    };
    let mut closure: Option<FunctionLike> = None;
    for s in &parsed.statements {
        php::visit_stmt(s, &mut |e| {
            if let Expr::MethodCall { method, args, .. } = e
                && method == "withExceptions"
                && let Some(Expr::Closure(f)) = args.first().map(|a| &a.value)
            {
                closure = Some((**f).clone());
            }
        });
    }
    let Some(f) = closure else {
        return Output::default();
    };
    let Some(exceptions) = f.params.first().map(|p| p.name.clone()) else {
        return Output::default();
    };
    let mut gaps = Vec::new();
    let mut renders = Vec::new();
    let mut notes = Vec::new();
    let mut json_when = JsonWhen::Default;
    let mut pages_blocked = Vec::new();
    for s in &f.body {
        let line = s.line();
        let gap = |construct: &str, evidence: String| Gap {
            class: GapClass::NotYet,
            construct: construct.to_owned(),
            location: Some(format!("{file}:{line}")),
            evidence,
            bridge: None,
        };
        match s {
            Stmt::Expr(
                _,
                Expr::MethodCall {
                    object,
                    method,
                    args,
                    ..
                },
            ) if matches!(&**object, Expr::Var(v) if *v == exceptions) => match method.as_str() {
                "render" => match args.first().map(|a| &a.value) {
                    Some(Expr::Closure(cb)) => {
                        let mut r = R::new(facts, file, lang);
                        match r.callback(cb) {
                            Some(callback) => renders.push(callback),
                            None => {
                                pages_blocked.extend(r.gaps.iter().cloned());
                                gaps.extend(r.gaps);
                            }
                        }
                    }
                    _ => {
                        let g = gap(
                            "render() with something other than a closure",
                            String::new(),
                        );
                        pages_blocked.push(g.clone());
                        gaps.push(g);
                    }
                },
                // Applied by `dont_flash.rs`, or the routes with a session answer 501.
                "dontFlash" => {}
                "shouldRenderJsonWhen" => {
                    let mut r = R::new(facts, file, lang);
                    r.line = line;
                    match args.first().map(|a| &a.value) {
                        Some(Expr::Closure(cb)) => match r.json_when(cb) {
                            Some(callback) => {
                                json_when = JsonWhen::Translated(callback);
                                notes.push("The translated `shouldRenderJsonWhen` callback decides when to render an exception as JSON.".to_owned());
                            }
                            None => {
                                json_when = JsonWhen::NotTranslated;
                                pages_blocked.extend(r.gaps);
                            }
                        },
                        _ => {
                            json_when = JsonWhen::NotTranslated;
                            pages_blocked.push(gap(
                                "shouldRenderJsonWhen() with something other than a closure",
                                String::new(),
                            ));
                        }
                    }
                }
                other => {
                    let g = gap(
                        &format!("$exceptions->{other}()"),
                        "only render() callbacks are translated".to_owned(),
                    );
                    if !REPORT_ONLY.contains(&other) {
                        pages_blocked.push(g.clone());
                    }
                    gaps.push(g);
                }
            },
            _ => {
                let g = gap("statement in withExceptions", String::new());
                pages_blocked.push(g.clone());
                gaps.push(g);
            }
        }
    }
    let id = "exceptions:bootstrap/app.php";
    let mut unit = Unit::new(
        Kind::Exceptions,
        id,
        if gaps.is_empty() {
            Status::Generated
        } else {
            Status::Partial
        },
    )
    .source(Some(format!("{file}:{}", f.line)))
    .file("src/errors.rs")
    .detail("render_callbacks", renders.len());
    for n in notes {
        unit = unit.reason(n);
    }
    unit.gaps = gaps;
    let any_render = !renders.is_empty();
    let render = (unit.gaps.is_empty() && any_render).then_some(renders);
    // Render callbacks PHP runs first but the generated app leaves out (a report-only gap drops
    // them all): the pages would answer where a callback answers in PHP.
    if any_render && render.is_none() && pages_blocked.is_empty() {
        pages_blocked.push(Gap {
            class: GapClass::NotYet,
            construct: "render callbacks left out".to_owned(),
            location: Some(format!("{file}:{}", f.line)),
            evidence: "the `withExceptions` render callbacks aren't generated (see the exceptions unit's gaps), and PHP runs them before its error pages".to_owned(),
            bridge: None,
        });
    }
    Output {
        render,
        units: vec![unit],
        json_when,
        pages_blocked,
    }
}

/// An expression node of its type.
fn rx(kind: RExprKind, ty: V) -> RExpr {
    RExpr { kind, ty }
}

/// `x` where a value of type `to` goes: as an array element when that is JSON, otherwise
/// unchanged.
fn conv(x: RExpr, to: V) -> RExpr {
    if x.ty == to || to != V::Json {
        return x;
    }
    match x.kind {
        RExprKind::Trans(key) => rx(RExprKind::TransJson(key), V::Json),
        _ => rx(RExprKind::ToJson(Box::new(x)), V::Json),
    }
}

struct R<'a> {
    facts: &'a Facts,
    file: &'a str,
    lang: bool,
    gaps: Vec<Gap>,
    line: u32,
    vars: BTreeMap<String, V>,
    closures: BTreeMap<String, FunctionLike>,
    exception: String,
    request: String,
    /// An app exception class the callback names: getters looked up there.
    app: Vec<AppException>,
}

impl<'a> R<'a> {
    fn new(facts: &'a Facts, file: &'a str, lang: bool) -> Self {
        R {
            facts,
            file,
            lang,
            gaps: Vec::new(),
            line: 0,
            vars: BTreeMap::new(),
            closures: BTreeMap::new(),
            exception: String::new(),
            request: String::new(),
            app: Vec::new(),
        }
    }

    fn gap<T>(&mut self, construct: &str, evidence: impl Into<String>) -> Option<T> {
        self.gaps.push(Gap {
            class: GapClass::NotYet,
            construct: construct.to_owned(),
            location: Some(format!("{}:{}", self.file, self.line)),
            evidence: evidence.into(),
            bridge: None,
        });
        None
    }

    /// `function (Throwable $e, Request $request) { ... }`.
    fn callback(&mut self, f: &FunctionLike) -> Option<RenderCallback> {
        self.line = f.line;
        let mut only = None;
        match f.params.as_slice() {
            [e, rest @ ..] if rest.len() <= 1 => {
                self.exception = e.name.clone();
                let hint = e
                    .hint
                    .as_deref()
                    .unwrap_or("Throwable")
                    .trim_start_matches('\\');
                if hint != "Throwable" {
                    only = Some(hint.to_owned());
                }
                if let Some(r) = rest.first() {
                    self.request = r.name.clone();
                }
            }
            _ => return self.gap("render callback with other parameters", String::new()),
        }
        let body = self.block(&f.body)?;
        Some(RenderCallback {
            only,
            lang: self.lang,
            body,
            falls_off: !php_returns(&f.body),
        })
    }

    /// `shouldRenderJsonWhen(fn (Request $request, Throwable $e) => ...)`: the callback gets the
    /// request first (`Handler.php:927-928`), and answers a boolean.
    fn json_when(&mut self, f: &FunctionLike) -> Option<JsonWhenFn> {
        self.line = f.line;
        match f.params.as_slice() {
            [request, rest @ ..] if rest.len() <= 1 => {
                self.request = request.name.clone();
                if let Some(e) = rest.first() {
                    self.exception = e.name.clone();
                }
            }
            _ => {
                return self.gap(
                    "shouldRenderJsonWhen callback with other parameters",
                    String::new(),
                );
            }
        }
        let body = match f.body.as_slice() {
            [Stmt::Return(line, Some(e))] => {
                self.line = *line;
                e
            }
            _ => {
                return self.gap(
                    "shouldRenderJsonWhen callback that isn't one `return`",
                    String::new(),
                );
            }
        };
        let value = self.expr_as(body, V::Bool)?;
        Some(JsonWhenFn {
            lang: self.lang,
            value,
        })
    }

    fn block(&mut self, stmts: &[Stmt]) -> Option<Vec<RStmt>> {
        let mut out = Vec::new();
        for st in stmts {
            self.line = st.line();
            if let Some(s) = self.stmt(st)? {
                out.push(s);
            }
        }
        Some(out)
    }

    /// A statement; `Some(None)` for one that leaves nothing to run (an arrow function kept for
    /// its calls).
    fn stmt(&mut self, st: &Stmt) -> Option<Option<RStmt>> {
        match st {
            Stmt::Return(_, None) | Stmt::Return(_, Some(Expr::Null)) => {
                Some(Some(RStmt::ReturnNone))
            }
            Stmt::Return(_, Some(e)) => {
                let (data, status) = self.response(e)?;
                Some(Some(RStmt::ReturnJson { data, status }))
            }
            Stmt::If {
                branches,
                otherwise,
                ..
            } => {
                let mut out = Vec::new();
                for (cond, body) in branches {
                    let c = self.expr_as(cond, V::Bool)?;
                    let b = self.block(body)?;
                    out.push((c, b));
                }
                let otherwise = match otherwise {
                    Some(o) => Some(self.block(o)?),
                    None => None,
                };
                Some(Some(RStmt::If {
                    branches: out,
                    otherwise,
                }))
            }
            Stmt::Expr(_, Expr::Assign { op, target, value }) if *op == php::AssignOp::Assign => {
                match &**target {
                    Expr::Var(name) => {
                        if let Expr::Closure(f) = &**value
                            && f.arrow
                        {
                            self.closures.insert(name.clone(), (**f).clone());
                            return Some(None);
                        }
                        let value = self.expr(value)?;
                        self.vars.insert(name.clone(), value.ty);
                        Some(Some(RStmt::Let {
                            var: name.clone(),
                            value,
                        }))
                    }
                    Expr::Array(items) => self.destructure(items, value).map(Some),
                    _ => self.gap(
                        "assignment to something other than a variable",
                        String::new(),
                    ),
                }
            }
            other => self.gap(
                "statement in a render callback",
                format!("{other:?}").chars().take(80).collect::<String>(),
            ),
        }
    }

    /// `[$a, $b] = match (true) { cond => [x, y], ..., default => [..] };`
    fn destructure(&mut self, items: &[php::ArrayItem], value: &Expr) -> Option<RStmt> {
        let mut names = Vec::new();
        for it in items {
            match (&it.key, &it.value, it.spread) {
                (None, Expr::Var(n), false) => names.push(n.clone()),
                _ => return self.gap("list() with keys or nested targets", String::new()),
            }
        }
        let Expr::Match { subject, arms } = value else {
            return self.gap(
                "list() assignment from something other than match (true)",
                String::new(),
            );
        };
        if !matches!(&**subject, Expr::Bool(true)) {
            return self.gap("list() assignment from a match on a value", String::new());
        }
        // Translate every arm's tuple, then unify each position's type.
        let mut out = Vec::new();
        let mut default = None;
        for arm in arms {
            let Expr::Array(vals) = &arm.value else {
                return self.gap("match arm that isn't an array", String::new());
            };
            if vals.len() != names.len() || vals.iter().any(|v| v.key.is_some() || v.spread) {
                return self.gap("match arm array of another shape", String::new());
            }
            // The conditions first: an `instanceof` names the app class whose getters the
            // values read.
            let mut parts = Vec::new();
            for c in arm.conditions.iter().flatten() {
                parts.push(self.expr_as(c, V::Bool)?);
            }
            let mut row = Vec::new();
            for v in vals {
                row.push(self.expr(&v.value)?);
            }
            match &arm.conditions {
                Some(_) => out.push((parts, row)),
                None => default = Some(row),
            }
        }
        let Some(default) = default else {
            return self.gap(
                "match (true) without a default arm",
                "an unmatched value throws UnhandledMatchError".to_owned(),
            );
        };
        let mut types = Vec::new();
        for i in 0..names.len() {
            let first = out.first().map_or(default[i].ty, |(_, r)| r[i].ty);
            let t = if out.iter().all(|(_, r)| r[i].ty == first) && default[i].ty == first {
                first
            } else {
                V::Json
            };
            types.push(t);
        }
        for (n, t) in names.iter().zip(&types) {
            self.vars.insert(n.clone(), *t);
        }
        let typed = |row: Vec<RExpr>| -> Vec<RExpr> {
            row.into_iter()
                .zip(&types)
                .map(|(x, t)| conv(x, *t))
                .collect()
        };
        let arms = out.into_iter().map(|(c, row)| (c, typed(row))).collect();
        let default = typed(default);
        Some(RStmt::Destructure {
            vars: names,
            arms,
            default,
            types,
        })
    }

    /// `response()->json($data, $status)`.
    fn response(&mut self, e: &Expr) -> Option<(RExpr, Option<RExpr>)> {
        if let Expr::MethodCall {
            object,
            method,
            args,
            ..
        } = e
            && method == "json"
            && matches!(&**object, Expr::Call(n, a) if n == "response" && a.is_empty())
            && !args.is_empty()
            && args.len() <= 2
            && args.iter().all(|a| a.name.is_none() && !a.spread)
        {
            let data = self.expr_as(&args[0].value, V::Json)?;
            let status = match args.get(1) {
                Some(a) => Some(self.expr_as(&a.value, V::Int)?),
                None => None,
            };
            return Some((data, status));
        }
        self.gap(
            "a render callback answer other than response()->json()",
            String::new(),
        )
    }

    fn expr_as(&mut self, e: &Expr, want: V) -> Option<RExpr> {
        let x = self.expr(e)?;
        if x.ty == want {
            return Some(x);
        }
        if want == V::Json {
            return Some(conv(x, V::Json));
        }
        if want == V::Bool && x.ty == V::Str {
            return Some(rx(RExprKind::Truthy(Box::new(x)), V::Bool));
        }
        let got = x.ty;
        self.gap(
            "a value of another type",
            format!("{got:?} where {want:?} is needed"),
        )
    }

    fn expr(&mut self, e: &Expr) -> Option<RExpr> {
        match e {
            Expr::Str(s) => Some(rx(RExprKind::Str(s.clone()), V::Str)),
            Expr::Int(i) => Some(rx(RExprKind::Int(*i), V::Int)),
            Expr::Bool(b) => Some(rx(RExprKind::Bool(*b), V::Bool)),
            Expr::Null => Some(rx(RExprKind::Null, V::Null)),
            Expr::Var(n) => match self.vars.get(n) {
                Some(v) => Some(rx(RExprKind::Var(n.clone()), *v)),
                None => self.gap("undefined variable", format!("${n}")),
            },
            Expr::Interp(parts) => {
                let mut out = Vec::new();
                for p in parts {
                    match p {
                        Expr::Str(s) => out.push(RPart::Lit(s.clone())),
                        other => {
                            let x = self.expr(other)?;
                            if !matches!(x.ty, V::Str | V::Int) {
                                return self.gap(
                                    "interpolated value that isn't text or an integer",
                                    String::new(),
                                );
                            }
                            out.push(RPart::Value(x));
                        }
                    }
                }
                Some(rx(RExprKind::Interp(out), V::Str))
            }
            Expr::Binary(op, l, r) => self.binary(*op, l, r),
            Expr::Unary(UnOp::Not, x) => {
                let c = self.expr_as(x, V::Bool)?;
                Some(rx(RExprKind::Not(Box::new(c)), V::Bool))
            }
            Expr::Ternary {
                cond,
                then,
                otherwise,
            } => match then {
                Some(t) => {
                    let c = self.expr_as(cond, V::Bool)?;
                    let a = self.expr(t)?;
                    let b = self.expr(otherwise)?;
                    let v = if a.ty == b.ty { a.ty } else { V::Json };
                    Some(rx(
                        RExprKind::Ternary {
                            cond: Box::new(c),
                            then: Box::new(conv(a, v)),
                            otherwise: Box::new(conv(b, v)),
                        },
                        v,
                    ))
                }
                None => {
                    let a = self.expr(cond)?;
                    let b = self.expr(otherwise)?;
                    if a.ty != V::Str || b.ty != V::Str {
                        return self.gap("?: on something other than text", String::new());
                    }
                    Some(rx(
                        RExprKind::Elvis {
                            value: Box::new(a),
                            otherwise: Box::new(b),
                        },
                        V::Str,
                    ))
                }
            },
            Expr::Array(items) => self.array(items),
            Expr::Match { subject, arms } => self.match_expr(subject, arms),
            Expr::VarCall(name, args) => {
                let Some(f) = self.closures.get(name).cloned() else {
                    return self.gap(
                        "call of a variable that isn't an arrow function",
                        format!("${name}()"),
                    );
                };
                if f.params.len() != args.len() || !f.uses.is_empty() {
                    return self.gap("arrow function call with other arguments", String::new());
                }
                let mut lets = Vec::new();
                let saved = self.vars.clone();
                for (p, a) in f.params.iter().zip(args) {
                    let want = match p.hint.as_deref() {
                        Some("int") => V::Int,
                        Some("string") => V::Str,
                        Some("bool") => V::Bool,
                        _ => {
                            return self.gap(
                                "arrow function parameter without a scalar type",
                                String::new(),
                            );
                        }
                    };
                    let c = self.expr_as(&a.value, want)?;
                    lets.push((p.name.clone(), c));
                    self.vars.insert(p.name.clone(), want);
                }
                let Some(Stmt::Return(_, Some(body))) = f.body.first() else {
                    self.vars = saved;
                    return self.gap("arrow function without a body", String::new());
                };
                let r = self.expr(body);
                self.vars = saved;
                let body = r?;
                let ty = body.ty;
                Some(rx(
                    RExprKind::Arrow {
                        lets,
                        body: Box::new(body),
                    },
                    ty,
                ))
            }
            Expr::Call(name, args) => self.call(name, args),
            Expr::StaticCall {
                class,
                method,
                args,
            } if class.ends_with("Facades\\Lang") && method == "has" => {
                if !self.lang || args.len() != 1 {
                    return self.gap(
                        "Lang::has()",
                        "the app has no language files, or more arguments".to_owned(),
                    );
                }
                let k = self.expr_as(&args[0].value, V::Str)?;
                Some(rx(RExprKind::LangHas(Box::new(k)), V::Bool))
            }
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } => self.method(object, method, args),
            other => self.gap(
                "expression in a render callback",
                crate::body::describe(other),
            ),
        }
    }

    fn call(&mut self, name: &str, args: &[php::Arg]) -> Option<RExpr> {
        match (name, args.len()) {
            ("__" | "trans", 1) if self.lang => {
                let k = self.expr_as(&args[0].value, V::Str)?;
                Some(rx(RExprKind::Trans(Box::new(k)), V::Str))
            }
            ("config", 1) if matches!(&args[0].value, Expr::Str(k) if k == "app.debug") => {
                Some(rx(RExprKind::AppDebug, V::Bool))
            }
            _ => self.gap(
                &format!("{name}()"),
                "not translated in a render callback".to_owned(),
            ),
        }
    }

    fn method(&mut self, object: &Expr, method: &str, args: &[php::Arg]) -> Option<RExpr> {
        let Expr::Var(var) = object else {
            return self.gap(&format!("->{method}()"), String::new());
        };
        if *var == self.request {
            if method == "is" && !args.is_empty() {
                let mut pats = Vec::new();
                for a in args {
                    match &a.value {
                        Expr::Str(p) => pats.push(p.clone()),
                        _ => {
                            return self
                                .gap("$request->is() with a computed pattern", String::new());
                        }
                    }
                }
                return Some(rx(RExprKind::RequestIs(pats), V::Bool));
            }
            // Laravel 13.45 `Http/Concerns/InteractsWithContentTypes.php:24-39` and
            // `Http/Request.php:299-312`, in src/errors.rs.
            let function = match method {
                "expectsJson" => Some(RequestFn::ExpectsJson),
                "wantsJson" => Some(RequestFn::WantsJson),
                "ajax" => Some(RequestFn::Ajax),
                "pjax" => Some(RequestFn::Pjax),
                _ => None,
            };
            if let Some(function) = function
                && args.is_empty()
            {
                return Some(rx(RExprKind::Request(function), V::Bool));
            }
            return self.gap(
                &format!("$request->{method}()"),
                "not translated in a render callback".to_owned(),
            );
        }
        if *var != self.exception || !args.is_empty() {
            return self.gap(&format!("->{method}()"), String::new());
        }
        match method {
            "getMessage" => Some(rx(RExprKind::ExcMessage, V::Str)),
            "getStatusCode" => Some(rx(RExprKind::ExcStatus, V::Int)),
            "getCode" => Some(rx(RExprKind::ExcCode, V::Int)),
            "errors" => Some(rx(RExprKind::ExcErrors, V::Json)),
            m => {
                for a in &self.app {
                    if let Some((prop, ty)) = a.getters.get(m) {
                        let int = ty == "int";
                        return Some(rx(
                            RExprKind::ExcProp {
                                prop: prop.clone(),
                                int,
                            },
                            if int { V::Int } else { V::Str },
                        ));
                    }
                }
                self.gap(
                    &format!("$e->{m}()"),
                    "a method of the exception the callback doesn't narrow to an app class"
                        .to_owned(),
                )
            }
        }
    }

    fn binary(&mut self, op: BinOp, l: &Expr, r: &Expr) -> Option<RExpr> {
        match op {
            BinOp::Instanceof => {
                let Expr::Var(v) = l else {
                    return self.gap(
                        "instanceof on something other than the exception",
                        String::new(),
                    );
                };
                if *v != self.exception {
                    return self.gap(
                        "instanceof on something other than the exception",
                        String::new(),
                    );
                }
                let class = match r {
                    Expr::ClassName(c) => c.clone(),
                    Expr::Const(c) => c.clone(),
                    other => {
                        return self
                            .gap("instanceof a computed class", crate::body::describe(other));
                    }
                };
                let class = class.trim_start_matches('\\').to_owned();
                if self.facts.class(&class).is_some() {
                    match app_exception(self.facts, &class) {
                        Ok(a) => self.app.push(a),
                        Err(why) => return self.gap("app exception class", why),
                    }
                }
                Some(rx(RExprKind::ExcIs(class), V::Bool))
            }
            BinOp::And | BinOp::Or => {
                let a = self.expr_as(l, V::Bool)?;
                let b = self.expr_as(r, V::Bool)?;
                Some(rx(
                    RExprKind::Logic {
                        and: op == BinOp::And,
                        a: Box::new(a),
                        b: Box::new(b),
                    },
                    V::Bool,
                ))
            }
            BinOp::Identical | BinOp::NotIdentical | BinOp::Eq | BinOp::NotEq => {
                let a = self.expr(l)?;
                let b = self.expr(r)?;
                if a.ty != b.ty || !matches!(a.ty, V::Int | V::Str | V::Bool) {
                    return self.gap("comparison of values of different types", String::new());
                }
                Some(rx(
                    RExprKind::Cmp {
                        eq: matches!(op, BinOp::Identical | BinOp::Eq),
                        a: Box::new(a),
                        b: Box::new(b),
                    },
                    V::Bool,
                ))
            }
            BinOp::Concat => {
                let a = self.expr(l)?;
                let b = self.expr(r)?;
                if !matches!(a.ty, V::Str | V::Int) || !matches!(b.ty, V::Str | V::Int) {
                    return self.gap("concatenation of something other than text", String::new());
                }
                Some(rx(RExprKind::Concat(Box::new(a), Box::new(b)), V::Str))
            }
            _ => self.gap("operator in a render callback", format!("{op:?}")),
        }
    }

    fn array(&mut self, items: &[php::ArrayItem]) -> Option<RExpr> {
        if items.is_empty() {
            return Some(rx(RExprKind::List(Vec::new()), V::Json));
        }
        if items.iter().all(|i| i.key.is_none() && !i.spread) {
            let mut parts = Vec::new();
            for it in items {
                parts.push(self.expr_as(&it.value, V::Json)?);
            }
            return Some(rx(RExprKind::List(parts), V::Json));
        }
        let mut out = Vec::new();
        for it in items {
            if it.spread {
                let c = self.expr_as(&it.value, V::Json)?;
                out.push(MapItem::Spread(c));
                continue;
            }
            let key = match &it.key {
                Some(Expr::Str(k)) => k.clone(),
                Some(Expr::Int(i)) => i.to_string(),
                _ => {
                    return self.gap(
                        "array item without a literal key, next to keyed items",
                        String::new(),
                    );
                }
            };
            let c = self.expr_as(&it.value, V::Json)?;
            out.push(MapItem::Entry(key, c));
        }
        Some(rx(RExprKind::Map(out), V::Json))
    }

    fn match_expr(&mut self, subject: &Expr, arms: &[php::MatchArm]) -> Option<RExpr> {
        let sub = self.expr(subject)?;
        if !matches!(sub.ty, V::Int | V::Str) {
            return self.gap(
                "match on a value that isn't an integer or text",
                String::new(),
            );
        }
        let mut out = Vec::new();
        let mut default = None;
        for arm in arms {
            let c = self.expr(&arm.value)?;
            match &arm.conditions {
                Some(cs) => {
                    let mut pats = Vec::new();
                    for cond in cs {
                        match (cond, sub.ty) {
                            (Expr::Int(i), V::Int) => pats.push(MatchPat::Int(*i)),
                            (Expr::Str(s), V::Str) => pats.push(MatchPat::Str(s.clone())),
                            _ => {
                                return self.gap(
                                    "match arm that isn't a literal of the subject's type",
                                    String::new(),
                                );
                            }
                        }
                    }
                    out.push((pats, c));
                }
                None => default = Some(c),
            }
        }
        let Some(default) = default else {
            return self.gap(
                "match without a default arm",
                "an unmatched value throws UnhandledMatchError".to_owned(),
            );
        };
        if out.iter().any(|(_, c)| c.ty != default.ty) {
            return self.gap("match arms of different types", String::new());
        }
        let ty = default.ty;
        Some(rx(
            RExprKind::Match {
                subject: Box::new(sub),
                arms: out,
                default: Box::new(default),
            },
            ty,
        ))
    }
}

fn php_returns(body: &[Stmt]) -> bool {
    matches!(body.last(), Some(Stmt::Return(..)))
}
