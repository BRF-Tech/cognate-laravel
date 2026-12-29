//! Handler bodies: a PHP controller method or route closure, translated by rules into a typed,
//! release-independent body IR that a target renders as Rust. A body is translated in full or
//! not at all (a partly translated body can't compile); what stops it is recorded as gaps with
//! file and line, classified (a) no Laravel Rust counterpart, (b) third-party package,
//! (c) dynamic PHP, or "not yet" for this generator's own coverage.

use std::collections::BTreeMap;

#[path = "body_app.rs"]
pub mod app;
#[path = "body_carbon.rs"]
pub mod carbon;
#[path = "body_cases.rs"]
mod cases;
#[path = "body_central.rs"]
mod central;
#[path = "body_changes.rs"]
pub mod changes;
#[path = "body_coll.rs"]
pub mod coll;
#[path = "body_resolve.rs"]
pub mod computed;
#[path = "body_counts.rs"]
pub(crate) mod counts;
#[path = "body_created.rs"]
pub mod created;
#[path = "body_deletes.rs"]
pub mod deletes;
#[path = "body_events.rs"]
pub mod events;
#[path = "body_gate.rs"]
mod gate;
#[path = "body_given.rs"]
mod given;
#[path = "body_hooks.rs"]
pub mod hooks;
#[path = "body_http.rs"]
pub mod http;
#[path = "body_island.rs"]
pub mod island;
#[path = "body_lazy.rs"]
pub mod lazy;
#[path = "body_loads.rs"]
pub mod loads;
#[path = "body_login.rs"]
pub mod login;
#[path = "body_loops.rs"]
pub mod loops;
#[path = "body_mass.rs"]
pub mod mass;
#[path = "body_methods.rs"]
pub mod methods;
#[path = "body_named.rs"]
mod named;
#[path = "body_number.rs"]
pub mod number;
#[path = "body_page.rs"]
pub mod page;
#[path = "body_pivot.rs"]
pub mod pivot;
#[path = "body_reads.rs"]
mod reads;
#[path = "body_redirect.rs"]
pub mod redirect;
#[path = "body_resource.rs"]
pub mod resource;
#[path = "body_scope.rs"]
mod scope;
#[path = "body_scope_args.rs"]
mod scope_args;
pub(crate) use reads::{step_of, steps, steps_but};
pub(crate) use scope::{BUILDER_METHODS, listed};
#[path = "body_seed.rs"]
pub mod seed;
#[path = "body_session.rs"]
pub mod session;
#[path = "body_soft.rs"]
pub mod soft;
#[path = "body_sums.rs"]
mod sums;
#[path = "body_thrown.rs"]
pub(crate) mod thrown;
#[path = "body_try.rs"]
pub mod try_;
#[path = "body_tx.rs"]
pub mod tx;
#[path = "body_upload.rs"]
pub mod upload;
#[path = "body_upsert.rs"]
pub mod upsert;
#[path = "body_views.rs"]
pub mod views;
#[path = "body_walk.rs"]
pub mod walk;
#[path = "body_when.rs"]
mod when;
#[path = "body_worker.rs"]
pub mod worker;
#[path = "body_writes.rs"]
pub mod writes;

use writes::Write;

pub use app::{AppCtx, AppE, AppFn, AppQuery, AppS, ColTy, FIND_KEY, FnParam, QEnd};

#[path = "body_adapters.rs"]
pub mod adapters;
#[path = "body_cache.rs"]
pub mod cache;
#[path = "body_console.rs"]
pub mod console;

use crate::form_request;
use crate::inputs;
use crate::ir::{self, FieldType};
use crate::names;
use crate::php::{self, BinOp, Expr, Stmt, UnOp};
use crate::php_ir;
use crate::report::{Gap, GapClass};

pub(crate) const SQLITE_TINY_GAP: &str = "SQLite tinyint(1) value outside INTEGER or NULL storage";
pub(crate) const SQLITE_DATE_GAP: &str = "SQLite date cast outside the supported JSON forms";

/// A handler body.
#[derive(Debug, Clone)]
pub enum Body {
    Translated(Translated),
    Stub(Stub),
}

#[derive(Debug, Clone)]
pub struct Translated {
    pub params: Vec<HParam>,
    pub stmts: Vec<S>,
    /// Set when only a prefix of the body was translated: the statements before its first gap
    /// or its first write. The handler answers 501 from there.
    pub cut: Option<Cut>,
    /// Gaps of a body translated in full that fails closed on a path laravel-rust can't follow
    /// (a job pushed now inside a transaction, `body_tx.rs`): the unit stays `partial`.
    pub runtime_gaps: Vec<Gap>,
    /// What the body does statement by statement, for the 501s it may answer after a write
    /// (`late.rs`); empty for a prefix, which writes nothing.
    pub parts: Vec<crate::late::Part>,
}

impl Translated {
    /// How many of the leading statements bind the route's models and coerce its `int`
    /// parameters. PHP does both before the action's first statement: the models in a middleware
    /// (`SubstituteBindings`), the coercions at the call. A target validates the input
    /// ([`HParam::Valid`]) after them, so a missing model answers 404 whatever the input is.
    pub fn bindings(&self) -> usize {
        self.stmts
            .iter()
            .take_while(|s| match s {
                S::Let {
                    value: E::Bind { .. },
                    ..
                } => true,
                S::Let {
                    value: E::App(a), ..
                } => matches!(
                    &**a,
                    AppE::Php {
                        op: "route_int" | "opt_route_int",
                        ..
                    }
                ),
                _ => false,
            })
            .count()
    }
}

/// Where a handler's translation stopped: everything before it is translated and has no side
/// effect (no write, no service call, no dispatch), so stopping there with a 501 fails closed
/// exactly like a handler that isn't translated at all, and the paths that end before it
/// (validation, `abort()`, guards that throw) answer like PHP.
#[derive(Debug, Clone)]
pub struct Cut {
    /// `file:line` of the statement it stopped at.
    pub location: String,
    /// `write` (the statement writes or calls something that may) or `gap`.
    pub reason: &'static str,
    /// The gaps of the statements from the cut on.
    pub gaps: Vec<Gap>,
}

/// Method names that write or send something: a statement that calls one ends a guard prefix.
const WRITE_METHODS: &[&str] = &[
    "create",
    "createmany",
    "createquietly",
    "update",
    "updatequietly",
    "updateorcreate",
    "updateorinsert",
    "upsert",
    "insert",
    "insertorignore",
    "insertgetid",
    "save",
    "savequietly",
    "savemany",
    "push",
    "delete",
    "deletequietly",
    "forcedelete",
    "destroy",
    "restore",
    "increment",
    "decrement",
    "incrementeach",
    "decrementeach",
    "touch",
    "sync",
    "syncwithoutdetaching",
    "attach",
    "detach",
    "toggle",
    "associate",
    "dissociate",
    "firstorcreate",
    "lockforupdate",
    "sharedlock",
    "lock",
    "dispatch",
    "dispatchsync",
    "dispatchnow",
    "queue",
    "send",
    "notify",
    "put",
    "forget",
    "flush",
    "flash",
    "regenerate",
    "invalidate",
    "regeneratetoken",
    "attempt",
    "login",
    "logout",
    "post",
    "patch",
    "transaction",
    "begintransaction",
    "statement",
    "unprepared",
    "fill",
    "forcefill",
    "setattribute",
    "store",
    "storeas",
    "move",
    "copy",
];

/// Functions that write or send something.
const WRITE_FUNCTIONS: &[&str] = &[
    "dispatch",
    "dispatch_sync",
    "event",
    "broadcast",
    "session",
    "cache",
    "logger",
    "info",
    "report",
    "file_put_contents",
    "unlink",
    "mail",
    "header",
    "setcookie",
    "cookie",
];

/// Whether a PHP statement may write: a write method or function, a static call on a facade
/// that does I/O, or a call on a constructor-injected service.
pub fn php_writes(s: &Stmt, injected: &BTreeMap<String, String>) -> bool {
    php_write_count(s, injected) > 0
}

/// How many calls that may write [`php_writes`] finds in a statement.
fn php_write_count(s: &Stmt, injected: &BTreeMap<String, String>) -> usize {
    let mut hits = 0;
    php::visit_stmt(s, &mut |e| match e {
        Expr::MethodCall { object, method, .. } => {
            let service = matches!(&**object, Expr::Prop { object: o, name, .. }
                if matches!(&**o, Expr::Var(t) if t == "this") && injected.contains_key(name));
            if service || WRITE_METHODS.contains(&method.to_ascii_lowercase().as_str()) {
                hits += 1;
            }
        }
        Expr::StaticCall { class, method, .. } => {
            let base = names::basename(class);
            if WRITE_METHODS.contains(&method.to_ascii_lowercase().as_str())
                || matches!(
                    base,
                    "DB" | "Cache"
                        | "Http"
                        | "Mail"
                        | "Queue"
                        | "Event"
                        | "Bus"
                        | "Storage"
                        | "Log"
                        | "Session"
                        | "Notification"
                        | "Artisan"
                        | "File"
                        | "Redis"
                )
            {
                hits += 1;
            }
        }
        Expr::Call(name, _) if WRITE_FUNCTIONS.contains(&name.as_str()) => hits += 1,
        _ => {}
    });
    hits
}

#[derive(Debug, Clone)]
pub struct Stub {
    /// The main reason, for the report's per-category count.
    pub category: String,
    pub gaps: Vec<Gap>,
}

/// A handler argument.
#[derive(Debug, Clone, PartialEq)]
pub enum HParam {
    /// Route parameters, in URI order: (variable, type, what the variable gets when the request
    /// leaves its optional URI parameter out). `None` for a parameter the body doesn't use. A
    /// model's key is `{name}_key`. An `int` parameter is its text, `{name}_text`: PHP passes the
    /// handler the text and coerces it at the call, after the model bindings (`route_int` in the
    /// body's first statements).
    Params(Vec<(Option<String>, Ty, Absent)>),
    /// The request's locale (`crate::lang::Locale`), for `__()`, `trans_choice()`,
    /// `app()->getLocale()` and views that translate. `mutable` when the body calls
    /// `App::setLocale()`.
    Locale { mutable: bool },
    /// The validated input (last argument).
    Valid {
        var: String,
        input: String,
        module: String,
    },
    /// The framework's login guard (`body_login.rs`), for a body that logs in or out.
    Guard { model: String },
    /// The request itself (last argument): the body reads its attributes, its input, or
    /// validates it where PHP does. `mutable` unless the handler takes it only to validate its
    /// input after coercing its `int` parameters.
    Request { mutable: bool },
}

/// What a handler's route parameter gets when the request leaves its URI parameter out
/// (`{name?}`): see [`absent_of`].
#[derive(Debug, Clone, PartialEq)]
pub enum Absent {
    /// A required URI parameter: every request has it.
    Required,
    /// An optional URI parameter the handler doesn't read.
    Unused,
    /// This text: the route's `defaults()`, or the PHP parameter's own default.
    Text(String),
    /// This integer: an `int` parameter's own default, or its route default's text. A
    /// handler's parameters ([`HParam::Params`]) carry it as its text, which the handler coerces
    /// as it does the request's.
    Int(i64),
    /// PHP's `null`: the variable is optional (`Ty::Opt`).
    Null,
    /// Not translated: the request without the parameter answers 501, for this reason.
    NotHere(String),
}

/// What the handler's parameter `p` gets when the request leaves its URI parameter out. PHP
/// passes the route's parameters to the handler by position (`ControllerDispatcher`,
/// `Route::parametersWithoutNulls()`): the values the path matched, in URI order, then the
/// route's `defaults()` for the keys the path didn't give, in the order the route set them
/// (`RouteParameterBinder::replaceDefaults`); a handler parameter past them gets its own default.
/// That is the parameter's own value only when the route's defaults (past its required
/// parameters) are its first optional parameters, in URI order, and the handler takes its route
/// parameters in URI order: otherwise 501. `pos` is the URI parameter's position (`uri_params`
/// end in `?` when optional), `at` the parameter's among the handler's route parameters;
/// `defaults` are the route's, `None` when the php-facts file doesn't record them. `nulls`: a
/// `null` default makes the variable optional (every read of it is one a `null` is translated
/// for, `null_reads_translated`); otherwise that request answers 501.
pub fn absent_of(
    p: &php::Param,
    pos: usize,
    at: usize,
    model: bool,
    uri_params: &[String],
    defaults: Option<&[(String, serde_json::Value)]>,
    nulls: bool,
) -> Absent {
    if !uri_params.get(pos).is_some_and(|u| u.ends_with('?')) {
        return Absent::Required;
    }
    let not_here = |why: &str| Absent::NotHere(why.to_owned());
    if model {
        return not_here("a model bound to an optional route parameter");
    }
    let Some(defaults) = defaults else {
        return not_here("the php-facts file doesn't record the route's defaults()");
    };
    let required: Vec<&str> = uri_params
        .iter()
        .filter(|u| !u.ends_with('?'))
        .map(String::as_str)
        .collect();
    let optional: Vec<&str> = uri_params
        .iter()
        .filter_map(|u| u.strip_suffix('?'))
        .collect();
    let passed: Vec<&str> = defaults
        .iter()
        .map(|(k, _)| k.as_str())
        .filter(|k| !required.contains(k))
        .collect();
    if passed.len() > optional.len() || passed.iter().zip(&optional).any(|(a, b)| a != b) {
        return not_here(
            "the route's defaults() aren't its first optional parameters in URI order, and PHP passes them to the handler by position",
        );
    }
    if at != pos {
        return not_here(
            "the handler doesn't take its route parameters in URI order, and PHP passes them by position",
        );
    }
    let hint = p.hint.as_deref().unwrap_or("");
    if let Some((_, value)) = defaults.iter().find(|(k, _)| *k == p.name) {
        return match (value, hint) {
            (serde_json::Value::String(s), "string" | "") => Absent::Text(s.clone()),
            (serde_json::Value::String(s), "int") => match php_int(s) {
                Some(n) => Absent::Int(n),
                None => not_here("an `int` parameter whose route default isn't an integer's text"),
            },
            (serde_json::Value::Number(n), "int") => match n.as_i64() {
                Some(n) => Absent::Int(n),
                None => not_here("an `int` parameter whose route default isn't an integer"),
            },
            _ => not_here("a route default of another type than the parameter's"),
        };
    }
    match (&p.default, hint) {
        (None, _) => {
            not_here("the PHP parameter has no default, so PHP's call of the handler fails")
        }
        (Some(Expr::Null), "string" | "" | "int") if nulls => Absent::Null,
        (Some(Expr::Null), "string" | "" | "int") => {
            not_here("the handler reads the parameter where a null value isn't translated")
        }
        (Some(Expr::Null), _) => {
            not_here("a null default of a parameter that isn't text or an int")
        }
        (Some(Expr::Str(s)), "string" | "") => Absent::Text(s.clone()),
        (Some(Expr::Int(n)), "int") => Absent::Int(*n),
        _ => not_here("a default that isn't a literal of the parameter's type"),
    }
}

/// An integer's text as PHP writes it (`0`, `-12`), as an integer.
fn php_int(s: &str) -> Option<i64> {
    let digits = s.strip_prefix('-').unwrap_or(s);
    let canonical = s == "0"
        || (!digits.is_empty()
            && !digits.starts_with('0')
            && digits.bytes().all(|b| b.is_ascii_digit()));
    if canonical { s.parse().ok() } else { None }
}

/// Whether every read of the variable `$name` in `body` is one the translation of a `null`
/// value covers: an operand of `.`, a part of an interpolation (both read `null` as empty), the
/// left of `??`, or a side of `=== null` / `!== null`. Any other read, or a write, leaves the
/// variable plain (and a request without the parameter answers 501).
pub fn null_reads_translated(body: &[Stmt], name: &str) -> bool {
    let is_var = |e: &Expr| matches!(e, Expr::Var(v) if v == name);
    let (mut all, mut covered) = (0usize, 0usize);
    for s in body {
        php::visit_stmt(s, &mut |e| {
            if is_var(e) {
                all += 1;
            }
            match e {
                Expr::Binary(BinOp::Concat, l, r) => {
                    covered += usize::from(is_var(l)) + usize::from(is_var(r));
                }
                Expr::Interp(parts) => covered += parts.iter().filter(|p| is_var(p)).count(),
                Expr::Binary(BinOp::Coalesce, l, _) => covered += usize::from(is_var(l)),
                Expr::Binary(BinOp::Identical | BinOp::NotIdentical, l, r) => {
                    if matches!(&**r, Expr::Null) {
                        covered += usize::from(is_var(l));
                    } else if matches!(&**l, Expr::Null) {
                        covered += usize::from(is_var(r));
                    }
                }
                _ => {}
            }
        });
    }
    all == covered
}

/// The raw attributes of a create: `(attribute, field, kind)` (`body_app.rs`).
pub type RawAttrs = Vec<(String, String, &'static str)>;

/// What a body's object ([`Ty::Obj`]) is.
#[derive(Debug, Clone, PartialEq)]
pub enum ObjTy {
    /// An object of one of the app's services: a class's object, an interface's object, an
    /// enum's case.
    Service(crate::php_ir::ClassRef),
    /// Laravel's HTTP client response (`Http::get(..)`).
    HttpResponse,
    /// The responses of `Http::pool(..)`.
    HttpPooled,
    /// A list of paths (`File::files()`, ...).
    Paths,
    /// A list of files with their information (`File::allFiles()`).
    Files,
    /// One file and its information.
    FileInfo,
    /// A command's progress bar.
    ProgressBar,
}

/// A body type.
#[derive(Debug, Clone, PartialEq)]
pub enum Ty {
    Str,
    Int,
    Float,
    Bool,
    /// `serde_json::Value`.
    Json,
    Model(String),
    OptModel(String),
    Models(String),
    /// A collection of models whose keys may no longer be `0..n` (`filter()`, `take()`,
    /// `keyBy()`): `(PHP key, model)` pairs (`body_coll.rs`).
    KeyedModels(String),
    /// The validated input struct.
    Input(String),
    Opt(Box<Ty>),
    Response,
    Null,
    /// A point in time (`laravel::time::Timestamp`): `now()`, a timestamp column.
    Time,
    /// An object: of one of the app's value classes (the services translator's struct), or one
    /// the framework's rules hold (an HTTP response, a command's progress bar). Its PHP class
    /// and what it is.
    Obj(String, ObjTy),
    /// An exception (`crate::errors::Exception`, PHP's view of it) of PHP's or the app's class
    /// (`body_try.rs`): a value `new X(..)` built, a function returned or a `catch` took.
    Exc(String),
    /// A user one of the PHP app's session guards has (`Auth::guard('x')->user()`), as the bridge
    /// reports it (`crate::bridge::GuardUser`: its class, key and attributes).
    PhpUser,
    /// An object of one of the app's value classes that holds models (a model, a collection of
    /// them): a struct of `src/app_code.rs` (`body_app.rs`, [`app::RecordDef`]), by PHP class.
    Record(String),
    /// A PHP value as the services rules hold it (`crate::php_rt::Value`): an array of the app's
    /// objects a service returned (its docblock's element class), which a `foreach` takes object
    /// by object and an island reads as it is (generators v0.11, `body_console.rs`).
    Php(Option<String>),
    /// Models grouped by a column's value (`groupBy('col')`): `(PHP key, models)` pairs, the
    /// groups in the order their first model came (`body_console.rs`).
    Groups(String),
    /// A page of models `paginate()` gave (`body_page.rs`): the models are in the variable, what
    /// the paginator knows besides them in one of its own.
    Page(String),
}

/// How a body reads a validated value, which PHP leaves in the type the request gave it
/// (`"7"` stays text under `integer`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputRead {
    /// The value where its PHP type is the read's, else the named 501.
    Exact,
    /// A write to or a comparison with a column of the read's type, which converts text of a number.
    Column,
    /// PHP's value as it is (`Ty::Json`): an answer, an array's item.
    Raw,
}

impl E {
    /// A validated value (or one with a default) read as `read`, a missing key as null when
    /// `or_null`; any other expression as it is.
    pub(crate) fn input_as(self, read: InputRead, or_null: bool) -> E {
        match self {
            E::InputField(of, key, ty, InputRead::Exact, null) => {
                E::InputField(of, key, ty, read, null || or_null)
            }
            E::UnwrapOr(v, d) => E::UnwrapOr(Box::new(v.input_as(read, or_null)), d),
            other => other,
        }
    }

    /// A value on its way to a column of its type.
    pub(crate) fn for_column(self) -> E {
        self.input_as(InputRead::Column, false)
    }

    /// PHP's value (`Ty::Json`) of a validated field or of `$request->input('key')`, if this
    /// reads one.
    pub(crate) fn input_raw(&self, or_null: bool) -> Option<E> {
        if let E::Input(key) = self {
            return Some(E::App(Box::new(AppE::Php {
                op: "sent_value",
                args: vec![E::App(Box::new(AppE::InputValue(key.clone())))],
            })));
        }
        // `$request->input('key', 'default')`.
        if let E::App(a) = self
            && let AppE::Php {
                op: "input_text_or",
                args,
            } = &**a
        {
            return Some(E::App(Box::new(AppE::Php {
                op: "sent_or",
                args: args.clone(),
            })));
        }
        matches!(self, E::InputField(..)).then(|| self.clone().input_as(InputRead::Raw, or_null))
    }
}

/// A query cast can raise PHP's array-to-string warning inside a translation probe.
/// The probe must let that error wait until the original statement.
pub fn casts_query(e: &E) -> bool {
    let mut found = false;
    walk::each_call(e, &mut |v| {
        found |= matches!(
            v,
            walk::Visit::Op {
                op: "query_cast",
                ..
            }
        );
    });
    found
}

/// `view()`'s data, with `compact('a', 'b')` as the array it makes of those variables.
fn view_data(args: &[php::Arg]) -> Option<Expr> {
    let data = Expr::positional(args, 1)?;
    let Expr::Call(name, names) = data else {
        return Some(data.clone());
    };
    if name != "compact" {
        return Some(data.clone());
    }
    let mut items = Vec::new();
    for name in names {
        let list = match &name.value {
            Expr::Array(list) if list.iter().all(|i| i.key.is_none() && !i.spread) => {
                list.iter().map(|i| &i.value).collect()
            }
            one => vec![one],
        };
        for name in list {
            let Expr::Str(var) = name else {
                return Some(data.clone());
            };
            items.push(php::ArrayItem {
                key: Some(Expr::Str(var.clone())),
                value: Expr::Var(var.clone()),
                spread: false,
            });
        }
    }
    Some(Expr::Array(items))
}

/// Whether an enum's case, as a view has it, holds the answer of `what`.
fn case_has(case: &Expr, what: &str) -> bool {
    let Expr::Array(entries) = case else {
        return false;
    };
    let has = |key: &str| {
        entries
            .iter()
            .any(|e| matches!(&e.key, Some(Expr::Str(k)) if k == key))
    };
    has(crate::enums::CASE) && has(what)
}

/// The models a view's data gives it, and those their relations reach.
fn view_models<'a>(app: &'a AppCtx<'_>, tys: &[Ty]) -> Vec<&'a crate::ir::Model> {
    fn models_of(ty: &Ty, out: &mut Vec<String>) {
        match ty {
            Ty::Model(m)
            | Ty::OptModel(m)
            | Ty::Models(m)
            | Ty::KeyedModels(m)
            | Ty::Groups(m)
            | Ty::Page(m) => out.push(m.clone()),
            Ty::Opt(t) => models_of(t, out),
            _ => {}
        }
    }
    let mut todo = Vec::new();
    for t in tys {
        models_of(t, &mut todo);
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut models = Vec::new();
    while let Some(name) = todo.pop() {
        if seen.insert(name.clone())
            && let Some(m) = app.model(&name)
        {
            todo.extend(m.relations.iter().map(|r| r.target.clone()));
            models.push(m);
        }
    }
    models
}

/// A value an island reads: a body variable or a node the body rules translated, bound to a
/// variable of the island (`body_island.rs`).
#[derive(Debug, Clone, PartialEq)]
pub struct IslandBind {
    pub name: String,
    pub value: E,
    pub conv: IslandConv,
    /// The island writes it (bound `mut`, written back).
    pub mutable: bool,
}

/// How a body value enters an island (`php_rt`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandConv {
    /// Numbers and booleans, plain or optional.
    Copy,
    /// Text as PHP's bytes.
    Str,
    OptStr,
    /// A JSON value as `json_decode($json, true)` reads it.
    Json,
    Null,
    /// An object, by reference.
    Obj,
    OptObj,
    /// A PHP value the body holds (`Ty::Php`), a copy (its arrays are copy on write).
    Php,
}

/// An argument of a translated service's method (`E::Service`).
#[derive(Debug, Clone, PartialEq)]
pub enum ServiceArg {
    /// A body value and how it enters the service: `str` | `int` | `float` | `bool` | `json` (an
    /// array, as `json_decode(.., true)` reads it).
    Value(Box<E>, &'static str),
    /// A parameter the call leaves out: its PHP default.
    Default(crate::php_ir::DefaultLit),
}

/// How an island's result goes back to the body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandBack {
    Copy,
    Str,
    OptStr,
    /// An array as PHP's `json_encode` writes it.
    Json,
}

/// A statement.
#[derive(Debug, Clone, PartialEq)]
pub enum S {
    Let {
        name: String,
        value: E,
        mutable: bool,
    },
    Assign {
        name: String,
        value: E,
    },
    If {
        branches: Vec<(E, Vec<S>)>,
        otherwise: Option<Vec<S>>,
    },
    ForEach {
        var: String,
        iter: E,
        body: Vec<S>,
    },
    Return(E),
    /// `abort(status)`.
    Abort(u16),
    Expr(E),
    /// A job's or a command's `return;` (`return self::SUCCESS;`).
    ReturnUnit,
    /// A policy's `return <bool>;`.
    ReturnValue(E),
    /// A command's `return self::FAILURE;` (an exit code other than 0).
    ReturnCode(u8),
    /// A command's `$this->info(..)` / `line` / `comment` / `error` / `warn`: Laravel prints
    /// them all on stdout, as plain lines when the output isn't a terminal.
    ConsoleLine(E),
    /// `App::setLocale($x)` / `app()->setLocale($x)`: the locale of the rest of the body.
    SetLocale(E),
    /// `abort($status, $message)`.
    AbortWith(u16, E),
    /// `if (! $x) { <leaves> }` on an optional value: from here on `name` holds the value.
    /// `truthy_text`: text PHP calls false (`""`, `"0"`) leaves too.
    LetSome {
        name: String,
        value: E,
        truthy_text: bool,
        otherwise: Vec<S>,
        /// A later statement writes the value (`$x->update([...])`): `let Some(mut x)`.
        mutable: bool,
    },
    /// A middleware's `return $next($request);`.
    Next,
    /// A middleware's `$response = $next($request);`: the rest of the middleware changes the
    /// response the request got (the request is gone after it, as Laravel Rust's `Next` takes it).
    NextInto {
        var: String,
        mutable: bool,
        /// The app uses stancl/tenancy and the rest of the middleware does more than set
        /// headers (v0.11): `$next` runs in `crate::bridge::keep_tenant`, and the rest runs in
        /// the tenant the request initialized, if any (`resume_tenant`), as PHP's middleware
        /// still sees it after `$next`.
        kept: bool,
    },
    /// `$response->headers->set('Name', $text, $replace)` on the response `$next` returned.
    SetHeader {
        var: String,
        name: String,
        value: E,
        replace: bool,
    },
    /// `$response->headers->remove('Name')` on the response `$next` returned.
    RemoveHeader {
        var: String,
        name: String,
    },
    /// `return $response;`: the response `$next` returned, changed.
    ReturnNextResponse(String),
    /// A middleware's `tenancy()->initialize($tenant)` (stancl/tenancy): the PHP side resolves
    /// the tenant through the bridge (`tenant_context`), and the rest of the body and the request
    /// after it run on the tenant's connection.
    InTenant {
        tenant: E,
        body: Vec<S>,
    },
    /// `$request->attributes->set('name', $value)`, with the value's type.
    SetAttribute(String, E, Ty),
    /// What the app-level rules translate (`body_app.rs`).
    App(Box<AppS>),
    /// A command's output, the `File` facade, a command that runs another (`body_worker.rs`).
    Worker(Box<worker::WorkerS>),
    /// Statements over PHP values translated by the services rules (`body_island.rs`); the
    /// body variables they assign are written back.
    Island {
        binds: Vec<IslandBind>,
        muts: Vec<(String, IslandBack)>,
        block: Box<crate::php_ir::Block>,
    },
    /// `$model->forceFill([...])->save()` / `->saveQuietly()`: the fields set, then written.
    Update {
        var: String,
        fields: Vec<(String, E)>,
        quietly: bool,
        /// The model, when it has an `id` key: the write goes through a keyed query, so the
        /// `updated_at` the generated clock gives is written even when it equals the stored one
        /// (before 0.5.0 a model-level `update!` replaced it with laravel-rust's clock).
        model: Option<String>,
    },
    /// The end of a guard prefix: the rest of the PHP body, from this place (`file:line`), isn't
    /// translated, the handler answers 501 (fails closed).
    NotTranslated(String),
    /// A write to the PHP app's session (`session_write`, `body_session.rs`): queued where PHP
    /// makes it, sent through the bridge with the handler's response.
    SessionWrite(session::SessionWrite),
    /// stancl/tenancy's `tenancy()->end()` (`body_session.rs`): nothing outside a tenant; fails
    /// closed (501) inside one. The `file:line`.
    EndTenant(String),
    /// A package's API called through the bridge (`adapter_call`): `service.method` of a
    /// generated adapter, with named arguments (a JSON object). The result is dropped, as PHP
    /// dropped it.
    PackageCall {
        service: String,
        method: String,
        args: E,
    },
}

/// An expression, with what it means in Laravel terms.
#[derive(Debug, Clone, PartialEq)]
pub enum E {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Null,
    Var(String, Ty),
    /// A JSON value built from parts.
    JsonObject(Vec<(String, E)>),
    JsonArray(Vec<E>),
    /// A value of type `ty` as JSON.
    ToJson(Box<E>),
    /// String concatenation and interpolation.
    Format(Vec<E>),
    Binary(BinOp, Box<E>, Box<E>, Ty),
    Not(Box<E>),
    /// A model field read: (object, field, field type).
    Field(Box<E>, String, Ty),
    /// An input field read: (object, field, type).
    /// PHP's key, and whether a missing one is null (`??`) rather than PHP's error.
    InputField(Box<E>, String, Ty, InputRead, bool),
    /// `Model::findOrFail(key)`: the model, or Eloquent's `ModelNotFoundException` for `class`
    /// with the key as given.
    FindOrFail {
        model: String,
        class: String,
        key: Box<E>,
    },
    /// `Model::find(key)`.
    Find {
        model: String,
        key: Box<E>,
    },
    /// Route model binding: the model, or the 404 PHP's binding gives
    /// (`No query results for model [App\Models\Note] 7`). `column` is the database column PHP's
    /// binding queries when it isn't the primary key (a route's `{post:slug}`, the model's
    /// getRouteKeyName()): the query compares it with the route's text, `WHERE column = ?`, as
    /// PHP's does. `None` finds by the primary key.
    Bind {
        model: String,
        class: String,
        key: Box<E>,
        column: Option<String>,
        /// The width in bits of an integer key, which the database compares with the route's text
        /// (`crate::php::int_key`): `/notes/abc` finds no row on SQLite and is PostgreSQL's error.
        /// 8 is SQLite's one-byte integer. `None` for a text key and for `column`.
        bits: Option<i64>,
        /// Pass PHP's original route text to MySQL even for integer columns.
        mysql_text: bool,
        /// Without the rows PHP soft-deleted.
        soft: bool,
    },
    /// `Model::all()`.
    All {
        model: String,
    },
    /// A query on a model: filters `(field, operator, value)`, ordering `(field, descending)`,
    /// a limit and what it returns. `class` is the model's PHP class (`firstOrFail()`'s
    /// `ModelNotFoundException`).
    Query {
        model: String,
        class: String,
        filters: Vec<(String, &'static str, E)>,
        order: Vec<(String, bool)>,
        limit: Option<i64>,
        terminal: QueryEnd,
    },
    /// A model with relations loaded: `$post->load('comments')`.
    Load {
        model: String,
        value: Box<E>,
        /// Fields, the ones of a nested path (`comments.user`) with a dot between.
        relations: Vec<String>,
        /// The same paths as the target's eager loads: each step's model and field.
        paths: Vec<app::LoadPath>,
        /// The relations whose related model PHP soft-deletes, with that model. `None`: one
        /// can't leave the deleted rows out.
        soft: Option<Vec<(String, String)>>,
    },
    /// `Str::uuid()` as text.
    Uuid,
    /// A value converted to text.
    ToText(Box<E>),
    /// `cond ? a : b`.
    IfElse(Box<E>, Box<E>, Box<E>),
    /// `$x ?? $default` on an optional value.
    UnwrapOr(Box<E>, Box<E>),
    /// A PHP string or number function from [`STRING_FUNCTIONS`].
    Func(String, Vec<E>),
    /// A JSON response.
    JsonResponse {
        value: Box<E>,
        status: u16,
        /// The value's run tells whether it is JSON: the router's and `response($value)`'s own
        /// rule (`Router::toResponse`, `Response::setContent`), an array or a model as JSON, any
        /// other value as its text, null as an empty page. `response()->json()` is always JSON.
        content: bool,
    },
    /// An HTML (text) response.
    Text {
        value: Box<E>,
        status: u16,
    },
    Redirect {
        to: Box<E>,
        status: u16,
        /// What it leaves in the session for the next page, in PHP's order.
        flash: Vec<redirect::Flash>,
    },
    NoContent,
    /// `Some(x)` for an `Option` slot.
    Some(Box<E>),
    /// A view rendered with its data (the Blade view converted to MiniJinja), and the model
    /// methods it calls, computed by the handler (generators v0.12, `body_views.rs`).
    View {
        name: String,
        data: Vec<(String, E)>,
        calls: Vec<views::ViewCallE>,
        /// It calls `@vite` or prints a line whose key may name a group: rendered through
        /// `crate::views::render`, for the exceptions PHP raises there.
        vite: bool,
    },
    /// `view($name, [..])` with a name computed at run time (v0.11): the converted view of that
    /// name among `views` (the app's views the name's literal parts allow), 501 for one of
    /// `untranslated` (a view that didn't convert), PHP's `InvalidArgumentException` for any
    /// other name. `namespaces`: the app's view namespaces (an unknown one is PHP's "No hint
    /// path defined").
    ///
    /// `calls`: the model methods each of `views` calls (generators v0.12); `why`: how the
    /// candidates were found, when the name's values are a finite set the code shows
    /// (`body_views.rs` `text_values`).
    ViewComputed {
        name: Box<E>,
        views: Vec<String>,
        untranslated: Vec<String>,
        namespaces: Vec<String>,
        data: Vec<(String, E)>,
        calls: Vec<(String, Vec<views::ViewCallE>)>,
        why: Option<String>,
    },
    /// `Str::random(n)`.
    Random(Box<E>),
    /// `$this->name` on a job (its serialized fields) or a command's argument.
    SelfField(ThisProp, Ty),
    /// `__($key, [...], $locale)` / `trans()`: the line as text, or (`json`) a whole group of
    /// lines (`__('messages')`) as JSON.
    Trans {
        key: Box<E>,
        replace: Vec<(String, E)>,
        locale: Option<Box<E>>,
        json: bool,
    },
    /// `trans_choice($key, $number, [...], $locale)`; `countable`: the number is a list, counted;
    /// `refuses`: the key may name a group of lines, PHP's `TypeError`.
    TransChoice {
        key: Box<E>,
        number: Box<E>,
        countable: bool,
        refuses: bool,
        replace: Vec<(String, E)>,
        locale: Option<Box<E>>,
    },
    /// `app()->getLocale()`: the current locale.
    Locale,
    /// The app's configured locale, outside a request (jobs, commands, policies).
    DefaultLocale,
    /// `$request->header('Name')`: the first value, `None` when the header is missing.
    Header(String),
    /// `$request->bearerToken()`, by Laravel's rule.
    BearerToken,
    /// `$a ?: $b` on text: `a` unless PHP calls it false (null, `""`, `"0"`). The type is the
    /// result's: `Str` when `b` is text, `Opt(Str)` when it is optional.
    Elvis(Box<E>, Box<E>, Ty),
    /// `$x === null` (`true`) or `$x !== null` (`false`) on an optional value.
    IsNull(Box<E>, bool),
    /// `$model->field === null` / `!== null` on a nullable column of any type.
    FieldIsNull {
        object: Box<E>,
        field: String,
        is_null: bool,
    },
    /// `hash('sha256', $text)`: lowercase hex.
    Sha256(Box<E>),
    /// `now()`, as a value written to a timestamp column.
    Now,
    /// A query run on a named connection: `Model::on('pgsql')->...`.
    OnConnection(String, Box<E>),
    /// `$request->input('key')` in a middleware: the text PHP reads after its global
    /// `TrimStrings` and `ConvertEmptyStringsToNull` (`None` when missing or empty).
    Input(String),
    /// PHP's truthiness of a JSON value (`! $claims` on an array a service returned).
    JsonTruthy(Box<E>),
    /// `$a['key']` on a JSON value. `strict`: a missing key throws as PHP's warning does under
    /// Laravel (`ErrorException`); otherwise (`$a['key'] ?? null`) it is null.
    JsonGet {
        value: Box<E>,
        key: String,
        strict: bool,
    },
    /// `Model::find($value)` with a JSON value or text: the value as the model's key (`int`: the
    /// bits of an integer key), no query for null.
    FindJson {
        model: String,
        key: Box<E>,
        int: Option<i64>,
    },
    /// A translated service's method: `new()` (a constructor without parameters), then the call.
    /// `returns`: `json` | `str` | `int` | `float` | `bool`.
    Service {
        class: crate::php_ir::ClassRef,
        /// How the object is made: `new` (a fresh object) or `cognate_booted` (a container
        /// singleton as the service providers left it).
        ctor: &'static str,
        method: crate::php_ir::Member,
        args: Vec<ServiceArg>,
        returns: &'static str,
    },
    /// What the app-level rules translate (`body_app.rs`).
    App(Box<AppE>),
    /// The paths helpers, the `File` facade, a job's attempts (`body_worker.rs`).
    Worker(Box<worker::WorkerE>),
    /// Laravel's `Http` client (`body_http.rs`).
    Http(Box<http::HttpE>),
    /// An expression over PHP values translated by the services rules (`body_island.rs`).
    Island {
        binds: Vec<IslandBind>,
        value: Box<crate::php_ir::Expr>,
        back: IslandBack,
    },
    /// What the v0.11 console rules add (`body_console.rs`).
    Console(Box<console::ConsoleE>),
}

/// What a query returns.
#[derive(Debug, Clone, PartialEq)]
pub enum QueryEnd {
    Get,
    /// `get(['id', 'title'])`: only those fields, as JSON objects: each field and its column, the
    /// JSON's key.
    GetFields(Vec<(String, String)>),
    First,
    FirstOrFail,
    Count,
    Exists,
}

/// What `$this->x` reads in a job or a command ([`Ctx::this_props`]).
#[derive(Debug, Clone, PartialEq)]
pub enum ThisProp {
    /// A field of the job (its serialized constructor parameter).
    Field(String),
    /// A variable the command binds (an argument or option).
    Var(String),
}

/// What the translator knows about the app.
pub struct Ctx<'a> {
    /// PHP model class -> Rust struct.
    pub structs: &'a BTreeMap<String, String>,
    /// Rust struct -> fields (name, type, nullable), hidden fields left out.
    pub fields: BTreeMap<String, Vec<(String, FieldType, bool)>>,
    /// Rust struct -> relation fields (PHP name -> Rust field).
    pub relations: BTreeMap<String, BTreeMap<String, String>>,
    /// Route names -> URI, for `redirect()->route('name')`.
    pub route_names: &'a BTreeMap<String, String>,
    /// The app's Blade views, converted on demand.
    pub views: Option<&'a crate::view_files::Views<'a>>,
    /// What the method is: a route handler, or a job's, command's or policy's method.
    pub mode: Mode,
    /// `$this->x` reads the method may make: PHP property -> (what it reads, type).
    pub this_props: BTreeMap<String, (ThisProp, Ty)>,
    /// The PHP file, for gap locations.
    pub file: String,
    /// The app's language lines: whether a literal key is a line or a whole group.
    pub lang: Option<&'a ir::Lang>,
    /// The translated services: how to construct one and call its methods.
    pub services: Option<&'a crate::services::Catalog>,
    /// The class's constructor-injected services: property -> PHP class.
    pub injected: BTreeMap<String, String>,
    /// The app-level rules: the app's own methods, models and request attributes.
    pub app: Option<&'a AppCtx<'a>>,
    /// The PHP class `$this` is (a controller, a service, a model).
    pub class: Option<String>,
    /// A function's return type (`Mode::Function`).
    pub returns: Option<Ty>,
    /// A middleware the app runs on every request (`$middleware->append()` in
    /// `bootstrap/app.php`): it runs before routing, so before the session starts.
    pub global: bool,
    /// A route of the handler runs a middleware that may start a tenant before the body
    /// (`tenancy()->initialize()` in one of the app's middleware, or stancl's own): the body may
    /// run inside one.
    pub tenant_routes: bool,
    /// The parameters of the handler's route's domain (`{account}.example.com`), which PHP passes
    /// to the handler before the path's: none outside a route handler.
    pub host_params: Vec<String>,
}

/// An input struct's fields as body types (request key -> type), for `$data['key']` reads.
pub fn input_types(input: &ir::Input) -> BTreeMap<String, Ty> {
    let mut out = BTreeMap::new();
    for field in &input.fields {
        let base = match field.ty {
            ir::InputType::Text => Ty::Str,
            ir::InputType::Int => Ty::Int,
            ir::InputType::Float => Ty::Float,
            ir::InputType::Bool => Ty::Bool,
            ir::InputType::List => Ty::Json,
            ir::InputType::File => continue,
        };
        let ty = match field.presence {
            ir::Presence::Required => base,
            _ => Ty::Opt(Box::new(base)),
        };
        out.insert(field.key.clone().unwrap_or_else(|| field.name.clone()), ty);
    }
    out
}

/// The type a validated field is read as: a list as the JSON it is, null in it.
pub(super) fn read_as(ty: Ty) -> Ty {
    match ty {
        Ty::Opt(inner) if *inner == Ty::Json => Ty::Json,
        ty => ty,
    }
}

impl Ctx<'_> {
    /// The injected services whose calls may write or send: all but the classes the services
    /// translator translated in full (plain computation over PHP values, no I/O).
    pub fn effectful_injected(&self) -> BTreeMap<String, String> {
        self.injected
            .iter()
            .filter(|(_, class)| {
                !self
                    .services
                    .and_then(|c| c.classes.get(*class))
                    .is_some_and(|c| {
                        !c.methods.is_empty() && c.methods.values().all(|m| m.translated)
                    })
            })
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }
}

/// The interface whose instances the container validates when it resolves them:
/// `FormRequestServiceProvider::boot()` registers `afterResolving(ValidatesWhenResolved::class,
/// fn ($resolved) => $resolved->validateResolved())`.
const VALIDATES_WHEN_RESOLVED: &str = "Illuminate\\Contracts\\Validation\\ValidatesWhenResolved";

/// Why the container may validate an instance of the app's class `class` when it resolves it,
/// which the generator doesn't translate: (the gap's construct, its evidence). The class or an
/// ancestor (`Facts::ancestors`) is `FormRequest`; one of them implements
/// `ValidatesWhenResolved` (directly or through an app interface); or the app hasn't got the
/// class's source, or its chain leaves the app at a parent whose source the app hasn't got, so
/// whether it is validated isn't known. `None`: the whole chain is the app's and none of it
/// implements the interface.
pub(crate) fn validated_when_resolved(
    facts: &crate::facts::Facts,
    class: &str,
) -> Option<(&'static str, String)> {
    let class = class.trim_start_matches('\\');
    let mut chain = vec![class.to_owned()];
    chain.extend(facts.ancestors(class));
    if chain.iter().any(|c| c == form_request::FORM_REQUEST) {
        return Some((
            "form request parameter",
            format!(
                "`{class}` is a `FormRequest`: the container runs its `authorize()` and `rules()` when it resolves it (`FormRequestServiceProvider`), which isn't translated for it"
            ),
        ));
    }
    if let Some(c) = chain
        .iter()
        .find(|c| implements(facts, c, VALIDATES_WHEN_RESOLVED, 0))
    {
        return Some((
            "form request parameter",
            format!(
                "`{c}` implements `ValidatesWhenResolved`: the container runs its `validateResolved()` when it resolves it (`FormRequestServiceProvider`), which isn't translated yet"
            ),
        ));
    }
    let last = chain.last().map_or(class, String::as_str);
    if facts.class(last).is_some() {
        return None;
    }
    Some(if last == class {
        (
            "parameter of a class whose source isn't the app's",
            format!(
                "the app hasn't got `{class}`'s source, so whether the container validates it when it resolves it (`ValidatesWhenResolved`) isn't known"
            ),
        )
    } else {
        (
            "parameter of a class whose parent isn't the app's",
            format!(
                "`{class}` extends `{last}`, whose source the app hasn't got, so whether the container validates it when it resolves it (`ValidatesWhenResolved`) isn't known"
            ),
        )
    })
}

/// Whether the app's class or interface `class` implements `interface`, directly or through an
/// app interface it implements or extends (at most 8 deep).
pub(crate) fn implements(
    facts: &crate::facts::Facts,
    class: &str,
    interface: &str,
    depth: usize,
) -> bool {
    if depth > 8 {
        return false;
    }
    let Some((_, file)) = facts.class(class) else {
        return false;
    };
    let Some(c) = file.class(class) else {
        return false;
    };
    c.implements
        .iter()
        .chain(&c.parents)
        .map(|i| i.trim_start_matches('\\'))
        .any(|i| i == interface || implements(facts, i, interface, depth + 1))
}

/// The gaps that stop a handler before its first statement, so it answers 501 naming them:
/// each attribute the generator doesn't read (`attributes::unread_in_chain`) on the
/// controller (its class, methods, parameters, properties and the closures in its methods; its
/// app parents' and app traits' too) or on a route's closure; and each class the controller's
/// constructor takes that the container validates when it resolves it
/// (`validated_when_resolved`).
fn handler_stops(ctx: &Ctx<'_>, f: &php::FunctionLike) -> Vec<Gap> {
    let at = format!("{}:{}", ctx.file, f.line);
    let Some(app) = ctx.app else {
        return Vec::new();
    };
    let unread = match &ctx.class {
        Some(class) => {
            crate::attributes::unread_in_chain(app.facts, class, crate::attributes::ALLOWED)
        }
        None => crate::attributes::unread_route(f, crate::attributes::ALLOWED),
    };
    let mut gaps = crate::attributes::gaps(&unread, &at);
    for (prop, class) in &ctx.injected {
        let app_class = class.starts_with("App\\") || class.starts_with("Modules\\");
        if !(app_class || class == form_request::FORM_REQUEST)
            || ctx.structs.contains_key(class)
            || app.kept_models.contains_key(class)
        {
            continue;
        }
        if let Some((construct, why)) = validated_when_resolved(app.facts, class) {
            gaps.push(Gap {
                class: GapClass::NotYet,
                construct: construct.to_owned(),
                location: Some(at.clone()),
                evidence: format!("`{class} ${prop}` of the controller's `__construct()`: {why}"),
                bridge: None,
            });
        }
    }
    gaps
}

/// A class's constructor-promoted parameters typed with a class: property -> class.
pub fn injected(class: &php::Class) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Some(ctor) = class.method("__construct") {
        for p in &ctor.params {
            if p.promoted.is_some()
                && let Some(h) = &p.hint
                && h.contains('\\')
            {
                out.insert(p.name.clone(), h.trim_start_matches('\\').to_owned());
            }
        }
    }
    out
}

/// The variable that holds the locale in generated bodies (a PHP variable can't be named so by
/// accident: `cognate_` is the generator's prefix).
pub const LOCALE_VAR: &str = "cognate_locale";

/// What kind of method a body belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// A route action: it returns a response.
    #[default]
    Handler,
    /// A job's `handle()`: returns nothing.
    Job,
    /// A command's `handle()`: returns an exit code (only `SUCCESS`/`0` is translated).
    Command,
    /// A policy ability: returns a bool.
    Policy,
    /// A middleware's `handle(Request $request, Closure $next)`: runs `$next` or answers itself.
    Middleware,
    /// One of the app's own methods a body calls: a function of `src/app_code.rs`.
    Function,
}

/// What a translated middleware body needs from the generated crate.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MiddlewareUses {
    /// It starts a tenant (`tenancy()->initialize()`): bridge `tenant_context`.
    pub tenant: bool,
    /// It hashes with SHA-256 (`sha2`, `hex`).
    pub sha256: bool,
    /// It reads the request's input (`$request->input()`): the request is read and put back.
    pub input: bool,
    /// It reads the request's query string (`$request->query()`).
    pub query: bool,
    /// It calls translated services (`php_rt`).
    pub services: bool,
    /// It reads the tenant the bridge put around the request (`tenant()`, `tenancy()`).
    pub tenant_read: bool,
}

/// The coverage numbers of one body.
#[derive(Debug, Clone, Copy, Default)]
pub struct Counts {
    pub expressions: usize,
    pub translated: usize,
}

impl Ty {
    fn service_class(&self) -> Option<&php_ir::ClassRef> {
        match self {
            Ty::Opt(inner) => inner.service_class(),
            Ty::Obj(_, ObjTy::Service(c)) => Some(c),
            _ => None,
        }
    }

    fn carries_object(&self) -> bool {
        self.service_class()
            .is_some_and(|c| c.kind != php_ir::ClassKind::Enum)
    }
}

/// The parameters of framework methods that a rule reads by their names.
const NAMED_PARAMETERS: &[(&str, &str)] = &[
    ("make", "get"),
    ("make", "set"),
    ("random", "length"),
    ("retry", "sleepMilliseconds"),
    ("retry", "throw"),
    ("retry", "times"),
    ("retry", "when"),
];

struct T<'c, 'a> {
    ctx: &'c Ctx<'a>,
    vars: BTreeMap<String, Ty>,
    gaps: Vec<Gap>,
    /// The variables a query compares, and those that may hold a number where their type says
    /// text (`mysql_queries.rs`), on MySQL.
    compared: std::collections::BTreeSet<String>,
    /// The variables that hold models a query read on a connection it names.
    named: named::Named,
    numbers: std::collections::BTreeSet<String>,
    /// Native arrays and PHP islands share the same body.
    comparisons: crate::services::identity::Comparisons,
    /// Models made JSON while translating the current statement whose columns PHP serializes
    /// through a security cast the model doesn't hold (`json()`, `T::secure_serialized`): the
    /// statement fails closed (`T::stmt`).
    json_gaps: std::cell::RefCell<Vec<String>>,
    /// Models made JSON while translating the current statement whose columns the model
    /// leaves out and PHP's JSON shows (`json()`, `T::note_left_out_json`): the statement
    /// fails closed (`T::stmt`).
    json_left_out: std::cell::RefCell<Vec<String>>,
    /// Models made JSON while translating the current statement whose JSON PHP builds with
    /// what the generated model doesn't hold (`$appends`, the model's own serialization
    /// methods, a call in its own source that changes what it shows; `T::json_extras`), as
    /// (gap construct, evidence): the statement fails closed (`T::stmt`).
    json_extras: std::cell::RefCell<Vec<(&'static str, String)>>,
    /// What PHP reads or loads on each variable's model (`body_loads.rs`).
    touched: loads::Touched,
    /// Where the body names a variable's model twice, and what it reads before a `loadMissing()`.
    load_uses: loads::Uses,
    /// Variable -> the relation paths a `load()` with a condition or an order loaded on it.
    narrowed: loads::Touched,
    /// Variable -> the relations a method it was passed to read on it, so far.
    read_by_calls: loads::Touched,
    /// Variable -> the eager loads its model is known to carry; `None`: any.
    carried: BTreeMap<String, Option<std::collections::BTreeSet<String>>>,
    /// Variable -> what PHP's model holds of one the body created, and the block it was bound in
    /// (`body_created.rs`).
    created: BTreeMap<String, (created::Held, u32)>,
    /// Variable -> the block that set it last.
    set_in: BTreeMap<String, u32>,
    /// The variables made JSON that this body didn't create: its parameters' callers may have.
    shown: std::cell::RefCell<std::collections::BTreeSet<String>>,
    /// The variables whose models are made JSON, for the order of the relations on them.
    order_shown: std::cell::RefCell<std::collections::BTreeSet<String>>,
    /// Variable -> the variable its model, or the model's owner, comes from.
    order_from: BTreeMap<String, String>,
    /// What each `return` of a function gives, and the variables returned.
    returns_held: Vec<Option<created::Held>>,
    returns_recent: Vec<created::Recent>,
    /// The order of the relations loaded on what each `return` gives (`T::load_order`).
    returns_order: Vec<Option<Vec<String>>>,
    /// The variables whose array a model's write takes, and the arrays they hold (`body_mass.rs`).
    mass_vars: std::collections::BTreeSet<String>,
    /// The variables whose model the body shows (`mass::shown`).
    shown_models: std::collections::BTreeSet<String>,
    /// Whether the statement shows the model it writes: PHP's model then holds the values the
    /// request gave, text of a number among them, which the generated one can't.
    shows_write: bool,
    /// The write whose values are translated, where it is known which observers it runs.
    writing: Option<tx::WriteKind>,
    /// The variable the statement writes a model through (`T::write_of`).
    write_to: Option<(String, bool)>,
    /// Columns a create was given a whole number for that the request may have sent as text, with
    /// what it sent (`body_given.rs`): for the model's JSON, and for its observers (`Some` where
    /// they read the raw attributes).
    given: Vec<(String, E)>,
    raw_given: Option<Vec<(String, E)>>,
    given_lets: Vec<(String, E)>,
    /// What the request sent for columns an `update()` of a variable's model set, for its JSON
    /// (`body_given.rs`).
    refilled: BTreeMap<String, Vec<given::Refill>>,
    /// Variables the body only puts into arrays, as the validated values they stand for.
    stand_ins: BTreeMap<String, (E, Ty)>,
    mass: BTreeMap<String, mass::Mass>,
    mass_cells: Vec<mass::Cell>,
    mass_seq: u32,
    /// Variable -> whether the request created its model.
    recent: BTreeMap<String, created::Recent>,
    returns_vars: std::collections::BTreeSet<String>,
    /// The time columns without a date cast (or whose cast status is unknown) a model value
    /// made JSON shows (`T::note_left_out_json`): the statement answers 501 naming them.
    json_uncast_time: std::cell::RefCell<Vec<String>>,
    /// A SQLite date cast needs a runtime check only when JSON exposes its value.
    json_sqlite_dates: std::cell::RefCell<Vec<String>>,
    /// SQLite can store non-integer cells in a tinyint column.
    sqlite_tiny_reads: std::cell::RefCell<Vec<String>>,
    /// Policy bodies don't have an app context. Share only the typed column names.
    policy_tiny: std::collections::BTreeSet<(String, String)>,
    /// The models with a connection of their own (`ir::Model::pinned`), for a policy.
    policy_pinned: std::collections::BTreeSet<String>,
    input: Option<(String, String, String)>,
    /// Field name -> type of the validated input.
    input_fields: BTreeMap<String, Ty>,
    counts: Counts,
    /// The body translates or reads the locale.
    uses_locale: bool,
    /// The body sets the locale.
    sets_locale: bool,
    /// The `Illuminate\Http\Request` parameter's variable.
    request_var: Option<String>,
    /// The names of the route's parameters, where they are known (a handler's).
    route_names: Option<Vec<String>>,
    /// A middleware's `Closure $next` parameter.
    next_var: Option<String>,
    /// The variable that holds the response `$next` returned (`$response = $next($request);`):
    /// from there on the request is gone.
    response_var: Option<String>,
    uses: MiddlewareUses,
    /// The body needs the request itself (attributes, input, `validate()` where it stands).
    needs_request: bool,
    /// The class `self::` names inside a model's local scope.
    self_class: Option<String>,
    /// Variables PHP's code sets to a value known at translation time (a global middleware's
    /// `$request->hasSession()`): branches on them are folded.
    consts: BTreeMap<String, bool>,
    /// The variables that may join `consts` (`foldable_vars`): set once, at the body's top
    /// level. Any other variable keeps its run-time value, even when PHP sets it to a literal.
    foldable: std::collections::BTreeSet<String>,
    /// The variables of optional route parameters that are `null` when the request leaves them
    /// out (`Absent::Null`): `.` and interpolation read that `null` as empty, as PHP does.
    route_nulls: std::collections::BTreeSet<String>,
    /// Nullable model fields the enclosing `if` checked against null (`$m->f !== null && ..`),
    /// as (variable, field): read as their value inside the branch (`field_null_checks`).
    narrowed_fields: std::collections::BTreeSet<(String, String)>,
    /// The model field being read is only compared with null (`$m->f === null`): a time column
    /// without a date cast is read there, its value unused (`T::prop`).
    null_test: bool,
    /// A statement that writes was translated (a call of a partly translated function after it
    /// would leave the write behind a 501).
    wrote: bool,
    /// A called function stops at a guard prefix: this body inherits its cut.
    inherited_cut: Option<Cut>,
    /// Package calls wired through the bridge so far (`adapter_call`): each is a write for the
    /// guard prefix, since the package may write.
    package_calls: usize,
    /// Handler parameters resolved from the container: variable -> the app class.
    injected_vars: BTreeMap<String, String>,
    /// Operands bound by islands so far (their variables are numbered).
    island_n: usize,
    /// Inside a `DB::transaction()` closure: what its `return`s give (`body_tx.rs`).
    tx: Option<tx::TxScope>,
    /// Gaps of paths that fail closed at run time while the body is translated in full.
    runtime_gaps: Vec<Gap>,
    /// The same, for paths that fail only when the function runs inside a caller's transaction
    /// (a job a function dispatches outside its own `DB::transaction()`).
    tx_runtime_gaps: Vec<Gap>,
    /// The blocks being translated, innermost last (`block()`), and the last one's number: a
    /// model's pending attribute changes belong to the block that made them (`body_tx.rs`).
    scopes: Vec<u32>,
    scope_seq: u32,
    /// Model attributes set (`$m->x = ..`) and not saved yet: variable -> (columns, block).
    pending: BTreeMap<String, (Vec<String>, u32)>,
    /// Variables whose `wasRecentlyCreated` the body reads (a scan of the PHP body).
    created_reads: std::collections::BTreeSet<String>,
    /// Variables bound with their `wasRecentlyCreated`: variable -> the flag (`None`: false).
    created_vars: BTreeMap<String, Option<String>>,
    /// Variables passed to a function that writes the model they hold (`&mut`): their `let`s
    /// are `mut`.
    force_mut: std::collections::BTreeSet<String>,
    /// Variables `firstOrNew()` bound and not saved yet (`body_upsert.rs`).
    drafts: BTreeMap<String, upsert::DraftVar>,
    /// While a `$x = ..::create(..)` statement is translated: the observer methods its insert
    /// runs (class, event), for the statement to call after it.
    observe_into: Option<Vec<(String, String)>>,
    /// The raw attributes PHP's model holds after the create being translated
    /// (`$model->getAttributes()` in an observer): `(attribute, field, kind)`, or why they can't
    /// be given.
    created_raw: Option<Result<RawAttrs, String>>,
    /// Variables holding models a query with `with()` gave, and the relation paths it loaded
    /// (`a`, `a.b`): reads of those relations read the loaded value (v0.11, `body_app.rs`).
    loaded: BTreeMap<String, std::collections::BTreeSet<String>>,
    /// The relation paths loaded on a variable's model or models, in the order PHP loaded them
    /// (`body_loads.rs`). `None`: it depends on the branch that ran.
    load_order: BTreeMap<String, Option<Vec<String>>>,
    /// A route handler's PHP statements: what a returned resource's model holds is followed
    /// through them (`body_resource.rs`).
    php_body: Option<Vec<Stmt>>,
    /// The expression being translated is an answer's JSON, where a paginator is its own array.
    shows_pages: bool,
    /// The variables a `simplePaginate()` is in: it has no total.
    uncounted: std::collections::BTreeSet<String>,
    /// The `withCount()` keys on the models of a variable (`posts_count`).
    row_counts: std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
    /// What `$model->load(..)` loaded in PHP: the variable, the block (`scopes`) and the relation
    /// path. The generated code loads it where it is read.
    php_loaded: Vec<(String, u32, String)>,
    /// The variables such a statement loaded relations on: PHP's JSON of one shows them.
    load_statements: std::collections::BTreeSet<String>,
    /// A middleware's `$next` ran in `keep_tenant`: after it, the tenant is the one the request
    /// initialized (v0.11).
    kept_tenant: bool,
    /// Why the last model write couldn't bind its changes for an `updated` observer.
    changes_why: Option<String>,
    /// Models a query read and attributes set, for `getChanges()` after a write (v0.12,
    /// `body_changes.rs`).
    changes: changes::State,
    /// The `catch` blocks being translated, innermost last: (PHP variable, the Rust variable
    /// holding the error as it came, for a rethrow).
    catches: Vec<(String, String)>,
    /// What a job's or command's body uses (`body_worker.rs`).
    worker: worker::WorkerState,
    /// Variables that hold rows written in the code (`$rows = [..];`, only literals), with the
    /// block that set them: a later `foreach` over one in that block is unrolled
    /// (`body_console.rs`).
    rows: BTreeMap<String, (Expr, u32)>,
    /// Variables holding a service method's array of objects: (class, method), for the keys'
    /// type its docblock gives (`body_console.rs`).
    php_sources: BTreeMap<String, (String, String)>,
    /// The order of the relation a query being built started from (`relation_start` to
    /// `app_query`, v0.11).
    rel_order: Vec<(String, bool)>,
    /// The PHP statements credited so far, by address: a statement of the body two rules
    /// translate (one that gave up after translating part of it, then the one that succeeded)
    /// counts once (v0.12; before, `expressions_translated` could pass `expressions_total`).
    /// Only the body's own statements (`originals`) are deduplicated: a copy a rule makes is
    /// dropped after, and another copy may get its address.
    credited: std::collections::HashSet<usize>,
    originals: std::collections::HashSet<usize>,
    /// Whether a `break` / `continue` here reaches the innermost PHP loop as the innermost Rust
    /// loop: a loop rule that renders a Rust `for` / `while` sets it for its body; every other
    /// loop, a `try` and a tenant's rest clear it (v0.12).
    jump_ok: bool,
    /// A private method's text parameters whose values are the literals its calls pass
    /// (`views::param_literals`, generators v0.12): the candidates of a view name built from one.
    param_values: BTreeMap<String, views::ParamValues>,
    /// An app function's name and return type as its PHP declares them (`App\Models\X::f`, `?int`),
    /// for the `TypeError` PHP throws at its `return`.
    declared: (String, String),
    /// The body may leave a tenant initialized for its caller (`app::AppFn::tenant`, app-fn-tenant).
    starts_tenant: bool,
    /// Calls of methods that may start a tenant translated so far: a statement that adds
    /// one has it as its whole value (`tenant_call_shape`).
    tenant_calls: usize,
    /// Translating the rest of the body's own `tenancy()->initialize()` (`tenant_rest`).
    in_tenant_rest: bool,
    /// The variables the body's loops and lists fill, by line: whether PHP reads one after it.
    filled: BTreeMap<(u32, String), bool>,
}

/// Whether a statement's translation has a call of a method that may start a tenant as its whole
/// value, `$x = $this->m(..);`, `$this->m(..);` or `return $this->m(..);`, and no other such
/// call among its arguments.
pub(crate) fn tenant_call_shape(out: &[S]) -> bool {
    match out {
        [S::Let { value, .. } | S::Assign { value, .. } | S::Expr(value) | S::Return(value)] => {
            is_tenant_call(value)
        }
        [S::App(a)] => match &**a {
            AppS::Effect(e) | AppS::Return(e) | AppS::ReturnResponse(e) => is_tenant_call(e),
            _ => false,
        },
        _ => false,
    }
}

/// Whether `e` is a call of a method that may start a tenant (`AppE::Call { tenant: true }`)
/// whose arguments aren't such calls.
pub(crate) fn is_tenant_call(e: &E) -> bool {
    let tenant = |x: &E| matches!(x, E::App(a) if matches!(&**a, AppE::Call { tenant: true, .. }));
    match e {
        E::App(a) => match &**a {
            AppE::Call {
                tenant: true, args, ..
            } => !args.iter().any(tenant),
            _ => false,
        },
        _ => false,
    }
}

/// The addresses of a body's statements, nested blocks and closures' bodies included.
pub(crate) fn stmt_addresses(body: &[Stmt]) -> std::collections::HashSet<usize> {
    fn walk(body: &[Stmt], out: &mut std::collections::HashSet<usize>) {
        for s in body {
            out.insert(s as *const Stmt as usize);
            match s {
                Stmt::If {
                    branches,
                    otherwise,
                    ..
                } => {
                    for (_, b) in branches {
                        walk(b, out);
                    }
                    if let Some(o) = otherwise {
                        walk(o, out);
                    }
                }
                Stmt::Foreach { body, .. } | Stmt::While { body, .. } => walk(body, out),
                Stmt::Try {
                    body,
                    catches,
                    finally,
                    ..
                } => {
                    walk(body, out);
                    for c in catches {
                        walk(&c.body, out);
                    }
                    if let Some(f) = finally {
                        walk(f, out);
                    }
                }
                _ => {}
            }
            php::visit_stmt(s, &mut |e| {
                if let Expr::Closure(c) = e {
                    walk(&c.body, out);
                }
            });
        }
    }
    let mut out = std::collections::HashSet::new();
    walk(body, &mut out);
    out
}

/// Why a route model binding isn't translated: (construct, evidence).
pub type BindGap = (String, String);

/// What php-facts say about how PHP binds a route's handler parameters (routes.rs
/// `route_binds`).
#[derive(Debug, Clone)]
pub struct RouteBinds {
    /// The route parameters a router binder resolves (`Route::bind`, `Route::model`); `None`
    /// with php-facts from before the field.
    pub explicit: Option<Vec<String>>,
    /// Handler variable -> the database column PHP's implicit binding queries, or why its binding
    /// isn't translated (construct, evidence). `Err`: why none of the route's is (php-facts
    /// without its bindings, a route that doesn't run `SubstituteBindings`).
    pub implicit: Result<BTreeMap<String, Result<String, BindGap>>, BindGap>,
}

impl Default for RouteBinds {
    fn default() -> Self {
        RouteBinds {
            explicit: None,
            implicit: Err((
                "route model binding php-facts don't describe".to_owned(),
                "the route's php-facts carry no `bindings`: run php-facts again".to_owned(),
            )),
        }
    }
}

/// The width in bits of the integer key of `model` ([`E::Bind`]).
fn key_bits(ctx: &Ctx<'_>, model: &str) -> i64 {
    let fields = ctx.app.and_then(|a| a.model(model)).map(|m| &m.fields);
    if fields.is_some_and(|f| f.iter().any(|f| f.name == "id" && f.sqlite_tiny)) {
        return 8;
    }
    let id = ctx
        .fields
        .get(model)
        .and_then(|f| f.iter().find(|(n, _, _)| n == "id"));
    match id.map(|(_, ft, _)| ft) {
        Some(FieldType::I16) => 16,
        Some(FieldType::I32) => 32,
        _ => 64,
    }
}

/// The column PHP's route model binding of `$name` (`hint`, the model `model`) queries: `None`
/// for the `id` key, the column otherwise (a text column the model maps); `Err` (construct,
/// evidence) when it isn't translated.
fn bind_key(
    ctx: &Ctx<'_>,
    binds: &RouteBinds,
    model: &str,
    hint: &str,
    name: &str,
) -> Result<Option<String>, (String, String)> {
    let column = match &binds.implicit {
        Err(why) => return Err(why.clone()),
        Ok(by_var) => match by_var.get(name) {
            None => {
                return Err((
                    "route model binding php-facts don't describe".to_owned(),
                    format!("`{hint} ${name}` has no entry in the route's `bindings`"),
                ));
            }
            Some(Err(why)) => return Err(why.clone()),
            Some(Ok(column)) => column,
        },
    };
    if column == "id" {
        return Ok(None);
    }
    let field = names::ident(column);
    match ctx
        .fields
        .get(model)
        .and_then(|f| f.iter().find(|(n, _, _)| *n == field))
    {
        Some((_, ft, _)) if field_ty(ft) == Some(Ty::Str) => Ok(Some(column.clone())),
        Some(_) => Err((
            "route model binding on a column that isn't text".to_owned(),
            format!("`{hint} ${name}` binds by `{column}`"),
        )),
        None => Err((
            "route model binding on a column the model doesn't map".to_owned(),
            format!("`{hint} ${name}` binds by `{column}`"),
        )),
    }
}

/// Translates a handler: `uri_params` are the route's parameters in URI order (an optional one
/// ends in `?`); `defaults` are the route's `defaults()` (`PhpRoute::defaults`); `input` is the
/// generated input struct for the body's first `validate()` (module, name), if any; `binds` is
/// how PHP binds the route's parameters.
pub fn translate(
    ctx: &Ctx<'_>,
    f: &php::FunctionLike,
    uri_params: &[String],
    defaults: Option<&[(String, serde_json::Value)]>,
    input: Option<(&str, &str, &ir::Input)>,
    binds: &RouteBinds,
) -> (Body, Counts) {
    let shown = resource::shown_loads(f);
    let f = shown.as_ref().unwrap_or(f);
    let hoisted = resource::hoist(ctx, f);
    let f = hoisted.as_ref().unwrap_or(f);
    let paged = page::hoist(f);
    let f = paged.as_ref().unwrap_or(f);
    let writes = mass::rewritten_body(f, ctx);
    let f = writes.as_ref().unwrap_or(f);
    let mut t = T::new(ctx, BTreeMap::new());
    t.php_body = Some(f.body.clone());
    t.route_names = Some(
        (ctx.host_params.iter().map(String::as_str))
            .chain(uri_params.iter().map(|u| u.trim_end_matches('?')))
            .map(str::to_owned)
            .collect(),
    );
    t.created_reads = tx::created_reads(&f.body);
    t.mass_vars = mass::mass_vars(&f.body);
    t.shown_models = mass::shown(&f.body, &t.number_columns());
    t.touched = loads::touched(&f.body);
    t.load_uses = loads::uses(&f.body);
    t.foldable = foldable_vars(&f.body);
    t.filled = loops::filled(&f.body);
    t.originals = stmt_addresses(&f.body);
    t.compared = crate::mysql_queries::compared(&f.body);
    t.named = named::of(ctx, &f.body);
    for s in &f.body {
        php::visit_stmt(s, &mut |_| t.counts.expressions += 1);
    }
    // Before its first statement: a gap here leaves nothing safe to run (`guard_prefix`).
    t.gaps.extend(handler_stops(ctx, f));
    // Parameters.
    let mut params = Vec::new();
    let mut route_vars = Vec::new();
    // Handler variable -> the column its route model binding queries, where it isn't the key.
    let mut bind_columns: BTreeMap<String, String> = BTreeMap::new();
    let mut bind_bits: BTreeMap<String, i64> = BTreeMap::new();
    let mut taken_params = vec![false; uri_params.len()];
    for p in &f.params {
        let hint = p.hint.as_deref().unwrap_or("");
        if hint.ends_with("Illuminate\\Http\\Request") || hint.ends_with("\\FormRequest") {
            if hint.ends_with("\\FormRequest") || !hint.ends_with("Illuminate\\Http\\Request") {
                t.gap(
                    f.line,
                    GapClass::NotYet,
                    "form request parameter",
                    format!("`{hint} ${}`", p.name),
                );
            }
            t.vars.insert(p.name.clone(), Ty::Null);
            t.request_var = Some(p.name.clone());
            continue;
        }
        let pos = uri_params
            .iter()
            .position(|u| u.trim_end_matches('?') == p.name);
        // A model PHP keeps (`models::Output::kept`): why, for the gap on the parameter.
        let kept = ctx.app.and_then(|a| a.kept_models.get(hint));
        // A parameter the container resolves to one of the app's classes: called like a
        // constructor-injected service.
        if pos.is_none()
            && ctx.app.is_some()
            && (hint.starts_with("App\\") || hint.starts_with("Modules\\"))
            && !ctx.structs.contains_key(hint)
            && kept.is_none()
        {
            // One the container validates when it resolves it (an app form request): its
            // `authorize()` and `rules()` would be skipped.
            if let Some((construct, why)) =
                ctx.app.and_then(|a| validated_when_resolved(a.facts, hint))
            {
                // `routes.rs` opened the form requests it could.
                let why = match ctx.app.and_then(|a| form_request::open(a.facts, f)) {
                    Some(Err(reason)) => format!("{why}: {reason}"),
                    _ => why,
                };
                t.gap(
                    f.line,
                    GapClass::NotYet,
                    construct,
                    format!("`{hint} ${}`: {why}", p.name),
                );
                continue;
            }
            t.injected_vars.insert(p.name.clone(), hint.to_owned());
            continue;
        }
        let Some(pos) = pos else {
            t.gap(
                f.line,
                GapClass::NotYet,
                "parameter resolved from the container",
                format!("`${}` ({}) isn't a route parameter; dependency injection into handlers isn't translated yet", p.name, if hint.is_empty() { "untyped" } else { hint }),
            );
            continue;
        };
        taken_params[pos] = true;
        // A router binder (`Route::bind`, `Route::model`) runs before implicit binding and hands
        // the handler whatever it returns, whatever the parameter's type.
        let route_param = uri_params[pos].trim_end_matches('?');
        if binds
            .explicit
            .as_ref()
            .is_some_and(|e| e.iter().any(|n| n == route_param))
        {
            t.gap(
                f.line,
                GapClass::NotYet,
                "route parameter a router binder resolves",
                format!(
                    "`{{{route_param}}}` has a `Route::bind()` or `Route::model()` binder: `${}` gets what it returns",
                    p.name
                ),
            );
            route_vars.push((pos, p.name.clone(), Ty::Str, None, p));
            continue;
        }
        let (ty, model) = match hint {
            "int" => (Ty::Int, None),
            "string" | "" => (Ty::Str, None),
            h => match ctx.structs.get(h) {
                Some(s) => match bind_key(ctx, binds, s, h, &p.name) {
                    Err((construct, evidence)) => {
                        t.gap(f.line, GapClass::NotYet, &construct, evidence);
                        (Ty::Str, None)
                    }
                    // A column other than the key: the route's text, compared as PHP's query does.
                    Ok(Some(column)) => {
                        bind_columns.insert(p.name.clone(), column);
                        (Ty::Str, Some(s.clone()))
                    }
                    Ok(None) => {
                        let key = ctx
                            .fields
                            .get(s)
                            .and_then(|f| f.iter().find(|(n, _, _)| n == "id"))
                            .and_then(|(_, ft, _)| field_ty(ft));
                        match key {
                            Some(Ty::Str) => (Ty::Str, Some(s.clone())),
                            // PHP binds the route's text and the database reads it.
                            Some(Ty::Int) => {
                                bind_bits.insert(p.name.clone(), key_bits(ctx, s));
                                (Ty::Str, Some(s.clone()))
                            }
                            _ => {
                                t.gap(
                                    f.line,
                                    GapClass::NotYet,
                                    "route model binding on a model without an `id` key",
                                    format!("`{h} ${}`", p.name),
                                );
                                (Ty::Str, None)
                            }
                        }
                    }
                },
                None => {
                    t.gap(
                        f.line,
                        GapClass::NotYet,
                        "route parameter of an unsupported type",
                        match kept {
                            Some(why) => format!("`{h} ${}`: PHP keeps the model: {why}", p.name),
                            None => format!("`{h} ${}`", p.name),
                        },
                    );
                    (Ty::Str, None)
                }
            },
        };
        route_vars.push((pos, p.name.clone(), ty, model, p));
    }
    // PHP binds the route parameters by position: past what the container injects (the
    // request, a service), the handler's k-th parameter gets the k-th value of the route's list,
    // the domain's parameters first and the path's after them (`RouteParameterBinder`). The
    // translation binds by name, so it holds only under positional equality: each parameter has
    // the name of the route parameter at its position, and none is variadic. A handler with
    // fewer parameters than the route is held to it too (`$b` on `{a}/{b}` gets `{a}`'s value).
    let hosts = ctx.host_params.len();
    let named = |k: usize| -> String {
        ctx.host_params
            .iter()
            .cloned()
            .chain(
                uri_params
                    .iter()
                    .map(|u| u.trim_end_matches('?').to_owned()),
            )
            .nth(k)
            .map_or_else(|| "none".to_owned(), |n| format!("`{{{n}}}`"))
    };
    for (at, (pos, name, .., p)) in route_vars.iter().enumerate() {
        if at != hosts + pos || p.variadic {
            t.gap(
                f.line,
                GapClass::NotYet,
                "route parameters that don't equal the route's by position",
                format!(
                    "`{}${name}` is the handler's route parameter {k}, and PHP passes it the route's parameter {k}, {} (by position{}{}); the translation binds by name",
                    if p.variadic { "..." } else { "" },
                    named(at),
                    if hosts > 0 { ", the domain's parameters first" } else { "" },
                    if p.variadic { ", the rest in an array" } else { "" },
                    k = at + 1,
                ),
            );
            break;
        }
    }
    // The coercions of the `int` parameters, after the model bindings: Laravel binds the models
    // before it calls the handler (`SubstituteBindings`), so a missing model's 404 comes first.
    let mut int_lets: Vec<S> = Vec::new();
    if !uri_params.is_empty() {
        let mut list: Vec<(Option<String>, Ty, Absent)> = uri_params
            .iter()
            .map(|u| {
                let absent = if u.ends_with('?') {
                    Absent::Unused
                } else {
                    Absent::Required
                };
                (None, Ty::Str, absent)
            })
            .collect();
        for (at, (pos, name, ty, model, p)) in route_vars.iter().enumerate() {
            let nulls = null_reads_translated(&f.body, name);
            let absent = absent_of(p, *pos, at, model.is_some(), uri_params, defaults, nulls);
            if model.is_none() && *ty == Ty::Int {
                // PHP's router passes the handler the parameter's text; PHP coerces it to the
                // `int` parameter at the call, or throws its `TypeError` (Laravel's dispatcher
                // has no `strict_types`). A default is the text of the int it is.
                let text = format!("{name}_text");
                let absent = match absent {
                    Absent::Int(n) => Absent::Text(n.to_string()),
                    other => other,
                };
                let null = absent == Absent::Null;
                let function = match &ctx.class {
                    Some(class) => format!("{class}::{}", f.name),
                    None => "{closure}".to_owned(),
                };
                let arg = f
                    .params
                    .iter()
                    .position(|q| q.name == *name)
                    .map_or(0, |i| i + 1);
                let message = format!(
                    "{function}(): Argument #{arg} (${name}) must be of type {}int, string given",
                    if null || p.nullable { "?" } else { "" }
                );
                let (text_ty, int_ty, op) = if null {
                    t.route_nulls.insert(names::ident(name));
                    (
                        Ty::Opt(Box::new(Ty::Str)),
                        Ty::Opt(Box::new(Ty::Int)),
                        "opt_route_int",
                    )
                } else {
                    (Ty::Str, Ty::Int, "route_int")
                };
                list[*pos] = (Some(text.clone()), text_ty.clone(), absent);
                t.vars.insert(text.clone(), text_ty.clone());
                int_lets.push(S::Let {
                    name: name.clone(),
                    value: E::App(Box::new(app::AppE::Php {
                        op,
                        args: vec![E::Var(text, text_ty), E::Str(message)],
                    })),
                    mutable: false,
                });
                t.vars.insert(name.clone(), int_ty);
                continue;
            }
            let var = if model.is_some() {
                format!("{name}_key")
            } else {
                name.clone()
            };
            let ty = if absent == Absent::Null {
                t.route_nulls.insert(names::ident(&var));
                Ty::Opt(Box::new(ty.clone()))
            } else {
                ty.clone()
            };
            list[*pos] = (Some(var.clone()), ty.clone(), absent);
            t.vars.insert(var, ty);
        }
        params.push(HParam::Params(list));
    }
    let mut prelude = Vec::new();
    for (_, name, key_ty, model, _) in &route_vars {
        if let Some(model) = model {
            prelude.push(S::Let {
                name: name.clone(),
                value: E::Bind {
                    model: model.clone(),
                    class: ctx
                        .structs
                        .iter()
                        .find(|(_, s)| *s == model)
                        .map(|(c, _)| c.clone())
                        .unwrap_or_default(),
                    key: Box::new(E::Var(format!("{name}_key"), key_ty.clone())),
                    // MySQL compares the original parameter text with the integer key.
                    // Parsing it first changes matches such as "1e0" and "1x".
                    mysql_text: ctx
                        .app
                        .is_some_and(|a| a.driver == Some(crate::ir::Driver::MySql))
                        && bind_bits.contains_key(name),
                    column: bind_columns.get(name).cloned(),
                    bits: bind_bits.get(name).copied(),
                    soft: ctx.app.and_then(|a| a.model(model)).is_some_and(|m| m.soft),
                },
                mutable: false,
            });
            t.vars.insert(name.clone(), Ty::Model(model.clone()));
            t.carry_bound(name, &Ty::Model(model.clone()));
        }
    }
    let coerces = !int_lets.is_empty();
    // PHP resolves a form request, and so validates it, before it calls the handler and coerces
    // its `int` parameters.
    let resolved = if form_request::is_opened(f) {
        f.body
            .iter()
            .position(|s| !inputs::validate_calls(std::slice::from_ref(s)).is_empty())
    } else {
        prelude.append(&mut int_lets);
        None
    };
    if let Some((_, _, input)) = input {
        t.input_fields.extend(input_types(input));
    }

    let prelude_len = prelude.len();
    let mut stmts = prelude;
    let mut ignored = Vec::new();
    let mut ok = true;
    // For a body that isn't translated in full: where its first write and its first gap are
    // (line, statements translated before it, gaps before it).
    let mut first_write: Option<(u32, usize, usize)> = None;
    let mut first_gap: Option<(u32, usize, usize)> = None;
    if t.mysql_refused(f.line, &mut stmts) {
        first_gap = Some((f.line, 0, t.gaps.len()));
        ok = false;
    }
    // The statements that may read the input after a write (`reads`).
    let mut after_write: Option<reads::AfterWrite> = None;
    let mut marks: Vec<reads::Mark> = Vec::new();
    let late = reads::validates_late(&f.body);
    for (i, s) in f.body.iter().enumerate() {
        if resolved.is_some_and(|at| i == at + 1) {
            stmts.append(&mut int_lets);
        }
        if first_write.is_none() && php_writes(s, &ctx.effectful_injected()) {
            first_write = Some((s.line(), stmts.len(), t.gaps.len()));
        }
        // `$data = $request->validate([...])` as the first statement becomes the input.
        if i == 0
            && let Some((module, name, input)) = input
            && let Stmt::Expr(_, Expr::Assign { target, value, .. }) = s
            && let Expr::Var(var) = &**target
            && matches!(&**value, Expr::MethodCall { method, object, .. } if method == "validate" && inputs::is_request(object))
        {
            // A form request's rules, which stand here as a `validate()`, run without the macro.
            let replaced = !form_request::is_opened(f) && t.macro_before(s.line(), "validate");
            // A `unique` rule that leaves a row out reads the body's variables first.
            match (!replaced).then(|| t.ignored(s.line(), name)).flatten() {
                Some(list) => {
                    t.needs_request |= !list.is_empty();
                    ignored = list;
                }
                // The body stops before it: PHP runs a macro, or the rule can't be asked without
                // the row.
                None => {
                    first_gap = Some((s.line(), stmts.len(), 0));
                    ok = false;
                    t.vars.insert(var.clone(), Ty::Input(name.to_owned()));
                    continue;
                }
            }
            params.push(HParam::Valid {
                var: var.clone(),
                input: name.to_owned(),
                module: module.to_owned(),
            });
            t.vars.insert(var.clone(), Ty::Input(name.to_owned()));
            t.input = Some((module.to_owned(), name.to_owned(), var.clone()));
            t.credit_stmt(s);
            let _ = input;
            stmts.extend(t.mass_input(var, name));
            continue;
        }
        if let Some((_, line)) = late.filter(|(at, _)| *at == i) {
            t.gaps.push(late_validate_gap(&ctx.file, line));
            if first_gap.is_none() {
                first_gap = Some((line, stmts.len(), t.gaps.len() - 1));
            }
            ok = false;
            continue;
        }
        if let Some(r) = t.tenant_rest(s, &f.body[i + 1..]) {
            if let Some((_, line)) = late {
                t.gaps.push(late_validate_gap(&ctx.file, line));
            }
            match r.filter(|_| late.is_none()) {
                Some(v) => {
                    let at = stmts.len();
                    after_write = after_write.or(Some(reads::AfterWrite {
                        write: at,
                        reads: at,
                    }));
                    marks.push(reads::mark(s, at, &ctx.effectful_injected(), true));
                    stmts.extend(v)
                }
                None => {
                    if first_gap.is_none() {
                        first_gap = Some((s.line(), stmts.len(), 0));
                    }
                    ok = false;
                }
            }
            break;
        }
        let (at, before) = (stmts.len(), t.gaps.len());
        let calls = t.package_calls;
        match t.stmt(s) {
            Some(out) => {
                // A package call may write: the guard prefix stops before it.
                if first_write.is_none() && t.package_calls > calls {
                    first_write = Some((s.line(), at, before));
                }
                after_write = after_write.or_else(|| {
                    let source = std::slice::from_ref(s);
                    let package = t.package_calls > calls;
                    reads::after_write(source, &out, at, &ctx.effectful_injected(), package)
                });
                let package = t.package_calls > calls;
                marks.push(reads::mark(s, at, &ctx.effectful_injected(), package));
                t.credit_stmt(s);
                stmts.extend(out);
            }
            None => {
                if first_gap.is_none() {
                    first_gap = Some((s.line(), at, before));
                }
                ok = false;
            }
        }
    }
    stmts.append(&mut int_lets);
    if ok && t.gaps.is_empty() && !t.astray(f.line, &stmts) {
        first_gap = t.renewed_token(&stmts).map(|line| (line, 0, 0));
    }
    let counts = t.counts;
    // The body needs the request itself, or the handler coerces an `int` parameter (PHP does
    // that at the call, before the body's validate() runs; a `Valid<T>` would validate first):
    // it takes `Request` last instead of `Valid<T>`, and validates where PHP did (the first
    // statement).
    let valid_at = params
        .iter()
        .position(|p| matches!(p, HParam::Valid { .. }));
    if t.needs_request || (coerces && valid_at.is_some()) {
        if let Some(at) = valid_at {
            let HParam::Valid { var, input, module } = params.remove(at) else {
                unreachable!()
            };
            // After the prelude: PHP binds the models and coerces the `int` parameters before
            // the body's first statement runs.
            stmts.insert(
                prelude_len,
                S::Let {
                    name: var,
                    value: E::App(Box::new(AppE::Validated {
                        path: format!("crate::http::inputs::{module}::{input}"),
                        ignored,
                    })),
                    mutable: false,
                },
            );
            // The statements the guard prefix keeps were counted before this one: it keeps
            // the validation too.
            for (_, keep, _) in [&mut first_write, &mut first_gap].into_iter().flatten() {
                if *keep >= prelude_len {
                    *keep += 1;
                }
            }
            for m in marks.iter_mut().filter(|m| m.at >= prelude_len) {
                m.at += 1;
            }
            if let Some(after) = &mut after_write {
                after.write += 1;
                after.reads += 1;
            }
        }
        params.push(HParam::Request {
            mutable: t.needs_request,
        });
    }
    mark_mutable_with(&mut stmts, &t.force_mut);
    if !(ok && t.gaps.is_empty())
        && let Some(prefix) = guard_prefix(ctx, &mut t, stmts.clone(), first_write, first_gap)
    {
        let (stmts, cut) = prefix;
        if t.uses_locale {
            let at = params
                .iter()
                .position(|p| matches!(p, HParam::Valid { .. } | HParam::Request { .. }))
                .unwrap_or(params.len());
            params.insert(
                at,
                HParam::Locale {
                    mutable: t.sets_locale,
                },
            );
        }
        return (
            Body::Translated(Translated {
                params,
                stmts,
                cut: Some(cut),
                runtime_gaps: Vec::new(),
                parts: Vec::new(),
            }),
            counts,
        );
    }
    if ok && t.gaps.is_empty() {
        if !stmts.iter().any(|s| matches!(s, S::Return(_))) && !ends_in_return(&stmts) {
            stmts.push(S::Return(E::NoContent));
        }
        // PHP never runs what follows a statement that ends every path.
        if let Some(at) = stmts.iter().position(|s| leaves(std::slice::from_ref(s))) {
            stmts.truncate(at + 1);
        }
        t.settle_sums(&mut stmts);
        let mut parts = Vec::new();
        if let Some(after) = after_write {
            let valid = params.iter().find_map(|p| match p {
                HParam::Valid { var, .. } => Some((var.as_str(), prelude_len)),
                _ => None,
            });
            parts = reads::parts(&stmts, &marks, valid, Some(after), &[]);
            reads::check_first(&mut stmts, valid, after, &[]);
        }
        login::guard_param(&mut params, &stmts, ctx.app);
        // A called function stops at its guard prefix: so does this handler, where it does.
        let inherited = t.inherited_cut.clone();
        if t.uses_locale {
            // An extractor from the request's parts: before the body-reading `Valid<T>`.
            let at = params
                .iter()
                .position(|p| matches!(p, HParam::Valid { .. } | HParam::Request { .. }))
                .unwrap_or(params.len());
            params.insert(
                at,
                HParam::Locale {
                    mutable: t.sets_locale,
                },
            );
        }
        (
            Body::Translated(Translated {
                params,
                stmts,
                cut: inherited,
                runtime_gaps: t.runtime_gaps.clone(),
                parts,
            }),
            counts,
        )
    } else {
        let category = category(&t.gaps);
        (
            Body::Stub(Stub {
                category,
                gaps: t.gaps,
            }),
            counts,
        )
    }
}

/// The gap of a `validate()` that runs after a write: its rules answer 501 for a value they have
/// no answer for, which would leave the rows written before it.
fn late_validate_gap(file: &str, line: u32) -> Gap {
    Gap {
        class: GapClass::NotYet,
        construct: "validate() after a write".to_owned(),
        location: Some(format!("{file}:{line}")),
        evidence: "a value the rules answer 501 for would leave what was written before it; \
                   validating before the first write is translated"
            .to_owned(),
        bridge: None,
    }
}

/// The guard prefix of a body that isn't translated in full: its statements before the first
/// write or the first gap, whichever comes first, then a 501. `None` when there is nothing to
/// keep (the cut is at the first statement, a gap comes from the handler's parameters, or the
/// prefix already ends every path).
fn guard_prefix(
    ctx: &Ctx<'_>,
    t: &mut T<'_, '_>,
    mut stmts: Vec<S>,
    first_write: Option<(u32, usize, usize)>,
    first_gap: Option<(u32, usize, usize)>,
) -> Option<(Vec<S>, Cut)> {
    let (line, keep, gaps_before, reason) = match (first_write, first_gap) {
        (Some(w), Some(g)) if w.0 <= g.0 => (w.0, w.1, w.2, "write"),
        (_, Some(g)) => (g.0, g.1, g.2, "gap"),
        (Some(w), None) => (w.0, w.1, w.2, "write"),
        (None, None) => return None,
    };
    // A gap before the first statement (a parameter) leaves nothing safe to run.
    if gaps_before > 0 || keep == 0 {
        return None;
    }
    stmts.truncate(keep);
    // What is kept answers too.
    if leaves(&stmts) || t.astray(line, &stmts) {
        return None;
    }
    stmts.push(S::NotTranslated(format!("{}:{line}", ctx.file)));
    let mut gaps = std::mem::take(&mut t.gaps);
    if gaps.is_empty() {
        gaps.push(Gap {
            class: GapClass::NotYet,
            construct: "statement after a guard prefix".to_owned(),
            location: Some(format!("{}:{line}", ctx.file)),
            evidence: "the body's first write: the translated statements stop before it".to_owned(),
            bridge: None,
        });
    }
    Some((
        stmts,
        Cut {
            location: format!("{}:{line}", ctx.file),
            reason,
            gaps,
        },
    ))
}

/// Translates a job's, command's or policy's method body with the given variables in scope.
/// Returns the statements, or the gaps that stopped it.
pub fn translate_unit(
    ctx: &Ctx<'_>,
    f: &php::FunctionLike,
    vars: Vec<(String, Ty)>,
) -> (Result<Vec<S>, Vec<Gap>>, Counts) {
    let out = translate_worker(ctx, f, vars, BTreeMap::new());
    (out.body, out.counts)
}

/// A policy that reads a checked SQLite field returns a fallible decision.
/// Propagate a conversion error before a boolean expression can hide it.
pub(crate) fn translate_policy(
    ctx: &Ctx<'_>,
    f: &php::FunctionLike,
    vars: Vec<(String, Ty)>,
    app: Option<&AppCtx<'_>>,
) -> WorkerBody {
    let mut t = T::new(ctx, vars.into_iter().collect());
    if let Some(app) = app {
        for model in app.models.values() {
            if model.pinned {
                t.policy_pinned.insert(model.name.clone());
            }
            for field in model
                .fields
                .iter()
                .filter(|f| f.sqlite_tiny || f.mysql_float)
            {
                t.policy_tiny
                    .insert((model.name.clone(), field.name.clone()));
            }
        }
    }
    // Reading one of these returns a `Result`, though it doesn't fail.
    let floats = app.is_some_and(|app| {
        app.models
            .values()
            .any(|m| m.fields.iter().any(|f| f.mysql_float))
    });
    let mut translated = finish_worker(t, f);
    if (!translated.runtime_gaps.is_empty() || floats)
        && let Ok(body) = &mut translated.body
    {
        fallible_decisions(body);
    }
    translated
}

/// laravel::auth::Decision accepts a Result<bool>. Return Ok for every
/// ordinary decision, including early returns before the first checked read.
fn fallible_decisions(stmts: &mut [S]) {
    for stmt in stmts {
        match stmt {
            S::ReturnValue(value) => *stmt = S::App(Box::new(AppS::Return(value.clone()))),
            S::If {
                branches,
                otherwise,
            } => {
                for (_, body) in branches {
                    fallible_decisions(body);
                }
                if let Some(body) = otherwise {
                    fallible_decisions(body);
                }
            }
            S::ForEach { body, .. }
            | S::LetSome {
                otherwise: body, ..
            } => {
                fallible_decisions(body);
            }
            _ => {}
        }
    }
}

/// A job, command or policy method translated outside a request.
pub struct WorkerBody {
    pub body: Result<Vec<S>, Vec<Gap>>,
    pub counts: Counts,
    /// Paths of a body translated in full that fail closed at run time (the `runtime_gaps` of
    /// the app's functions it calls): the unit stays `partial`.
    pub runtime_gaps: Vec<Gap>,
    /// The body reads `$this->attempts()`: a job's `handle` takes laravel-rust's `&Attempt`.
    pub attempt: bool,
    /// What the body does, statement by statement (`late.rs`).
    pub parts: Vec<crate::late::Part>,
}

/// Translates a job's, command's or policy's method body with the given variables in scope and,
/// for a job's or command's `handle()`, the parameters the container injects into it
/// (variable -> PHP class), called as a handler's injected parameters are.
pub fn translate_worker(
    ctx: &Ctx<'_>,
    f: &php::FunctionLike,
    vars: Vec<(String, Ty)>,
    injected: BTreeMap<String, String>,
) -> WorkerBody {
    let mut t = T::new(ctx, vars.into_iter().collect());
    t.injected_vars = injected;
    finish_worker(t, f)
}

fn finish_worker(mut t: T<'_, '_>, f: &php::FunctionLike) -> WorkerBody {
    let (body, counts) = translate_unit_with(&mut t, f);
    let runtime_gaps = if body.is_ok() {
        t.runtime_gaps.clone()
    } else {
        Vec::new()
    };
    WorkerBody {
        body,
        counts,
        runtime_gaps,
        attempt: t.worker.attempt,
        parts: t.worker.parts,
    }
}

fn translate_unit_with(
    t: &mut T<'_, '_>,
    f: &php::FunctionLike,
) -> (Result<Vec<S>, Vec<Gap>>, Counts) {
    let ctx = t.ctx;
    let writes = mass::rewritten_body(f, ctx);
    let f = writes.as_ref().unwrap_or(f);
    t.created_reads = tx::created_reads(&f.body);
    t.mass_vars = mass::mass_vars(&f.body);
    t.shown_models = mass::shown(&f.body, &t.number_columns());
    t.touched = loads::touched(&f.body);
    t.load_uses = loads::uses(&f.body);
    t.foldable = foldable_vars(&f.body);
    t.filled = loops::filled(&f.body);
    t.originals = stmt_addresses(&f.body);
    t.compared = crate::mysql_queries::compared(&f.body);
    t.named = named::of(ctx, &f.body);
    for s in &f.body {
        php::visit_stmt(s, &mut |_| t.counts.expressions += 1);
    }
    let mut stmts = Vec::new();
    let mut marks = Vec::new();
    let mut ok = true;
    for s in &f.body {
        let calls = t.package_calls;
        match t.stmt(s) {
            Some(out) => {
                marks.push(reads::mark(
                    s,
                    stmts.len(),
                    &ctx.effectful_injected(),
                    t.package_calls > calls,
                ));
                t.credit_stmt(s);
                stmts.extend(out);
            }
            None => ok = false,
        }
    }
    // Outside a request: a called function that needs the request, or that stops at a guard
    // prefix (a 501 where a request has no one to answer), isn't translated in full.
    if ok && t.needs_request {
        t.gap(
            f.line,
            GapClass::NotYet,
            "a call that needs the HTTP request, outside a request",
            String::new(),
        );
    }
    if ok && let Some(cut) = t.inherited_cut.clone() {
        t.gap(
            f.line,
            GapClass::NotYet,
            "call of a function translated only up to a guard prefix",
            format!("it stops at {} ({})", cut.location, cut.reason),
        );
    }
    if ok && t.gaps.is_empty() {
        t.astray(f.line, &stmts);
    }
    let counts = t.counts;
    mark_mutable_with(&mut stmts, &t.force_mut);
    if ok && t.gaps.is_empty() {
        t.settle_sums(&mut stmts);
        t.worker.parts = reads::job_parts(&stmts, &marks);
        if t.uses_locale {
            // Outside a request PHP's locale is the configured one.
            stmts.insert(
                0,
                S::Let {
                    name: LOCALE_VAR.to_owned(),
                    value: E::DefaultLocale,
                    mutable: t.sets_locale,
                },
            );
        }
        match ctx.mode {
            Mode::Policy => {
                if !matches!(stmts.last(), Some(S::ReturnValue(_) | S::If { .. })) {
                    return (
                        Err(vec![Gap {
                            class: GapClass::NotYet,
                            construct: "policy method that doesn't end in a return".to_owned(),
                            location: Some(format!("{}:{}", ctx.file, f.line)),
                            evidence: String::new(),
                            bridge: None,
                        }]),
                        counts,
                    );
                }
            }
            _ => {
                if !matches!(stmts.last(), Some(S::ReturnUnit | S::ReturnCode(_))) {
                    stmts.push(S::ReturnUnit);
                }
            }
        }
        (Ok(stmts), counts)
    } else {
        (Err(std::mem::take(&mut t.gaps)), counts)
    }
}

/// Translates a middleware's `handle(Request $request, Closure $next)`. Returns the statements
/// (which end the request, or run `$next`) or the gaps that stopped it, and what the body needs.
pub fn translate_middleware(
    ctx: &Ctx<'_>,
    f: &php::FunctionLike,
) -> (Result<Vec<S>, Vec<Gap>>, Counts, MiddlewareUses) {
    let mut t = T::new(ctx, BTreeMap::new());
    t.foldable = foldable_vars(&f.body);
    t.filled = loops::filled(&f.body);
    t.originals = stmt_addresses(&f.body);
    t.compared = crate::mysql_queries::compared(&f.body);
    t.named = named::of(ctx, &f.body);
    for s in &f.body {
        php::visit_stmt(s, &mut |_| t.counts.expressions += 1);
    }
    let hint = |i: usize| {
        f.params
            .get(i)
            .and_then(|p| p.hint.as_deref())
            .unwrap_or("")
            .trim_start_matches('\\')
            .to_owned()
    };
    if f.params.len() < 2 || hint(0) != "Illuminate\\Http\\Request" || hint(1) != "Closure" {
        t.gap(
            f.line,
            GapClass::NotYet,
            "middleware whose `handle()` isn't `(Request $request, Closure $next, ...)`",
            "only `handle(Request $request, Closure $next)` and text parameters after them are translated so far".to_owned(),
        );
        return (Err(t.gaps), t.counts, t.uses);
    }
    match middleware_params(f) {
        Ok(params) => {
            for (name, _) in params {
                t.vars.insert(name, Ty::Str);
            }
        }
        Err(why) => {
            t.gap(f.line, GapClass::NotYet, "middleware parameter", why);
            return (Err(t.gaps), t.counts, t.uses);
        }
    }
    t.vars.insert(f.params[0].name.clone(), Ty::Null);
    t.request_var = Some(f.params[0].name.clone());
    t.next_var = Some(f.params[1].name.clone());
    let mut stmts = t.middleware_block(&f.body);
    if let Some(s) = stmts.as_mut() {
        t.mysql_refused(f.line, s);
        t.astray(f.line, s);
        mark_mutable(s);
        mark_changed_responses(s);
    }
    // The handler rules read the locale from the `Locale` extractor a middleware doesn't have.
    if t.uses_locale && t.gaps.is_empty() {
        t.gap(
            f.line,
            GapClass::NotYet,
            "the locale read in a middleware",
            "`app()->getLocale()` and translations in a middleware body".to_owned(),
        );
    }
    let counts = t.counts;
    match stmts {
        Some(stmts) if t.gaps.is_empty() => {
            if !leaves(&stmts) {
                let gap = Gap {
                    class: GapClass::NotYet,
                    construct: "middleware that can end without a response".to_owned(),
                    location: Some(format!("{}:{}", ctx.file, f.line)),
                    evidence: "every path must run `$next` or end the request".to_owned(),
                    bridge: None,
                };
                return (Err(vec![gap]), counts, t.uses);
            }
            (Ok(stmts), counts, t.uses)
        }
        _ => (Err(t.gaps), counts, t.uses),
    }
}

/// Whether statements set the request's locale (`App::setLocale()` in a middleware).
pub fn sets_request_locale(stmts: &[S]) -> bool {
    stmts.iter().any(|s| match s {
        S::App(a) => match &**a {
            AppS::SetRequestLocale(_) => true,
            AppS::InTenant { body, .. } | AppS::Transaction { body, .. } => {
                sets_request_locale(body)
            }
            AppS::Try(t) => {
                sets_request_locale(&t.body)
                    || t.catches.iter().any(|c| sets_request_locale(&c.body))
            }
            _ => false,
        },
        S::SetLocale(_) => true,
        S::If {
            branches,
            otherwise,
        } => {
            branches.iter().any(|(_, b)| sets_request_locale(b))
                || otherwise.as_deref().is_some_and(sets_request_locale)
        }
        S::LetSome { otherwise, .. } => sets_request_locale(otherwise),
        S::InTenant { body, .. } => sets_request_locale(body),
        _ => false,
    })
}

/// Marks the `let` of every variable a later statement assigns as `mut`.
pub fn mark_mutable(stmts: &mut [S]) {
    mark_mutable_with(stmts, &std::collections::BTreeSet::new());
}

/// [`mark_mutable`], with variables a call borrows mutably (`&mut`) as written too.
pub fn mark_mutable_with(stmts: &mut [S], borrowed: &std::collections::BTreeSet<String>) {
    use std::collections::BTreeSet;
    // `reassigned`: `x = ..` needs the `let` to be `mut`. `written`: a model write changes the
    // binding's fields, which needs the binding that holds the model (the `let Some(x)` that
    // narrowed it, when there is one) to be `mut`.
    fn walk(
        stmts: &[S],
        reassigned: &mut BTreeSet<String>,
        written: &mut BTreeSet<String>,
        narrowed: &mut BTreeSet<String>,
    ) {
        for s in stmts {
            match s {
                S::Assign { name, .. } => {
                    reassigned.insert(name.clone());
                }
                S::Island { muts, .. } => {
                    for (name, _) in muts {
                        reassigned.insert(name.clone());
                        // A declared variable (`let x;` before the branches that set it) that an
                        // island writes again.
                        written.insert(format!("\u{1}{name}"));
                    }
                }
                S::Update {
                    var,
                    model: Some(_),
                    ..
                } => {
                    written.insert(var.clone());
                }
                S::If {
                    branches,
                    otherwise,
                } => {
                    for (_, b) in branches {
                        walk(b, reassigned, written, narrowed);
                    }
                    if let Some(o) = otherwise {
                        walk(o, reassigned, written, narrowed);
                    }
                }
                S::ForEach { body, .. } | S::InTenant { body, .. } => {
                    walk(body, reassigned, written, narrowed)
                }
                S::LetSome {
                    name, otherwise, ..
                } => {
                    narrowed.insert(name.clone());
                    walk(otherwise, reassigned, written, narrowed);
                }
                S::App(a) => match &**a {
                    AppS::InTenant { body, .. } => walk(body, reassigned, written, narrowed),
                    AppS::Transaction {
                        body, bind, assign, ..
                    } => {
                        if *assign && let Some(name) = bind {
                            reassigned.insert(name.clone());
                        }
                        walk(body, reassigned, written, narrowed)
                    }
                    AppS::Try(t) => {
                        walk(&t.body, reassigned, written, narrowed);
                        for c in &t.catches {
                            walk(&c.body, reassigned, written, narrowed);
                        }
                    }
                    AppS::ForEachJson(l) => walk(&l.body, reassigned, written, narrowed),
                    AppS::JsonSet { var, .. } => {
                        reassigned.insert(var.clone());
                    }
                    AppS::While { body, .. } => walk(body, reassigned, written, narrowed),
                    AppS::MustSome { var, body, .. } => {
                        written.insert(var.clone());
                        walk(body, reassigned, written, narrowed)
                    }
                    AppS::Write { var, .. }
                    | AppS::SetField { var, .. }
                    | AppS::Save { var, .. }
                    | AppS::Fill { var, .. }
                    | AppS::Refresh { var, .. } => {
                        written.insert(var.clone());
                    }
                    _ => {}
                },
                _ => {}
            }
        }
    }
    fn set(stmts: &mut [S], lets: &BTreeSet<String>, somes: &BTreeSet<String>) {
        for s in stmts {
            match s {
                S::Let { name, mutable, .. } if lets.contains(name) => *mutable = true,
                S::If {
                    branches,
                    otherwise,
                } => {
                    for (_, b) in branches {
                        set(b, lets, somes);
                    }
                    if let Some(o) = otherwise {
                        set(o, lets, somes);
                    }
                }
                S::ForEach { body, .. } | S::InTenant { body, .. } => set(body, lets, somes),
                S::LetSome {
                    name,
                    otherwise,
                    mutable,
                    ..
                } => {
                    if somes.contains(name) {
                        *mutable = true;
                    }
                    set(otherwise, lets, somes);
                }
                S::App(a) => match &mut **a {
                    AppS::InTenant { body, .. } => set(body, lets, somes),
                    AppS::Declare { name, mutable, .. }
                        if lets.contains(&format!("\u{1}{name}")) =>
                    {
                        *mutable = true;
                    }
                    AppS::Transaction {
                        body,
                        bind,
                        mutable,
                        assign: false,
                        ..
                    } => {
                        if bind.as_ref().is_some_and(|b| lets.contains(b)) {
                            *mutable = true;
                        }
                        set(body, lets, somes)
                    }
                    AppS::Transaction { body, .. } => set(body, lets, somes),
                    AppS::Try(t) => {
                        set(&mut t.body, lets, somes);
                        for c in &mut t.catches {
                            set(&mut c.body, lets, somes);
                        }
                    }
                    AppS::ForEachJson(l) => set(&mut l.body, lets, somes),
                    AppS::While { body, .. } | AppS::MustSome { body, .. } => {
                        set(body, lets, somes)
                    }
                    AppS::LetCreated { name, mutable, .. } if lets.contains(name) => {
                        *mutable = true;
                    }
                    _ => {}
                },
                _ => {}
            }
        }
    }
    let (mut reassigned, mut written, mut narrowed) =
        (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    walk(stmts, &mut reassigned, &mut written, &mut narrowed);
    written.extend(borrowed.iter().cloned());
    let mut lets = reassigned.clone();
    let mut somes = BTreeSet::new();
    for w in written {
        if narrowed.contains(&w) {
            somes.insert(w);
        } else {
            lets.insert(w);
        }
    }
    set(stmts, &lets, &somes);
}

/// `__($key)` whose key is known at run time, where the code reads text (`trans_text`): the line or
/// the group of lines itself, as PHP's array value.
fn any_line(v: &E) -> Option<&E> {
    match v {
        E::App(a) => match &**a {
            AppE::Php {
                op: "trans_text",
                args,
            } => args.first(),
            _ => None,
        },
        _ => None,
    }
}

impl T<'_, '_> {
    /// An array value in a string context (`.` or `"{$x}"`): PHP's string conversion of it
    /// (`crate::php::json_text`; an array is `"Array"` with PHP's warning). Other values as they
    /// are.
    fn json_as_text(&self, v: E, ty: Ty) -> (E, Ty) {
        if ty == Ty::Json && self.ctx.app.is_some() {
            return (
                E::App(Box::new(app::AppE::Php {
                    op: "json_text",
                    args: vec![v],
                })),
                Ty::Str,
            );
        }
        (v, ty)
    }

    /// `$request->input('key')` or `$request->query('key')`, with a text as its default or none
    /// (`??` too), in a string context or under `(string)`: PHP converts the value the request
    /// sent, so a list or an object is its "Array to string conversion".
    /// So does a line whose key names a group of them ([`any_line`]).
    pub(crate) fn sent_as_text(&self, v: &E) -> Option<E> {
        self.ctx.app?;
        let php = |op, args| E::App(Box::new(AppE::Php { op, args }));
        if let Some(line) = any_line(v) {
            return Some(php("json_text", vec![line.clone()]));
        }
        let is_query = |v: &E| matches!(v, E::App(a) if matches!(&**a, AppE::QueryParam(_)));
        let is_input = |v: &E| {
            matches!(v, E::Input(_))
                || matches!(v, E::App(a) if matches!(&**a, AppE::Php { op: "input_text_or", .. }))
        };
        let (read, default) = match v {
            E::UnwrapOr(read, default) if matches!(&**default, E::Str(_)) => {
                (&**read, Some((**default).clone()))
            }
            read => (read, None),
        };
        if is_query(read) {
            let default = default.unwrap_or_else(|| E::Str(String::new()));
            return Some(php("query_cast", vec![read.clone(), default]));
        }
        if !is_input(read) {
            return None;
        }
        let sent = read.input_raw(false)?;
        let sent = match default {
            Some(default) => {
                let default = self.to_json(default, &Ty::Str);
                php("json_or", vec![sent, default])
            }
            None => sent,
        };
        Some(php("json_text", vec![sent]))
    }

    /// An operand of `.` or a part of an interpolation: JSON as its text (`json_as_text`), and
    /// an optional route parameter's variable that is `null` without the parameter
    /// (`route_nulls`) as PHP reads `null` there, empty (an `int` one's value as its text).
    fn text_operand(&self, v: E, ty: Ty) -> (E, Ty) {
        if let Some(text) = self.sent_as_text(&v) {
            return (text, Ty::Str);
        }
        let (v, ty) = self.json_as_text(v, ty);
        let op = if ty == Ty::Opt(Box::new(Ty::Str)) {
            "opt_text_or_empty"
        } else if ty == Ty::Opt(Box::new(Ty::Int)) {
            "opt_int_text_or_empty"
        } else {
            return (v, ty);
        };
        if self.ctx.app.is_some()
            && matches!(&v, E::Var(name, _) if self.route_nulls.contains(name))
        {
            return (
                E::App(Box::new(app::AppE::Php { op, args: vec![v] })),
                Ty::Str,
            );
        }
        (v, ty)
    }
}

/// The variables a body may fold to a value known at translation time (`T::consts`): set by
/// a statement at the body's top level and nowhere else, closures included. A variable set again
/// in a branch (`$oversize = $grams > 20000; if (..) { $oversize = false; }`) holds a run-time
/// value: folding its `false` would make every later read `false`, on every path.
fn foldable_vars(body: &[Stmt]) -> std::collections::BTreeSet<String> {
    fn loop_vars(stmts: &[Stmt], out: &mut std::collections::BTreeSet<String>) {
        for s in stmts {
            match s {
                Stmt::If {
                    branches,
                    otherwise,
                    ..
                } => {
                    for (_, b) in branches {
                        loop_vars(b, out);
                    }
                    if let Some(b) = otherwise {
                        loop_vars(b, out);
                    }
                }
                Stmt::Foreach {
                    key, value, body, ..
                } => {
                    for e in key.iter().chain(std::iter::once(value)) {
                        php::visit_expr(e, &mut |x| {
                            if let Expr::Var(v) = x {
                                out.insert(v.clone());
                            }
                        });
                    }
                    loop_vars(body, out);
                }
                Stmt::While { body, .. } => loop_vars(body, out),
                Stmt::Try {
                    body,
                    catches,
                    finally,
                    ..
                } => {
                    loop_vars(body, out);
                    for c in catches {
                        if let Some(v) = &c.var {
                            out.insert(v.clone());
                        }
                        loop_vars(&c.body, out);
                    }
                    if let Some(b) = finally {
                        loop_vars(b, out);
                    }
                }
                _ => {}
            }
        }
    }
    let mut writes: BTreeMap<String, usize> = BTreeMap::new();
    for s in body {
        php::visit_stmt(s, &mut |e| {
            let target = match e {
                Expr::Assign { target, .. } => Some(&**target),
                Expr::Unary(UnOp::PreInc | UnOp::PostInc | UnOp::PreDec | UnOp::PostDec, x) => {
                    Some(&**x)
                }
                _ => None,
            };
            if let Some(Expr::Var(v)) = target {
                *writes.entry(v.clone()).or_default() += 1;
            }
        });
    }
    let mut other = std::collections::BTreeSet::new();
    loop_vars(body, &mut other);
    body.iter()
        .filter_map(|s| match s {
            Stmt::Expr(
                _,
                Expr::Assign {
                    op: php::AssignOp::Assign,
                    target,
                    ..
                },
            ) => match &**target {
                Expr::Var(v) if writes.get(v) == Some(&1) && !other.contains(v) => Some(v.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// The model fields a condition checks against null on every path into its branch: the
/// `$m->f !== null` (or `null !== $m->f`) conjuncts of a chain of `&&`, as (variable, field).
fn field_null_checks(cond: &Expr) -> Vec<(String, String)> {
    let mut out = Vec::new();
    match cond {
        Expr::Binary(BinOp::And, l, r) => {
            out.extend(field_null_checks(l));
            out.extend(field_null_checks(r));
        }
        Expr::Binary(BinOp::NotIdentical, l, r) => {
            let prop = match (&**l, &**r) {
                (p, Expr::Null) | (Expr::Null, p) => p,
                _ => return out,
            };
            if let Expr::Prop {
                object,
                name,
                nullsafe: false,
            } = prop
                && let Expr::Var(v) = &**object
            {
                out.push((v.clone(), name.clone()));
            }
        }
        _ => {}
    }
    out
}

/// Whether a block only reads `$var`'s properties: every `$var` in it (closures included) is the
/// object of a property read that nothing assigns to. A method call, an argument or a write
/// could change a field the enclosing `if` checked (PHP's objects are handles).
fn only_reads_props(var: &str, body: &[Stmt]) -> bool {
    let (mut uses, mut reads, mut writes) = (0usize, 0usize, 0usize);
    for s in body {
        php::visit_stmt(s, &mut |e| match e {
            Expr::Var(v) if v == var => uses += 1,
            Expr::Prop {
                object,
                nullsafe: false,
                ..
            } if matches!(&**object, Expr::Var(v) if v == var) => reads += 1,
            Expr::Assign { target, .. }
            | Expr::Unary(
                UnOp::PreInc | UnOp::PostInc | UnOp::PreDec | UnOp::PostDec | UnOp::Reference,
                target,
            ) => {
                let mut cur = &**target;
                while let Expr::Index(inner, _) = cur {
                    cur = inner;
                }
                if let Expr::Prop { object, .. } = cur
                    && matches!(&**object, Expr::Var(v) if v == var)
                {
                    writes += 1;
                }
            }
            _ => {}
        });
    }
    fn unsets(stmts: &[Stmt]) -> bool {
        stmts.iter().any(|s| match s {
            Stmt::Unset(..) => true,
            Stmt::If {
                branches,
                otherwise,
                ..
            } => {
                branches.iter().any(|(_, b)| unsets(b)) || otherwise.as_deref().is_some_and(unsets)
            }
            Stmt::Foreach { body, .. } | Stmt::While { body, .. } => unsets(body),
            Stmt::Try {
                body,
                catches,
                finally,
                ..
            } => {
                unsets(body)
                    || catches.iter().any(|c| unsets(&c.body))
                    || finally.as_deref().is_some_and(unsets)
            }
            _ => false,
        })
    }
    uses == reads && writes == 0 && !unsets(body)
}

/// Whether a block writes the model variable `var` (an update, a set attribute, a save).
fn writes_var(stmts: &[S], var: &str) -> bool {
    stmts.iter().any(|s| match s {
        S::Update { var: v, .. } => v == var,
        S::If {
            branches,
            otherwise,
        } => {
            branches.iter().any(|(_, b)| writes_var(b, var))
                || otherwise.as_deref().is_some_and(|o| writes_var(o, var))
        }
        S::ForEach { body, .. } | S::InTenant { body, .. } => writes_var(body, var),
        S::LetSome { otherwise, .. } => writes_var(otherwise, var),
        S::App(a) => match &**a {
            AppS::Write { var: v, .. }
            | AppS::SetField { var: v, .. }
            | AppS::Save { var: v, .. }
            | AppS::Fill { var: v, .. }
            | AppS::Refresh { var: v, .. } => v == var,
            AppS::InTenant { body, .. } | AppS::While { body, .. } => writes_var(body, var),
            AppS::MustSome { var: v, body, .. } => v == var || writes_var(body, var),
            AppS::Transaction { body, .. } => writes_var(body, var),
            AppS::ForEachJson(l) => writes_var(&l.body, var),
            AppS::Try(t) => {
                writes_var(&t.body, var) || t.catches.iter().any(|c| writes_var(&c.body, var))
            }
            _ => false,
        },
        _ => false,
    })
}

/// Whether a block never falls through: it returns, aborts, runs `$next` or hands the rest to a
/// tenant.
pub fn leaves(stmts: &[S]) -> bool {
    match stmts.last() {
        Some(
            S::Return(_)
            | S::Abort(_)
            | S::AbortWith(..)
            | S::Next
            | S::ReturnNextResponse(_)
            | S::ReturnUnit
            | S::ReturnValue(_)
            | S::ReturnCode(_)
            | S::NotTranslated(_),
        ) => true,
        Some(S::InTenant { body, .. }) => leaves(body),
        Some(S::App(a)) => match &**a {
            AppS::Throw(_) | AppS::Return(_) | AppS::ReturnResponse(_) | AppS::ReturnVoid => true,
            AppS::InTenant { body, .. } => leaves(body),
            _ => false,
        },
        Some(S::If {
            branches,
            otherwise: Some(o),
        }) => branches.iter().all(|(_, b)| leaves(b)) && leaves(o),
        _ => false,
    }
}

/// A middleware's parameters after `$request` and `$next` (`handle($request, $next, string
/// $role, string $mode = 'strict')`), which a route gives as `Class:admin,strict`: PHP passes them
/// as text (Laravel's pipeline `explode(',', ..)`s them). Each is (name, default). Only text
/// parameters (typed `string` or untyped) with no default or a literal text default; an `int`
/// parameter (coerced from the text), a variadic or a by-reference one isn't translated yet.
pub fn middleware_params(f: &php::FunctionLike) -> Result<Vec<(String, Option<String>)>, String> {
    let mut out: Vec<(String, Option<String>)> = Vec::new();
    for p in f.params.iter().skip(2) {
        if p.variadic || p.by_ref || p.nullable {
            return Err(format!(
                "`${}`: a variadic, by-reference or nullable middleware parameter",
                p.name
            ));
        }
        if p.union {
            return Err(format!(
                "`${}`: a middleware parameter of more than one type (PHP coerces the route's text)",
                p.name
            ));
        }
        if !matches!(p.hint.as_deref(), None | Some("string")) {
            return Err(format!(
                "`${}`: a `{}` middleware parameter (PHP coerces the route's text)",
                p.name,
                p.hint.as_deref().unwrap_or_default()
            ));
        }
        let default = match &p.default {
            None => None,
            Some(Expr::Str(d)) => Some(d.clone()),
            Some(_) => {
                return Err(format!(
                    "`${}`: a middleware parameter whose default isn't literal text",
                    p.name
                ));
            }
        };
        if default.is_none() && out.iter().any(|(_, d)| d.is_some()) {
            return Err(format!(
                "`${}`: a required parameter after an optional one",
                p.name
            ));
        }
        out.push((p.name.clone(), default));
    }
    Ok(out)
}

/// Marks `$response = $next($request)` as `let mut` when a later statement changes the response.
fn mark_changed_responses(stmts: &mut [S]) {
    fn changes(stmts: &[S], var: &str) -> bool {
        stmts.iter().any(|s| match s {
            S::SetHeader { var: v, .. } | S::RemoveHeader { var: v, .. } => v == var,
            S::If {
                branches,
                otherwise,
            } => {
                branches.iter().any(|(_, b)| changes(b, var))
                    || otherwise.as_deref().is_some_and(|o| changes(o, var))
            }
            S::LetSome { otherwise, .. } => changes(otherwise, var),
            S::InTenant { body, .. } | S::ForEach { body, .. } => changes(body, var),
            _ => false,
        })
    }
    for i in 0..stmts.len() {
        let (head, rest) = stmts.split_at_mut(i + 1);
        match &mut head[i] {
            S::NextInto { var, mutable, .. } => *mutable = changes(rest, var),
            S::InTenant { body, .. } => mark_changed_responses(body),
            S::If {
                branches,
                otherwise,
            } => {
                for (_, b) in branches {
                    mark_changed_responses(b);
                }
                if let Some(o) = otherwise {
                    mark_changed_responses(o);
                }
            }
            _ => {}
        }
    }
}

/// Whether a PHP statement reads the variable `$name` anywhere (closures included).
fn mentions_var(s: &Stmt, name: &str) -> bool {
    let mut hit = false;
    php::visit_stmt(s, &mut |e| {
        if matches!(e, Expr::Var(v) if v == name) {
            hit = true;
        }
    });
    hit
}

/// The gap of an `orderBy()` whose direction [`descending`] can't tell.
const ORDER_DIRECTION: &str = "orderBy() with a direction that isn't a written asc or desc";

/// Whether a written `orderBy()` direction is `desc`, in any case, as PHP reads it. `None` for a
/// computed one and for any other text, which PHP refuses with an `InvalidArgumentException`.
fn descending(direction: &Expr) -> Option<bool> {
    let Expr::Str(d) = direction else {
        return None;
    };
    if d.eq_ignore_ascii_case("desc") {
        Some(true)
    } else if d.eq_ignore_ascii_case("asc") {
        Some(false)
    } else {
        None
    }
}

/// `in_array()`'s third argument: `false` when it isn't given, `None` when it isn't a written
/// `true` or `false`.
fn strict_argument(args: &[php::Arg]) -> Option<bool> {
    match args.get(2) {
        None => Some(false),
        Some(a) if a.name.is_none() && !a.spread => bool_literal(&a.value),
        Some(_) => None,
    }
}

/// A literal `true` / `false`.
fn bool_literal(e: &Expr) -> Option<bool> {
    match e {
        Expr::Bool(b) => Some(*b),
        _ => None,
    }
}

/// Whether a PHP block ends by leaving: `return`, `abort(...)` or `throw`.
fn php_leaves(body: &[Stmt]) -> bool {
    match body.last() {
        Some(Stmt::Return(..)) => true,
        Some(Stmt::Expr(_, Expr::Call(n, _))) => n == "abort",
        Some(Stmt::Expr(_, Expr::Throw(_))) => true,
        _ => false,
    }
}

/// `tenancy()->initialize($tenant)` as a statement: its argument.
fn tenancy_initialize(s: &Stmt) -> Option<&Expr> {
    match s {
        Stmt::Expr(
            _,
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            },
        ) if method == "initialize"
            && matches!(&**object, Expr::Call(n, a) if n == "tenancy" && a.is_empty())
            && args.len() == 1 =>
        {
            Expr::positional(args, 0)
        }
        _ => None,
    }
}

impl<'c, 'a> T<'c, 'a> {
    fn new(ctx: &'c Ctx<'a>, vars: BTreeMap<String, Ty>) -> Self {
        T {
            ctx,
            vars,
            gaps: Vec::new(),
            compared: Default::default(),
            named: Default::default(),
            numbers: Default::default(),
            comparisons: Default::default(),
            json_gaps: std::cell::RefCell::new(Vec::new()),
            json_left_out: std::cell::RefCell::new(Vec::new()),
            json_extras: std::cell::RefCell::new(Vec::new()),
            touched: loads::Touched::new(),
            load_uses: loads::Uses::default(),
            narrowed: loads::Touched::new(),
            read_by_calls: loads::Touched::new(),
            carried: BTreeMap::new(),
            created: BTreeMap::new(),
            set_in: BTreeMap::new(),
            shown: std::cell::RefCell::new(std::collections::BTreeSet::new()),
            order_shown: std::cell::RefCell::new(std::collections::BTreeSet::new()),
            order_from: BTreeMap::new(),
            returns_held: Vec::new(),
            returns_recent: Vec::new(),
            returns_order: Vec::new(),
            mass_vars: std::collections::BTreeSet::new(),
            shown_models: std::collections::BTreeSet::new(),
            shows_write: true,
            writing: None,
            write_to: None,
            given: Vec::new(),
            raw_given: None,
            given_lets: Vec::new(),
            refilled: BTreeMap::new(),
            stand_ins: BTreeMap::new(),
            mass: BTreeMap::new(),
            mass_cells: Vec::new(),
            mass_seq: 0,
            recent: BTreeMap::new(),
            returns_vars: std::collections::BTreeSet::new(),
            json_uncast_time: std::cell::RefCell::new(Vec::new()),
            json_sqlite_dates: std::cell::RefCell::new(Vec::new()),
            sqlite_tiny_reads: std::cell::RefCell::new(Vec::new()),
            policy_tiny: std::collections::BTreeSet::new(),
            policy_pinned: std::collections::BTreeSet::new(),
            input: None,
            input_fields: BTreeMap::new(),
            counts: Counts::default(),
            uses_locale: false,
            sets_locale: false,
            request_var: None,
            route_names: None,
            next_var: None,
            response_var: None,
            needs_request: false,
            self_class: None,
            consts: BTreeMap::new(),
            foldable: std::collections::BTreeSet::new(),
            route_nulls: std::collections::BTreeSet::new(),
            narrowed_fields: std::collections::BTreeSet::new(),
            null_test: false,
            wrote: false,
            inherited_cut: None,
            package_calls: 0,
            injected_vars: BTreeMap::new(),
            uses: MiddlewareUses::default(),
            island_n: 0,
            tx: None,
            runtime_gaps: Vec::new(),
            tx_runtime_gaps: Vec::new(),
            scopes: Vec::new(),
            scope_seq: 0,
            pending: BTreeMap::new(),
            created_reads: std::collections::BTreeSet::new(),
            created_vars: BTreeMap::new(),
            force_mut: std::collections::BTreeSet::new(),
            drafts: BTreeMap::new(),
            observe_into: None,
            created_raw: None,
            loaded: BTreeMap::new(),
            php_body: None,
            shows_pages: false,
            uncounted: std::collections::BTreeSet::new(),
            row_counts: std::collections::BTreeMap::new(),
            php_loaded: Vec::new(),
            load_statements: std::collections::BTreeSet::new(),
            load_order: BTreeMap::new(),
            kept_tenant: false,
            changes_why: None,
            changes: changes::State::default(),
            catches: Vec::new(),
            worker: worker::WorkerState::default(),
            rows: BTreeMap::new(),
            php_sources: BTreeMap::new(),
            rel_order: Vec::new(),
            jump_ok: false,
            credited: std::collections::HashSet::new(),
            originals: std::collections::HashSet::new(),
            param_values: BTreeMap::new(),
            declared: Default::default(),
            starts_tenant: false,
            tenant_calls: 0,
            in_tenant_rest: false,
            filled: BTreeMap::new(),
        }
    }

    /// A middleware's statements: `tenancy()->initialize()` at the top level hands the rest of
    /// the block to the tenant.
    fn middleware_block(&mut self, body: &[Stmt]) -> Option<Vec<S>> {
        let mut out = Vec::new();
        let mut ok = true;
        for (i, s) in body.iter().enumerate() {
            if let Some(arg) = tenancy_initialize(s) {
                self.keeps_connections(s)?;
                let line = s.line();
                let (tenant, ty) = self.expr(line, arg)?;
                let Ty::Model(model) = &ty else {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "tenancy()->initialize() with something other than a found tenant model",
                        "check it against null first (`if (! $tenant) abort(...)`)".to_owned(),
                    );
                    return None;
                };
                let has_id = self.ctx.fields.get(model).is_some_and(|f| {
                    f.iter().any(|(n, ft, _)| {
                        n == "id"
                            && matches!(
                                ft,
                                FieldType::Text | FieldType::I64 | FieldType::I32 | FieldType::Uuid
                            )
                    })
                });
                if !has_id {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "tenant model without an `id` key",
                        format!("`{model}`"),
                    );
                    return None;
                }
                self.credit_stmt(s);
                self.uses.tenant = true;
                let rest = self.middleware_block(&body[i + 1..]);
                let rest = rest?;
                if !ok {
                    return None;
                }
                out.push(S::InTenant { tenant, body: rest });
                return Some(out);
            }
            // `$response = $next($request);` followed by more than header changes, in an app
            // that uses stancl/tenancy (v0.11): the tenant a handler initializes stays current
            // for the rest of PHP's request, so the rest of the middleware runs in it.
            let keep = self.is_next_into(s)
                && self.app_has_tenancy()
                && body[i + 1..].iter().any(|r| !self.header_or_return(r));
            if keep {
                self.kept_tenant = true;
                self.uses.tenant_read = true;
                if let Some(app) = self.ctx.app {
                    app.tenant_used.set(true);
                }
            }
            match self.stmt(s) {
                Some(mut v) => {
                    self.credit_stmt(s);
                    if keep && let Some(S::NextInto { kept, .. }) = v.first_mut() {
                        *kept = true;
                    }
                    out.extend(v);
                }
                None => ok = false,
            }
        }
        ok.then_some(out)
    }

    /// `$response = $next($request);` (the request variable, the `$next` variable).
    fn is_next_into(&self, s: &Stmt) -> bool {
        matches!(s, Stmt::Expr(_, Expr::Assign { op: php::AssignOp::Assign, target, value })
            if matches!(&**target, Expr::Var(_))
                && matches!(&**value, Expr::VarCall(f, args)
                    if Some(f) == self.next_var.as_ref()
                        && args.len() == 1
                        && matches!(Expr::positional(args, 0), Some(Expr::Var(r)) if Some(r) == self.request_var.as_ref())))
    }

    /// A statement after `$next` that only changes the response's headers or returns it.
    fn header_or_return(&self, s: &Stmt) -> bool {
        match s {
            Stmt::Return(_, Some(Expr::Var(_))) => true,
            Stmt::Expr(_, Expr::MethodCall { object, method, .. }) => {
                matches!(method.as_str(), "set" | "remove")
                    && matches!(&**object, Expr::Prop { name, .. } if name == "headers")
            }
            _ => false,
        }
    }

    /// `$request->...` in a handler or a middleware.
    fn request_call(&mut self, line: u32, method: &str, args: &[php::Arg]) -> Option<(E, Ty)> {
        match (method, args.len()) {
            // Both read the request: a handler takes it (`needs_request`).
            ("header", 1) => match Expr::positional(args, 0) {
                Some(Expr::Str(name)) => {
                    self.needs_request = true;
                    Some((
                        E::Header(name.to_ascii_lowercase()),
                        Ty::Opt(Box::new(Ty::Str)),
                    ))
                }
                _ => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "$request->header() with a computed name",
                        String::new(),
                    );
                    None
                }
            },
            ("bearerToken", 0) => {
                self.needs_request = true;
                Some((E::BearerToken, Ty::Opt(Box::new(Ty::Str))))
            }
            ("input", 1) if self.ctx.mode == Mode::Middleware => match Expr::positional(args, 0) {
                Some(Expr::Str(key)) if !key.contains('.') && !key.contains('*') => {
                    self.uses.input = true;
                    Some((E::Input(key.clone()), Ty::Opt(Box::new(Ty::Str))))
                }
                _ => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "$request->input() with a computed or dotted key",
                        String::new(),
                    );
                    None
                }
            },
            _ => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    &format!("$request->{method}()"),
                    String::new(),
                );
                None
            }
        }
    }

    /// `$this->service->method(...)` on a constructor-injected app service the services
    /// translator translated: constructed with `new()` and called, its result converted.
    fn service_call(
        &mut self,
        line: u32,
        object: &Expr,
        method: &str,
        args: &[php::Arg],
    ) -> Option<(E, Ty)> {
        let Expr::Prop { name, .. } = object else {
            return None;
        };
        let class = self.ctx.injected.get(name).cloned().unwrap_or_default();
        let construct = format!("$this->{name}->{method}()");
        self.service_call_class(line, class, construct, method, args)
    }

    /// A translated service's method, on a new object of `class`.
    fn service_call_class(
        &mut self,
        line: u32,
        class: String,
        construct: String,
        method: &str,
        args: &[php::Arg],
    ) -> Option<(E, Ty)> {
        let Some(entry) = self.ctx.services.and_then(|c| c.classes.get(&class)) else {
            self.gap(
                line,
                GapClass::NotYet,
                &construct,
                format!("`{class}` isn't a translated service"),
            );
            return None;
        };
        // Every method it reaches must be translated too, or it answers `Cognate\NotTranslated`:
        // the constructor's and the method's.
        let world = self.ctx.services.and_then(|c| c.world.as_ref());
        let fully = |m: &str| world.is_none_or(|w| w.fully_translated(&class, m));
        let ctor_ok = entry.booted
            || entry
                .constructor
                .as_ref()
                .is_some_and(|c| c.params.is_empty() && c.translated && fully("__construct"));
        let Some(m) = entry.methods.get(&method.to_ascii_lowercase()) else {
            self.gap(
                line,
                GapClass::NotYet,
                &construct,
                "no such method".to_owned(),
            );
            return None;
        };
        if !ctor_ok || !m.translated || !fully(method) || m.receiver != "ref" {
            self.gap(
                line,
                GapClass::NotYet,
                &construct,
                "a service whose constructor takes arguments, or a method that isn't translated or mutates the service".to_owned(),
            );
            return None;
        }
        // PHP binds positional arguments first, then named ones by parameter name; a parameter
        // left out takes its default (v0.11; the catalog has it as a Rust expression). An
        // unknown name or a spread is a gap, as is a parameter without a value or default.
        let positional = args.iter().take_while(|a| a.name.is_none()).count();
        let named_ok = args[positional..].iter().all(|a| {
            a.name
                .as_ref()
                .is_some_and(|n| m.params.iter().any(|p| &p.php == n))
        });
        if args.iter().any(|a| a.spread) || !named_ok || positional > m.params.len() {
            self.gap(
                line,
                GapClass::NotYet,
                &construct,
                "spread arguments, an unknown argument name or more arguments than parameters"
                    .to_owned(),
            );
            return None;
        }
        let mut bound: Vec<Option<&php::Arg>> = Vec::new();
        for (i, p) in m.params.iter().enumerate() {
            let given = if i < positional {
                Some(&args[i])
            } else {
                args[positional..]
                    .iter()
                    .find(|a| a.name.as_deref() == Some(p.php.as_str()))
            };
            if given.is_none() && p.default.is_none() {
                self.gap(
                    line,
                    GapClass::NotYet,
                    &construct,
                    format!("argument `${}` without a value or a default", p.php),
                );
                return None;
            }
            bound.push(given);
        }
        // Named arguments come after the positional ones (PHP forbids the other order), so
        // binding in the parameters' order evaluates them in the order the call writes them
        // unless the names are out of order; then their expressions must have no effects.
        let named: Vec<usize> = bound
            .iter()
            .enumerate()
            .skip(positional)
            .filter_map(|(i, b)| b.map(|_| i))
            .collect();
        let written: Vec<usize> = args[positional..]
            .iter()
            .filter_map(|a| {
                m.params
                    .iter()
                    .position(|p| Some(&p.php) == a.name.as_ref())
            })
            .collect();
        if named != written
            && args[positional..].iter().any(|a| {
                !matches!(
                    a.value,
                    Expr::Var(_)
                        | Expr::Str(_)
                        | Expr::Int(_)
                        | Expr::Float(_)
                        | Expr::Bool(_)
                        | Expr::Null
                )
            })
        {
            self.gap(
                line,
                GapClass::NotYet,
                &construct,
                "named arguments out of the parameters' order, with effects".to_owned(),
            );
            return None;
        }
        let mut out = Vec::new();
        for (given, p) in bound.into_iter().zip(&m.params) {
            let Some(a) = given else {
                // The parameter's PHP default (a literal: the catalog has none otherwise, and
                // the binding above stops at a parameter without a value or a default).
                out.push(ServiceArg::Default(p.default.clone()?));
                continue;
            };
            let (v, ty) = self.expr(line, &a.value)?;
            let kind = match (&p.ty, &ty) {
                (php_ir::Ty::Str, Ty::Str) => "str",
                (php_ir::Ty::Int, Ty::Int) => "int",
                (php_ir::Ty::Float, Ty::Float) => "float",
                (php_ir::Ty::Bool, Ty::Bool) => "bool",
                // An array: the value as `json_decode(.., true)` reads it.
                (t, Ty::Json) if untyped(t) => "json",
                _ => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        &construct,
                        format!("argument `${}` of type `{}`", p.php, p.shown),
                    );
                    return None;
                }
            };
            out.push(ServiceArg::Value(Box::new(v), kind));
        }
        // An array of the app's objects (its docblock says so): kept as PHP holds it (v0.11).
        let elem = if untyped(&m.ret) {
            self.php_array_elem(&class, method)
        } else {
            None
        };
        let (returns, ty) = match &m.ret {
            t if untyped(t) && elem.is_some() => ("php", Ty::Php(elem.clone())),
            t if untyped(t) => ("json", Ty::Json),
            php_ir::Ty::Str => ("str", Ty::Str),
            php_ir::Ty::Int => ("int", Ty::Int),
            php_ir::Ty::Float => ("float", Ty::Float),
            php_ir::Ty::Bool => ("bool", Ty::Bool),
            _ => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    &construct,
                    format!("a result of type `{}`", m.ret_shown),
                );
                return None;
            }
        };
        self.uses.services = true;
        Some((
            E::Service {
                class: entry.class.clone(),
                ctor: if entry.booted {
                    "cognate_booted"
                } else {
                    "new"
                },
                method: crate::php_ir::Member {
                    php: m.php.clone(),
                    name: m.rust.clone(),
                },
                args: out,
                returns,
            },
            ty,
        ))
    }

    /// `if (! $x) { <leaves> }` and `if (! $x || <cond on $x>) { <leaves> }` on an optional
    /// variable: the value is unwrapped for the rest of the block.
    fn narrowing(&mut self, line: u32, cond: &Expr, body: &[Stmt]) -> Option<Option<Vec<S>>> {
        let (var, rest) = match cond {
            Expr::Unary(UnOp::Not, x) => match &**x {
                Expr::Var(v) => (v, None),
                _ => return None,
            },
            Expr::Binary(BinOp::Or, l, r) => match &**l {
                Expr::Unary(UnOp::Not, x) => match &**x {
                    Expr::Var(v) => (v, Some(&**r)),
                    _ => return None,
                },
                _ => return None,
            },
            _ => return None,
        };
        let (inner, truthy_text) = match self.vars.get(var)? {
            Ty::OptModel(m) => (Ty::Model(m.clone()), false),
            Ty::Opt(t) if **t == Ty::Str => (Ty::Str, true),
            Ty::Opt(t) if matches!(**t, Ty::Model(_)) => ((**t).clone(), false),
            _ => return None,
        };
        let saved = self.vars.clone();
        let otherwise = self.block(body);
        self.vars = saved;
        let Some(otherwise) = otherwise else {
            return Some(None);
        };
        let value = E::Var(names::ident(var), self.vars[var].clone());
        self.vars.insert(var.clone(), inner);
        let mut out = vec![S::LetSome {
            name: var.clone(),
            value,
            truthy_text,
            otherwise: otherwise.clone(),
            mutable: false,
        }];
        if let Some(rest) = rest {
            let Some((c, ty)) = self.expr(line, rest) else {
                return Some(None);
            };
            if ty != Ty::Bool {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "condition that isn't a boolean",
                    "PHP truthiness of a non-boolean value".to_owned(),
                );
                return Some(None);
            }
            out.push(S::If {
                branches: vec![(c, otherwise)],
                otherwise: None,
            });
        }
        Some(Some(out))
    }

    /// `abort_unless($x instanceof C, 404)` / `abort_if($x === null, 404)` on an optional value:
    /// the value is unwrapped for the rest of the block, as `if (! $x) { abort(404); }` does.
    fn abort_narrowing(&mut self, _line: u32, s: &Stmt) -> Option<Option<Vec<S>>> {
        let Stmt::Expr(_, Expr::Call(name, args)) = s else {
            return None;
        };
        if args.len() != 2 || !matches!(name.as_str(), "abort_unless" | "abort_if") {
            return None;
        }
        let (var, ok) = match (name.as_str(), &args[0].value) {
            ("abort_unless", Expr::Binary(BinOp::Instanceof, l, r)) => match (&**l, &**r) {
                (Expr::Var(v), Expr::ClassName(c)) => (v, Some(c.trim_start_matches('\\'))),
                _ => return None,
            },
            ("abort_if", Expr::Binary(BinOp::Identical, l, r)) if matches!(&**r, Expr::Null) => {
                match &**l {
                    Expr::Var(v) => (v, None),
                    _ => return None,
                }
            }
            _ => return None,
        };
        let Expr::Int(status) = &args[1].value else {
            return None;
        };
        let inner = match self.vars.get(var)? {
            Ty::Opt(t) => match (&**t, ok) {
                (Ty::Obj(class, _), Some(c)) if class == c => (**t).clone(),
                (t, None) => t.clone(),
                _ => return None,
            },
            Ty::OptModel(m) if ok.is_none() => Ty::Model(m.clone()),
            _ => return None,
        };
        let status = u16::try_from(*status).ok()?;
        let value = E::Var(names::ident(var), self.vars[var].clone());
        self.vars.insert(var.clone(), inner);
        Some(Some(vec![S::LetSome {
            name: var.clone(),
            value,
            truthy_text: false,
            otherwise: vec![S::Abort(status)],
            mutable: false,
        }]))
    }

    /// `$model->forceFill([...])->save()` / `->saveQuietly()`.
    fn update(&mut self, line: u32, e: &Expr) -> Option<Option<Vec<S>>> {
        let Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } = e
        else {
            return None;
        };
        // Only `saveQuietly()`: a plain `save()` fires the model's events, and the app's
        // observers and listeners aren't translated.
        let quietly = match method.as_str() {
            "saveQuietly" => true,
            _ => return None,
        };
        let Expr::MethodCall {
            object: target,
            method: fill,
            args: fill_args,
            nullsafe: false,
        } = &**object
        else {
            return None;
        };
        if fill != "forceFill" || !args.is_empty() || fill_args.len() != 1 {
            return None;
        }
        let Expr::Var(var) = &**target else {
            return None;
        };
        let Some(Ty::Model(model)) = self.vars.get(var).cloned() else {
            return None;
        };
        let Some(Expr::Array(items)) = Expr::positional(fill_args, 0) else {
            return None;
        };
        if let Some(m) = self.ctx.app.and_then(|a| a.model(&model))
            && self.write_rules_gap(line, m, Write::Save)
        {
            return Some(None);
        }
        if let Some(m) = self.ctx.app.and_then(|a| a.model(&model)) {
            return self.quiet_fill(line, var, m, items);
        }
        let columns = self.ctx.fields.get(&model).cloned().unwrap_or_default();
        let mut fields = Vec::new();
        for item in items {
            let Some(Expr::Str(key)) = &item.key else {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "forceFill() with a computed key",
                    String::new(),
                );
                return Some(None);
            };
            let field = names::ident(key);
            let Some((_, ft, nullable)) = columns.iter().find(|(n, _, _)| *n == field) else {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "forceFill() of a column the model doesn't map",
                    format!("`{model}::{key}`"),
                );
                return Some(None);
            };
            let value = match (&item.value, ft) {
                (Expr::Call(n, a), FieldType::Timestamp | FieldType::DateTime)
                    if n == "now" && a.is_empty() =>
                {
                    E::Now
                }
                (v, ft) => {
                    let (x, ty) = self.expr(line, v)?;
                    match field_ty(ft) {
                        Some(t) if t == ty => {
                            let x = int_binding(float_binding(x, &ty), ft);
                            if *nullable { E::Some(Box::new(x)) } else { x }
                        }
                        _ => {
                            self.gap(
                                line,
                                GapClass::NotYet,
                                "forceFill() value of another type than its column",
                                format!("`{model}::{key}`"),
                            );
                            return Some(None);
                        }
                    }
                }
            };
            fields.push((field, value));
        }
        // `save()` touches `updated_at` with PHP's clock: the generated clock writes it, so
        // laravel-rust's own (which a replay can't move) doesn't.
        let stamped = self
            .ctx
            .app
            .and_then(|a| a.model(&model))
            .is_none_or(|m| m.stamps("updated_at"));
        if stamped
            && columns.iter().any(|(n, ft, _)| {
                n == "updated_at" && matches!(ft, FieldType::Timestamp | FieldType::DateTime)
            })
            && !fields.iter().any(|(f, _)| f == "updated_at")
        {
            fields.push(("updated_at".to_owned(), E::Now));
        }
        let keyed = columns.iter().any(|(n, _, _)| n == "id");
        Some(Some(vec![S::Update {
            var: var.clone(),
            fields,
            quietly,
            // A model with a connection of its own is named for `leaves_central`, which refuses it.
            model: (keyed || self.pinned(&model)).then(|| model.clone()),
        }]))
    }
}

fn ends_in_return(stmts: &[S]) -> bool {
    matches!(
        stmts.last(),
        Some(S::Return(_) | S::Abort(_) | S::AbortWith(..) | S::NotTranslated(_))
    ) || leaves(stmts)
}

/// The report category of a stub: the first gap's family.
fn category(gaps: &[Gap]) -> String {
    let mut by: Vec<&Gap> = gaps.iter().collect();
    by.sort_by_key(|g| match g.class {
        GapClass::ThirdParty => 0,
        GapClass::NoEquivalent => 1,
        GapClass::Dynamic => 2,
        GapClass::NotYet => 3,
    });
    match by.first() {
        Some(g) => match g.class {
            GapClass::ThirdParty => format!("third-party package: {}", g.construct),
            GapClass::NoEquivalent => format!("no counterpart in the target: {}", g.construct),
            GapClass::Dynamic => format!("dynamic PHP: {}", g.construct),
            GapClass::NotYet => format!("not translated yet: {}", g.construct),
        },
        None => "not translated yet".to_owned(),
    }
}

impl T<'_, '_> {
    fn gap(&mut self, line: u32, class: GapClass, construct: &str, evidence: String) {
        self.gaps.push(Gap {
            class,
            construct: construct.to_owned(),
            location: Some(format!("{}:{line}", self.ctx.file)),
            evidence,
            bridge: None,
        });
    }

    /// Counts a translated statement's expressions. A block's own statements are counted when
    /// `block` translates them, so `if` and `foreach` count only their head here.
    fn credit_stmt(&mut self, s: &Stmt) {
        let at = s as *const Stmt as usize;
        if self.originals.contains(&at) && !self.credited.insert(at) {
            return;
        }
        let mut n = 0;
        match s {
            Stmt::If { branches, .. } => {
                for (cond, _) in branches {
                    php::visit_expr(cond, &mut |_| n += 1);
                }
            }
            Stmt::Foreach {
                subject,
                key,
                value,
                ..
            } => {
                php::visit_expr(subject, &mut |_| n += 1);
                if let Some(k) = key {
                    php::visit_expr(k, &mut |_| n += 1);
                }
                php::visit_expr(value, &mut |_| n += 1);
            }
            // `while` (and `for`, which the parser reads as one): its body is counted where
            // `block` translates it, the condition here (v0.11; before, the body counted twice).
            Stmt::While { cond, .. } => {
                php::visit_expr(cond, &mut |_| n += 1);
            }
            // Its blocks are counted where they are translated; a `try` has no head.
            Stmt::Try { .. } => {}
            other => {
                php::visit_stmt(other, &mut |_| n += 1);
                n -= tx::closure_exprs(other);
            }
        }
        self.counts.translated += n;
    }

    /// Whether MySQL may answer `out` otherwise than PHP: a gap then (`mysql_queries.rs`).
    fn mysql_refused(&mut self, line: u32, out: &mut [S]) -> bool {
        let Some(app) = self
            .ctx
            .app
            .filter(|a| a.driver == Some(crate::ir::Driver::MySql))
        else {
            return false;
        };
        crate::mysql_queries::read_as_text(out, &self.compared);
        match crate::mysql_queries::refused(out, &mut self.numbers, app) {
            Some((construct, evidence)) => {
                self.gap(line, GapClass::NotYet, construct, evidence);
                true
            }
            None => false,
        }
    }

    /// Refuses a statement with a call a macro may take, or that names or spreads an argument of a
    /// method that isn't the app's own: the rules read a framework method's arguments by their places. A block's statements
    /// are asked where they are translated.
    fn argument_names(&mut self, s: &Stmt) -> Option<()> {
        let Some(app) = self.ctx.app else {
            return Some(());
        };
        let facts = app.facts;
        let mut found: Option<String> = None;
        let mut replaced: Option<String> = None;
        let mut read = |e: &Expr| {
            let (Expr::MethodCall { method, args, .. } | Expr::StaticCall { method, args, .. }) = e
            else {
                return;
            };
            if replaced.is_none() && facts.macros().before(method) {
                replaced = Some(method.clone());
            }
            let known = |a: &php::Arg| {
                let name = a.name.as_deref();
                a.plain()
                    || name.is_some_and(|n| NAMED_PARAMETERS.contains(&(method.as_str(), n)))
                    || facts.own_parameter(method, name)
            };
            if found.is_none() && !args.iter().all(known) {
                found = Some(method.clone());
            }
        };
        match s {
            Stmt::If { branches, .. } => {
                for (cond, _) in branches {
                    php::visit_expr(cond, &mut read);
                }
            }
            Stmt::Foreach { subject, .. } => php::visit_expr(subject, &mut read),
            Stmt::While { cond, .. } => php::visit_expr(cond, &mut read),
            Stmt::Try { .. } => {}
            _ => php::visit_stmt(s, &mut read),
        }
        if replaced.is_some_and(|method| self.macro_before(s.line(), &method)) {
            return None;
        }
        let Some(method) = found else {
            return Some(());
        };
        self.gap(
            s.line(),
            GapClass::NotYet,
            &format!("{method}() with named or spread arguments"),
            String::new(),
        );
        None
    }

    /// Refuses a call of a method PHP may run a macro in place of ([`crate::macros`]).
    fn macro_before(&mut self, line: u32, method: &str) -> bool {
        let Some(app) = self.ctx.app else {
            return false;
        };
        if !app.facts.macros().before(method) {
            return false;
        }
        self.gap(
            line,
            GapClass::NotYet,
            &format!("{method}() where the app may have a macro of this name"),
            "PHP runs the macro in place of the framework's method".to_owned(),
        );
        true
    }

    /// A statement. One with a call of a method that may start a tenant has it as its
    /// whole value, so the targets can run the statements after it in the tenant.
    fn stmt(&mut self, s: &Stmt) -> Option<Vec<S>> {
        self.argument_names(s)?;
        self.keeps_connections(s)?;
        let calls = self.tenant_calls;
        let shows = std::mem::replace(
            &mut self.shows_write,
            mass::shows_write(s, &self.shown_models),
        );
        let write_to = self.write_of(s);
        let write_to = std::mem::replace(&mut self.write_to, write_to);
        let out = self.stmt_rules(s);
        self.write_to = write_to;
        self.shows_write = shows;
        if let Some(out) = &out {
            self.held_stmt(s, out);
        }
        let serialized = std::mem::take(&mut *self.json_gaps.borrow_mut());
        let left_out = std::mem::take(&mut *self.json_left_out.borrow_mut());
        let extras = std::mem::take(&mut *self.json_extras.borrow_mut());
        let times = std::mem::take(&mut *self.json_uncast_time.borrow_mut());
        let dates = std::mem::take(&mut *self.json_sqlite_dates.borrow_mut());
        let tiny = std::mem::take(&mut *self.sqlite_tiny_reads.borrow_mut());
        let mut out = out?;
        if self.reads_deleted(s.line(), &out)
            || self.leaves_central(s.line(), &out)
            || self.mysql_refused(s.line(), &mut out)
        {
            return None;
        }
        for column in dates {
            self.sqlite_date_json_gap(s.line(), column);
        }
        // On MySQL every stored number reads.
        let mysql = self
            .app()
            .is_some_and(|app| app.driver == Some(crate::ir::Driver::MySql));
        for column in tiny.into_iter().filter(|_| !mysql) {
            let gap = Gap {
                class: GapClass::NotYet,
                construct: SQLITE_TINY_GAP.to_owned(),
                location: Some(format!("{}:{}", self.ctx.file, s.line())),
                evidence: column,
                bridge: None,
            };
            if !self.runtime_gaps.contains(&gap) {
                self.runtime_gaps.push(gap);
            }
        }
        // Check after the statement rules so an island fallback cannot
        // turn the same comparison into one of plain JSON values.
        if let Some(reason) = self.comparisons.take_gap() {
            self.gap(s.line(), GapClass::NotYet, reason, String::new());
            return None;
        }
        if !serialized.is_empty() {
            self.gap(
                s.line(),
                GapClass::NotYet,
                "JSON of a model with a column whose cast isn't modelled here yet",
                format!(
                    "{}: PHP serializes the value its cast reads",
                    serialized.join(", ")
                ),
            );
        }
        // A model's JSON without a column PHP's can show: the statement answers 501 naming it.
        if !left_out.is_empty() {
            self.gap(
                s.line(),
                GapClass::NotYet,
                "JSON of a model with a column the model leaves out",
                format!(
                    "{}: PHP's JSON of the model can show it, and the generated model doesn't hold it",
                    left_out.join(", ")
                ),
            );
        }
        // What PHP's JSON of a model shows beyond its columns' values: one gap per construct.
        let mut constructs: Vec<&'static str> = Vec::new();
        for (construct, _) in &extras {
            if !constructs.contains(construct) {
                constructs.push(construct);
            }
        }
        for construct in constructs {
            let evidence: Vec<&str> = extras
                .iter()
                .filter(|(c, _)| *c == construct)
                .map(|(_, e)| e.as_str())
                .collect();
            self.gap(s.line(), GapClass::NotYet, construct, evidence.join(", "));
        }
        // A model's JSON with a time column PHP shows as the text it holds.
        if !times.is_empty() {
            self.gap(
                s.line(),
                GapClass::NotYet,
                "JSON of a model with a time column without a date cast",
                format!(
                    "{}: PHP shows the text as stored, and the generated model holds a point in time",
                    times.join(", ")
                ),
            );
        }
        if !serialized.is_empty() || !left_out.is_empty() || !extras.is_empty() || !times.is_empty()
        {
            return None;
        }
        // A rule that gave up after translating the call may have counted it once more: the
        // statement's translation decides.
        if self.tenant_calls == calls || (tenant_call_shape(&out) && walk::tenant_calls(&out) == 1)
        {
            return Some(out);
        }
        self.gap(
            s.line(),
            GapClass::NotYet,
            app::TENANT_CALL_GAP,
            "the call isn't the whole value of its statement (`$x = $this->m(..);`, `$this->m(..);`, `return $this->m(..);`)".to_owned(),
        );
        None
    }

    fn stmt_rules(&mut self, s: &Stmt) -> Option<Vec<S>> {
        if self.loop_fills(s) {
            return None;
        }
        // `break;` / `continue;` of a loop rendered as a Rust loop (v0.12): the same jump.
        if self.jump_ok && matches!(s, Stmt::Break(_) | Stmt::Continue(_)) {
            let w = if matches!(s, Stmt::Break(_)) {
                worker::WorkerS::Break
            } else {
                worker::WorkerS::Continue
            };
            return Some(vec![S::Worker(Box::new(w))]);
        }
        // Another loop, a `try`: a jump inside is theirs, or a gap (their rules allow it).
        let jump_ok = self.jump_ok;
        if matches!(
            s,
            Stmt::Foreach { .. } | Stmt::While { .. } | Stmt::Try { .. }
        ) {
            self.jump_ok = false;
        }
        let out = self.stmt_jumps_kept(s);
        self.jump_ok = jump_ok;
        out
    }

    fn stmt_jumps_kept(&mut self, s: &Stmt) -> Option<Vec<S>> {
        let mark = self.gaps.len();
        let mut out = self.stmt_inner(s);
        if out.is_none() && self.ctx.services.and_then(|c| c.world.as_ref()).is_some() {
            let native: Vec<Gap> = self.gaps.drain(mark..).collect();
            out = self.island_stmt(s);
            if out.is_none() {
                self.restore_gaps(mark, native);
            }
        }
        if out.is_some() && php_writes(s, &self.ctx.effectful_injected()) {
            self.wrote = true;
        }
        out
    }

    fn stmt_inner(&mut self, s: &Stmt) -> Option<Vec<S>> {
        let line = s.line();
        // The app's own login, and its session beside it (`body_login.rs`).
        if let Stmt::Expr(_, e) = s
            && let Some(out) = self.login_stmt(line, e)
        {
            return out;
        }
        // A write to the PHP app's session: through the bridge, with the keys the code proves
        // (`session_write`, `body_session.rs`).
        if let Stmt::Expr(_, e) = s
            && let Some(write) = session::session_write(e)
        {
            return self.session_write_stmt(line, e, &write);
        }
        // stancl/tenancy's `tenancy()->end()`.
        if let Stmt::Expr(_, e) = s
            && let Some(out) = self.tenancy_end_stmt(line, e)
        {
            return out;
        }
        // A package's API on a model, before the app's rules read it as an app method.
        if let Stmt::Expr(_, e) = s
            && let Some(out) = self.package_call(line, e)
        {
            return out;
        }
        // A command's output, the `File` facade (`body_worker.rs`), before the app's rules.
        if let Some(out) = self.worker_stmt(s) {
            return out;
        }
        if let Some(out) = self.http_stmt(s) {
            return out;
        }
        if let Some(out) = self.app_stmt(s) {
            return out;
        }
        if self.ctx.mode != Mode::Handler
            && let Some(out) = self.unit_stmt(line, s)
        {
            return out;
        }
        if let Stmt::If {
            branches,
            otherwise: None,
            ..
        } = s
            && branches.len() == 1
            && php_leaves(&branches[0].1)
            && let Some(out) = self.narrowing(line, &branches[0].0, &branches[0].1)
        {
            return out;
        }
        if let Some(out) = self.abort_narrowing(line, s) {
            return out;
        }
        if let Stmt::Expr(_, e) = s
            && let Some(out) = self.update(line, e)
        {
            return out;
        }
        if let Some(out) = self.page_stmt(line, s) {
            return out;
        }
        match s {
            Stmt::Return(_, Some(e)) => {
                let v = self.response(line, e)?;
                Some(vec![S::Return(v)])
            }
            Stmt::Return(_, None) => Some(vec![S::Return(E::NoContent)]),
            Stmt::Expr(
                _,
                Expr::Assign {
                    op: php::AssignOp::Assign,
                    target,
                    value,
                },
            ) => {
                let Expr::Var(name) = &**target else {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "assignment to a property or array element",
                        "only `$var = ...` is translated so far".to_owned(),
                    );
                    return None;
                };
                let (v, ty) = self.expr(line, value)?;
                if self.stands_for(s, name, &v, &ty) {
                    return Some(Vec::new());
                }
                self.assigned(name, &v);
                if let Some(prev) = self.vars.get(name).cloned() {
                    if prev != ty {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            "variable that changes type",
                            format!("`${name}`"),
                        );
                        return None;
                    }
                    return Some(vec![S::Assign {
                        name: name.clone(),
                        value: v,
                    }]);
                }
                self.vars.insert(name.clone(), ty);
                Some(vec![S::Let {
                    name: name.clone(),
                    value: v,
                    mutable: self.reassigned(name),
                }])
            }
            Stmt::Expr(_, Expr::Call(name, args)) if name == "abort" => {
                let Some(Expr::Int(code)) = Expr::positional(args, 0) else {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "abort() with a computed status",
                        String::new(),
                    );
                    return None;
                };
                if args.len() == 2 {
                    let (m, ty) = self.expr(line, Expr::positional(args, 1)?)?;
                    if ty == Ty::Str {
                        return Some(vec![S::AbortWith(*code as u16, m)]);
                    }
                }
                if args.len() > 1 {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "abort() with a message or headers",
                        String::new(),
                    );
                    return None;
                }
                Some(vec![S::Abort(*code as u16)])
            }
            Stmt::Expr(_, Expr::Call(name, args))
                if name == "abort_if" || name == "abort_unless" =>
            {
                let (Some(cond), Some(Expr::Int(code)), 2) = (
                    Expr::positional(args, 0),
                    Expr::positional(args, 1),
                    args.len(),
                ) else {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "abort_if() with a message or computed status",
                        String::new(),
                    );
                    return None;
                };
                let (c, ty) = self.expr(line, cond)?;
                if ty != Ty::Bool {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "condition that isn't a boolean",
                        "PHP truthiness of a non-boolean value".to_owned(),
                    );
                    return None;
                }
                let c = if name == "abort_unless" {
                    E::Not(Box::new(c))
                } else {
                    c
                };
                Some(vec![S::If {
                    branches: vec![(c, vec![S::Abort(*code as u16)])],
                    otherwise: None,
                }])
            }
            Stmt::Expr(
                _,
                Expr::MethodCall {
                    object,
                    method,
                    args,
                    nullsafe: false,
                },
            ) if self.ctx.mode == Mode::Middleware
                && method == "set"
                && args.len() == 2
                && matches!(&**object, Expr::Prop { object: r, name, nullsafe: false }
                    if name == "attributes" && matches!(&**r, Expr::Var(v) if Some(v) == self.request_var.as_ref())) =>
            {
                let Some(Expr::Str(key)) = Expr::positional(args, 0) else {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "request attribute with a computed name",
                        String::new(),
                    );
                    return None;
                };
                let (v, ty) = self.expr(line, Expr::positional(args, 1)?)?;
                Some(vec![S::SetAttribute(key.clone(), v, ty)])
            }
            Stmt::If {
                branches,
                otherwise,
                ..
            } => {
                let mut out = Vec::new();
                for (cond, body) in branches {
                    let (c, ty) = self.expr(line, cond)?;
                    if ty != Ty::Bool {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            "condition that isn't a boolean",
                            "PHP truthiness of a non-boolean value".to_owned(),
                        );
                        return None;
                    }
                    let saved = self.vars.clone();
                    let saved_fields = self.narrowed_fields.clone();
                    for (v, f) in field_null_checks(cond) {
                        if matches!(self.vars.get(&v), Some(Ty::Model(_)))
                            && only_reads_props(&v, body)
                        {
                            self.narrowed_fields.insert((v, f));
                        }
                    }
                    let b = self.block(body);
                    self.narrowed_fields = saved_fields;
                    let b = b?;
                    self.vars = saved;
                    out.push((c, b));
                }
                let otherwise = match otherwise {
                    Some(b) => {
                        let saved = self.vars.clone();
                        let b = self.block(b)?;
                        self.vars = saved;
                        Some(b)
                    }
                    None => None,
                };
                Some(vec![S::If {
                    branches: out,
                    otherwise,
                }])
            }
            Stmt::Foreach {
                subject,
                key: None,
                value: Expr::Var(var),
                body,
                ..
            } => {
                let (iter, ty) = self.expr(line, subject)?;
                // Keyed models (a filtered collection): the models, in their order.
                let (iter, ty) = match ty {
                    Ty::KeyedModels(m) => (
                        E::App(Box::new(app::AppE::ModelColl(Box::new(
                            coll::CollOp::Values { list: iter },
                        )))),
                        Ty::Models(m),
                    ),
                    t => (iter, t),
                };
                let Ty::Models(m) = ty else {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "foreach over something other than a model list",
                        String::new(),
                    );
                    return None;
                };
                let saved = self.vars.clone();
                self.vars.insert(var.clone(), Ty::Model(m));
                self.carry_item(var, subject);
                // A Rust `for`: its body's `break` / `continue` are this loop's.
                self.jump_ok = true;
                let b = self.block(body);
                self.vars = saved;
                let b = b?;
                // A list variable is read again after the loop: the loop takes a copy. PHP's
                // models are shared objects, so a loop that writes them is a gap there.
                let iter = match iter {
                    E::Var(name, ty) => {
                        if writes_var(&b, var) {
                            self.gap(
                                line,
                                GapClass::NotYet,
                                "foreach that writes the models of a list variable",
                                format!("`${var}`: PHP's collection keeps the written objects"),
                            );
                            return None;
                        }
                        E::App(Box::new(app::AppE::Php {
                            op: "cloned",
                            args: vec![E::Var(name, ty)],
                        }))
                    }
                    other => other,
                };
                Some(vec![S::ForEach {
                    var: var.clone(),
                    iter,
                    body: b,
                }])
            }
            Stmt::Expr(_, e) if set_locale_arg(e).is_some() => {
                let arg = set_locale_arg(e)?;
                let (v, ty) = self.expr(line, arg)?;
                if ty != Ty::Str {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "setLocale() with a value that isn't text",
                        String::new(),
                    );
                    return None;
                }
                self.uses_locale = true;
                self.sets_locale = true;
                Some(vec![S::SetLocale(v)])
            }
            Stmt::Unsupported(_, what) => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    &format!("`{what}` statement"),
                    String::new(),
                );
                None
            }
            Stmt::Expr(_, e) => {
                let construct = self.describe(e);
                let class = self.classify(e);
                self.gap(line, class.0, &construct, class.1);
                None
            }
            other => {
                self.gap(line, GapClass::NotYet, &stmt_kind(other), String::new());
                None
            }
        }
    }

    /// Statements that differ outside route handlers: returns, and a command's output.
    /// `None` when the statement isn't one of them.
    fn unit_stmt(&mut self, line: u32, s: &Stmt) -> Option<Option<Vec<S>>> {
        match (self.ctx.mode, s) {
            (Mode::Job, Stmt::Return(_, None)) => Some(Some(vec![S::ReturnUnit])),
            (Mode::Middleware, Stmt::Return(_, Some(Expr::VarCall(f, args))))
                if Some(f) == self.next_var.as_ref()
                    && args.len() == 1
                    && matches!(Expr::positional(args, 0), Some(Expr::Var(r)) if Some(r) == self.request_var.as_ref()) =>
            {
                Some(Some(vec![S::Next]))
            }
            // After `$next`, Laravel Rust's request is gone (`Next::run` takes it); PHP's is still
            // there. Reading it isn't translated yet.
            (Mode::Middleware, s)
                if self.response_var.is_some()
                    && self
                        .request_var
                        .as_ref()
                        .is_some_and(|r| mentions_var(s, r)) =>
            {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "the request after `$next`",
                    "The generator cannot translate reads of the request after `$next` returns."
                        .to_owned(),
                );
                Some(None)
            }
            // `$response = $next($request);`
            (
                Mode::Middleware,
                Stmt::Expr(
                    _,
                    Expr::Assign {
                        op: php::AssignOp::Assign,
                        target,
                        value,
                    },
                ),
            ) if matches!(&**target, Expr::Var(_))
                && matches!(&**value, Expr::VarCall(f, args)
                    if Some(f) == self.next_var.as_ref()
                        && args.len() == 1
                        && matches!(Expr::positional(args, 0), Some(Expr::Var(r)) if Some(r) == self.request_var.as_ref())) =>
            {
                let Expr::Var(name) = &**target else {
                    return Some(None);
                };
                if self.response_var.is_some() || self.vars.contains_key(name) {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "`$next` run twice, or into a variable already in use",
                        String::new(),
                    );
                    return Some(None);
                }
                self.response_var = Some(name.clone());
                self.vars.insert(name.clone(), Ty::Response);
                Some(Some(vec![S::NextInto {
                    var: name.clone(),
                    mutable: false,
                    kept: false,
                }]))
            }
            // `$response->headers->set(..)` / `->remove(..)`.
            (
                Mode::Middleware,
                Stmt::Expr(
                    _,
                    Expr::MethodCall {
                        object,
                        method,
                        args,
                        nullsafe: false,
                    },
                ),
            ) if matches!(&**object, Expr::Prop { object: o, name, nullsafe: false }
                    if name == "headers" && matches!(&**o, Expr::Var(v) if Some(v) == self.response_var.as_ref())) =>
            {
                let var = self.response_var.clone().unwrap_or_default();
                let header = match Expr::positional(args, 0) {
                    Some(Expr::Str(h))
                        if args.iter().all(|a| a.name.is_none())
                            && !h.is_empty()
                            && h.bytes().all(|b| {
                                b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
                            }) =>
                    {
                        h.to_ascii_lowercase()
                    }
                    _ => {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            "a response header with a computed or invalid name",
                            String::new(),
                        );
                        return Some(None);
                    }
                };
                match (method.as_str(), args.len()) {
                    ("remove", 1) => Some(Some(vec![S::RemoveHeader { var, name: header }])),
                    ("set", 2 | 3) => {
                        let replace = match Expr::positional(args, 2) {
                            None => true,
                            Some(e) => match bool_literal(e) {
                                Some(b) => b,
                                None => {
                                    self.gap(
                                        line,
                                        GapClass::NotYet,
                                        "$response->headers->set() with a computed `$replace`",
                                        String::new(),
                                    );
                                    return Some(None);
                                }
                            },
                        };
                        let value_expr = Expr::positional(args, 1)?;
                        let (value, ty) = self.expr(line, value_expr)?;
                        if ty != Ty::Str {
                            self.gap(
                                line,
                                GapClass::NotYet,
                                "a response header set to something other than text",
                                format!("{ty:?}"),
                            );
                            return Some(None);
                        }
                        Some(Some(vec![S::SetHeader {
                            var,
                            name: header,
                            value,
                            replace,
                        }]))
                    }
                    _ => {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            &format!("$response->headers->{method}()"),
                            String::new(),
                        );
                        Some(None)
                    }
                }
            }
            (Mode::Middleware, Stmt::Return(_, Some(Expr::Var(v))))
                if Some(v) == self.response_var.as_ref() =>
            {
                Some(Some(vec![S::ReturnNextResponse(v.clone())]))
            }
            (Mode::Middleware, Stmt::Return(..)) => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "middleware that answers with its own response",
                    "only `return $next($request);` is translated so far".to_owned(),
                );
                Some(None)
            }
            (Mode::Command, Stmt::Return(_, e)) => {
                // laravel-rust docs/console.md "Exit status": a command returns `u8`.
                let code = match e {
                    None => Some(0),
                    Some(Expr::Int(n)) if (0..=255).contains(n) => Some(*n as u8),
                    Some(Expr::ClassConst(_, c)) => match c.as_str() {
                        "SUCCESS" => Some(0),
                        "FAILURE" => Some(1),
                        "INVALID" => Some(2),
                        _ => None,
                    },
                    _ => None,
                };
                match code {
                    Some(0) => Some(Some(vec![S::ReturnUnit])),
                    Some(n) => Some(Some(vec![S::ReturnCode(n)])),
                    None => {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            "command exit code computed at run time",
                            String::new(),
                        );
                        Some(None)
                    }
                }
            }
            (Mode::Policy, Stmt::Return(_, Some(e))) => {
                let Some((v, ty)) = self.expr(line, e) else {
                    return Some(None);
                };
                if ty != Ty::Bool {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "policy return that isn't a boolean",
                        "PHP truthiness, or a Response::deny()".to_owned(),
                    );
                    return Some(None);
                }
                Some(Some(vec![S::ReturnValue(v)]))
            }
            (
                Mode::Command,
                Stmt::Expr(
                    _,
                    Expr::MethodCall {
                        object,
                        method,
                        args,
                        ..
                    },
                ),
            ) if php::is_this(object)
                && matches!(
                    method.as_str(),
                    "info" | "line" | "comment" | "error" | "warn"
                )
                && args.len() == 1 =>
            {
                let Some((v, ty)) = self.expr(line, &args[0].value) else {
                    return Some(None);
                };
                if !matches!(ty, Ty::Str | Ty::Int) {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "command output of a non-scalar",
                        String::new(),
                    );
                    return Some(None);
                }
                Some(Some(vec![S::ConsoleLine(match ty {
                    Ty::Int => E::ToText(Box::new(v)),
                    _ => v,
                })]))
            }
            _ => None,
        }
    }

    fn block(&mut self, body: &[Stmt]) -> Option<Vec<S>> {
        self.scope_seq += 1;
        self.scopes.push(self.scope_seq);
        let out = self.block_inner(body);
        self.scopes.pop();
        out
    }

    fn block_inner(&mut self, body: &[Stmt]) -> Option<Vec<S>> {
        let mut out = Vec::new();
        let mut ok = true;
        for (i, s) in body.iter().enumerate() {
            // The tenant's rest may run in a closure: no loop jump crosses it.
            let jump_ok = std::mem::replace(&mut self.jump_ok, false);
            let rest = self.tenant_rest(s, &body[i + 1..]);
            self.jump_ok = jump_ok;
            if let Some(r) = rest {
                match r {
                    Some(v) if ok => {
                        out.extend(v);
                        return Some(out);
                    }
                    _ => return None,
                }
            }
            // `$q = Model::query()->..;` used by one later chain: the chain in its place.
            if let Some(rest) = self.query_var_inline(s, &body[i + 1..]) {
                self.credit_stmt(s);
                let r = self.block_inner(&rest);
                return match r {
                    Some(v) if ok => {
                        out.extend(v);
                        Some(out)
                    }
                    _ => None,
                };
            }
            let before = self.counts.translated;
            match self.stmt(s) {
                Some(v) => {
                    self.credit_stmt(s);
                    if std::env::var_os("COGNATE_DEBUG_COUNTS").is_some() {
                        let mut n = 0;
                        php::visit_stmt(s, &mut |_| n += 1);
                        let got = self.counts.translated - before;
                        if got > n {
                            eprintln!(
                                "COGNATE-COUNT {}:{} credited {got} of {n}",
                                self.ctx.file,
                                s.line()
                            );
                        }
                    }
                    out.extend(v)
                }
                None => ok = false,
            }
        }
        ok.then_some(out)
    }

    /// `$m->load(..)` as a value (and `$m->fresh()->loadMissing(..)`: `fresh()` loads no
    /// relation, Laravel 13 `Model::fresh` with `with([])`, so nothing is loaded yet and it is
    /// `load(..)`): the model with those relations loaded (`E::Load`), as PHP serializes them.
    pub(super) fn load_value(
        &mut self,
        line: u32,
        object: &Expr,
        method: &str,
        args: &[php::Arg],
    ) -> Option<(E, Ty)> {
        let (o, ty) = self.expr(line, object)?;
        let (o, m) = match ty {
            Ty::Model(m) => (o, m),
            // `fresh()` of a row that is gone: PHP's `Error` on the call.
            Ty::OptModel(m) => (
                E::App(Box::new(app::AppE::Php {
                    op: "must_some",
                    args: vec![o, E::Str(method.to_owned())],
                })),
                m,
            ),
            _ => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "load() on a non-model",
                    String::new(),
                );
                return None;
            }
        };
        let mut wanted = Vec::new();
        for a in args {
            match &a.value {
                _ if !a.plain() => {
                    self.named_load(line);
                    return None;
                }
                Expr::Str(r) => wanted.push(r.clone()),
                Expr::Array(items)
                    if items
                        .iter()
                        .all(|i| i.key.is_none() && matches!(i.value, Expr::Str(_))) =>
                {
                    wanted.extend(
                        items
                            .iter()
                            .filter_map(|i| i.value.as_str().map(str::to_owned)),
                    )
                }
                _ => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "load() with constraints or computed names",
                        String::new(),
                    );
                    return None;
                }
            }
        }
        let rels = self.ctx.relations.get(&m).cloned().unwrap_or_default();
        // A nested path, or a relation its definition orders.
        if wanted.iter().any(|n| !rels.contains_key(n))
            && let Some(out) = self.load_paths(line, &o, &m, &wanted)
        {
            return out.map(|e| (e, Ty::Model(m)));
        }
        let mut fields = Vec::new();
        let mut paths = Vec::new();
        for n in wanted {
            let steps = match n.contains('.') {
                true if self.relation_path(&m, &n) => self.relation_steps(&m, &n),
                true => None,
                false => rels.get(&n).map(|f| vec![(m.clone(), f.clone())]),
            };
            match steps {
                Some(steps) => {
                    let path: Vec<&str> = steps.iter().map(|(_, f)| f.as_str()).collect();
                    fields.push(path.join("."));
                    paths.push(steps);
                }
                None => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "load() of a relation that wasn't generated",
                        format!("`{m}::{n}`"),
                    );
                    return None;
                }
            }
        }
        Some((
            E::Load {
                soft: self.soft_loads(&m, &fields),
                model: m.clone(),
                value: Box::new(o),
                relations: fields,
                paths,
            },
            Ty::Model(m),
        ))
    }

    fn reassigned(&self, _name: &str) -> bool {
        false
    }

    /// A value returned from a handler, as a response.
    fn response(&mut self, line: u32, e: &Expr) -> Option<E> {
        if let Some(out) = self.resource_response(line, e) {
            return out;
        }
        let shows = std::mem::replace(&mut self.shows_pages, !page::is_view(e));
        let out = self.response_rules(line, e);
        self.shows_pages = shows;
        out
    }

    fn response_rules(&mut self, line: u32, e: &Expr) -> Option<E> {
        self.unread_argument(line, e)?;
        if let Expr::Var(name) = e
            && let Some(Ty::Page(_)) = self.vars.get(name)
        {
            let (v, ty) = self.expr(line, e)?;
            return Some(E::JsonResponse {
                value: Box::new(self.json(v, &ty)),
                status: 200,
                content: false,
            });
        }
        match e {
            Expr::Call(name, args) if name == "response" => match args.len() {
                0 => {
                    self.gap(line, GapClass::NotYet, "response() factory", String::new());
                    None
                }
                _ => {
                    let (Some(body), status) =
                        (Expr::positional(args, 0), Expr::positional(args, 1))
                    else {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            "response() with named arguments",
                            String::new(),
                        );
                        return None;
                    };
                    let status = self.status(line, status)?;
                    let (v, ty) = self.expr(line, body)?;
                    if ty == Ty::Response {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            "response() of a response",
                            String::new(),
                        );
                        return None;
                    }
                    self.content(line, body, v, ty, Some(status))
                }
            },
            Expr::MethodCall {
                object,
                method,
                args,
                ..
            } if matches!(&**object, Expr::Call(n, a) if n == "response" && a.is_empty()) => {
                match method.as_str() {
                    "json" => {
                        let (Some(body), status) =
                            (Expr::positional(args, 0), Expr::positional(args, 1))
                        else {
                            self.gap(
                                line,
                                GapClass::NotYet,
                                "response()->json() without a body",
                                String::new(),
                            );
                            return None;
                        };
                        if args.len() > 2 {
                            self.gap(
                                line,
                                GapClass::NotYet,
                                "response()->json() with headers or options",
                                String::new(),
                            );
                            return None;
                        }
                        let status = self.status(line, status)?;
                        let (v, ty) = self.expr(line, body)?;
                        Some(E::JsonResponse {
                            value: Box::new(self.json(v, &ty)),
                            status,
                            content: false,
                        })
                    }
                    "noContent" if args.is_empty() => Some(E::NoContent),
                    other => {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            &format!("response()->{other}()"),
                            String::new(),
                        );
                        None
                    }
                }
            }
            e if redirect::is_redirect(e) => self.redirect_response(line, e),
            Expr::Call(name, args) if name == "view" => self.view(line, args),
            Expr::Call(name, _) if name == "abort" => {
                self.gap(line, GapClass::NotYet, "abort() as a value", String::new());
                None
            }
            other => {
                let (v, ty) = self.expr(line, other)?;
                if ty == Ty::Response {
                    return Some(v);
                }
                self.content(line, other, v, ty, None)
            }
        }
    }

    /// What Laravel answers with a value that isn't a response: one a route returns
    /// (`Router::toResponse`, `given` is `None`) or `response($e, $status)`'s. Both write an array
    /// or a model as JSON and any other value as text/html, null as no text. The router gives a
    /// model the request created its 201.
    fn content(&mut self, line: u32, e: &Expr, v: E, ty: Ty, given: Option<u16>) -> Option<E> {
        // The router answers a group of lines as JSON, a line as text.
        let (v, ty) = match any_line(&v) {
            Some(line) => (line.clone(), Ty::Json),
            None => (v, ty),
        };
        // json_encode() returns string|false even though the island carries it as a mixed value.
        let text = |op, v| E::App(Box::new(AppE::Php { op, args: vec![v] }));
        let value = match &ty {
            Ty::Str => v,
            Ty::Null => E::Str(String::new()),
            Ty::Int => E::ToText(Box::new(v)),
            Ty::Float => text("float_text", v),
            Ty::Opt(t) if **t == Ty::Float => text("opt_float_text", v),
            Ty::Opt(t) if **t == Ty::Int => text("opt_int_text_or_empty", v),
            Ty::Opt(t) if **t == Ty::Str => text("opt_text_or_empty", v),
            Ty::Bool => text("json_text", self.to_json(v, &ty)),
            Ty::Opt(t) if **t == Ty::Bool => text("json_text", self.to_json(v, &ty)),
            Ty::Json if matches!(e, Expr::Call(f, _) if f == "json_encode") => text("json_text", v),
            _ => {
                let status = match (given, &ty) {
                    (Some(status), _) => status,
                    (None, Ty::Model(_) | Ty::OptModel(_)) => self.model_status(line, &v)?,
                    (None, _) => 200,
                };
                let value = self.json(v, &ty);
                let content = matches!(ty, Ty::Json | Ty::Opt(_) | Ty::OptModel(_))
                    && !matches!(value, E::JsonObject(_) | E::JsonArray(_));
                return Some(E::JsonResponse {
                    value: Box::new(value),
                    status,
                    content,
                });
            }
        };
        Some(E::Text {
            value: Box::new(value),
            status: given.unwrap_or(200),
        })
    }

    /// `view('name', [...])`: the converted view, with the relations it reads loaded first
    /// (Laravel Rust panics on a relation that isn't loaded; Blade loads it lazily).
    fn view(&mut self, line: u32, args: &[php::Arg]) -> Option<E> {
        let Some(Expr::Str(name)) = Expr::positional(args, 0) else {
            return self.computed_view(line, args);
        };
        if args.len() > 2 {
            self.gap(
                line,
                GapClass::NotYet,
                "view() with merge data",
                String::new(),
            );
            return None;
        }
        let Some(views) = self.ctx.views else {
            self.gap(
                line,
                GapClass::NotYet,
                "Blade view",
                "no app directory to read views from".to_owned(),
            );
            return None;
        };
        let entry = match views.load(name) {
            Ok(e) => e,
            Err(mut g) => {
                g.location = Some(format!("{}:{line}", self.ctx.file));
                self.gaps.push(g);
                return None;
            }
        };
        let mut data = Vec::new();
        let mut data_tys: Vec<Ty> = Vec::new();
        // Each value's name, whether it is a paginator, and one without a total.
        let mut passed: Vec<(String, bool, bool)> = Vec::new();
        let mut times = std::collections::BTreeSet::new();
        let given = view_data(args).map(|data| self.view_cases(data));
        let mut ok = entry.gaps.is_empty();
        self.gaps.extend(entry.gaps.iter().cloned());
        match given.as_ref() {
            None => {}
            Some(Expr::Array(items))
                if items
                    .iter()
                    .all(|i| matches!(i.key, Some(Expr::Str(_))) && !i.spread) =>
            {
                for i in items {
                    let Some(Expr::Str(k)) = &i.key else {
                        return None;
                    };
                    let Some((v, ty)) = self.expr(line, &i.value) else {
                        ok = false;
                        continue;
                    };
                    data_tys.push(ty.clone());
                    let uncounted = matches!(&i.value, Expr::Var(v) if self.uncounted.contains(v));
                    passed.push((k.clone(), matches!(ty, Ty::Page(_)), uncounted));
                    if ty == Ty::Time || matches!(&ty, Ty::Opt(t) if **t == Ty::Time) {
                        times.insert(format!("${k}"));
                    }
                    ok &= self.view_loops(line, k, &i.value, &ty, &entry.loops);
                    let deep = match self.view_paths(
                        line,
                        k,
                        (&i.value, &v),
                        &ty,
                        &entry.paths,
                        &entry.source,
                    ) {
                        Some(d) => d,
                        None => {
                            ok = false;
                            Vec::new()
                        }
                    };
                    // The relations the view reads on this value.
                    let v = match &ty {
                        Ty::Model(m) => {
                            let rels = self.ctx.relations.get(m).cloned().unwrap_or_default();
                            let fields = self.ctx.fields.get(m).cloned().unwrap_or_default();
                            let mut load = Vec::new();
                            let called = entry.calls.iter().any(|(_, c, _)| c.var == *k);
                            self.held_shown(&v, &entry.props, called);
                            // A time column without a date cast the view shows.
                            if self.view_uncast_times(line, m, k, &entry.reads) {
                                ok = false;
                            }
                            let loaded = self.loaded_of(&i.value).unwrap_or_default();
                            for (var, prop) in &entry.reads {
                                if var != k
                                    || fields.iter().any(|(f, _, _)| *f == names::ident(prop))
                                    || self.counts_on(&i.value, prop)
                                    || loaded.contains(prop)
                                    // `deep` loads every relation the view reads, one whose
                                    // definition orders it too.
                                    || !deep.is_empty() && self.relation_reach(m, prop)
                                {
                                    continue;
                                }
                                match rels.get(prop) {
                                    Some(f) => {
                                        if !load.contains(f) && !loaded.contains(prop) {
                                            load.push(f.clone());
                                        }
                                    }
                                    None => {
                                        self.gap(
                                            line,
                                            GapClass::NotYet,
                                            "view reads a model attribute that isn't a field or a generated relation",
                                            format!("`${k}->{prop}` in {}", entry.source),
                                        );
                                        ok = false;
                                    }
                                }
                            }
                            let loads = !deep.is_empty() || !load.is_empty();
                            let v = if !deep.is_empty() {
                                self.view_load(line, v, false, deep)?
                            } else if load.is_empty() {
                                v
                            } else {
                                E::Load {
                                    soft: self.soft_loads(m, &load),
                                    model: m.clone(),
                                    value: Box::new(v),
                                    paths: load
                                        .iter()
                                        .map(|f| vec![(m.clone(), f.clone())])
                                        .collect(),
                                    relations: load,
                                }
                            };
                            let loads = loads || self.view_calls_load(k, m, &entry.calls, &loaded);
                            self.view_writes(k, m, &v, loads, &entry.written);
                            v
                        }
                        Ty::Page(_) => {
                            let (state, rows, model) = self.page_view(&v)?;
                            let loaded = if deep.is_empty() {
                                rows.clone()
                            } else {
                                self.view_load(line, rows.clone(), true, deep)?
                            };
                            let items = self.json(loaded, &Ty::Models(model));
                            page::view_value(state, items, rows)
                        }
                        Ty::Models(_) if !deep.is_empty() => {
                            let v = self.view_load(line, v, true, deep)?;
                            self.json(v, &ty)
                        }
                        _ => self.json(v, &ty),
                    };
                    data.push((k.clone(), v));
                }
            }
            Some(_) => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "view() data that isn't an array literal",
                    String::new(),
                );
                return None;
            }
        }
        if entry.uses_user {
            match self.view_user(line, &entry.reads) {
                Some((v, ty)) => {
                    data.push((crate::blade::VIEW_USER.to_owned(), v));
                    data_tys.push(ty);
                }
                None => ok = false,
            }
        }
        ok &= self.view_pages(line, &entry, &passed);
        ok &= self.view_untraced(line, &data_tys, &entry.untraced);
        ok &= self.view_reads_cases(line, &entry.cases, given.as_ref());
        ok &= self.view_asks(line, &entry.asks, given.as_ref(), &mut data);
        if !self.view_reads_left_out(line, &data_tys, &entry.props) {
            ok = false;
        }
        if !self.view_compares_dates(line, &data_tys, &times, &entry.compares) {
            ok = false;
        }
        if entry.uses_locale {
            // The view's `php_trans()` and `php_locale()` read the locale from its data.
            self.uses_locale = true;
            data.push((VIEW_LOCALE.to_owned(), E::Locale));
        }
        // The model methods the view calls (generators v0.12).
        let calls = if entry.calls.is_empty() {
            Vec::new()
        } else {
            match self.view_calls(line, &entry.calls, given.as_ref()) {
                Some(c) => c,
                None => {
                    ok = false;
                    Vec::new()
                }
            }
        };
        ok.then(|| E::View {
            name: name.clone(),
            data,
            calls,
            vite: entry.uses_vite || entry.raises,
        })
    }

    /// Whether the models of the variable `value` hold `withCount()`'s `key`.
    fn counts_on(&self, value: &Expr, key: &str) -> bool {
        matches!(value, Expr::Var(v) if self.row_counts.get(v).is_some_and(|c| c.contains(key)))
    }

    /// Whether the handler passes a paginator where the view reads one, and nowhere else.
    fn view_pages(
        &mut self,
        line: u32,
        entry: &crate::view_files::ViewEntry,
        given: &[(String, bool, bool)],
    ) -> bool {
        let mut wrong = Vec::new();
        for v in &entry.pages {
            match given.iter().find(|(k, ..)| k == v) {
                Some((_, true, uncounted)) => {
                    if *uncounted && entry.counted_pages.contains(v) {
                        wrong.push(("the total of a simplePaginate() in a view", v));
                    }
                }
                _ => wrong.push(("a paginator's method on another value in a view", v)),
            }
        }
        for (v, page, _) in given {
            if *page && !entry.pages.contains(v) {
                wrong.push(("a paginator used as a value in a view", v));
            }
        }
        for (construct, v) in &wrong {
            self.gap(
                line,
                GapClass::NotYet,
                construct,
                format!("`${v}` in {}", entry.source),
            );
        }
        wrong.is_empty()
    }

    /// Whether no loop of a view goes over a model in the data `key`: PHP goes over the public
    /// properties of the object.
    fn view_loops(
        &mut self,
        line: u32,
        key: &str,
        value: &Expr,
        ty: &Ty,
        loops: &std::collections::BTreeSet<crate::view_origin::GivenLoop>,
    ) -> bool {
        let wrong: Vec<String> = loops
            .iter()
            .filter(|l| l.var == key && self.is_model_at(value, ty, &l.steps))
            .map(|l| format!("{}, of `${key}`", l.place))
            .collect();
        for l in &wrong {
            self.gap(
                line,
                GapClass::NotYet,
                "@foreach over a model",
                format!("{l}: PHP goes over the public properties of the object"),
            );
        }
        wrong.is_empty()
    }

    /// Whether what `steps` read of `value` is one model.
    fn is_model_at(&self, value: &Expr, ty: &Ty, steps: &[crate::view_origin::Step]) -> bool {
        use crate::ir::RelationKind::{BelongsTo, HasOne, MorphOne, MorphTo};
        use crate::view_origin::Step;
        let (model, mut lists) = match (ty, value) {
            (Ty::Opt(ty), _) => return self.is_model_at(value, ty, steps),
            (Ty::Model(m) | Ty::OptModel(m), _) => (m, 0),
            (Ty::Models(m) | Ty::KeyedModels(m) | Ty::Page(m), _) => (m, 1),
            (Ty::Groups(m), _) => (m, 2),
            // An array the handler writes, by the variables in it.
            (Ty::Json, Expr::Array(items)) => {
                let Some((first, rest)) = steps.split_first() else {
                    return false;
                };
                return items.iter().any(|i| {
                    let read = match (first, &i.key) {
                        (Step::Key(k), Some(Expr::Str(key))) => k == key,
                        (Step::Key(_) | Step::Item, _) => true,
                        (Step::Property(_), _) => false,
                    };
                    read && match &i.value {
                        Expr::Var(v) => self
                            .vars
                            .get(v)
                            .is_some_and(|ty| self.is_model_at(&i.value, ty, rest)),
                        value => self.is_model_at(value, &Ty::Json, rest),
                    }
                });
            }
            _ => return false,
        };
        let mut model = model.clone();
        for step in steps {
            match step {
                Step::Item | Step::Key(_) if lists > 0 => lists -= 1,
                // An item of a model: the loop that reads it is one over a model itself.
                Step::Item => return false,
                Step::Property(name) | Step::Key(name) if lists == 0 => {
                    let relation = self
                        .ctx
                        .app
                        .and_then(|app| app.model(&model))
                        .and_then(|m| m.relations.iter().find(|r| r.php_name == *name));
                    let Some(r) = relation else {
                        return false;
                    };
                    lists = u8::from(!matches!(r.kind, BelongsTo | HasOne | MorphOne | MorphTo));
                    model = r.target.clone();
                }
                Step::Property(_) | Step::Key(_) => return false,
            }
        }
        lists == 0
    }

    /// The relation paths a view reads on the data `key` that the handler didn't load, for
    /// [`view_load`]: PHP loads each where the view reads it. Empty when all are loaded, and for
    /// a model whose first level is all there is (`view()` loads that itself). `None` with a gap:
    /// the view reads what the generated model has no field or relation for, or a relation that
    /// can't be loaded ahead.
    fn view_paths(
        &mut self,
        line: u32,
        key: &str,
        (value, made): (&Expr, &E),
        ty: &Ty,
        paths: &std::collections::BTreeSet<(String, String)>,
        source: &str,
    ) -> Option<Vec<Vec<(String, String)>>> {
        let (root, one) = match ty {
            Ty::Model(m) | Ty::OptModel(m) => (m, true),
            Ty::Models(m) | Ty::Page(m) => (m, false),
            _ => return Some(Vec::new()),
        };
        let Some(app) = self.ctx.app else {
            return Some(Vec::new());
        };
        let mut wanted = std::collections::BTreeSet::new();
        let mut wrong = Vec::new();
        for (_, path) in paths.iter().filter(|(v, _)| v == key) {
            let mut cur = root.clone();
            let mut done: Vec<&str> = Vec::new();
            for seg in path.split('.') {
                let Some(m) = app.model(&cur) else {
                    break;
                };
                if let Some(r) = m.relations.iter().find(|r| r.php_name == seg) {
                    done.push(seg);
                    cur = r.target.clone();
                    continue;
                }
                let known = self
                    .ctx
                    .fields
                    .get(&cur)
                    .is_some_and(|f| f.iter().any(|(f, _, _)| *f == names::ident(seg)))
                    || done.is_empty() && self.counts_on(value, seg);
                // `view()` answers for a model's own first level.
                if !known && !(one && done.is_empty()) {
                    wrong.push((
                        "view reads a model attribute that isn't a field or a generated relation",
                        format!("`${key}`: `{path}` in {source}"),
                    ));
                }
                break;
            }
            if done.is_empty() {
                continue;
            }
            let done = done.join(".");
            if self.relation_reach(root, &done) || (one && !done.contains('.')) {
                wanted.insert(done);
            } else {
                wrong.push((
                    "view reads a relation that can't be loaded ahead of it",
                    format!("`${key}`: `{done}` in {source}"),
                ));
            }
        }
        if let Some(loaded) = self.loaded_of(value) {
            wanted.retain(|p| !loaded.contains(p));
        }
        if let Some(at) = self.ctx.views.and_then(|v| v.strict()) {
            // PHP throws on a lazy load of a row that came with others.
            for p in wanted.iter().filter(|p| !one || p.contains('.')) {
                if !self.php_loads(value, p) {
                    wrong.push((
                        "view reads a relation that isn't loaded in an app that forbids lazy loading",
                        format!("`${key}`: `{p}` in {source}; {at}"),
                    ));
                }
            }
        }
        if app.driver == Some(crate::ir::Driver::MySql) {
            // PHP asks for each of these where the view reads it. The generated app loads them
            // for all rows at once, as `with()` does, and that matches a text key exactly.
            let loaded = self
                .loaded_of(value)
                .or_else(|| app::eager_paths(made))
                .unwrap_or_default();
            let mut text = std::collections::BTreeSet::new();
            for p in &wanted {
                for (end, _) in p.match_indices('.').chain([(p.len(), "")]) {
                    let path = &p[..end];
                    if loaded.contains(path) || self.php_loads(value, path) {
                        continue;
                    }
                    let joined = self
                        .relation_steps(root, path)
                        .and_then(|steps| steps.last().cloned())
                        .and_then(|(model, field)| {
                            let m = app.model(&model)?;
                            let r = m.relations.iter().find(|r| r.field == field)?;
                            Some(crate::mysql::integer_keys(m, r, &app.models))
                        });
                    if joined != Some(true) {
                        text.insert(path.to_owned());
                    }
                }
            }
            for path in text {
                wrong.push((
                    "view reads an unloaded MySQL relation without integer keys",
                    format!("`${key}`: `{path}` in {source}"),
                ));
            }
        }
        let mut linked = false;
        for p in &wanted {
            let steps = self.relation_steps(root, p).unwrap_or_default();
            for (model, field) in &steps {
                let Some(r) = app
                    .model(model)
                    .and_then(|m| m.relations.iter().find(|r| &r.field == field))
                else {
                    continue;
                };
                linked |= r.kind == crate::ir::RelationKind::BelongsToMany
                    || !r.order.is_empty()
                    || app.model(&r.target).is_some_and(|m| m.soft);
            }
        }
        if wrong.is_empty() && *ty == Ty::OptModel(root.clone()) && !wanted.is_empty() {
            wrong.push((
                "view reads a relation of a model that may be null",
                format!("`${key}` in {source}"),
            ));
        }
        if !wrong.is_empty() {
            for (construct, evidence) in wrong {
                self.gap(line, GapClass::NotYet, construct, evidence);
            }
            return None;
        }
        if one && !linked && wanted.iter().all(|p| !p.contains('.')) {
            return Some(Vec::new());
        }
        let longest = wanted
            .iter()
            .filter(|p| !wanted.iter().any(|q| q.starts_with(&format!("{p}."))));
        longest.map(|p| self.relation_steps(root, p)).collect()
    }

    /// `value` with the relations of `paths` loaded on it for a view, each in the order its
    /// definition gives.
    fn view_load(
        &mut self,
        line: u32,
        value: E,
        many: bool,
        paths: Vec<Vec<(String, String)>>,
    ) -> Option<E> {
        let clauses = self.relation_orders(line, &paths)?;
        Some(E::App(Box::new(app::AppE::ViewLoad {
            value: Box::new(value),
            many,
            paths,
            clauses,
        })))
    }

    /// Whether the handler's `$model->load(..)` loaded `path` on the variable `value`, in a block
    /// that is still open.
    fn php_loads(&self, value: &Expr, path: &str) -> bool {
        let Expr::Var(var) = value else {
            return false;
        };
        self.php_loaded.iter().any(|(v, scope, p)| {
            v == var
                && (*scope == 0 || self.scopes.contains(scope))
                && (p == path || p.starts_with(&format!("{path}.")))
        })
    }

    /// The view writes the model it has under `key`, or one of its relations, as JSON: what PHP's
    /// JSON of `value` shows and the generated model doesn't, or the other way round, is a gap. A
    /// view that writes only columns of it writes what the model holds.
    fn view_writes(
        &self,
        key: &str,
        model: &str,
        value: &E,
        loads: bool,
        written: &std::collections::BTreeSet<(String, String)>,
    ) {
        let whole = |path: &str| {
            let Some(app) = self.ctx.app else {
                return true;
            };
            let mut cur = model.to_owned();
            path.split('.').filter(|s| !s.is_empty()).all(|segment| {
                let relation = app
                    .model(&cur)
                    .and_then(|m| m.relations.iter().find(|r| r.php_name == segment));
                if let Some(r) = relation {
                    cur = r.target.clone();
                }
                relation.is_some()
            })
        };
        if !written
            .iter()
            .any(|(var, path)| var.is_empty() || var == key && whole(path))
        {
            return;
        }
        let ty = Ty::Model(model.to_owned());
        let pivots = self.pivots_shown(value, &ty).is_some();
        // Only for its gaps: the view has the model itself.
        self.json_value(value.clone(), &ty);
        let mut extras = self.json_extras.borrow_mut();
        if pivots {
            extras.push((
                "a view writes a model with a loaded pivot as JSON",
                format!("`${key}`"),
            ));
        }
        if loads {
            extras.push((
                "a view writes a model as JSON and reads a relation the handler doesn't load",
                format!("`${key}`: PHP loads it where the view reads it"),
            ));
        }
    }

    /// A relation read on a value whose origin the view doesn't show (a component's own
    /// variable, say): nothing tells whether it is loaded, so it is a gap (`false`). So is a column
    /// kept out of the model's JSON, which the view's data doesn't have.
    fn view_untraced(
        &mut self,
        line: u32,
        tys: &[Ty],
        untraced: &std::collections::BTreeSet<String>,
    ) -> bool {
        let Some(app) = self.ctx.app else {
            return true;
        };
        let mut found = std::collections::BTreeSet::new();
        let mut hidden = std::collections::BTreeSet::new();
        for m in view_models(app, tys) {
            for f in m.fields.iter().filter(|f| f.hidden) {
                let column = f.column.as_deref().unwrap_or(&f.name);
                if untraced.contains(column) {
                    hidden.insert(format!("`{}::{column}`", m.name));
                }
            }
            for r in m
                .relations
                .iter()
                .filter(|r| untraced.contains(&r.php_name))
            {
                found.insert(format!("`{}::{}`", m.name, r.php_name));
            }
        }
        for f in &found {
            self.gap(
                line,
                GapClass::NotYet,
                "view reads a relation on a value a component or the view itself sets",
                f.clone(),
            );
        }
        for f in &hidden {
            self.gap(
                line,
                GapClass::NotYet,
                "view reads a hidden column on a value a component or the view itself sets",
                f.clone(),
            );
        }
        found.is_empty() && hidden.is_empty()
    }

    /// `view()`'s data with an enum's `cases()` as what a view reads of them.
    fn view_cases(&self, mut data: Expr) -> Expr {
        if let Expr::Array(items) = &mut data
            && let Some(views) = self.ctx.views
        {
            for item in items {
                if let Expr::StaticCall {
                    class,
                    method,
                    args,
                } = &item.value
                    && method == "cases"
                    && args.is_empty()
                    && let Some(cases) = views.enum_cases(class)
                {
                    item.value = cases.list();
                }
            }
        }
        data
    }

    /// The view reads a method of a loop variable: the loop runs over an enum's cases, each of
    /// which has its answer. Anything else is a gap (`false`).
    fn view_reads_cases(
        &mut self,
        line: u32,
        cases: &std::collections::BTreeSet<(String, String)>,
        given: Option<&Expr>,
    ) -> bool {
        let mut ok = true;
        for (var, what) in cases {
            let known = match given {
                Some(Expr::Array(items)) => items.iter().any(|i| {
                    matches!(&i.key, Some(Expr::Str(k)) if k == var)
                        && matches!(&i.value, Expr::Array(cases) if !cases.is_empty()
                            && cases.iter().all(|c| case_has(&c.value, what)))
                }),
                _ => false,
            };
            if !known {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "method call on a loop variable in a view",
                    format!("`->{what}` on an item of `${var}`"),
                );
                ok = false;
            }
        }
        ok
    }

    /// What a view leaves to its handler (`request('search')`), as its data; `false` with gaps when
    /// the handler can't compute it either.
    fn view_asks(
        &mut self,
        line: u32,
        asks: &std::collections::BTreeMap<String, crate::blade::AskedExpr>,
        given: Option<&Expr>,
        data: &mut Vec<(String, E)>,
    ) -> bool {
        let mut ok = true;
        for (key, asked) in asks {
            let value = asked.about().map(|var| match given {
                Some(Expr::Array(items)) => items
                    .iter()
                    .find(|i| matches!(&i.key, Some(Expr::Str(k)) if k == var))
                    .map(|i| &i.value)
                    .filter(|v| matches!(v, Expr::Var(_))),
                _ => None,
            });
            let e = match value {
                None => asked.0.clone(),
                Some(Some(value)) => asked.with(value),
                Some(None) => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "@can about a value that isn't one of the handler's variables",
                        format!("`{key}`"),
                    );
                    ok = false;
                    continue;
                }
            };
            match self.expr(line, &e) {
                Some((v, ty)) => data.push((format!("cognate::{key}"), self.json(v, &ty))),
                None => ok = false,
            }
        }
        ok
    }

    /// The logged-in user a view reads (`@auth`, `auth()->user()->name`), as its data.
    fn view_user(
        &mut self,
        line: u32,
        reads: &std::collections::BTreeSet<(String, String)>,
    ) -> Option<(E, Ty)> {
        let call = |object: Expr| Expr::MethodCall {
            object: Box::new(object),
            method: "user".to_owned(),
            args: Vec::new(),
            nullsafe: false,
        };
        let user = call(Expr::Call("auth".to_owned(), Vec::new()));
        let (mut v, ty) = self.expr(line, &user)?;
        if let E::App(app) = &mut v
            && let AppE::Login(login::LoginE::User { asks, .. }) = &mut **app
        {
            *asks = false;
        }
        let model = match &ty {
            Ty::Model(m) | Ty::OptModel(m) => Some(m),
            Ty::Opt(t) => match &**t {
                Ty::Model(m) => Some(m),
                _ => None,
            },
            _ => None,
        };
        let fields = model
            .and_then(|m| self.ctx.fields.get(m).cloned())
            .unwrap_or_default();
        let whole = (
            crate::blade::VIEW_USER.to_owned(),
            crate::blade::WHOLE_USER.to_owned(),
        );
        for (var, prop) in reads.iter().filter(|r| **r != whole) {
            if var == crate::blade::VIEW_USER
                && !fields.iter().any(|(f, _, _)| *f == names::ident(prop))
            {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "view reads something of the logged-in user that isn't a column",
                    format!("`auth()->user()->{prop}`"),
                );
                return None;
            }
        }
        let at = self.json_extras.borrow().len();
        let json = self.json(v, &ty);
        if !reads.contains(&whole) {
            self.only_columns_read(at);
        }
        Some((json, ty))
    }

    /// The view reads a property (`->name`, `['name']`, anywhere in it) named like a column that
    /// a model of its data leaves out, or one those models' relations reach: nothing holds the
    /// column's value, so the page could show it empty where PHP shows it. Each such column is
    /// a gap (`false`).
    fn view_reads_left_out(
        &mut self,
        line: u32,
        tys: &[Ty],
        props: &std::collections::BTreeSet<String>,
    ) -> bool {
        let Some(app) = self.ctx.app else {
            return true;
        };
        let mut found = std::collections::BTreeSet::new();
        for m in view_models(app, tys) {
            for (column, why) in &m.left_out {
                if props.contains(column) {
                    found.insert(format!("`{}.{column}` ({why})", m.table));
                }
            }
        }
        for f in &found {
            self.gap(
                line,
                GapClass::NotYet,
                "view reads a column a model of its data leaves out",
                format!("{f}: the view reads a property of that name"),
            );
        }
        found.is_empty()
    }

    /// The view compares (`<`, `<=`, `>`, `>=`) a date with something else than a date of the same
    /// kind or null. PHP compares a Carbon object, by instant with another one and as its text with
    /// a string; the view's data has the date's JSON text, which only orders dates of one kind. A
    /// side is a date by its name: a property named like a date column of a model the data reaches,
    /// or a variable the handler gives a time. Each such comparison is a gap (`false`).
    fn view_compares_dates(
        &mut self,
        line: u32,
        tys: &[Ty],
        times: &std::collections::BTreeSet<String>,
        compares: &std::collections::BTreeSet<crate::blade::Compared>,
    ) -> bool {
        use crate::ir::FieldType;
        if compares.is_empty() {
            return true;
        }
        let Some(app) = self.ctx.app else {
            return true;
        };
        // What a name can be: a date's kind, `None` for anything else, and whether the kind's
        // text orders as the date does (a cast's own format needn't).
        let models = view_models(app, tys);
        let kinds = |name: &String| -> Vec<Option<(String, bool)>> {
            if times.contains(name) {
                return vec![Some(("time".to_owned(), true))];
            }
            let mut kinds: Vec<_> = models
                .iter()
                .flat_map(|m| m.fields.iter())
                .filter(|f| f.column.as_deref().unwrap_or(&f.name) == name)
                .map(|f| {
                    let date = matches!(
                        f.ty,
                        FieldType::Timestamp | FieldType::DateTime | FieldType::Date
                    ) && f.uncast_time.is_none();
                    let format = f.cast.as_deref().filter(|c| c.contains(':'));
                    date.then(|| {
                        (
                            format!("{:?} {}", f.ty, format.unwrap_or("")),
                            format.is_none(),
                        )
                    })
                })
                .collect();
            if kinds.is_empty() {
                kinds.push(None);
            }
            kinds
        };
        let mut found = std::collections::BTreeSet::new();
        for (l, r) in compares {
            if l.is_empty() || r.is_empty() {
                // Next to null, a date is what its text is: true.
                continue;
            }
            let sides: Vec<_> = l.iter().chain(r).flat_map(kinds).collect();
            let date = sides.iter().any(Option::is_some);
            let alike = sides.iter().all(|k| *k == sides[0])
                && sides[0].as_ref().is_some_and(|(_, ordered)| *ordered);
            if date && !alike {
                let names = |side: &std::collections::BTreeSet<String>| {
                    side.iter()
                        .map(|n| {
                            if n == "?" {
                                "another value".to_owned()
                            } else {
                                format!("`{n}`")
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(" or ")
                };
                found.insert(format!("{} with {}", names(l), names(r)));
            }
        }
        for f in &found {
            self.gap(
                line,
                GapClass::NotYet,
                "view compares a date with a value that isn't a date of its kind",
                f.clone(),
            );
        }
        found.is_empty()
    }

    /// `view($name, [..])` with a name computed at run time (v0.11). The candidates are the
    /// app's views (its `resources/views` and its own namespaces, `view_ns.rs`) whose names the
    /// expression's literal start and end allow (`$style->kind.'::page'` allows `*::page`, through
    /// the one `return` of the app's method that builds it); each is converted, and the data is
    /// translated once for all of them (their relation reads loaded, as each view needs).
    fn computed_view(&mut self, line: u32, args: &[php::Arg]) -> Option<E> {
        let gap = |t: &mut Self, construct: &str, why: String| {
            t.gap(line, GapClass::NotYet, construct, why);
        };
        let Some(name_expr) = Expr::positional(args, 0) else {
            gap(self, "view() without a name", String::new());
            return None;
        };
        if args.len() > 2 || args.iter().any(|a| a.name.is_some() || a.spread) {
            gap(
                self,
                "view() with merge data or named arguments",
                String::new(),
            );
            return None;
        }
        let Some(views) = self.ctx.views else {
            gap(
                self,
                "Blade view",
                "no app directory to read views from".to_owned(),
            );
            return None;
        };
        let (name, nt) = self.expr(line, name_expr)?;
        if nt != Ty::Str {
            gap(
                self,
                "view() with a computed name that isn't text",
                format!("{nt:?}"),
            );
            return None;
        }
        // The name's values, when the code shows a finite set (generators v0.12): exactly those
        // views. A value the app has no view for falls to PHP's "not found" error, unless its
        // namespace is a package's (then it isn't translated).
        let app_names = views.names();
        let namespaces = views.namespace_names();
        let mut untranslated = Vec::new();
        let why: Option<String>;
        let candidates: Vec<String> = match self.text_values(name_expr) {
            Some((values, evidence)) => {
                why = Some(format!(
                    "view names: {}; {}",
                    values.join(", "),
                    evidence.join("; ")
                ));
                for v in &values {
                    if !app_names.contains(v)
                        && v.split_once("::")
                            .is_some_and(|(ns, _)| !namespaces.iter().any(|n| n == ns))
                        && !untranslated.contains(v)
                    {
                        untranslated.push(v.clone());
                    }
                }
                values
                    .into_iter()
                    .filter(|v| app_names.contains(v))
                    .collect()
            }
            None => {
                let (prefix, suffix) = self.text_shape(name_expr, 0);
                let candidates: Vec<String> = app_names
                    .into_iter()
                    .filter(|n| {
                        n.len() >= prefix.len() + suffix.len()
                            && n.starts_with(&prefix)
                            && n.ends_with(&suffix)
                    })
                    .collect();
                if candidates.is_empty() {
                    gap(
                        self,
                        "view() with a computed name no view of the app matches",
                        format!("`{prefix}*{suffix}`"),
                    );
                    return None;
                }
                why = Some(format!(
                    "view names: the app's views the name's literal start and end allow (`{prefix}*{suffix}`)"
                ));
                candidates
            }
        };
        let mut converted = Vec::new();
        let mut entries = Vec::new();
        let mut reads = std::collections::BTreeSet::new();
        let mut props = std::collections::BTreeSet::new();
        let mut compares = std::collections::BTreeSet::new();
        let mut uses_locale = false;
        let mut uses_user = false;
        let mut paths = std::collections::BTreeSet::new();
        let mut untraced = std::collections::BTreeSet::new();
        let mut loops = std::collections::BTreeSet::new();
        let mut written = std::collections::BTreeSet::new();
        let mut asks = std::collections::BTreeMap::new();
        let mut cases = std::collections::BTreeSet::new();
        for c in &candidates {
            match views.load(c) {
                Ok(mut entry) if !entry.pages.is_empty() => {
                    entry.gaps.push(Gap {
                        class: GapClass::NotYet,
                        construct: "a paginator in a view with a computed name".to_owned(),
                        location: Some(entry.source),
                        evidence: format!("`{c}`"),
                        bridge: None,
                    });
                    for g in entry.gaps {
                        if !self.runtime_gaps.contains(&g) {
                            self.runtime_gaps.push(g);
                        }
                    }
                    untranslated.push(c.clone());
                }
                Ok(entry) if entry.gaps.is_empty() => {
                    reads.extend(entry.reads.iter().cloned());
                    props.extend(entry.props.iter().cloned());
                    compares.extend(entry.compares.iter().cloned());
                    uses_locale |= entry.uses_locale;
                    uses_user |= entry.uses_user;
                    paths.extend(entry.paths);
                    untraced.extend(entry.untraced);
                    loops.extend(entry.loops);
                    written.extend(entry.written);
                    asks.extend(entry.asks);
                    cases.extend(entry.cases);
                    converted.push(c.clone());
                    entries.push((c.clone(), entry.calls, entry.uses_vite || entry.raises));
                }
                Ok(entry) => {
                    // A path of the body that answers 501 at run time, with its gaps.
                    for g in entry.gaps {
                        if !self.runtime_gaps.contains(&g) {
                            self.runtime_gaps.push(g);
                        }
                    }
                    untranslated.push(c.clone());
                }
                Err(g) => {
                    if !self.runtime_gaps.contains(&g) {
                        self.runtime_gaps.push(g);
                    }
                    untranslated.push(c.clone());
                }
            }
        }
        if converted.is_empty() {
            gap(
                self,
                "view() with a computed name none of whose views converts",
                if candidates.is_empty() {
                    why.clone().unwrap_or_default()
                } else {
                    candidates.join(", ")
                },
            );
            return None;
        }
        let given = view_data(args).map(|data| self.view_cases(data));
        let mut data = Vec::new();
        let mut data_tys: Vec<Ty> = Vec::new();
        let mut times = std::collections::BTreeSet::new();
        let mut ok = true;
        match given.as_ref() {
            None => {}
            Some(Expr::Array(items))
                if items
                    .iter()
                    .all(|i| matches!(i.key, Some(Expr::Str(_))) && !i.spread) =>
            {
                for i in items {
                    let Some(Expr::Str(k)) = &i.key else {
                        return None;
                    };
                    let Some((v, ty)) = self.expr(line, &i.value) else {
                        ok = false;
                        continue;
                    };
                    data_tys.push(ty.clone());
                    if ty == Ty::Time || matches!(&ty, Ty::Opt(t) if **t == Ty::Time) {
                        times.insert(format!("${k}"));
                    }
                    ok &= self.view_loops(line, k, &i.value, &ty, &loops);
                    let given = (&i.value, &v);
                    let deep = match self.view_paths(line, k, given, &ty, &paths, "its views") {
                        Some(d) => d,
                        None => {
                            ok = false;
                            Vec::new()
                        }
                    };
                    let v = match &ty {
                        Ty::Model(m) => {
                            let rels = self.ctx.relations.get(m).cloned().unwrap_or_default();
                            let fields = self.ctx.fields.get(m).cloned().unwrap_or_default();
                            let mut load = Vec::new();
                            let called = |(_, c, _): &(_, crate::blade::ViewCall, _)| c.var == *k;
                            let called = entries.iter().any(|(_, c, _)| c.iter().any(called));
                            self.held_shown(&v, &props, called);
                            // A time column without a date cast the view shows.
                            if self.view_uncast_times(line, m, k, &reads) {
                                ok = false;
                            }
                            let loaded = self.loaded_of(&i.value).unwrap_or_default();
                            for (var, prop) in &reads {
                                if var != k
                                    || fields.iter().any(|(f, _, _)| *f == names::ident(prop))
                                    || self.counts_on(&i.value, prop)
                                    || loaded.contains(prop)
                                    // `deep` loads every relation the view reads, one whose
                                    // definition orders it too.
                                    || !deep.is_empty() && self.relation_reach(m, prop)
                                {
                                    continue;
                                }
                                match rels.get(prop) {
                                    Some(f) => {
                                        if !load.contains(f) && !loaded.contains(prop) {
                                            load.push(f.clone());
                                        }
                                    }
                                    None => {
                                        self.gap(
                                            line,
                                            GapClass::NotYet,
                                            "view reads a model attribute that isn't a field or a generated relation",
                                            format!("`${k}->{prop}`"),
                                        );
                                        ok = false;
                                    }
                                }
                            }
                            let loads = !deep.is_empty() || !load.is_empty();
                            let v = if !deep.is_empty() {
                                self.view_load(line, v, false, deep)?
                            } else if load.is_empty() {
                                v
                            } else {
                                E::Load {
                                    soft: self.soft_loads(m, &load),
                                    model: m.clone(),
                                    value: Box::new(v),
                                    paths: load
                                        .iter()
                                        .map(|f| vec![(m.clone(), f.clone())])
                                        .collect(),
                                    relations: load,
                                }
                            };
                            let loads = loads
                                || entries
                                    .iter()
                                    .any(|(_, c, _)| self.view_calls_load(k, m, c, &loaded));
                            self.view_writes(k, m, &v, loads, &written);
                            v
                        }
                        Ty::Models(_) if !deep.is_empty() => {
                            let v = self.view_load(line, v, true, deep)?;
                            self.json(v, &ty)
                        }
                        _ => self.json(v, &ty),
                    };
                    data.push((k.clone(), v));
                }
            }
            Some(_) => {
                gap(
                    self,
                    "view() data that isn't an array literal",
                    String::new(),
                );
                return None;
            }
        }
        if uses_user {
            match self.view_user(line, &reads) {
                Some((v, ty)) => {
                    data.push((crate::blade::VIEW_USER.to_owned(), v));
                    data_tys.push(ty);
                }
                None => ok = false,
            }
        }
        ok &= self.view_untraced(line, &data_tys, &untraced);
        ok &= self.view_reads_cases(line, &cases, given.as_ref());
        ok &= self.view_asks(line, &asks, given.as_ref(), &mut data);
        if !self.view_reads_left_out(line, &data_tys, &props) {
            ok = false;
        }
        if !self.view_compares_dates(line, &data_tys, &times, &compares) {
            ok = false;
        }
        if uses_locale {
            self.uses_locale = true;
            data.push((VIEW_LOCALE.to_owned(), E::Locale));
        }
        // The model methods each view calls (generators v0.12); a view whose calls can't be
        // computed answers 501 with their gaps.
        let mut calls = Vec::new();
        for (view, view_calls, vite) in entries {
            if view_calls.is_empty() {
                if vite {
                    // Rendered through `crate::views::render`, for the exceptions PHP raises there.
                    calls.push((view, Vec::new()));
                }
                continue;
            }
            let mark = self.gaps.len();
            match self.view_calls(line, &view_calls, given.as_ref()) {
                Some(c) => calls.push((view, c)),
                None => {
                    self.gaps_to_runtime(mark);
                    converted.retain(|v| *v != view);
                    untranslated.push(view);
                }
            }
        }
        if converted.is_empty() {
            gap(
                self,
                "view() with a computed name none of whose views converts",
                candidates.join(", "),
            );
            return None;
        }
        ok.then(|| E::ViewComputed {
            name: Box::new(name),
            views: converted,
            untranslated,
            namespaces,
            data,
            calls,
            why,
        })
    }

    /// The literal start and end of a text the expression builds (`'a.'.$x` starts with `a.`,
    /// `$x.'::host'` ends with `::host`); an app method's or a value object's one `return` is
    /// followed (`$style->view()`).
    fn text_shape(&self, e: &Expr, depth: usize) -> (String, String) {
        if depth > 6 {
            return (String::new(), String::new());
        }
        match e {
            Expr::Str(s) => (s.clone(), s.clone()),
            Expr::Binary(BinOp::Concat, l, r) => {
                let (lp, ls) = self.text_shape(l, depth + 1);
                let (rp, rs) = self.text_shape(r, depth + 1);
                let exact_l = matches!(&**l, Expr::Str(_));
                let exact_r = matches!(&**r, Expr::Str(_));
                let prefix = if exact_l { format!("{lp}{rp}") } else { lp };
                let suffix = if exact_r { format!("{ls}{rs}") } else { rs };
                (prefix, suffix)
            }
            Expr::Interp(parts) => {
                let mut prefix = String::new();
                for p in parts {
                    match p {
                        Expr::Str(s) => prefix.push_str(s),
                        _ => break,
                    }
                }
                let mut suffix = String::new();
                for p in parts.iter().rev() {
                    match p {
                        Expr::Str(s) => suffix.insert_str(0, s),
                        _ => break,
                    }
                }
                (prefix, suffix)
            }
            Expr::MethodCall { object, method, .. } => {
                let class = match &**object {
                    Expr::Var(v) => match self.vars.get(v) {
                        Some(Ty::Obj(c, _)) => Some(c.clone()),
                        _ => None,
                    },
                    o if php::is_this(o) => self.ctx.class.clone(),
                    _ => None,
                };
                let Some(class) = class else {
                    return (String::new(), String::new());
                };
                let Some(app) = self.ctx.app else {
                    return (String::new(), String::new());
                };
                let Some((_, parsed)) = app.facts.class(&class) else {
                    return (String::new(), String::new());
                };
                let Some(m) = parsed.class(&class).and_then(|c| c.method(method)) else {
                    return (String::new(), String::new());
                };
                match m.body.as_slice() {
                    [Stmt::Return(_, Some(r))] => self.text_shape(r, depth + 1),
                    _ => (String::new(), String::new()),
                }
            }
            _ => (String::new(), String::new()),
        }
    }

    fn status(&mut self, line: u32, e: Option<&Expr>) -> Option<u16> {
        match e {
            None => Some(200),
            Some(Expr::Int(i)) if (100..600).contains(i) => Some(*i as u16),
            Some(_) => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "computed response status",
                    String::new(),
                );
                None
            }
        }
    }

    /// The path of a named route with parameters, as Laravel's `RouteUrlGenerator` writes it:
    /// each `{name}` (or `{name?}`) takes the named value, or the next positional one; a value is
    /// `rawurlencode`d with the characters the generator keeps (`$dontEncode`: `/ @ : ; , = + ! *
    /// | ? & # %`); a model gives its key; a missing optional segment goes with its slash.
    /// Values left over (PHP's query string) and a missing required one (PHP's
    /// `UrlGenerationException`) are gaps, and so is a path with characters PHP would encode.
    fn route_path(&mut self, line: u32, name: &str, uri: &str, params: &Expr) -> Option<E> {
        let mut named: Vec<(String, Expr)> = Vec::new();
        let mut positional: Vec<Expr> = Vec::new();
        match params {
            Expr::Array(items) => {
                for it in items {
                    match (&it.key, it.spread) {
                        (Some(Expr::Str(k)), false) => named.push((k.clone(), it.value.clone())),
                        (None, false) => positional.push(it.value.clone()),
                        _ => {
                            self.gap(
                                line,
                                GapClass::NotYet,
                                "route() parameters with computed keys or a spread",
                                format!("`{name}`"),
                            );
                            return None;
                        }
                    }
                }
            }
            other => positional.push(other.clone()),
        }
        let path = uri.trim_matches('/');
        let mut parts: Vec<E> = Vec::new();
        let mut literal = String::new();
        let mut positional = positional.into_iter();
        for segment in path.split('/') {
            let placeholder = segment
                .strip_prefix('{')
                .and_then(|s| s.strip_suffix('}'))
                .map(|p| (p.trim_end_matches('?'), p.ends_with('?')));
            let Some((param, optional)) = placeholder else {
                if segment.contains(['{', '}'])
                    || !segment
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.~".contains(&b))
                {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "route() of a path PHP would encode or with a parameter inside a segment",
                        format!("`{name}`: `{uri}`"),
                    );
                    return None;
                }
                literal.push('/');
                literal.push_str(segment);
                continue;
            };
            let value = match named.iter().position(|(k, _)| k == param) {
                Some(at) => Some(named.remove(at).1),
                None => positional.next(),
            };
            let Some(value) = value else {
                if optional {
                    continue;
                }
                self.gap(
                    line,
                    GapClass::NotYet,
                    "route() without a required parameter (PHP's UrlGenerationException)",
                    format!("`{name}`: `{{{param}}}`"),
                );
                return None;
            };
            let (v, ty) = self.expr(line, &value)?;
            let text = match ty {
                Ty::Str => v,
                Ty::Int => E::ToText(Box::new(v)),
                Ty::Model(ref s) => {
                    let key = self
                        .ctx
                        .fields
                        .get(s)
                        .and_then(|f| f.iter().find(|(n, _, _)| n == "id"))
                        .and_then(|(_, ft, _)| field_ty(ft));
                    match key {
                        Some(Ty::Int) => {
                            E::ToText(Box::new(E::Field(Box::new(v), "id".to_owned(), Ty::Int)))
                        }
                        Some(Ty::Str) => E::Field(Box::new(v), "id".to_owned(), Ty::Str),
                        _ => {
                            self.gap(
                                line,
                                GapClass::NotYet,
                                "route() with a model whose route key isn't an `id` column",
                                format!("`{name}`"),
                            );
                            return None;
                        }
                    }
                }
                _ => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "route() parameter that isn't text, an integer or a model",
                        format!("`{name}`: `{{{param}}}`"),
                    );
                    return None;
                }
            };
            literal.push('/');
            parts.push(E::Str(std::mem::take(&mut literal)));
            parts.push(E::Func("route_param".to_owned(), vec![text]));
        }
        if !named.is_empty() || positional.next().is_some() {
            self.gap(
                line,
                GapClass::NotYet,
                "route() with parameters the path doesn't name (PHP's query string)",
                format!("`{name}`"),
            );
            return None;
        }
        if parts.is_empty() {
            return Some(E::Str(if literal.is_empty() {
                "/".to_owned()
            } else {
                literal
            }));
        }
        if !literal.is_empty() {
            parts.push(E::Str(literal));
        }
        Some(E::Format(parts))
    }

    /// `$name = v`: what is known of the variable's model from here on.
    fn assigned(&mut self, name: &str, v: &E) {
        // An eager load (`with()`) the value carries (v0.11): its relations are loaded.
        self.carry(name, v);
        self.order_loads(name, v);
        self.hold(name, v);
        self.row_counts.remove(name);
        if let E::App(a) = v
            && let app::AppE::Query(q) = &**a
            && !q.counts.is_empty()
        {
            let keys = q.counts.iter().map(|(field, _)| format!("{field}_count"));
            self.row_counts.insert(name.to_owned(), keys.collect());
        }
        self.loaded.remove(name);
        if let Some(paths) = app::eager_paths(v) {
            self.loaded.insert(name.to_owned(), paths);
        }
        // A model a query read keeps the table's column order (v0.12).
        self.changes.read_rows.remove(name);
        if changes::read_row(v) {
            self.changes.read_rows.insert(name.to_owned());
        }
    }

    /// A value as JSON for a response body.
    fn json(&self, v: E, ty: &Ty) -> E {
        let refilled = match &v {
            E::Var(name, _) => self.refilled.get(&names::ident(name)).cloned(),
            _ => None,
        };
        let row = self.json_row(v, ty);
        Self::with_refilled(row, refilled.unwrap_or_default())
    }

    fn json_row(&self, v: E, ty: &Ty) -> E {
        let Some(mut pivots) = self.pivots_shown(&v, ty) else {
            return self.json_value(v, ty);
        };
        pivots.insert(0, self.json_value(v, ty));
        if let Some(app) = self.ctx.app {
            app.pivots.set(true);
        }
        E::App(Box::new(AppE::Php {
            op: "with_pivots",
            args: pivots,
        }))
    }

    fn json_value(&self, v: E, ty: &Ty) -> E {
        if let Some(page) = self.page_json(&v) {
            return page;
        }
        self.note_left_out_json(&v, ty);
        if let E::Var(name, _) = &v
            && self.load_statements.contains(name)
        {
            self.json_extras.borrow_mut().push((
                "JSON of a model whose relations a load() statement loaded",
                format!("`${name}`"),
            ));
        }
        if let Some(held) = self.held_json(&v, ty) {
            let given = self.held_by(&v).map(|h| h.given).unwrap_or_default();
            return Self::with_given(self.in_load_order(&v, ty, held), given);
        }
        // An enum case is comparable by value, but its native representation
        // cannot be written as PHP JSON. Its explicit backing value is scalar.
        if let Some(class) = ty.service_class() {
            let gap = if class.kind == php_ir::ClassKind::Enum {
                (
                    "an enum case converted to JSON",
                    "the native writer cannot encode this case as PHP does".to_owned(),
                )
            } else {
                (
                    "a service object converted to JSON",
                    "the object's identity and PHP serialization are unavailable here".to_owned(),
                )
            };
            self.json_extras.borrow_mut().push(gap);
        }
        // `$data` itself: the validated array.
        if matches!(ty, Ty::Input(_)) {
            return E::App(Box::new(AppE::Php {
                op: "valid_all",
                args: vec![v],
            }));
        }
        // A line, or the group of lines its key names.
        if let Some(line) = any_line(&v) {
            return line.clone();
        }
        // A validated value goes out as the request sent it.
        if let Some(raw) = v.input_raw(false) {
            return raw;
        }
        if let E::UnwrapOr(l, d) = &v
            && let Some(raw) = l.input_raw(false)
        {
            return E::App(Box::new(AppE::Php {
                op: "json_or",
                args: vec![raw, self.json((**d).clone(), ty)],
            }));
        }
        // `$request->input('a') ?? $request->input('b')` too.
        if let E::App(x) = &v
            && let AppE::Php {
                op: "or_else",
                args,
            } = &**x
            && let [l, r] = args.as_slice()
            && let Some(raw) = l.input_raw(true)
        {
            return E::App(Box::new(AppE::Php {
                op: "json_or",
                args: vec![raw, self.json(r.clone(), ty)],
            }));
        }
        // `$request->input('key') ?: $d` answers the value as the request sent it too: 7, not "7".
        if let E::Elvis(l, d, _) = &v
            && let Some(raw) = l.input_raw(false)
        {
            return E::IfElse(
                Box::new(E::JsonTruthy(Box::new(raw.clone()))),
                Box::new(raw),
                Box::new(self.json((**d).clone(), ty)),
            );
        }
        match (ty, &v) {
            (_, E::JsonObject(_) | E::JsonArray(_)) => v,
            (Ty::Json, _) => v,
            // `Carbon::toJSON()` has six digits of the fraction, whatever they are.
            (Ty::Time, _) => E::App(Box::new(AppE::Php {
                op: "time_json",
                args: vec![v],
            })),
            (Ty::Opt(t), _) if **t == Ty::Time => E::App(Box::new(AppE::Php {
                op: "opt_time_json",
                args: vec![v],
            })),
            _ => {
                let out = E::ToJson(Box::new(v.clone()));
                self.in_load_order(&v, ty, out)
            }
        }
    }

    /// An expression: by the body rules, or as an island when they leave a gap.
    fn expr(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        let mark = self.gaps.len();
        if let Some(x) = self.expr_native(line, e) {
            return Some(x);
        }
        // Islands need the services rules (an app with services).
        self.ctx.services.and_then(|c| c.world.as_ref())?;
        let native: Vec<Gap> = self.gaps.drain(mark..).collect();
        match self.island_expr(line, e) {
            Some(x) => Some(x),
            None => {
                self.restore_gaps(mark, native);
                None
            }
        }
    }

    fn expr_native(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        if let Some(out) = self.login_expr(line, e) {
            return out;
        }
        // The paths helpers, the `File` facade, a command's arguments (`body_worker.rs`) and
        // Laravel's `Http` client (`body_http.rs`).
        if let Some(out) = self.worker_expr(line, e) {
            return out;
        }
        if let Some(out) = self.http_expr(line, e) {
            return out;
        }
        if let Some(out) = self.tx_expr(line, e) {
            return out;
        }
        if let Some(out) = self.exc_expr(line, e) {
            return out;
        }
        if let Some(out) = self.resource_expr(line, e) {
            return out;
        }
        // Carbon on a point in time (v0.12, `body_carbon.rs`), before the collection rules
        // read the chain.
        if let Some(out) = self.carbon_expr(line, e) {
            return out;
        }
        // `$this->list` of a property with a literal default nothing writes (v0.12).
        if let Some(out) = self.seed_expr(line, e) {
            return out;
        }
        // `random()`, `groupBy()`, `sortBy()`, a package model's write (v0.11,
        // `body_console.rs`), before the collection rules read the chain.
        if self.ctx.app.is_some()
            && let Some(out) = self.console_expr(line, e)
        {
            return out;
        }
        if let Some(out) = self.coll_expr(line, e) {
            return out;
        }
        if let Some(out) = self.coll_chain(line, e) {
            return out;
        }
        if let Some(out) = self.model_method(line, e) {
            return out;
        }
        if let Some(out) = self.app_expr(line, e) {
            return out;
        }
        // Each longer case is a function of its own. An unoptimized build gives a function's frame
        // room for the values of all its cases, and this one is on the stack once for each level the
        // app's code nests.
        match e {
            Expr::Str(s) => Some((E::Str(s.clone()), Ty::Str)),
            Expr::Int(i) => Some((E::Int(*i), Ty::Int)),
            Expr::Float(f) => Some((E::Float(*f), Ty::Float)),
            Expr::Bool(b) => Some((E::Bool(*b), Ty::Bool)),
            Expr::Null => Some((E::Null, Ty::Null)),
            Expr::Call(name, args)
                if matches!(name.as_str(), "__" | "trans" | "trans_choice") && !args.is_empty() =>
            {
                self.trans(line, name, args)
            }
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if is_app(object) && LOCALE_METHODS.contains(&method.as_str()) => {
                self.locale_call(line, method, args)
            }
            Expr::StaticCall {
                class,
                method,
                args,
            } if is_app_facade(class) && LOCALE_METHODS.contains(&method.as_str()) => {
                self.locale_call(line, method, args)
            }
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if matches!(&**object, Expr::Var(v) if Some(v) == self.request_var.as_ref()) => {
                self.request_call(line, method, args)
            }
            Expr::Ternary { then: None, .. } => self.short_ternary(line, e),
            Expr::Call(name, args)
                if name == "hash"
                    && args.len() == 2
                    && matches!(Expr::positional(args, 0), Some(Expr::Str(a)) if a == "sha256") =>
            {
                self.sha256_call(line, e)
            }
            Expr::MethodCall { method, args, .. }
                if method == "trashed" && args.is_empty() && self.trashed_test(e).is_some() =>
            {
                let test = self.trashed_test(e)?;
                self.expr(line, &test)
            }
            Expr::Binary(BinOp::Identical | BinOp::NotIdentical, l, r)
                if matches!(&**r, Expr::Null) || matches!(&**l, Expr::Null) =>
            {
                self.null_test_of(line, e)
            }
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if method == "find"
                && args.len() == 1
                && matches!(&**object, Expr::StaticCall { method: on, args: a, class } if on == "on" && a.len() == 1 && self.ctx.structs.contains_key(class)) =>
            {
                self.find_call(line, e)
            }
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if matches!(&**object, Expr::Prop { object: o, name, nullsafe: false } if matches!(&**o, Expr::Var(t) if t == "this") && self.ctx.injected.contains_key(name)) => {
                self.service_call(line, object, method, args)
            }
            Expr::Var(v) if v == "this" => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "$this",
                    "controller state".to_owned(),
                );
                None
            }
            Expr::Var(v) if self.stand_ins.contains_key(&names::ident(v)) => {
                self.stand_ins.get(&names::ident(v)).cloned()
            }
            Expr::Var(v) => match self.vars.get(v) {
                Some(Ty::Null) => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "use of the Request object",
                        format!("`${v}`"),
                    );
                    None
                }
                Some(ty) => Some((E::Var(names::ident(v), ty.clone()), ty.clone())),
                None => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "undefined variable",
                        format!("`${v}`"),
                    );
                    None
                }
            },
            Expr::Array(_) => self.array_literal(line, e),
            Expr::Interp(_) => self.interpolation(line, e),
            Expr::Binary(BinOp::Concat, _, _) => self.concatenation(line, e),
            Expr::Binary(
                BinOp::Identical
                | BinOp::NotIdentical
                | BinOp::Lt
                | BinOp::Le
                | BinOp::Gt
                | BinOp::Ge,
                _,
                _,
            ) => self.comparison(line, e),
            Expr::Binary(BinOp::And | BinOp::Or, _, _) => self.logic(line, e),
            Expr::Binary(BinOp::Add | BinOp::Sub | BinOp::Mul, _, _) => self.arithmetic(line, e),
            Expr::Unary(UnOp::Not, _) => self.negation(line, e),
            Expr::Prop {
                object,
                name,
                nullsafe: false,
            } if php::is_this(object) && self.ctx.this_props.contains_key(name) => {
                let (rust, ty) = self.ctx.this_props[name].clone();
                Some((E::SelfField(rust, ty.clone()), ty))
            }
            Expr::Prop {
                nullsafe: false, ..
            } => self.property_read(line, e),
            Expr::Index(_, Some(_)) => self.index(line, e),
            Expr::MethodCall { .. } | Expr::StaticCall { .. } if self.query_chain(e).is_some() => {
                self.query(line, e)
            }
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if method == "load" => self.load_value(line, object, method, args),
            Expr::StaticCall {
                class,
                method,
                args,
            } if class == "Illuminate\\Support\\Str" && method == "uuid" && args.is_empty() => {
                Some((E::Uuid, Ty::Str))
            }
            Expr::StaticCall {
                class,
                method,
                args,
            } if class == "Illuminate\\Support\\Str"
                && method == "random"
                && args.len() <= 1
                && args
                    .iter()
                    .all(|a| !a.spread && a.name.as_deref().is_none_or(|n| n == "length")) =>
            {
                self.random_text(line, e)
            }
            Expr::Unary(UnOp::CastString, _) => self.string_cast(line, e),
            Expr::Unary(UnOp::CastInt, _) => self.int_cast(line, e),
            Expr::StaticCall { .. } => self.static_call_value(line, e),
            Expr::Ternary { then: Some(_), .. } => self.ternary(line, e),
            Expr::Binary(BinOp::Coalesce, l, r)
                if matches!(&**r, Expr::Null)
                    && matches!(&**l, Expr::Index(_, Some(k)) if matches!(&**k, Expr::Str(_))) =>
            {
                self.json_or_null(line, e)
            }
            Expr::Binary(BinOp::Coalesce, _, _) => self.coalesced(line, e),
            Expr::Call(name, _) if STRING_FUNCTIONS.contains(&name.as_str()) => {
                self.string_function(line, e)
            }
            other => {
                let (class, why) = self.classify(other);
                let construct = self.describe(other);
                self.gap(line, class, &construct, why);
                None
            }
        }
    }

    fn short_ternary(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        let Expr::Ternary {
            cond,
            then: None,
            otherwise,
        } = e
        else {
            return None;
        };
        let (a, at) = self.expr(line, cond)?;
        let (b, bt) = self.expr(line, otherwise)?;
        let text = |t: &Ty| matches!(t, Ty::Str) || matches!(t, Ty::Opt(x) if **x == Ty::Str);
        // `$request->input('key') ?: 5`: the value as the request sent it, or the default.
        if !(text(&at) && text(&bt))
            && matches!(at, Ty::Opt(_))
            && let Some(raw) = a.input_raw(true)
        {
            return Some((
                E::IfElse(
                    Box::new(E::JsonTruthy(Box::new(raw.clone()))),
                    Box::new(raw),
                    Box::new(self.to_json(b, &bt)),
                ),
                Ty::Json,
            ));
        }
        if !text(&at) || !text(&bt) {
            self.gap(
                line,
                GapClass::NotYet,
                "`?:` on something other than text",
                "PHP truthiness".to_owned(),
            );
            return None;
        }
        let a = match at {
            Ty::Str => E::Some(Box::new(a)),
            _ => a,
        };
        Some((E::Elvis(Box::new(a), Box::new(b), bt.clone()), bt))
    }

    fn sha256_call(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        let Expr::Call(_, args) = e else {
            return None;
        };
        let (x, ty) = self.expr(line, Expr::positional(args, 1)?)?;
        if ty != Ty::Str {
            self.gap(
                line,
                GapClass::NotYet,
                "hash() of something other than text",
                String::new(),
            );
            return None;
        }
        self.uses.sha256 = true;
        Some((E::Sha256(Box::new(x)), Ty::Str))
    }

    fn null_test_of(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        let Expr::Binary(op @ (BinOp::Identical | BinOp::NotIdentical), l, r) = e else {
            return None;
        };
        let other = if matches!(&**r, Expr::Null) { l } else { r };
        let is_null = *op == BinOp::Identical;
        if let Expr::Prop {
            object,
            name,
            nullsafe: false,
        } = &**other
        {
            let (o, ty) = self.expr(line, object)?;
            if let Ty::Model(m) = &ty {
                let field = names::ident(name);
                if self
                    .ctx
                    .fields
                    .get(m)
                    .is_some_and(|f| f.iter().any(|(n, _, nullable)| *n == field && *nullable))
                {
                    return Some((
                        E::FieldIsNull {
                            object: Box::new(o),
                            field,
                            is_null,
                        },
                        Ty::Bool,
                    ));
                }
            }
            self.gap(
                line,
                GapClass::NotYet,
                "null check of something that can't be null",
                format!("`->{name}`"),
            );
            return None;
        }
        let (v, ty) = self.expr(line, other)?;
        if !matches!(ty, Ty::Opt(_) | Ty::OptModel(_)) {
            self.gap(
                line,
                GapClass::NotYet,
                "null check of something that can't be null",
                String::new(),
            );
            return None;
        }
        Some((E::IsNull(Box::new(v), is_null), Ty::Bool))
    }

    fn find_call(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        let Expr::MethodCall {
            object,
            args,
            nullsafe: false,
            ..
        } = e
        else {
            return None;
        };
        let Expr::StaticCall {
            class,
            args: on_args,
            ..
        } = &**object
        else {
            return None;
        };
        let Some(Expr::Str(connection)) = Expr::positional(on_args, 0) else {
            self.gap(
                line,
                GapClass::NotYet,
                "Model::on() with a computed connection",
                String::new(),
            );
            return None;
        };
        let model = self.ctx.structs[class].clone();
        let (key, key_ty) = self.expr(line, Expr::positional(args, 0)?)?;
        let int = self.ctx.fields.get(&model).and_then(|f| {
            f.iter().find_map(|(n, ft, _)| match ft {
                FieldType::I64 if n == "id" => Some(64),
                FieldType::I32 if n == "id" => Some(32),
                _ => None,
            })
        });
        let text = key_ty == Ty::Str || matches!(&key_ty, Ty::Opt(t) if **t == Ty::Str);
        let app = self
            .ctx
            .app
            .filter(|a| a.driver == Some(crate::ir::Driver::MySql));
        let mut key = key;
        let mut key_ty = key_ty;
        if int.is_none()
            && let Some(m) = app.and_then(|a| a.model(&model)).cloned()
            && let Some(f) = m.fields.iter().find(|f| f.name == "id" || f.key)
        {
            if let Some(raw) = key.input_raw(true) {
                (key, key_ty) = (raw, Ty::Json);
            }
            if let Some(text) = self.key_as_text(line, &m, f, &key, &key_ty).ok()? {
                (key, key_ty) = (text, Ty::Json);
            }
        }
        let find = if key_ty == Ty::Json || (int.is_some() && text) {
            E::FindJson {
                model: model.clone(),
                key: Box::new(key),
                int,
            }
        } else {
            E::Find {
                model: model.clone(),
                key: Box::new(key.for_column()),
            }
        };
        let connection = self.connection_read(line, class, connection)?;
        Some((
            E::OnConnection(connection, Box::new(find)),
            Ty::OptModel(model),
        ))
    }

    fn array_literal(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        let Expr::Array(items) = e else {
            return None;
        };
        if items.iter().all(|i| i.key.is_none() && !i.spread) {
            let mut out = Vec::new();
            for i in items {
                let (v, ty) = self.expr(line, &i.value)?;
                if ty.carries_object() {
                    self.comparisons.store_object();
                }
                out.push(self.json(v, &ty));
            }
            Some((E::JsonArray(out), Ty::Json))
        } else if items
            .iter()
            .all(|i| matches!(i.key, Some(Expr::Str(_))) && !i.spread)
        {
            let mut out = Vec::new();
            for i in items {
                let Some(Expr::Str(k)) = &i.key else {
                    unreachable!()
                };
                let (v, ty) = self.expr(line, &i.value)?;
                if ty.carries_object() {
                    self.comparisons.store_object();
                }
                out.push((k.clone(), self.json(v, &ty)));
            }
            Some((E::JsonObject(out), Ty::Json))
        } else {
            self.gap(
                line,
                GapClass::NotYet,
                "array with computed or numeric keys",
                String::new(),
            );
            None
        }
    }

    fn interpolation(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        let Expr::Interp(parts) = e else {
            return None;
        };
        let mut out = Vec::new();
        for p in parts {
            let (v, ty) = self.expr(line, p)?;
            let (v, ty) = self.text_operand(v, ty);
            if !matches!(ty, Ty::Str | Ty::Int | Ty::Float) {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "string interpolation of a non-scalar",
                    String::new(),
                );
                return None;
            }
            // A float as PHP prints it (`precision=14`), not Rust's shortest form (v0.12).
            let v = if ty == Ty::Float {
                E::App(Box::new(app::AppE::Php {
                    op: "float_text",
                    args: vec![v],
                }))
            } else {
                v
            };
            out.push(v);
        }
        Some((E::Format(out), Ty::Str))
    }

    fn concatenation(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        let Expr::Binary(BinOp::Concat, l, r) = e else {
            return None;
        };
        let (lv, lt) = self.expr(line, l)?;
        let (lv, lt) = self.text_operand(lv, lt);
        let (rv, rt) = self.expr(line, r)?;
        let (rv, rt) = self.text_operand(rv, rt);
        if !matches!(lt, Ty::Str | Ty::Int) || !matches!(rt, Ty::Str | Ty::Int) {
            self.gap(
                line,
                GapClass::NotYet,
                "concatenation of a non-scalar",
                String::new(),
            );
            return None;
        }
        let mut parts = Vec::new();
        for v in [lv, rv] {
            match v {
                E::Format(p) => parts.extend(p),
                other => parts.push(other),
            }
        }
        Some((E::Format(parts), Ty::Str))
    }

    fn comparison(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        let Expr::Binary(
            op @ (BinOp::Identical
            | BinOp::NotIdentical
            | BinOp::Lt
            | BinOp::Le
            | BinOp::Gt
            | BinOp::Ge),
            l,
            r,
        ) = e
        else {
            return None;
        };
        let (lv, lt) = self.expr(line, l)?;
        let (rv, rt) = self.expr(line, r)?;
        if lt != rt || !matches!(lt, Ty::Str | Ty::Int | Ty::Float | Ty::Bool) {
            self.gap(
                line,
                GapClass::NotYet,
                "comparison of different or non-scalar types",
                String::new(),
            );
            return None;
        }
        Some((E::Binary(*op, Box::new(lv), Box::new(rv), lt), Ty::Bool))
    }

    fn logic(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        let Expr::Binary(op @ (BinOp::And | BinOp::Or), l, r) = e else {
            return None;
        };
        let (lv, lt) = self.expr(line, l)?;
        let (rv, rt) = self.expr(line, r)?;
        if lt != Ty::Bool || rt != Ty::Bool {
            self.gap(
                line,
                GapClass::NotYet,
                "boolean operator on non-booleans",
                "PHP truthiness".to_owned(),
            );
            return None;
        }
        Some((
            E::Binary(*op, Box::new(lv), Box::new(rv), Ty::Bool),
            Ty::Bool,
        ))
    }

    fn arithmetic(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        let Expr::Binary(op @ (BinOp::Add | BinOp::Sub | BinOp::Mul), l, r) = e else {
            return None;
        };
        let (lv, lt) = self.expr(line, l)?;
        let (rv, rt) = self.expr(line, r)?;
        if lt != rt || !matches!(lt, Ty::Int | Ty::Float) {
            self.gap(
                line,
                GapClass::NotYet,
                "arithmetic on mixed or non-numeric types",
                String::new(),
            );
            return None;
        }
        Some((E::Binary(*op, Box::new(lv), Box::new(rv), lt.clone()), lt))
    }

    fn negation(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        let Expr::Unary(UnOp::Not, x) = e else {
            return None;
        };
        let (v, ty) = self.expr(line, x)?;
        if ty == Ty::Json {
            return Some((E::Not(Box::new(E::JsonTruthy(Box::new(v)))), Ty::Bool));
        }
        if ty != Ty::Bool {
            self.gap(
                line,
                GapClass::NotYet,
                "negation of a non-boolean",
                "PHP truthiness".to_owned(),
            );
            return None;
        }
        Some((E::Not(Box::new(v)), Ty::Bool))
    }

    fn property_read(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        let Expr::Prop {
            object,
            name,
            nullsafe: false,
        } = e
        else {
            return None;
        };
        let (o, ty) = self.expr(line, object)?;
        self.held_field(&o, name);
        match ty {
            Ty::Model(m) => {
                let fields = self.ctx.fields.get(&m).cloned().unwrap_or_default();
                match fields.iter().find(|(f, _, _)| f == &names::ident(name)) {
                    Some((f, ft, nullable)) => {
                        let Some(t) = field_ty(ft) else {
                            self.gap(
                                line,
                                GapClass::NotYet,
                                "read of a model field of an unsupported type",
                                format!("`{m}::{name}`"),
                            );
                            return None;
                        };
                        let read = |o: E, ty| {
                            let field = E::Field(Box::new(o), f.clone(), ty);
                            if self.policy_tiny.contains(&(m.clone(), f.clone())) {
                                self.sqlite_tiny_reads
                                    .borrow_mut()
                                    .push(format!("`{m}::{name}`"));
                                E::App(Box::new(app::AppE::Php {
                                    op: if *nullable {
                                        "opt_tiny_read"
                                    } else {
                                        "tiny_read"
                                    },
                                    args: vec![field],
                                }))
                            } else {
                                field
                            }
                        };
                        // Checked against null by the enclosing `if`: its value.
                        if *nullable
                            && let Expr::Var(v) = &**object
                            && self.narrowed_fields.contains(&(v.clone(), name.clone()))
                        {
                            let opt = Ty::Opt(Box::new(t.clone()));
                            return Some((
                                E::App(Box::new(app::AppE::Php {
                                    op: "checked",
                                    args: vec![read(o, opt)],
                                })),
                                t,
                            ));
                        }
                        let t = if *nullable { Ty::Opt(Box::new(t)) } else { t };
                        Some((read(o, t.clone()), t))
                    }
                    None => {
                        self.gap(line, GapClass::NotYet, "read of a model relation or accessor", format!("The generator cannot plan the eager load needed to read `{m}->{name}` in this handler."));
                        None
                    }
                }
            }
            _ => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "property read on a non-model",
                    format!("`->{name}`"),
                );
                None
            }
        }
    }

    fn index(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        let Expr::Index(arr, Some(key)) = e else {
            return None;
        };
        let (o, ty) = self.expr(line, arr)?;
        match (ty, &**key) {
            (Ty::Json, Expr::Str(k)) => Some((
                E::JsonGet {
                    value: Box::new(o),
                    key: k.clone(),
                    strict: true,
                },
                Ty::Json,
            )),
            (Ty::Input(_), Expr::Str(k)) => match self.input_fields.get(k).cloned() {
                Some(ty) => {
                    let ty = read_as(ty);
                    Some((
                        E::InputField(Box::new(o), k.clone(), ty.clone(), InputRead::Exact, false),
                        ty,
                    ))
                }
                None => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "read of an input field that isn't validated",
                        format!("`{k}`"),
                    );
                    None
                }
            },
            // A computed key: PHP's warning when the key is missing.
            (ref t, k)
                if self.ctx.app.is_some()
                    && (*t == Ty::Json || matches!(t, Ty::Opt(i) if **i == Ty::Json)) =>
            {
                let o = self.to_json(o, t);
                let (kv, kt) = self.expr(line, k)?;
                let kv = match kt {
                    Ty::Str | Ty::Int | Ty::Json => self.to_json(kv, &kt),
                    Ty::Opt(ref t) if matches!(**t, Ty::Str | Ty::Int) => self.to_json(kv, &kt),
                    _ => {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            "array element read with a key that isn't text or an integer",
                            String::new(),
                        );
                        return None;
                    }
                };
                Some((
                    E::App(Box::new(app::AppE::Php {
                        op: "json_index",
                        args: vec![o, kv],
                    })),
                    Ty::Json,
                ))
            }
            _ => {
                self.gap(line, GapClass::NotYet, "array element read", String::new());
                None
            }
        }
    }

    fn random_text(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        let Expr::StaticCall { args, .. } = e else {
            return None;
        };
        let n = match args.first().map(|a| &a.value) {
            Some(x) => {
                let (v, ty) = self.expr(line, x)?;
                if ty != Ty::Int {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "Str::random() of a non-integer",
                        String::new(),
                    );
                    return None;
                }
                v
            }
            None => E::Int(16),
        };
        Some((E::Random(Box::new(n)), Ty::Str))
    }

    fn string_cast(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        let Expr::Unary(UnOp::CastString, x) = e else {
            return None;
        };
        let (v, ty) = self.expr(line, x)?;
        match ty {
            Ty::Str => Some((v, Ty::Str)),
            Ty::Int => Some((E::ToText(Box::new(v)), Ty::Str)),
            Ty::Float => Some((
                E::App(Box::new(AppE::Php {
                    op: "float_text",
                    args: vec![v],
                })),
                Ty::Str,
            )),
            _ => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "(string) of a non-scalar",
                    String::new(),
                );
                None
            }
        }
    }

    fn int_cast(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        let Expr::Unary(UnOp::CastInt, x) = e else {
            return None;
        };
        let (v, ty) = self.expr(line, x)?;
        if let Some(raw) = v.input_raw(false) {
            return Some((
                E::App(Box::new(AppE::Php {
                    op: "json_int",
                    args: vec![raw],
                })),
                Ty::Int,
            ));
        }
        if ty == Ty::Int {
            Some((v, Ty::Int))
        } else {
            self.gap(
                line,
                GapClass::NotYet,
                "(int) of a non-integer",
                "PHP's numeric-string conversion".to_owned(),
            );
            None
        }
    }

    fn static_call_value(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        let Expr::StaticCall {
            class,
            method,
            args,
        } = e
        else {
            return None;
        };
        if let Some(model) = self.ctx.structs.get(class).cloned() {
            if self.pinned(&model) && matches!(method.as_str(), "find" | "findOrFail" | "all") {
                return self.expr(line, &central::query(class, method, args));
            }
            return match (method.as_str(), args.len()) {
                ("findOrFail", 1) => {
                    let (k, _) = self.expr(line, &args[0].value)?;
                    Some((
                        E::FindOrFail {
                            model: model.clone(),
                            class: class.clone(),
                            key: Box::new(k.for_column()),
                        },
                        Ty::Model(model),
                    ))
                }
                ("find", 1) => {
                    let (k, _) = self.expr(line, &args[0].value)?;
                    Some((
                        E::Find {
                            model: model.clone(),
                            key: Box::new(k.for_column()),
                        },
                        Ty::OptModel(model),
                    ))
                }
                // The query carries `SoftDeletingScope`'s condition.
                ("all", 0)
                    if self
                        .ctx
                        .app
                        .and_then(|a| a.model(&model))
                        .is_some_and(|m| m.soft) =>
                {
                    self.expr(line, &soft::every_row(class))
                }
                ("all", 0) => Some((
                    E::All {
                        model: model.clone(),
                    },
                    Ty::Models(model),
                )),
                _ => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        &format!("Eloquent `{}::{method}()`", names::basename(class)),
                        "this query builder method isn't translated yet".to_owned(),
                    );
                    None
                }
            };
        }
        let (class_, why) = self.classify(e);
        self.gap(line, class_, &self.describe(e), why);
        None
    }

    fn ternary(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        let Expr::Ternary {
            cond,
            then: Some(then),
            otherwise,
        } = e
        else {
            return None;
        };
        let (c, ct) = self.expr(line, cond)?;
        if ct != Ty::Bool {
            self.gap(
                line,
                GapClass::NotYet,
                "condition that isn't a boolean",
                "PHP truthiness of a non-boolean value".to_owned(),
            );
            return None;
        }
        let (a, at) = self.expr(line, then)?;
        let (b, bt) = self.expr(line, otherwise)?;
        if at != bt {
            self.gap(
                line,
                GapClass::NotYet,
                "ternary with branches of different types",
                String::new(),
            );
            return None;
        }
        Some((E::IfElse(Box::new(c), Box::new(a), Box::new(b)), at))
    }

    fn json_or_null(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        let Expr::Binary(BinOp::Coalesce, l, _) = e else {
            return None;
        };
        let (lv, lt) = self.expr(line, l)?;
        match (lt, lv) {
            (Ty::Json, E::JsonGet { value, key, .. }) => Some((
                E::JsonGet {
                    value,
                    key,
                    strict: false,
                },
                Ty::Json,
            )),
            _ => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "?? null on an element of something other than an array",
                    String::new(),
                );
                None
            }
        }
    }

    fn coalesced(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        let Expr::Binary(BinOp::Coalesce, l, r) = e else {
            return None;
        };
        let (lv, lt) = self.expr(line, l)?;
        let lv = lv.input_as(InputRead::Exact, true);
        let (rv, rt) = self.expr(line, r)?;
        match lt {
            Ty::Opt(inner) if *inner == rt => Some((E::UnwrapOr(Box::new(lv), Box::new(rv)), rt)),
            Ty::OptModel(m) if rt == Ty::Model(m.clone()) => {
                Some((E::UnwrapOr(Box::new(lv), Box::new(rv)), rt))
            }
            _ => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "?? on a value that isn't optional, or with a default of another type",
                    String::new(),
                );
                None
            }
        }
    }

    /// Refuses a call with an argument nobody reads (`php_args`).
    fn unread_argument(&mut self, line: u32, e: &Expr) -> Option<()> {
        if let Expr::Call(_, args) = e
            && let Some(why) = crate::php_args::refused(args)
        {
            self.gap(line, GapClass::NotYet, why, String::new());
            return None;
        }
        Some(())
    }

    fn string_function(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        let Expr::Call(name, args) = e else {
            return None;
        };
        let mut vals = Vec::new();
        for a in args {
            if a.name.is_some() || a.spread {
                self.gap(
                    line,
                    GapClass::NotYet,
                    &format!("{name}() with named or spread arguments"),
                    String::new(),
                );
                return None;
            }
            vals.push(self.expr(line, &a.value)?);
        }
        let tys: Vec<&Ty> = vals.iter().map(|(_, t)| t).collect();
        let ok = match (name.as_str(), tys.as_slice()) {
            (
                "trim" | "ltrim" | "rtrim" | "strtolower" | "strtoupper" | "mb_strtolower"
                | "mb_strtoupper" | "strlen" | "ucfirst",
                [Ty::Str],
            ) => true,
            ("str_contains" | "str_starts_with" | "str_ends_with", [Ty::Str, Ty::Str]) => true,
            ("max" | "min", [a, b]) => a == b && matches!(a, Ty::Int | Ty::Float),
            ("mb_substr", [Ty::Str, Ty::Int] | [Ty::Str, Ty::Int, Ty::Int | Ty::Null]) => true,
            ("abs", [Ty::Int | Ty::Float]) => true,
            _ => false,
        };
        if !ok {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("{name}() with these argument types"),
                String::new(),
            );
            return None;
        }
        // mb_strtolower() lowers a word-final capital sigma to final sigma from PHP 8.3:
        // translated only where the app's PHP range settles it as the targets lower it.
        if name == "mb_strtolower" {
            let why = match self.ctx.app {
                Some(app) => app.facts.php_range.gap(&crate::php_range::FINAL_SIGMA),
                None => Some("the app's PHP range isn't known here".to_owned()),
            };
            if let Some(why) = why {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "mb_strtolower() where PHP's final-sigma rule depends on the PHP version",
                    why,
                );
                return None;
            }
        }
        let ty = match name.as_str() {
            "strlen" => Ty::Int,
            "str_contains" | "str_starts_with" | "str_ends_with" => Ty::Bool,
            "max" | "min" | "abs" => vals[0].1.clone(),
            _ => Ty::Str,
        };
        Some((
            E::Func(name.clone(), vals.into_iter().map(|(v, _)| v).collect()),
            ty,
        ))
    }

    /// `__()`, `trans()` and `trans_choice()`.
    fn trans(&mut self, line: u32, name: &str, args: &[php::Arg]) -> Option<(E, Ty)> {
        if args.iter().any(|a| a.name.is_some() || a.spread) {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("{name}() with named or spread arguments"),
                String::new(),
            );
            return None;
        }
        let choice = name == "trans_choice";
        let (key, kt) = self.expr(line, &args[0].value)?;
        if kt != Ty::Str {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("{name}() with a key that isn't text"),
                String::new(),
            );
            return None;
        }
        let mut next = 1;
        let mut number = None;
        if choice {
            let Some(n) = args.get(1) else {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "trans_choice() without a number",
                    String::new(),
                );
                return None;
            };
            let (v, ty) = self.expr(line, &n.value)?;
            let countable = match ty {
                Ty::Int | Ty::Float => false,
                Ty::Models(_) => true,
                _ => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "trans_choice() with a number that isn't an int, a float or a model list",
                        String::new(),
                    );
                    return None;
                }
            };
            number = Some((v, countable));
            next = 2;
        }
        let mut replace: Vec<(String, E)> = Vec::new();
        match args.get(next).map(|a| &a.value) {
            None => {}
            Some(Expr::Array(items)) => {
                for i in items {
                    let (Some(Expr::Str(k)), false) = (&i.key, i.spread) else {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            "replacements with computed or numeric keys",
                            String::new(),
                        );
                        return None;
                    };
                    let (v, ty) = self.expr(line, &i.value)?;
                    let scalar = |t: &Ty| matches!(t, Ty::Str | Ty::Int | Ty::Float | Ty::Bool);
                    let ok = match &ty {
                        Ty::Null => true,
                        Ty::Opt(inner) => scalar(inner),
                        t => scalar(t),
                    };
                    if !ok {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            "replacement that isn't a scalar",
                            format!("`:{k}`"),
                        );
                        return None;
                    }
                    match replace.iter_mut().find(|(rk, _)| rk == k) {
                        Some(slot) => slot.1 = v,
                        None => replace.push((k.clone(), v)),
                    }
                }
            }
            Some(_) => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    &format!("{name}() with replacements that aren't an array literal"),
                    String::new(),
                );
                return None;
            }
        }
        let locale = match args.get(next + 1).map(|a| &a.value) {
            None | Some(Expr::Null) => None,
            Some(l) => {
                let (v, ty) = self.expr(line, l)?;
                match ty {
                    Ty::Str => Some(Box::new(v)),
                    // An array value (a loop over a list of locales): the text it holds; anything
                    // else is the `TypeError` of the translator's `string` parameter.
                    Ty::Json if self.ctx.app.is_some() => {
                        Some(Box::new(E::App(Box::new(app::AppE::Php {
                            op: "strict_text",
                            args: vec![v],
                        }))))
                    }
                    _ => {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            &format!("{name}() with a locale that isn't text"),
                            String::new(),
                        );
                        return None;
                    }
                }
            }
        };
        if args.len() > next + 2 {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("{name}() with extra arguments"),
                String::new(),
            );
            return None;
        }
        self.uses_locale = true;
        if let Some((number, countable)) = number {
            let refuses = match (&key, self.ctx.lang) {
                (E::Str(k), Some(lang)) => {
                    crate::lang::key_kind(lang, k) != crate::lang::KeyKind::Text
                }
                (E::Str(_), None) => false,
                _ => true,
            };
            return Some((
                E::TransChoice {
                    key: Box::new(key),
                    number: Box::new(number),
                    countable,
                    refuses,
                    replace,
                    locale,
                },
                Ty::Str,
            ));
        }
        // A literal key that names a whole group (`__('messages')`) gives an array.
        let json = match (&key, self.ctx.lang) {
            (E::Str(k), Some(lang)) => match crate::lang::key_kind(lang, k) {
                crate::lang::KeyKind::Text => false,
                crate::lang::KeyKind::Group => true,
                crate::lang::KeyKind::Mixed => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "translation key that is a line in one locale and a group in another",
                        format!("`{k}`"),
                    );
                    return None;
                }
            },
            _ => false,
        };
        // A key known at run time may name a group too.
        if !matches!(key, E::Str(_)) && self.ctx.app.is_some() {
            let line = E::Trans {
                key: Box::new(key),
                replace,
                locale,
                json: true,
            };
            return Some((
                E::App(Box::new(AppE::Php {
                    op: "trans_text",
                    args: vec![line],
                })),
                Ty::Str,
            ));
        }
        Some((
            E::Trans {
                key: Box::new(key),
                replace,
                locale,
                json,
            },
            if json { Ty::Json } else { Ty::Str },
        ))
    }

    /// `app()->getLocale()`, `currentLocale()`, `isLocale($x)` (and the `App` facade's).
    fn locale_call(&mut self, line: u32, method: &str, args: &[php::Arg]) -> Option<(E, Ty)> {
        match (method, args) {
            ("getLocale" | "currentLocale", []) => {
                self.uses_locale = true;
                Some((E::Locale, Ty::Str))
            }
            ("isLocale", [a]) if a.name.is_none() && !a.spread => {
                let (v, ty) = self.expr(line, &a.value)?;
                if ty != Ty::Str {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "isLocale() with a value that isn't text",
                        String::new(),
                    );
                    return None;
                }
                self.uses_locale = true;
                Some((
                    E::Binary(BinOp::Identical, Box::new(E::Locale), Box::new(v), Ty::Str),
                    Ty::Bool,
                ))
            }
            _ => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    &format!("app()->{method}() with these arguments"),
                    String::new(),
                );
                None
            }
        }
    }

    /// `Note::query()->where(..)->orderBy(..)->get()` as (model, links), if it is a model query.
    /// A query chain's model struct, its PHP class and its links, in order.
    fn query_chain<'e>(&self, e: &'e Expr) -> Option<(String, String, QueryLinks<'e>)> {
        let mut links = Vec::new();
        let mut cur = e;
        loop {
            match cur {
                Expr::MethodCall {
                    object,
                    method,
                    args,
                    nullsafe: false,
                } => {
                    links.push((method.as_str(), args.as_slice()));
                    cur = object;
                }
                Expr::StaticCall {
                    class,
                    method,
                    args,
                } => {
                    let model = self.ctx.structs.get(class)?.clone();
                    if !QUERY_STARTS.contains(&method.as_str()) {
                        return None;
                    }
                    links.push((method.as_str(), args.as_slice()));
                    links.reverse();
                    if links.len() > 1
                        && links.iter().all(|(m, _)| {
                            QUERY_STARTS.contains(m)
                                || QUERY_LINKS.contains(m)
                                || QUERY_ENDS.contains(m)
                        })
                    {
                        return Some((model, class.clone(), links));
                    }
                    return None;
                }
                _ => return None,
            }
        }
    }

    fn query(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        let (model, class, links) = self.query_chain(e)?;
        let fields = self.ctx.fields.get(&model).cloned().unwrap_or_default();
        // `$hidden` leaves a column out of the model's JSON only: PHP's `where()` and `orderBy()`
        // on one are plain SQL, so a filter or an order may name it (`argument`), as a handler's
        // query does (`query_link`). A value the query returns (`get([..])`) names the visible
        // fields alone.
        let hidden = self.hidden_query_columns(&model);
        let field = |t: &mut Self, col: &Expr, argument: bool| -> Option<String> {
            let Expr::Str(c) = col else {
                t.gap(
                    line,
                    GapClass::NotYet,
                    "query on a computed column",
                    String::new(),
                );
                return None;
            };
            let f = names::ident(c);
            if fields.iter().any(|(n, _, _)| *n == f) {
                Some(f)
            } else if let Some((_, name)) =
                hidden.iter().find(|(column, _)| argument && column == c)
            {
                Some(name.clone())
            } else {
                t.gap(
                    line,
                    GapClass::NotYet,
                    "query on a column the model doesn't map",
                    format!("`{model}::{c}`"),
                );
                None
            }
        };
        let (mut filters, mut order, mut limit, mut terminal) =
            (Vec::new(), Vec::new(), None, None);
        let mut connection: Option<String> = None;
        let last = links.len() - 1;
        // PHP's `where()` asks for null with `is null`, and fails for it with an ordering.
        // Neither target compares a column with a value of another type.
        let compared = |t: &mut Self, name: &str, ty: &Ty| -> Option<()> {
            if t.ctx.mode != Mode::Middleware {
                return Some(());
            }
            let column = fields.iter().find(|(f, ..)| f == name).map(|(_, x, _)| x);
            if matches!(
                (column, ty),
                (Some(FieldType::Text), Ty::Int | Ty::Float | Ty::Bool)
                    | (
                        Some(FieldType::I16 | FieldType::I32 | FieldType::I64),
                        Ty::Str | Ty::Float | Ty::Bool
                    )
                    | (Some(FieldType::Bool), Ty::Str | Ty::Int | Ty::Float)
            ) {
                t.gap(
                    line,
                    GapClass::NotYet,
                    "middleware query with a value of another type than the column",
                    format!("`{model}::{name}`: {ty:?}"),
                );
                return None;
            }
            if matches!(ty, Ty::Opt(_)) {
                t.gap(
                    line,
                    GapClass::NotYet,
                    "middleware query with a value that may be null",
                    "check it against null first (`if (! $value) abort(...)`)".to_owned(),
                );
                return None;
            }
            Some(())
        };
        for (i, (m, args)) in links.iter().enumerate() {
            let pos = |n: usize| Expr::positional(args, n);
            match (*m, args.len()) {
                ("query", 0) => {}
                ("on", 1) if i == 0 => match pos(0) {
                    Some(Expr::Str(c)) => {
                        connection = Some(self.connection_read(line, &class, c)?);
                    }
                    _ => {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            "Model::on() with a computed connection",
                            String::new(),
                        );
                        return None;
                    }
                },
                ("where", 2) => {
                    let f = field(self, pos(0)?, true)?;
                    let (v, ty) = self.expr(line, pos(1)?)?;
                    compared(self, &f, &ty)?;
                    filters.push((f, "eq", float_binding(v.for_column(), &ty)));
                }
                ("where", 3) => {
                    let f = field(self, pos(0)?, true)?;
                    let op = match pos(1) {
                        Some(Expr::Str(o)) => match o.as_str() {
                            "=" => "eq",
                            "!=" | "<>" => "ne",
                            "<" => "lt",
                            "<=" => "le",
                            ">" => "gt",
                            ">=" => "ge",
                            _ => {
                                self.gap(
                                    line,
                                    GapClass::NotYet,
                                    "where() with an unsupported operator",
                                    format!("`{o}`"),
                                );
                                return None;
                            }
                        },
                        _ => {
                            self.gap(
                                line,
                                GapClass::NotYet,
                                "where() with a computed operator",
                                String::new(),
                            );
                            return None;
                        }
                    };
                    let (v, ty) = self.expr(line, pos(2)?)?;
                    compared(self, &f, &ty)?;
                    let v = v.for_column();
                    filters.push((f, op, float_binding(v, &ty)));
                }
                ("orderBy", 1) => order.push((field(self, pos(0)?, true)?, false)),
                ("orderBy", 2) => {
                    let Some(desc) = pos(1).and_then(descending) else {
                        self.gap(line, GapClass::NotYet, ORDER_DIRECTION, String::new());
                        return None;
                    };
                    order.push((field(self, pos(0)?, true)?, desc));
                }
                ("orderByDesc", 1) => order.push((field(self, pos(0)?, true)?, true)),
                ("latest", 0) => {
                    order.push((field(self, &Expr::Str("created_at".into()), true)?, true))
                }
                ("oldest", 0) => {
                    order.push((field(self, &Expr::Str("created_at".into()), true)?, false))
                }
                ("latest", 1) => order.push((field(self, pos(0)?, true)?, true)),
                ("oldest", 1) => order.push((field(self, pos(0)?, true)?, false)),
                ("limit" | "take", 1) => match pos(0) {
                    Some(Expr::Int(n)) => limit = Some(*n),
                    _ => {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            "limit() with a computed count",
                            String::new(),
                        );
                        return None;
                    }
                },
                ("get", 0) if i == last => terminal = Some(QueryEnd::Get),
                ("get", 1) if i == last => {
                    let Some(Expr::Array(items)) = pos(0) else {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            "get() with computed columns",
                            String::new(),
                        );
                        return None;
                    };
                    let mut cols = Vec::new();
                    for item in items {
                        let name = field(self, &item.value, false)?;
                        // `field` takes a literal only: the column as PHP names it.
                        let Expr::Str(column) = &item.value else {
                            return None;
                        };
                        cols.push((name, column.clone()));
                    }
                    terminal = Some(QueryEnd::GetFields(cols));
                }
                ("first", 0) if i == last => terminal = Some(QueryEnd::First),
                ("firstOrFail", 0) if i == last => terminal = Some(QueryEnd::FirstOrFail),
                ("count", 0) if i == last => terminal = Some(QueryEnd::Count),
                ("exists", 0) if i == last => terminal = Some(QueryEnd::Exists),
                (other, n) => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        &format!("Eloquent ->{other}() with {n} argument(s)"),
                        String::new(),
                    );
                    return None;
                }
            }
        }
        let Some(terminal) = terminal else {
            self.gap(
                line,
                GapClass::NotYet,
                "query builder kept as a value",
                "the query isn't run where it's built".to_owned(),
            );
            return None;
        };
        let ty = match &terminal {
            QueryEnd::Get => Ty::Models(model.clone()),
            QueryEnd::GetFields(_) => Ty::Json,
            QueryEnd::First => Ty::OptModel(model.clone()),
            QueryEnd::FirstOrFail => Ty::Model(model.clone()),
            QueryEnd::Count => Ty::Int,
            QueryEnd::Exists => Ty::Bool,
        };
        let query = E::Query {
            model,
            class,
            filters,
            order,
            limit,
            terminal,
        };
        Some((
            match connection {
                Some(c) => E::OnConnection(c, Box::new(query)),
                None => query,
            },
            ty,
        ))
    }

    /// Why an expression isn't translated: a package, a dynamic feature, or not yet.
    fn classify(&self, e: &Expr) -> (GapClass, String) {
        let mut found: Option<(GapClass, String)> = None;
        // A closure's statements are its own: what is inside one (a `tenant()` in a
        // `DB::transaction()` callback) doesn't make the call that takes it a package's.
        tx::visit_outside_closures(e, &mut |x| {
            if found.as_ref().is_some_and(|f| f.0 != GapClass::NotYet) {
                return;
            }
            let hit = match x {
                Expr::Call(name, _) if matches!(name.as_str(), "tenancy" | "tenant") => Some((
                    GapClass::ThirdParty,
                    "This use of stancl/tenancy (`tenancy()`/`tenant()`) depends on state in the PHP request that a separate bridge call cannot access.".to_owned(),
                )),
                Expr::Call(name, _) if matches!(name.as_str(), "call_user_func" | "call_user_func_array" | "compact" | "extract") => Some((
                    GapClass::Dynamic,
                    format!("`{name}()` resolves names at run time"),
                )),
                // A middleware's own `$next(...)` is the pipeline, not dynamic PHP: running it and
                // then changing its response isn't translated yet.
                Expr::VarCall(name, _) if Some(name) == self.next_var.as_ref() => Some((
                    GapClass::NotYet,
                    "the middleware changes the response `$next` returns; only `return $next($request);` is translated so far".to_owned(),
                )),
                Expr::VarCall(name, _) => Some((
                    GapClass::Dynamic,
                    format!("`${name}(...)` calls whatever the variable holds at run time"),
                )),
                Expr::Unsupported(what) if what.contains("dynamic") || what.contains("variable variable") => Some((
                    GapClass::Dynamic,
                    format!("{what}: resolved at run time"),
                )),
                Expr::VarStaticCall { var, method, .. } => Some((
                    GapClass::Dynamic,
                    format!("dynamic static call `${var}::{method}()`: resolved at run time"),
                )),
                Expr::StaticCall { class, .. } | Expr::New { class, .. } | Expr::ClassName(class)
                    if class.starts_with("Filament\\") || class.starts_with("Livewire\\") =>
                {
                    Some((
                        GapClass::ThirdParty,
                        format!("The generator has no mapping for this use of `{class}`. The bridge cannot render Filament or Livewire components."),
                    ))
                }
                Expr::StaticCall { class, .. } | Expr::New { class, .. } if class.starts_with("Stancl\\") => Some((
                    GapClass::ThirdParty,
                    format!("`{class}` uses a stancl/tenancy operation the generator cannot translate."),
                )),
                // A model PHP keeps (`models::Output::kept`): why.
                Expr::StaticCall { class, .. } | Expr::New { class, .. } => self
                    .ctx
                    .app
                    .and_then(|a| a.kept_models.get(class))
                    .map(|why| {
                        (
                            GapClass::NotYet,
                            format!("`{class}`: PHP keeps the model: {why}"),
                        )
                    }),
                _ => None,
            };
            if let Some(h) = hit {
                found = Some(h);
            }
        });
        found.unwrap_or((GapClass::NotYet, String::new()))
    }

    /// A short name for an untranslated construct, used to group gaps.
    fn describe(&self, e: &Expr) -> String {
        describe(e)
    }
}

pub fn describe(e: &Expr) -> String {
    match e {
        Expr::Call(name, _) => format!("{name}()"),
        Expr::StaticCall { class, method, .. } => format!("{}::{method}()", names::basename(class)),
        Expr::New { class, .. } => format!("new {}", names::basename(class)),
        Expr::MethodCall { object, method, .. } => match &**object {
            Expr::Var(v) if v == "this" => format!("$this->{method}()"),
            Expr::Prop {
                object: inner,
                name,
                ..
            } if php::is_this(inner) => format!("$this->{name}->{method}()"),
            Expr::Var(v) if v == "request" => format!("$request->{method}()"),
            Expr::Call(n, _) => format!("{n}()->{method}()"),
            Expr::StaticCall {
                class, method: m, ..
            } => format!("{}::{m}()->{method}()", names::basename(class)),
            Expr::MethodCall { .. } => format!("->…->{method}()"),
            _ => format!("->{method}()"),
        },
        Expr::Prop { object, name, .. } => match &**object {
            Expr::Var(v) if v == "this" => format!("$this->{name}"),
            _ => format!("->{name}"),
        },
        Expr::Assign { op, .. } => format!("assignment ({op:?})"),
        Expr::Closure(_) => "closure".to_owned(),
        Expr::Match { .. } => "match".to_owned(),
        Expr::Throw(inner) => match &**inner {
            Expr::New { class, .. } => format!("throw new {}", names::basename(class)),
            _ => "throw".to_owned(),
        },
        Expr::Ternary { .. } => "ternary".to_owned(),
        Expr::Binary(op, ..) => format!("binary {op:?}"),
        Expr::Unary(op, _) => format!("unary {op:?}"),
        Expr::Isset(_) => "isset()".to_owned(),
        Expr::Empty(_) => "empty()".to_owned(),
        Expr::Index(..) => "array access".to_owned(),
        Expr::Unsupported(what) => what.clone(),
        Expr::VarCall(name, _) => format!("${name}()"),
        Expr::VarStaticCall { var, method, .. } => format!("${var}::{method}()"),
        Expr::Var(v) => format!("${v}"),
        Expr::ClassConst(class, name) => format!("{}::{name}", names::basename(class)),
        Expr::Const(name) => name.clone(),
        Expr::StaticProp { class, name } => format!("{}::${name}", names::basename(class)),
        Expr::ClassName(class) => format!("{}::class", names::basename(class)),
        Expr::Interp(_) => "string interpolation".to_owned(),
        Expr::Array(_) => "array literal".to_owned(),
        Expr::Str(_) | Expr::Int(_) | Expr::Float(_) | Expr::Bool(_) | Expr::Null => {
            "literal".to_owned()
        }
    }
}

/// The data key that carries the locale into a view: no template variable can name it.
pub const VIEW_LOCALE: &str = "cognate::locale";

/// The locale methods of `app()` and the `App` facade that are translated.
const LOCALE_METHODS: &[&str] = &["getLocale", "currentLocale", "isLocale"];

/// `app()` with no arguments: the application.
fn is_app(e: &Expr) -> bool {
    matches!(e, Expr::Call(n, a) if n == "app" && a.is_empty())
}

/// The `App` facade.
fn is_app_facade(class: &str) -> bool {
    class == "Illuminate\\Support\\Facades\\App" || class == "App"
}

/// The argument of `App::setLocale($x)` / `app()->setLocale($x)`.
fn set_locale_arg(e: &Expr) -> Option<&Expr> {
    let (method, args) = match e {
        Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } if is_app(object) => (method, args),
        Expr::StaticCall {
            class,
            method,
            args,
        } if is_app_facade(class) => (method, args),
        _ => return None,
    };
    if method != "setLocale" || args.len() != 1 || args[0].name.is_some() || args[0].spread {
        return None;
    }
    Some(&args[0].value)
}

fn stmt_kind(s: &Stmt) -> String {
    match s {
        Stmt::Foreach { .. } => "foreach".to_owned(),
        Stmt::While { .. } => "while".to_owned(),
        Stmt::Try { .. } => "try/catch".to_owned(),
        Stmt::Echo(..) => "echo".to_owned(),
        Stmt::Unset(..) => "unset".to_owned(),
        Stmt::Break(_) | Stmt::Continue(_) => "break/continue".to_owned(),
        _ => "statement".to_owned(),
    }
}

/// PHP string and number functions with a direct Rust counterpart. PHP 8's `strtolower`,
/// `strtoupper` and `ucfirst` change ASCII letters only, like Rust's `to_ascii_*`; `strlen`
/// counts bytes, like `str::len`.
const STRING_FUNCTIONS: &[&str] = &[
    "trim",
    "ltrim",
    "rtrim",
    "strtolower",
    "strtoupper",
    "mb_strtolower",
    "mb_strtoupper",
    "strlen",
    "ucfirst",
    "mb_substr",
    "str_contains",
    "str_starts_with",
    "str_ends_with",
    "max",
    "min",
    "abs",
];

/// A query's method calls, in order: name and arguments.
type QueryLinks<'e> = Vec<(&'e str, &'e [php::Arg])>;

/// Static calls that start an Eloquent query.
const QUERY_STARTS: &[&str] = &[
    "query",
    "on",
    "where",
    "orderBy",
    "orderByDesc",
    "latest",
    "oldest",
];
/// Builder methods the translator maps.
const QUERY_LINKS: &[&str] = &[
    "where",
    "orderBy",
    "orderByDesc",
    "latest",
    "oldest",
    "limit",
    "take",
];
/// Methods that run the query.
const QUERY_ENDS: &[&str] = &["get", "first", "firstOrFail", "count", "exists"];

/// Preserve the operand type when a simple query or forceFill drops its type metadata.
/// Only a float requires the same column conversion as the full query builder.
fn float_binding(value: E, ty: &Ty) -> E {
    let optional = match ty {
        Ty::Float => false,
        Ty::Opt(inner) if **inner == Ty::Float => true,
        _ => return value,
    };
    E::App(Box::new(AppE::Column {
        value: Box::new(value),
        col: ColTy {
            ty: FieldType::F64,
            nullable: optional,
            from_opt: optional,
            encrypted: false,
        },
    }))
}

fn field_ty(ft: &FieldType) -> Option<Ty> {
    Some(match ft {
        FieldType::I16 | FieldType::I32 | FieldType::I64 => Ty::Int,
        FieldType::F32 | FieldType::F64 => Ty::Float,
        FieldType::Bool => Ty::Bool,
        FieldType::Text => Ty::Str,
        FieldType::Json => Ty::Json,
        _ => return None,
    })
}

/// PHP's whole number for a column narrower than 64 bits (`integer` on PostgreSQL).
fn int_binding(value: E, ft: &FieldType) -> E {
    if !matches!(ft, FieldType::I16 | FieldType::I32) {
        return value;
    }
    E::App(Box::new(AppE::Column {
        value: Box::new(value),
        col: ColTy {
            ty: ft.clone(),
            nullable: false,
            from_opt: false,
            encrypted: false,
        },
    }))
}

/// Whether a service's type is PHP's untyped value (an array, `mixed`): what the body holds as
/// JSON.
fn untyped(t: &php_ir::Ty) -> bool {
    matches!(t, php_ir::Ty::Value | php_ir::Ty::Null)
        || matches!(t, php_ir::Ty::Obj(c) if c.kind == php_ir::ClassKind::Unknown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_written_direction_orders_a_query() {
        let text = |d: &str| descending(&Expr::Str(d.into()));
        assert_eq!(text("desc"), Some(true));
        assert_eq!(text("DESC"), Some(true));
        assert_eq!(text("asc"), Some(false));
        assert_eq!(text("Asc"), Some(false));
        assert_eq!(text("down"), None);
        assert_eq!(text(" desc"), None);
        assert_eq!(text(""), None);
        assert_eq!(descending(&Expr::Null), None);
        assert_eq!(descending(&Expr::Var("dir".into())), None);
    }

    #[test]
    fn only_a_written_flag_makes_in_array_strict() {
        let strict = |third: Option<Expr>| {
            let args: Vec<php::Arg> = [Expr::Int(1), Expr::Array(Vec::new())]
                .into_iter()
                .chain(third)
                .map(|value| php::Arg {
                    name: None,
                    value,
                    spread: false,
                })
                .collect();
            strict_argument(&args)
        };
        assert_eq!(strict(None), Some(false));
        assert_eq!(strict(Some(Expr::Bool(true))), Some(true));
        assert_eq!(strict(Some(Expr::Bool(false))), Some(false));
        assert_eq!(strict(Some(Expr::Int(1))), None);
        assert_eq!(strict(Some(Expr::Var("strict".into()))), None);
    }

    fn ctx<'a>(
        structs: &'a BTreeMap<String, String>,
        names: &'a BTreeMap<String, String>,
    ) -> Ctx<'a> {
        Ctx {
            structs,
            fields: BTreeMap::new(),
            relations: BTreeMap::new(),
            route_names: names,
            views: None,
            mode: Mode::Handler,
            this_props: BTreeMap::new(),
            file: "routes/web.php".into(),
            lang: None,
            services: None,
            injected: BTreeMap::new(),
            app: None,
            class: None,
            returns: None,
            global: false,
            tenant_routes: false,
            host_params: Vec::new(),
        }
    }

    #[test]
    fn writes_end_a_guard_prefix() {
        let file = php::parse(
            b"<?php
function f($n, $q) {
    abort_if($n === null, 404);
    $x = Note::find(1);
    $x->update(['a' => 1]);
    $this->tickets->start('a');
    Note::query()->where('id', 1)->delete();
    dispatch(new Job());
    DB::table('notes')->get();
    return $x;
}
",
        );
        let f = &file.functions[0];
        let mut injected = BTreeMap::new();
        injected.insert("tickets".to_owned(), "App\\Tickets".to_owned());
        let writes: Vec<bool> = f.body.iter().map(|s| php_writes(s, &injected)).collect();
        assert_eq!(
            writes,
            vec![false, false, true, true, true, true, true, false]
        );
    }

    #[test]
    fn literal_closure_is_translated() {
        let file = php::parse(b"<?php\nRoute::get('/', fn () => ['app' => 'diff-fixture']);\n");
        let f = file.closures()[0];
        let (s, n) = (BTreeMap::new(), BTreeMap::new());
        let (body, counts) = translate(&ctx(&s, &n), f, &[], None, None, &RouteBinds::default());
        let Body::Translated(t) = body else {
            panic!("{body:?}")
        };
        assert_eq!(t.stmts.len(), 1);
        assert_eq!(counts.translated, counts.expressions);
    }

    #[test]
    fn only_floating_point_operands_need_the_float_column_writer() {
        let text = E::Var("digest".into(), Ty::Str);
        assert_eq!(float_binding(text.clone(), &Ty::Str), text);
        for ty in [Ty::Float, Ty::Opt(Box::new(Ty::Float))] {
            let value = E::Var("weight".into(), ty.clone());
            let E::App(binding) = float_binding(value.clone(), &ty) else {
                panic!("missing float binding");
            };
            let AppE::Column { value: v, col } = *binding else {
                panic!("expected column");
            };
            assert_eq!(*v, value);
            assert_eq!(col.ty, FieldType::F64);
            assert_eq!(col.from_opt, matches!(ty, Ty::Opt(_)));
        }
    }

    #[test]
    fn a_returned_float_is_text_unless_json_is_requested() {
        let file = php::parse(
            b"<?php
Route::get('/plain', fn () => 1.5);
Route::get('/json', fn () => response()->json(1.5, 201));
",
        );
        let (s, n) = (BTreeMap::new(), BTreeMap::new());
        let bodies: Vec<_> = file
            .closures()
            .into_iter()
            .map(|f| {
                let (body, _) = translate(&ctx(&s, &n), f, &[], None, None, &RouteBinds::default());
                let Body::Translated(t) = body else {
                    panic!("{body:?}")
                };
                t.stmts
            })
            .collect();
        assert_eq!(
            bodies,
            vec![
                vec![S::Return(E::Text {
                    value: Box::new(E::App(Box::new(AppE::Php {
                        op: "float_text",
                        args: vec![E::Float(1.5)],
                    }))),
                    status: 200,
                })],
                vec![S::Return(E::JsonResponse {
                    value: Box::new(E::ToJson(Box::new(E::Float(1.5)))),
                    status: 201,
                    content: false,
                })],
            ]
        );
    }

    #[test]
    fn absent_optional_route_parameters() {
        let file = php::parse(
            b"<?php
function f(string $kind = 'all', int $page = 1, ?string $shelf = null, $any = 'x', int $n = 2, string $none, ?int $count = null, string $code = 7) {}
",
        );
        let p = &file.functions[0].params;
        let uri = |u: &[&str]| u.iter().map(|s| (*s).to_owned()).collect::<Vec<String>>();
        let none: &[(String, serde_json::Value)] = &[];
        let one = uri(&["x?"]);
        let not_here = |a: Absent| matches!(a, Absent::NotHere(_));
        // The handler's own defaults.
        assert_eq!(
            absent_of(&p[0], 0, 0, false, &one, Some(none), true),
            Absent::Text("all".into())
        );
        assert_eq!(
            absent_of(&p[1], 0, 0, false, &one, Some(none), true),
            Absent::Int(1)
        );
        assert_eq!(
            absent_of(&p[2], 0, 0, false, &one, Some(none), true),
            Absent::Null
        );
        assert!(not_here(absent_of(
            &p[2],
            0,
            0,
            false,
            &one,
            Some(none),
            false
        )));
        assert_eq!(
            absent_of(&p[3], 0, 0, false, &one, Some(none), true),
            Absent::Text("x".into())
        );
        assert!(not_here(absent_of(
            &p[5],
            0,
            0,
            false,
            &one,
            Some(none),
            true
        )));
        assert_eq!(
            absent_of(&p[6], 0, 0, false, &one, Some(none), true),
            Absent::Null
        );
        assert!(not_here(absent_of(
            &p[6],
            0,
            0,
            false,
            &one,
            Some(none),
            false
        )));
        assert!(not_here(absent_of(
            &p[7],
            0,
            0,
            false,
            &one,
            Some(none),
            true
        )));
        // A required URI parameter, a model, facts without the route's defaults.
        assert_eq!(
            absent_of(&p[0], 0, 0, false, &uri(&["x", "y?"]), Some(none), true),
            Absent::Required
        );
        assert!(not_here(absent_of(
            &p[0],
            0,
            0,
            true,
            &one,
            Some(none),
            true
        )));
        assert!(not_here(absent_of(&p[0], 0, 0, false, &one, None, true)));
        // The route's defaults: by position, so only when they are its first optional parameters.
        let d = |pairs: &[(&str, serde_json::Value)]| -> Vec<(String, serde_json::Value)> {
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), v.clone()))
                .collect()
        };
        let text = |s: &str| serde_json::Value::String(s.to_owned());
        let kind = uri(&["kind?"]);
        assert_eq!(
            absent_of(
                &p[0],
                0,
                0,
                false,
                &kind,
                Some(&d(&[("kind", text("top"))])),
                true
            ),
            Absent::Text("top".into())
        );
        assert!(not_here(absent_of(
            &p[0],
            0,
            0,
            false,
            &kind,
            Some(&d(&[("source", text("a"))])),
            true
        )));
        assert_eq!(
            absent_of(
                &p[0],
                1,
                1,
                false,
                &uri(&["id", "kind?"]),
                Some(&d(&[("id", text("0")), ("kind", text("b"))])),
                true
            ),
            Absent::Text("b".into())
        );
        let page = uri(&["page?"]);
        assert_eq!(
            absent_of(
                &p[1],
                0,
                0,
                false,
                &page,
                Some(&d(&[("page", text("12"))])),
                true
            ),
            Absent::Int(12)
        );
        assert_eq!(
            absent_of(
                &p[1],
                0,
                0,
                false,
                &page,
                Some(&d(&[("page", serde_json::json!(5))])),
                true
            ),
            Absent::Int(5)
        );
        assert!(not_here(absent_of(
            &p[1],
            0,
            0,
            false,
            &page,
            Some(&d(&[("page", text("07"))])),
            true
        )));
        assert!(not_here(absent_of(
            &p[1],
            0,
            0,
            false,
            &page,
            Some(&d(&[("page", text("1.5"))])),
            true
        )));
        // A handler that takes its route parameters in another order than the URI's.
        assert!(not_here(absent_of(
            &p[0],
            1,
            0,
            false,
            &uri(&["a?", "b?"]),
            Some(none),
            true
        )));
        assert_eq!(php_int("-12"), Some(-12));
        assert_eq!(php_int("0"), Some(0));
        assert_eq!(php_int("-0"), None);
        assert_eq!(php_int(""), None);
    }

    #[test]
    fn null_reads_a_translation_covers() {
        let body = |src: &str| {
            php::parse(format!("<?php\nfunction f($x) {{ {src} }}\n").as_bytes()).functions[0]
                .body
                .clone()
        };
        assert!(null_reads_translated(
            &body("return 'a'.$x.' '.($x ?? 'n');"),
            "x"
        ));
        assert!(null_reads_translated(&body("return \"a{$x}\";"), "x"));
        assert!(null_reads_translated(
            &body("if ($x === null) { return 'n'; } return 'a'.$x;"),
            "x"
        ));
        assert!(null_reads_translated(&body("return 'none';"), "x"));
        assert!(!null_reads_translated(&body("return strlen($x);"), "x"));
        assert!(!null_reads_translated(
            &body("$x = 'b'; return 'a'.$x;"),
            "x"
        ));
        assert!(!null_reads_translated(&body("return $x;"), "x"));
    }

    #[test]
    fn route_parameters_must_equal_the_routes_by_position() {
        let mut s = BTreeMap::new();
        s.insert("App\\Models\\Post".to_owned(), "Post".to_owned());
        let n = BTreeMap::new();
        let none: &[(String, serde_json::Value)] = &[];
        let uri = |u: &[&str]| u.iter().map(|s| (*s).to_owned()).collect::<Vec<String>>();
        let run = |c: &Ctx<'_>, src: &str, u: &[String]| {
            let file = php::parse(format!("<?php\nRoute::get('x', {src});\n").as_bytes());
            translate(
                c,
                file.closures()[0],
                u,
                Some(none),
                None,
                &RouteBinds::default(),
            )
            .0
        };
        let gap = |b: &Body| match b {
            Body::Stub(stub) => stub.gaps.iter().any(|g| {
                g.construct == "route parameters that don't equal the route's by position"
            }),
            Body::Translated(_) => false,
        };
        let c = ctx(&s, &n);
        let ab = uri(&["a", "b"]);
        // Positional equality holds: translated.
        let b = run(&c, "fn (string $a, string $b) => $a.$b", &ab);
        assert!(matches!(b, Body::Translated(_)), "{b:?}");
        // The request between two route parameters: the container injects it, the route's
        // values go to the others in order.
        let b = run(
            &c,
            "fn (string $a, \\Illuminate\\Http\\Request $r, string $b) => $a.$b",
            &ab,
        );
        assert!(matches!(b, Body::Translated(_)), "{b:?}");
        // Another order, fewer parameters than the route, a variadic one.
        assert!(gap(&run(&c, "fn (string $b, string $a) => $a.$b", &ab)));
        assert!(gap(&run(&c, "fn (string $b) => $b", &ab)));
        assert!(gap(&run(&c, "fn (string $a, string ...$b) => $a", &ab)));
        // A model-bound parameter out of order (`{a}/{post}` on `(Post $post, string $a)`).
        assert!(gap(&run(
            &c,
            "fn (\\App\\Models\\Post $post, string $a) => $a",
            &uri(&["a", "post"])
        )));
        // The domain's parameters come first: a handler with route parameters doesn't hold.
        let mut h = ctx(&s, &n);
        h.host_params = vec!["account".to_owned()];
        assert!(gap(&run(&h, "fn (string $id) => $id", &uri(&["id"]))));
        let b = run(&h, "fn () => 'x'", &uri(&["id"]));
        assert!(matches!(b, Body::Translated(_)), "{b:?}");
    }

    #[test]
    fn view_without_an_app_is_a_gap() {
        let file =
            php::parse(b"<?php\nRoute::get('/', function () { return view('welcome'); });\n");
        let f = file.closures()[0];
        let (s, n) = (BTreeMap::new(), BTreeMap::new());
        let (body, _) = translate(&ctx(&s, &n), f, &[], None, None, &RouteBinds::default());
        let Body::Stub(stub) = body else { panic!() };
        assert_eq!(stub.gaps[0].construct, "Blade view");
    }

    #[test]
    fn an_int_parameter_is_coerced_before_the_body_validates() {
        let (s, n) = (BTreeMap::new(), BTreeMap::new());
        let none: &[(String, serde_json::Value)] = &[];
        let input = ir::Input {
            name: "TallyInput".to_owned(),
            php: String::new(),
            source: String::new(),
            fields: Vec::new(),
            auth: ir::Authorization::Authenticated {
                derived_from: Vec::new(),
            },
            untranslated: Vec::new(),
            rules: ir::PhpRules::default(),
        };
        let run = |hint: &str| {
            let file = php::parse(
                format!(
                    "<?php\nRoute::get('x/{{n}}', function (\\Illuminate\\Http\\Request $request, {hint} $n) {{ $data = $request->validate(['a' => 'required']); return 'n='.$n; }});\n"
                )
                .as_bytes(),
            );
            let (body, _) = translate(
                &ctx(&s, &n),
                file.closures()[0],
                &["n".to_owned()],
                Some(none),
                Some(("tally_inputs", "TallyInput", &input)),
                &RouteBinds::default(),
            );
            let Body::Translated(t) = body else {
                panic!("{body:?}")
            };
            t
        };
        // PHP coerces `$n` at the call, so its TypeError comes before the body's 422: the
        // handler takes the request and validates after the coercion.
        let t = run("int");
        assert!(
            matches!(t.params.last(), Some(HParam::Request { mutable: false })),
            "{:?}",
            t.params
        );
        assert!(
            matches!(&t.stmts[0], S::Let { name, value: E::App(a), .. }
                if name == "n" && matches!(&**a, AppE::Php { op: "route_int", .. })),
            "{:?}",
            t.stmts
        );
        assert!(
            matches!(&t.stmts[1], S::Let { name, value: E::App(a), .. }
                if name == "data" && matches!(&**a, AppE::Validated { .. })),
            "{:?}",
            t.stmts
        );
        // A text parameter has nothing to coerce: the input is validated as the handler's
        // last parameter.
        let t = run("string");
        assert!(
            matches!(t.params.last(), Some(HParam::Valid { var, .. }) if var == "data"),
            "{:?}",
            t.params
        );
    }
}
