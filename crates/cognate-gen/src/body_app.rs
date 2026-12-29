//! What a handler reaches beyond its own body (generators v0.6): the controller's own helper
//! methods (`$this->ensureOpen(..)`), the app's models' static methods and local scopes, the
//! app's services that use Eloquent, the request's attributes and input, `validate()` anywhere,
//! `throw` of the app's exceptions, model reads through relations and model writes.
//!
//! Each of these is translated by the same rules as a handler body, into a typed function in
//! `src/app_code.rs` (one per PHP method, translated once, on first use) or into the statement
//! itself. A PHP method that can't be translated in full makes its caller's statement a gap with
//! the callee's first gap as evidence: nothing is guessed, nothing falls back to PHP.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use super::writes::Write;
use super::{
    Counts, Ctx, E, InputRead, Mode, ORDER_DIRECTION, S, T, Ty, descending, field_ty,
    strict_argument,
};
use crate::config::{self, ConnectionName};
use crate::hooks;
use crate::ir::{self, FieldType, RelationKind};
use crate::models::OwnConnection;
use crate::names;
use crate::php::{self, BinOp, Expr, Stmt, UnOp};
use crate::report::{Gap, GapClass};
use crate::written_list;

/// Whether a PHP value of type `ty` may be a text.
fn may_be_text(ty: &Ty) -> bool {
    match ty {
        Ty::Opt(inner) => may_be_text(inner),
        Ty::Int
        | Ty::Float
        | Ty::Bool
        | Ty::Null
        | Ty::Model(_)
        | Ty::OptModel(_)
        | Ty::Models(_)
        | Ty::KeyedModels(_)
        | Ty::Time
        | Ty::Obj(..)
        | Ty::Exc(_)
        | Ty::PhpUser
        | Ty::Record(_)
        | Ty::Groups(_)
        | Ty::Page(_) => false,
        _ => true,
    }
}

/// A validated input struct: (module, name, field types).
type InputEntry = (String, String, BTreeMap<String, Ty>);
/// A translated branch: its condition, statements and the variables after it.
type Branch = (Option<E>, Vec<S>, BTreeMap<String, Ty>);
/// Where a query starts: the model, the filters that tie it, the model it goes through.
type QueryStart = (String, Vec<(String, &'static str, E)>, Option<(E, bool)>);

/// What the app-level translation shares between bodies: the facts, the models, the request
/// attributes the app's middleware set, and the functions translated so far.
pub struct AppCtx<'a> {
    pub facts: &'a crate::facts::Facts,
    /// The app's value classes that hold models, as structs of `src/app_code.rs` (generators
    /// v0.10), by PHP class.
    pub records: RefCell<BTreeMap<String, RecordDef>>,
    /// PHP model class -> Rust struct.
    pub structs: &'a BTreeMap<String, String>,
    /// Rust struct -> the generated model.
    pub models: BTreeMap<String, ir::Model>,
    /// PHP model class -> why PHP keeps it (`models::Output::kept`): a gap on code that uses it
    /// names the reason.
    pub kept_models: BTreeMap<String, String>,
    /// Never exposed to the model registry, including polymorphic relations.
    pub(crate) query_only: &'a [ir::Model],
    /// The schema's driver, when the caller supplied a schema.
    pub(crate) driver: Option<ir::Driver>,
    /// Laravel Rust checks the text of SQLite date casts at serialization time.
    pub(crate) sqlite_date_json: bool,
    /// PHP classes needed as tables for scalar aggregates, never as row values.
    pub(crate) aggregate_tables: RefCell<BTreeSet<String>>,
    pub route_names: &'a BTreeMap<String, String>,
    pub lang: Option<&'a ir::Lang>,
    pub services: Option<&'a crate::services::Catalog>,
    /// `$request->attributes->set(name, ..)` in translated middleware: name -> type. A name set
    /// with two types is left out (its reads stay gaps).
    pub attributes: RefCell<BTreeMap<String, Option<Ty>>>,
    /// Validated input structs by `file:line` of their `validate()` call: (module, name, fields).
    pub inputs: RefCell<BTreeMap<String, InputEntry>>,
    /// Each input struct's request keys, in the order of its rules (`validate()`'s array).
    pub input_keys: RefCell<BTreeMap<String, Vec<String>>>,
    /// The values an input's `unique` rules leave out ([`ir::PhpRules::ignored`]), by its name.
    pub ignored: RefCell<BTreeMap<String, Vec<Expr>>>,
    /// The keys of an input whose files the handler may read ([`super::upload::files`]), by its
    /// name.
    pub input_files: RefCell<BTreeMap<String, Vec<String>>>,
    /// `config()` keys translated bodies read (added to `crate::services::php_config`, which
    /// `crate::php::php_config` reads).
    pub config_keys: RefCell<std::collections::BTreeSet<String>>,
    /// Package calls wired through the bridge (`adapter_call`), for the manifest and the report.
    pub adapters: super::adapters::Adapters,
    /// The app's own session guard, as the handler being translated sees it (`body_login.rs`).
    pub guard: RefCell<super::login::Guard>,
    /// Where the app or a package changes how the gate answers (`body_gate.rs`), once asked.
    pub gate_hooks: std::cell::OnceCell<Option<String>>,
    /// Code beside the handlers may load a relation on the logged-in user (`body_loads.rs`),
    /// once asked.
    pub user_loaded: std::cell::OnceCell<bool>,
    /// A translated handler reads the user of the app's own guard, or logs in or out.
    pub own_login: std::cell::Cell<bool>,
    /// The generated app issues or reads the app's API tokens.
    pub own_tokens: std::cell::Cell<bool>,
    /// Session guards bodies ask the PHP app about (`Auth::guard('name')`), for the PHP side's
    /// `cognate-bridge.auth.guards`.
    pub php_guards: RefCell<BTreeSet<String>>,
    /// The app's queue connections, read once a translated body dispatches a job
    /// (`src/queueing.rs`, `body_tx.rs`).
    pub queue: RefCell<Option<ir::QueueConfig>>,
    /// stancl/tenancy's `QueueTenancyBootstrapper` in `config/tenancy.php` (its location): jobs
    /// carry the tenant they were dispatched in and run in it (`tx::queue_tenancy`).
    pub queue_tenancy: Option<String>,
    /// The jobs whose body isn't generated, by PHP class, each with its first gap: known from an
    /// earlier pass, as a job is translated after the code that sends it.
    pub failing_jobs: BTreeMap<String, crate::report::Gap>,
    /// The PHP classes of the jobs translated bodies send.
    pub sent_jobs: RefCell<BTreeSet<String>>,
    /// Container resolutions of a class computed at run time that the generator couldn't prove
    /// (`resolve.rs`): their review entries and `needs_decision` questions.
    pub reviews: RefCell<Vec<crate::report::Review>>,
    pub questions: RefCell<Vec<crate::report::Decision>>,
    /// The decisions file's answers for `resolve:` and `cache:` units, and the ones applied.
    pub resolve_answers: RefCell<Vec<crate::decisions::Decision>>,
    pub resolve_decided: RefCell<Vec<crate::report::Decided>>,
    /// A handler or one of the app's functions runs in a tenant (`tenancy()->initialize()`,
    /// `$tenant->run()`): the crate needs the bridge's tenant functions.
    pub tenant_used: std::cell::Cell<bool>,
    /// Attributes translated bodies read on a PHP guard user (`cognate-bridge.auth.attributes`).
    pub guard_attributes: RefCell<BTreeSet<String>>,
    /// A translated function reads the request it runs in (`crate::request_context`).
    pub request_context: std::cell::Cell<bool>,
    /// A translated query has a `like` clause (`crate::php::like`).
    pub likes: std::cell::Cell<bool>,
    /// The keys `$request->key` reads.
    pub request_properties: std::cell::RefCell<std::collections::BTreeSet<String>>,
    /// A translated body answers with a paginator (`crate::http::page`).
    pub pages: std::cell::Cell<bool>,
    pub pivot_writes: std::cell::Cell<bool>,
    pub pivots: std::cell::Cell<bool>,
    /// The web routes keep PHP's session through the bridge (`target::bridge::php_session_used`).
    pub php_session: bool,
    /// A handler's redirect reads or writes the session (`body_redirect.rs`).
    pub redirect_session: std::cell::Cell<bool>,
    /// A handler redirects to the page a guest was sent to the login from.
    pub pulls_intended: std::cell::Cell<bool>,
    /// The provider model classes of the PHP guards whose users translated bodies read.
    pub guard_classes: RefCell<BTreeSet<String>>,
    /// A body sends a request with Laravel's `Http` client (`body_http.rs`): the crate gets
    /// `src/http_client.rs`.
    pub http_client: std::cell::Cell<bool>,
    /// The PHP app's cache store, proved from its sources (`crate::cache_store`, v0.12).
    pub cache: crate::cache_store::Proof,
    /// A translated body reads or writes the PHP app's cache store: the crate gets
    /// `src/php_cache.rs`.
    pub cache_used: std::cell::Cell<bool>,
    /// Methods translated from a rewritten copy instead of the app's source, by
    /// `Class::method`: (file, class, method). An event listener takes the event's properties as
    /// its parameters (`body_events.rs`).
    pub overrides: RefCell<BTreeMap<String, (String, php::Class, php::FunctionLike)>>,
    fns: RefCell<BTreeMap<String, AppFn>>,
    names: RefCell<BTreeSet<String>>,
    busy: RefCell<BTreeSet<String>>,
    /// The names strings of the app's source hold, for an eager load's (`body_loads.rs`).
    pub(super) eager_names: std::cell::OnceCell<BTreeSet<String>>,
}

/// Eloquent's base class: a parameter of this type takes any of the app's models.
const ELOQUENT_MODEL: &str = "Illuminate\\Database\\Eloquent\\Model";

/// A PHP method translated into a function of `src/app_code.rs`.
#[derive(Debug, Clone)]
pub struct AppFn {
    /// `App\Http\Controllers\KitchenController::ensureOpen`.
    pub key: String,
    /// The Rust function.
    pub rust: String,
    /// `file:line` of the PHP method.
    pub source: String,
    pub params: Vec<FnParam>,
    pub ret: Ty,
    /// The function takes the request (`Request $request` in PHP).
    pub request: Option<usize>,
    /// The function takes the request's locale.
    pub locale: bool,
    pub body: Result<Vec<S>, Vec<Gap>>,
    /// The function is translated up to a guard prefix and answers 501 from there.
    pub cut: Option<super::Cut>,
    /// Paths of a function translated in full that fail closed at run time (`body_tx.rs`): its
    /// unit and its callers' stay `partial`.
    pub runtime_gaps: Vec<Gap>,
    /// Paths that fail closed only when the function runs inside its caller's transaction.
    pub tx_runtime_gaps: Vec<Gap>,
    /// What the body does statement by statement, for the 501s its callers may answer after a
    /// write (`late.rs`); empty for a function that isn't translated in full.
    pub parts: Vec<crate::late::Part>,
    /// The function may leave a stancl/tenancy tenant initialized for its caller: its own
    /// `tenancy()->initialize()`, or a call of a function that may. PHP's `tenancy()` keeps
    /// a tenant for the rest of the request, so the code after the call runs in it.
    pub tenant: bool,
    /// The relations it loads on the models it takes and returns.
    pub loads: super::loads::Loads,
    pub counts: Counts,
}

#[derive(Debug, Clone)]
pub struct FnParam {
    pub name: String,
    pub ty: Ty,
    /// A model the function writes (`$m->save()`, `->update()`, ...): passed as `&mut`, so the
    /// caller's model changes as PHP's object does.
    pub by_ref: bool,
    /// The PHP default, translated (a literal), for calls that leave it out.
    pub default: Option<E>,
    /// `Illuminate\Http\Request`.
    pub request: bool,
}

impl<'a> AppCtx<'a> {
    pub fn new(
        facts: &'a crate::facts::Facts,
        structs: &'a BTreeMap<String, String>,
        models: &[ir::Model],
        route_names: &'a BTreeMap<String, String>,
        services: Option<&'a crate::services::Catalog>,
    ) -> Self {
        AppCtx {
            facts,
            structs,
            models: models.iter().map(|m| (m.name.clone(), m.clone())).collect(),
            kept_models: BTreeMap::new(),
            query_only: &[],
            driver: None,
            sqlite_date_json: false,
            aggregate_tables: RefCell::new(BTreeSet::new()),
            route_names,
            lang: Some(&facts.lang().lang),
            services,
            attributes: RefCell::new(BTreeMap::new()),
            inputs: RefCell::new(BTreeMap::new()),
            input_keys: RefCell::new(BTreeMap::new()),
            ignored: RefCell::new(BTreeMap::new()),
            input_files: RefCell::new(BTreeMap::new()),
            config_keys: RefCell::new(BTreeSet::new()),
            adapters: super::adapters::Adapters::default(),
            guard: RefCell::new(super::login::Guard::default()),
            gate_hooks: std::cell::OnceCell::new(),
            user_loaded: std::cell::OnceCell::new(),
            own_login: std::cell::Cell::new(false),
            own_tokens: std::cell::Cell::new(false),
            php_guards: RefCell::new(BTreeSet::new()),
            queue: RefCell::new(None),
            queue_tenancy: super::tx::queue_tenancy(facts),
            failing_jobs: BTreeMap::new(),
            sent_jobs: RefCell::new(BTreeSet::new()),
            reviews: RefCell::new(Vec::new()),
            questions: RefCell::new(Vec::new()),
            resolve_answers: RefCell::new(Vec::new()),
            resolve_decided: RefCell::new(Vec::new()),
            tenant_used: std::cell::Cell::new(false),
            guard_attributes: RefCell::new(BTreeSet::new()),
            request_context: std::cell::Cell::new(false),
            likes: std::cell::Cell::new(false),
            request_properties: std::cell::RefCell::default(),
            pages: std::cell::Cell::new(false),
            pivot_writes: std::cell::Cell::new(false),
            pivots: std::cell::Cell::new(false),
            php_session: false,
            redirect_session: std::cell::Cell::new(false),
            pulls_intended: std::cell::Cell::new(false),
            records: RefCell::new(BTreeMap::new()),
            guard_classes: RefCell::new(BTreeSet::new()),
            http_client: std::cell::Cell::new(false),
            cache: crate::cache_store::prove(facts),
            cache_used: std::cell::Cell::new(false),
            overrides: RefCell::new(BTreeMap::new()),
            fns: RefCell::new(BTreeMap::new()),
            names: RefCell::new(BTreeSet::new()),
            busy: RefCell::new(BTreeSet::new()),
            eager_names: std::cell::OnceCell::new(),
        }
    }

    /// Records the attributes a translated middleware sets.
    pub fn record_attributes(&self, stmts: &[S]) {
        fn walk(stmts: &[S], out: &mut Vec<(String, Ty)>) {
            for s in stmts {
                match s {
                    S::SetAttribute(n, _, ty) => out.push((n.clone(), ty.clone())),
                    S::If {
                        branches,
                        otherwise,
                    } => {
                        for (_, b) in branches {
                            walk(b, out);
                        }
                        if let Some(o) = otherwise {
                            walk(o, out);
                        }
                    }
                    S::LetSome { otherwise, .. } => walk(otherwise, out),
                    S::InTenant { body, .. } => walk(body, out),
                    _ => {}
                }
            }
        }
        let mut found = Vec::new();
        walk(stmts, &mut found);
        let mut attrs = self.attributes.borrow_mut();
        for (name, ty) in found {
            let ty = match ty {
                Ty::Model(m) => Ty::Model(m),
                Ty::Json => Ty::Json,
                Ty::Str => Ty::Str,
                _ => {
                    attrs.insert(name, None);
                    continue;
                }
            };
            match attrs.get(&name) {
                None => {
                    attrs.insert(name, Some(ty));
                }
                Some(Some(prev)) if *prev == ty => {}
                _ => {
                    attrs.insert(name, None);
                }
            }
        }
    }

    /// The functions translated so far, in a stable order.
    pub fn functions(&self) -> Vec<AppFn> {
        self.fns.borrow().values().cloned().collect()
    }

    pub(super) fn model(&self, name: &str) -> Option<&ir::Model> {
        self.models.get(name)
    }

    /// The body of the function `rust` (its generated name), if it is translated.
    pub(super) fn body_of(&self, rust: &str) -> Option<Vec<S>> {
        let fns = self.fns.borrow();
        let f = fns.values().find(|f| f.rust == rust)?;
        f.body.as_ref().ok().cloned()
    }

    /// The function `rust` (its generated name), what it loads.
    pub(super) fn loads_of(&self, rust: &str) -> Option<super::loads::Loads> {
        self.fns
            .borrow()
            .values()
            .find(|f| f.rust == rust)
            .map(|f| f.loads.clone())
    }

    /// The relation `relation` of the generated model `model` (a Rust struct) when it points at
    /// a model PHP keeps (`models::Output::kept`), so the generated model hasn't got it: the
    /// evidence for a gap on its use, naming why PHP keeps that model.
    pub(super) fn kept_relation(&self, model: &str, relation: &str) -> Option<String> {
        let class = &self.model(model)?.class;
        let rel = self
            .facts
            .models
            .iter()
            .find(|m| &m.class == class)?
            .relations
            .iter()
            .find(|r| r.name == relation)?;
        let why = self.kept_models.get(&rel.related)?;
        Some(format!(
            "`{model}::{relation}()` -> `{}`: PHP keeps the model: {why}",
            rel.related
        ))
    }
}

/// The Rust type an attribute value is stored as.
pub fn attribute_rust(ty: &Ty) -> String {
    match ty {
        Ty::Model(m) => format!("crate::models::{m}"),
        Ty::Json => "serde_json::Value".to_owned(),
        _ => "String".to_owned(),
    }
}

/// One of the app's value classes that holds models (generators v0.10): its constructor only
/// promotes its parameters, one of them a model or a collection of models (a services struct
/// can't hold one: it holds PHP values). A struct of `src/app_code.rs`; `new X(..)` fills it,
/// `$x->prop` reads a field, and a method that returns one expression is that expression with
/// `$this` and the parameters put in.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordDef {
    pub fqn: String,
    /// The Rust struct (`src/app_code.rs`).
    pub name: String,
    pub fields: Vec<RecordField>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecordField {
    pub php: String,
    pub rust: String,
    pub ty: Ty,
}

/// The Rust type of a record of PHP class `fqn`.
pub fn record_type(fqn: &str) -> String {
    format!(
        "crate::app_code::{}",
        names::type_name(names::basename(fqn))
    )
}

/// `e` with `$this` and the parameters replaced (`map`), when it has none of the nodes a
/// one-expression method can't be inlined with (closures, assignments, `$this` left over).
fn substitute(e: &Expr, map: &BTreeMap<String, Expr>) -> Option<Expr> {
    let s = |x: &Expr| substitute(x, map);
    let sb = |x: &Expr| substitute(x, map).map(Box::new);
    let args = |a: &[php::Arg]| -> Option<Vec<php::Arg>> {
        a.iter()
            .map(|x| {
                Some(php::Arg {
                    name: x.name.clone(),
                    value: substitute(&x.value, map)?,
                    spread: x.spread,
                })
            })
            .collect()
    };
    Some(match e {
        Expr::Var(v) => match map.get(v) {
            Some(x) => x.clone(),
            None if v == "this" => return None,
            None => e.clone(),
        },
        Expr::Str(_)
        | Expr::Int(_)
        | Expr::Float(_)
        | Expr::Bool(_)
        | Expr::Null
        | Expr::ClassName(_)
        | Expr::ClassConst(..)
        | Expr::Const(_) => e.clone(),
        Expr::Interp(parts) => Expr::Interp(parts.iter().map(s).collect::<Option<_>>()?),
        Expr::Array(items) => Expr::Array(
            items
                .iter()
                .map(|i| {
                    Some(php::ArrayItem {
                        key: match &i.key {
                            Some(k) => Some(s(k)?),
                            None => None,
                        },
                        value: s(&i.value)?,
                        spread: i.spread,
                    })
                })
                .collect::<Option<_>>()?,
        ),
        Expr::Call(f, a) => Expr::Call(f.clone(), args(a)?),
        Expr::MethodCall {
            object,
            method,
            args: a,
            nullsafe,
        } => Expr::MethodCall {
            object: sb(object)?,
            method: method.clone(),
            args: args(a)?,
            nullsafe: *nullsafe,
        },
        Expr::StaticCall {
            class,
            method,
            args: a,
        } if !matches!(
            class.to_ascii_lowercase().as_str(),
            "self" | "static" | "parent"
        ) =>
        {
            Expr::StaticCall {
                class: class.clone(),
                method: method.clone(),
                args: args(a)?,
            }
        }
        Expr::Prop {
            object,
            name,
            nullsafe,
        } => Expr::Prop {
            object: sb(object)?,
            name: name.clone(),
            nullsafe: *nullsafe,
        },
        Expr::Index(o, k) => Expr::Index(
            sb(o)?,
            match k {
                Some(k) => Some(sb(k)?),
                None => None,
            },
        ),
        Expr::New { class, args: a } => Expr::New {
            class: class.clone(),
            args: args(a)?,
        },
        Expr::Binary(op, l, r) => Expr::Binary(*op, sb(l)?, sb(r)?),
        Expr::Unary(op, x) => Expr::Unary(*op, sb(x)?),
        Expr::Ternary {
            cond,
            then,
            otherwise,
        } => Expr::Ternary {
            cond: sb(cond)?,
            then: match then {
                Some(t) => Some(sb(t)?),
                None => None,
            },
            otherwise: sb(otherwise)?,
        },
        Expr::Isset(xs) => Expr::Isset(xs.iter().map(s).collect::<Option<_>>()?),
        Expr::Empty(x) => Expr::Empty(sb(x)?),
        _ => return None,
    })
}

/// Eloquent builder methods that run the query (or write): a chain that ends in one isn't a
/// builder kept as a value.
const QUERY_RUNS: &[&str] = &[
    "get",
    "first",
    "firstOrFail",
    "find",
    "findOrFail",
    "findMany",
    "count",
    "exists",
    "doesntExist",
    "pluck",
    "sum",
    "value",
    "max",
    "min",
    "avg",
    "average",
    "paginate",
    "simplePaginate",
    "cursorPaginate",
    "create",
    "insert",
    "update",
    "delete",
    "increment",
    "decrement",
    "all",
    "firstOrCreate",
    "firstOrNew",
    "updateOrCreate",
    "sole",
    "chunk",
    "chunkById",
    "each",
    "cursor",
    "lazy",
    "toArray",
    "toSql",
    "upsert",
    "forceDelete",
];

/// `e` with every `$var` replaced by `with` (generators v0.10: a query builder variable inlined
/// into its one use). `None` when `$var` is assigned, or read inside a closure.
fn replace_var(e: &Expr, var: &str, with: &Expr) -> Option<Expr> {
    let r = |x: &Expr| replace_var(x, var, with);
    let rb = |x: &Expr| replace_var(x, var, with).map(Box::new);
    let args = |a: &[php::Arg]| -> Option<Vec<php::Arg>> {
        a.iter()
            .map(|x| {
                Some(php::Arg {
                    name: x.name.clone(),
                    value: replace_var(&x.value, var, with)?,
                    spread: x.spread,
                })
            })
            .collect()
    };
    let mentions = |x: &Expr| {
        let mut hit = false;
        php::visit_expr(x, &mut |n| {
            if matches!(n, Expr::Var(v) if v == var) {
                hit = true;
            }
        });
        hit
    };
    Some(match e {
        Expr::Var(v) if v == var => with.clone(),
        Expr::Closure(f) => {
            let mut hit = f.uses.iter().any(|u| u == var);
            for s in &f.body {
                php::visit_stmt(s, &mut |n| {
                    if matches!(n, Expr::Var(v) if v == var) {
                        hit = true;
                    }
                });
            }
            if hit {
                return None;
            }
            e.clone()
        }
        Expr::Assign { op, target, value } => {
            if mentions(target) {
                return None;
            }
            Expr::Assign {
                op: *op,
                target: target.clone(),
                value: rb(value)?,
            }
        }
        Expr::Interp(parts) => Expr::Interp(parts.iter().map(r).collect::<Option<_>>()?),
        Expr::Array(items) => Expr::Array(
            items
                .iter()
                .map(|i| {
                    Some(php::ArrayItem {
                        key: match &i.key {
                            Some(k) => Some(r(k)?),
                            None => None,
                        },
                        value: r(&i.value)?,
                        spread: i.spread,
                    })
                })
                .collect::<Option<_>>()?,
        ),
        Expr::Call(f, a) => Expr::Call(f.clone(), args(a)?),
        Expr::VarCall(f, a) if f != var => Expr::VarCall(f.clone(), args(a)?),
        Expr::MethodCall {
            object,
            method,
            args: a,
            nullsafe,
        } => Expr::MethodCall {
            object: rb(object)?,
            method: method.clone(),
            args: args(a)?,
            nullsafe: *nullsafe,
        },
        Expr::StaticCall {
            class,
            method,
            args: a,
        } => Expr::StaticCall {
            class: class.clone(),
            method: method.clone(),
            args: args(a)?,
        },
        Expr::Prop {
            object,
            name,
            nullsafe,
        } => Expr::Prop {
            object: rb(object)?,
            name: name.clone(),
            nullsafe: *nullsafe,
        },
        Expr::Index(o, k) => Expr::Index(
            rb(o)?,
            match k {
                Some(k) => Some(rb(k)?),
                None => None,
            },
        ),
        Expr::New { class, args: a } => Expr::New {
            class: class.clone(),
            args: args(a)?,
        },
        Expr::Binary(op, l, rr) => Expr::Binary(*op, rb(l)?, rb(rr)?),
        Expr::Unary(op, x) => Expr::Unary(*op, rb(x)?),
        Expr::Ternary {
            cond,
            then,
            otherwise,
        } => Expr::Ternary {
            cond: rb(cond)?,
            then: match then {
                Some(t) => Some(rb(t)?),
                None => None,
            },
            otherwise: rb(otherwise)?,
        },
        Expr::Isset(xs) => Expr::Isset(xs.iter().map(r).collect::<Option<_>>()?),
        Expr::Empty(x) => Expr::Empty(rb(x)?),
        Expr::Match { subject, arms } => Expr::Match {
            subject: rb(subject)?,
            arms: arms
                .iter()
                .map(|a| {
                    Some(php::MatchArm {
                        conditions: match &a.conditions {
                            Some(cs) => Some(cs.iter().map(r).collect::<Option<_>>()?),
                            None => None,
                        },
                        value: r(&a.value)?,
                    })
                })
                .collect::<Option<_>>()?,
        },
        Expr::Throw(x) => Expr::Throw(rb(x)?),
        other if mentions(other) => return None,
        other => other.clone(),
    })
}

/// Statements with every `$var` replaced by `with` ([`replace_var`]).
fn replace_var_stmts(stmts: &[Stmt], var: &str, with: &Expr) -> Option<Vec<Stmt>> {
    stmts
        .iter()
        .map(|s| {
            Some(match s {
                Stmt::Expr(l, e) => Stmt::Expr(*l, replace_var(e, var, with)?),
                Stmt::Return(l, e) => Stmt::Return(
                    *l,
                    match e {
                        Some(e) => Some(replace_var(e, var, with)?),
                        None => None,
                    },
                ),
                Stmt::If {
                    line,
                    branches,
                    otherwise,
                } => Stmt::If {
                    line: *line,
                    branches: branches
                        .iter()
                        .map(|(c, b)| {
                            Some((replace_var(c, var, with)?, replace_var_stmts(b, var, with)?))
                        })
                        .collect::<Option<_>>()?,
                    otherwise: match otherwise {
                        Some(o) => Some(replace_var_stmts(o, var, with)?),
                        None => None,
                    },
                },
                Stmt::Echo(l, xs) => Stmt::Echo(
                    *l,
                    xs.iter()
                        .map(|x| replace_var(x, var, with))
                        .collect::<Option<_>>()?,
                ),
                Stmt::Break(_) | Stmt::Continue(_) => s.clone(),
                // A loop or a `try` could run the chain more than once, or not in order: left as
                // it is (the builder stays a gap).
                _ => {
                    let mut hit = false;
                    php::visit_stmt(s, &mut |n| {
                        if matches!(n, Expr::Var(v) if v == var) {
                            hit = true;
                        }
                    });
                    if hit {
                        return None;
                    }
                    s.clone()
                }
            })
        })
        .collect()
}

/// How many times `$var` is read in an expression.
fn var_reads(e: &Expr, var: &str) -> usize {
    let mut n = 0;
    php::visit_expr(e, &mut |x| {
        if matches!(x, Expr::Var(v) if v == var) {
            n += 1;
        }
    });
    n
}

/// The model a `Collection<K, Model>` / `Collection<Model>` docblock names for parameter `name`
/// (`@param Collection<string, Parcel> $byLabel`), resolved among the app's models.
fn collection_model(doc: &str, name: &str, structs: &BTreeMap<String, String>) -> Option<String> {
    let var = format!("${name}");
    let line = doc
        .lines()
        .find(|l| l.contains("@param") && l.split_whitespace().any(|w| w == var))?;
    let ty = line.split("@param").nth(1)?.split(&var).next()?.trim();
    let inner = ty.strip_prefix("Collection<")?.strip_suffix('>')?;
    let model = inner.rsplit(',').next()?.trim().trim_start_matches('\\');
    if model.contains('\\') {
        return structs.get(model).cloned();
    }
    let found: Vec<&String> = structs
        .iter()
        .filter(|(fqn, _)| names::basename(fqn) == model)
        .map(|(_, s)| s)
        .collect();
    match found.as_slice() {
        [one] => Some((*one).clone()),
        _ => None,
    }
}

/// What the container does for one class of an [`AppE::ClassDispatch`].
#[derive(Debug, Clone, PartialEq)]
pub enum DispatchArm {
    /// Its constructor builds it (no arguments; it may throw).
    Build(crate::php_ir::ClassRef),
    /// The container throws: PHP's exception class and message.
    Fail(String, String),
}

/// App-level expressions (`E::App`).
#[derive(Debug, Clone, PartialEq)]
pub enum AppE {
    /// `Auth::guard('name')->check()` / `guest()` / `id()` on a session guard only the PHP app
    /// logs users in to: the bridge asks PHP with the browser's cookies (`PhpUser` for that
    /// guard). `ask` is `check`, `guest` or `id`.
    PhpGuard { guard: String, ask: &'static str },
    /// The app's own login: its user, `Auth::attempt()`, `login()`, `logout()` (`body_login.rs`).
    Login(super::login::LoginE),
    /// A collection method (`body_coll.rs`).
    ModelColl(Box<super::coll::CollOp>),
    /// `Auth::guard($guard)->user()`: the PHP app's user on that session guard, through the
    /// bridge, with the class of the guard's provider model. `in_request`: read with the
    /// handler's `request`; otherwise from the request the function runs in
    /// (`crate::request_context`).
    GuardUser {
        guard: String,
        class: String,
        in_request: bool,
    },
    /// The attributes PHP's model holds right after a create (`getAttributes()`): the given ones
    /// in order, the foreign key a relation's create sets, `updated_at`, `created_at`, then the
    /// key; each `(attribute, field, kind)` read from the created model `var`.
    RawAttributes {
        var: String,
        attrs: Vec<(String, String, &'static str)>,
        /// Attributes there only when the code set them (`firstOrNew()`'s model, set in a
        /// branch): attribute -> the flag variable that says so (v0.11).
        when: Vec<(String, String)>,
    },
    /// `match var.clone() { Some(var) => some, None => none }`: a branch that reads an optional
    /// variable as the value it holds.
    MatchSome {
        var: String,
        some: Box<E>,
        none: Box<E>,
        /// The text must also be one PHP calls true (not `""` or `"0"`).
        truthy_text: bool,
    },
    /// A guard user's key (`getKey()`), class (`::class`) or attribute (`getAttribute('x')`).
    GuardUserGet {
        of: Box<E>,
        what: &'static str,
        name: String,
    },
    /// A translated function of `src/app_code.rs`.
    Call {
        function: String,
        args: Vec<E>,
        /// Pass the request (`&mut request`) at this position.
        request: Option<usize>,
        locale: bool,
        /// The callee may leave a tenant initialized (`AppFn::tenant`, app-fn-tenant): the code after the
        /// call runs in it. Such a call is always the whole value of a statement of a handler's
        /// or function's own block (`T::tenant_call_refused`, `tenant_call_shape`).
        tenant: bool,
    },
    /// `$request->attributes->get('name')`: an `Option<T>` for a model, the value or null for
    /// JSON.
    Attribute { name: String, ty: Ty },
    /// `$request->attributes->has('name')`.
    HasAttribute(String),
    /// `$request->validate([...])` where it stands: the input struct (full path).
    Validated {
        path: String,
        /// What its `unique` rules leave out, as text.
        ignored: Vec<E>,
    },
    /// `$request->query('key')`: the query string's value after the global middleware.
    QueryParam(String),
    /// `$request->route('name')`: the matched route's parameter, as text.
    RouteParam(String),
    /// The text a route's model binding queries: the matched route's parameter.
    RouteKey(String),
    /// `$request->ip()`.
    ClientIp,
    /// `url($path)`: the absolute URL, from the request's scheme and host.
    Url(Box<E>),
    /// `$request->validate([...])` as the array PHP returns: the input struct (full path)
    /// validates, then the keys of its rules the request has, as the global middleware left them.
    ValidatedJson {
        path: String,
        keys: Vec<String>,
        ignored: Vec<E>,
    },
    /// An uploaded file (`body_upload.rs`).
    Upload(super::upload::Upload),
    /// `$request->safe()->only([...])` and `except([...])`: the validated input `of`, and the rule
    /// keys of it that are left, in the order PHP gives them (those the request hasn't got are
    /// left out).
    ValidatedPick { of: Box<E>, keys: Vec<String> },
    /// No value yet of a variable of this optional type.
    NoneOf(Ty),
    /// An object the container gives a body: a container singleton the app's service providers
    /// fill, as they left it (`booted`: its `cognate_booted()`), or a new object (its constructor
    /// without arguments).
    Booted {
        class: crate::php_ir::ClassRef,
        booted: bool,
    },
    /// `app($class)` over classes the generator proved (generators v0.10): the container
    /// builds the one the string names, as an object of their common interface (`iface`).
    ClassDispatch {
        class: Box<E>,
        iface: crate::php_ir::ClassRef,
        arms: Vec<(String, DispatchArm)>,
    },
    /// `$request->input('key')`'s value, `None` when the request doesn't have the key
    /// (`crate::http::middleware::input_value`).
    InputValue(String),
    /// What `->paginate()`'s paginator knows besides its models, as JSON (`body_page.rs`): the
    /// total rows (-1: a `simplePaginate()`, which doesn't count), the call's `$perPage` (0: the model's own), the pages beside the current one,
    /// whether it carries the request's query, and its links' words.
    PageState {
        total: Box<E>,
        per_page: Box<E>,
        sides: i64,
        query: bool,
        previous: Box<E>,
        next: Box<E>,
    },
    /// `new X(..)` of a record: the struct with its fields.
    RecordNew {
        ty: String,
        fields: Vec<(String, E)>,
    },
    /// `$x->prop` of a record: a copy of the field.
    RecordField { base: Box<E>, field: String },
    /// `new X(..)` of one of the app's exceptions with literal arguments, as the error PHP
    /// throws.
    Exception(crate::exceptions::ExcNew),
    /// The exception a `catch` took, thrown again (the variable the catch bound).
    Rethrow(String),
    /// A runtime operation of `src/php.rs` (PHP's semantics on JSON values and conversions).
    Php { op: &'static str, args: Vec<E> },
    /// A belongs-to or has-one read (`$post->author`): the related model, or `None`.
    Related {
        of: Box<E>,
        of_optional: bool,
        target: String,
        /// For belongs-to: (this model's foreign key field, nullable, the target's owner key
        /// field); for has-one: (the target's foreign key field, nullable, this model's local
        /// key field).
        kind: RelationKind,
        fk: String,
        fk_nullable: bool,
        other: String,
        /// Without the rows PHP soft-deleted.
        soft: bool,
    },
    /// A field of an optional model, `$x?->field`: `None` when the model is.
    OptField {
        of: Box<E>,
        field: String,
        nullable: bool,
        widen: bool,
        /// A time field: the Rust target reads the column time's point in time.
        time: bool,
        json: bool,
    },
    /// A field of a model that may be missing, read without `?->`: PHP's warning on null
    /// (`ErrorException`) when it is.
    MustField {
        of: Box<E>,
        field: String,
        widen: bool,
        copy: bool,
        /// The column is nullable: the field is an `Option`.
        nullable: bool,
        /// A time field: the Rust target reads the column time's point in time.
        time: bool,
        json: bool,
    },
    /// A field of a model, widened to `i64` (`i16`/`i32` columns).
    Widen(Box<E>, bool),
    /// A query on a model.
    Query(Box<AppQuery>),
    /// A relation an eager load (`with()`) filled, read (v0.11): `(*of.field).clone()` (a
    /// belongs-to or has-one, an optional model), `of.field.to_vec()` (a has-many). `of_optional`:
    /// `of` may be null (`?->`).
    Loaded {
        of: Box<E>,
        of_optional: bool,
        field: String,
        many: bool,
        /// A belongs-to whose field isn't optional (`BelongsTo<T>`): wrapped in `Some`.
        wrap: bool,
    },
    /// A model, or a list of them, with the relations a view reads on it that weren't loaded yet:
    /// PHP loads each where the view reads it.
    ViewLoad {
        value: Box<E>,
        many: bool,
        /// Each relation path as its steps: the model and the relation's field.
        paths: Vec<LoadPath>,
        /// The relations among them whose query has an order or a condition, as such a query.
        clauses: LoadClauses,
    },
    /// `Model::create([...])`, `$parent->rel()->create([...])`.
    Create {
        model: String,
        fields: Vec<(String, E)>,
        /// What PHP's model holds after it (`body_created.rs`).
        held: Option<super::created::Held>,
        /// The fields written only when the request sent them (`body_mass.rs`).
        sent: super::mass::Sent,
    },
    /// JSON of a model the body created: PHP's attributes, `columns` in their order, without the
    /// model's other columns (`left`), then its loaded relations. `when`: a flag, only when it is
    /// true; an upsert as `of` gives its own.
    Held {
        of: Box<E>,
        columns: Vec<String>,
        left: Vec<String>,
        when: Option<Box<E>>,
        /// The columns it has only when the request sent them.
        sent: super::mass::Sent,
        /// The ones that stand later when it didn't.
        moved: super::mass::Moved,
    },
    /// A model passed to a function that writes it: `&mut`, as PHP passes the object.
    RefMut { var: String, model: String },
    /// `firstOrCreate($find, $values)` / `updateOrCreate($find, $values)` on a model, a query or a
    /// relation, with the observers of each path (`body_upsert.rs`).
    Upsert(Box<super::upsert::Upsert>),
    /// A value converted into a column's Rust type (`i32`, `Option<T>`, an encrypted text, ...).
    Column { value: Box<E>, col: ColTy },
    /// `$list->map(fn ($x) => ...)->values()->all()` over models, as a JSON list.
    MapModels {
        list: Box<E>,
        var: String,
        body: Box<E>,
    },
    /// `$m->fresh()`.
    Fresh { model: String, of: Box<E> },
    /// `$request->getPreferredLanguage($locales)` (Symfony's rules).
    PreferredLanguage(Box<E>),
    /// `$x?->...` on a model that may be null: the body with the model as `cognate_of`, or `None`.
    OptChain { of: Box<E>, body: Box<E> },
    /// `$x?->method()` whose method gives a value that may be null: the body (an `Option`) with
    /// the model as `cognate_of`, or `None`.
    OptThen { of: Box<E>, body: Box<E> },
    /// `now()` as text in PHP's `format()`, or a timestamp column's `isPast()` / `isFuture()`.
    Clock { op: &'static str, args: Vec<E> },
    /// An exception as a value (`body_try.rs`).
    Exc(Box<super::try_::ExcE>),
    /// A collection method on a list of models (`body_loops.rs`).
    Coll(Box<super::loops::CollE>),
}

/// The Rust type of a column a value is written to.
#[derive(Debug, Clone, PartialEq)]
pub struct ColTy {
    pub ty: FieldType,
    pub nullable: bool,
    /// The value given is optional (`Option<T>`) or null.
    pub from_opt: bool,
    /// PHP's `encrypted` cast: encrypt with the app key before writing.
    pub encrypted: bool,
}

/// A query: where it starts, what filters it, how it ends.
#[derive(Debug, Clone, PartialEq)]
pub struct AppQuery {
    pub model: String,
    /// The model's PHP class: `ModelNotFoundException`'s message names it when `findOrFail()` or
    /// `firstOrFail()` finds no row.
    pub class: String,
    /// A named connection (`Model::on('x')`, a model pinned to a connection).
    pub connection: Option<String>,
    /// `(field, op, value)`; `is_null`/`is_not_null` take no value (`E::Null`), `is_in` /
    /// `is_not_in` a JSON list.
    pub filters: Vec<(String, &'static str, E)>,
    /// `where(fn ($q) => $q->where(..)->orWhereNull(..))`: each group is the OR of its clauses
    /// (same shape as `filters`), ANDed with the rest.
    pub groups: Vec<Vec<(String, &'static str, E)>>,
    /// `when($value, fn ($q, $value) => $q->where(..))` (`body_when.rs`).
    pub whens: Vec<When>,
    pub order: Vec<(String, bool)>,
    pub limit: Option<i64>,
    /// The row lock, as laravel-rust's builder methods (`.lock_for_update().skip_locked()`).
    pub lock: Option<&'static str>,
    /// Relations loaded on the result (`with()`).
    pub with: Vec<String>,
    /// The same, as laravel-rust relation descriptors: each path as `(model struct, field)`
    /// steps (v0.11: `.with(Shelf::books.with(Book::author))`).
    pub with_rust: Vec<Vec<(String, String)>>,
    pub end: QEnd,
    /// Optional values a filter compares with a NOT NULL column: (binding, value). PHP's
    /// `where($col, null)` matches no row there, so the query runs only when each is there.
    pub guards: Vec<(String, E, Ty)>,
    /// `findOrFail($key)`: the key as the app gave it, bound once as [`FIND_KEY`] before the
    /// query. The query's key is that binding in its column's form; `ModelNotFoundException`
    /// prints the key as given (`setModel($class, $key)`: `"09"` stays `"09"`).
    pub find_key: Option<(E, Ty)>,
    /// The query has PHP's condition on soft-deleted rows, or the app asked for it without.
    pub soft: bool,
    /// The eager loads whose related model PHP soft-deletes: (the path of the relations' fields,
    /// the related model). `None`: not known.
    pub soft_with: Option<Vec<(String, String)>>,
    /// `withCount()`: each relation's field and, where PHP soft-deletes the related model, that
    /// model: its deleted rows aren't counted.
    pub counts: Vec<(String, Option<String>)>,
}

/// A relation path as its steps: the model and the relation's field.
pub type LoadPath = Vec<(String, String)>;

/// Relations by their path, each with its query's conditions and order.
pub type LoadClauses = Vec<(LoadPath, AppQuery)>;

impl AppQuery {
    /// The rows of a model with no clause of its own yet.
    #[must_use]
    pub fn of(model: &str, class: &str) -> Self {
        Self {
            model: model.to_owned(),
            class: class.to_owned(),
            connection: None,
            filters: Vec::new(),
            groups: Vec::new(),
            whens: Vec::new(),
            order: Vec::new(),
            limit: None,
            lock: None,
            with: Vec::new(),
            with_rust: Vec::new(),
            end: QEnd::Get,
            guards: Vec::new(),
            find_key: None,
            soft: true,
            soft_with: None,
            counts: Vec::new(),
        }
    }

    /// PHP's `SoftDeletingScope`.
    pub fn hide_deleted(&mut self) {
        self.filters
            .push((super::soft::DELETED_AT.to_owned(), "is_null", E::Null));
    }
}

/// The calls a closure `fn ($q) => $q->a()->b()` chains on its parameter, in order.
fn closure_links(f: &php::FunctionLike) -> Option<Vec<(&str, &[php::Arg])>> {
    let [param] = f.params.as_slice() else {
        return None;
    };
    let ([Stmt::Return(_, Some(body))] | [Stmt::Expr(_, body)]) = f.body.as_slice() else {
        return None;
    };
    let mut links: Vec<(&str, &[php::Arg])> = Vec::new();
    let mut cur = body;
    while let Expr::MethodCall {
        object,
        method,
        args,
        nullsafe: false,
    } = cur
    {
        links.push((method.as_str(), args.as_slice()));
        cur = object;
    }
    links.reverse();
    matches!(cur, Expr::Var(v) if *v == param.name).then_some(links)
}

/// One clause a query has only when a value is truthy to PHP: `any` of its filters (one, or a
/// group's), whose optional values `guards` bind as [`AppQuery::guards`] does.
#[derive(Debug, Clone, PartialEq)]
pub struct When {
    pub test: E,
    pub guards: Vec<(String, E, Ty)>,
    pub any: Vec<(String, &'static str, E)>,
}

/// The binding of `findOrFail()`'s key as the app gave it ([`AppQuery::find_key`]).
pub const FIND_KEY: &str = "cognate_find_key";

/// Text into an integer column (`op`: `crate::php::int_from_text` or the one of a value that may
/// be null). A validated value is read as the column's: a JSON body may send the number itself.
fn int_from_text(v: E, op: &'static str) -> E {
    match v {
        E::InputField(of, key, ty, _, or_null) => {
            let int = if matches!(ty, Ty::Opt(_)) {
                Ty::Opt(Box::new(Ty::Int))
            } else {
                Ty::Int
            };
            E::InputField(of, key, int, InputRead::Column, or_null)
        }
        v => E::App(Box::new(AppE::Php { op, args: vec![v] })),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum QEnd {
    Get,
    First,
    FirstOrFail,
    Count,
    Exists,
    /// `find($key)` / `findOrFail($key)`.
    Find(E, bool),
    /// `pluck('col')->all()`: a JSON list.
    Pluck(String),
    /// `pluck()` of a column whose cast PHP runs on each value: `"decrypt"` (`encrypted`),
    /// `"hash"` (`hashed`), `"date"` (`date`, whose JSON is a time).
    PluckCast(String, &'static str),
    /// `get(['id', 'title'])`: only those fields, as JSON objects: each field and its column, the
    /// JSON's key, and whether a `date` cast shows it as a time. `true`: the statement selects
    /// these columns alone, as PHP's does (MySQL, where an index that holds them may give the rows
    /// another order).
    GetFields(Vec<(String, String, bool)>, bool),
    /// `delete()` on a query: the rows it matches deleted, how many (v0.11).
    Delete,
    /// `update([...])` on a query: `(field, value)` written to every row it matches, `updated_at`
    /// included, how many (v0.11).
    Update(Vec<(String, E)>),
    /// Complete literal rows. Both drivers return the affected row count.
    MySqlUpsert(Box<crate::mysql::Upsert>),
    /// `pluck('col')` a loop goes over: the column's values in its own type (v0.11).
    PluckList(String),
    /// The page's rows (`PageState`): `offset(..)->limit(..)->get()`. With `true`, a
    /// `simplePaginate()`: one row more is read, which only tells that another page follows.
    Page(Box<E>, bool),
}

impl QEnd {
    /// Whether the query gives models, which hold what it loads and counts.
    pub fn gives_models(&self) -> bool {
        matches!(
            self,
            QEnd::Get | QEnd::Page(..) | QEnd::First | QEnd::FirstOrFail | QEnd::Find(..)
        )
    }
}

/// App-level statements (`S::App`).
#[derive(Debug, Clone, PartialEq)]
pub enum AppS {
    /// `throw $e`.
    Throw(E),
    /// A value returned from a translated function.
    Return(E),
    /// A response returned from a translated function (a view, JSON, a redirect).
    ReturnResponse(E),
    /// `App::setLocale($x)` in a middleware: the request's locale from here on.
    SetRequestLocale(E),
    /// Replace top-level input keys after Laravel's global input middleware.
    MergeInput(E),
    /// The end of a function returning nothing.
    ReturnVoid,
    /// An expression run for its effect (a call, a write).
    Effect(E),
    /// A variable assigned in every branch of the `if` that follows.
    /// `mutable`: written again after the branches (an island writes it back).
    Declare { name: String, ty: Ty, mutable: bool },
    /// Writes to a model variable (`increment()`, `decrement()`), the variable refreshed but for
    /// a [`ROW_ONLY`] column.
    /// `update([...])` is `Fill`, with its change check.
    Write {
        var: String,
        model: String,
        sets: Vec<(String, &'static str, E)>,
    },
    /// `tenancy()->initialize($tenant)` in a handler: the rest of the body runs in the tenant.
    InTenant { tenant: E, body: Vec<S> },
    /// `DB::transaction(function () use (..) { .. })`: the block in a transaction on the default
    /// connection (`laravel::db::transaction`), its value bound to `bind` (`assign`: a variable
    /// declared before), or dropped.
    Transaction {
        bind: Option<String>,
        assign: bool,
        mutable: bool,
        ret: Ty,
        body: Vec<S>,
        /// The block can end without a `return` (a closure that returns nothing).
        falls_through: bool,
        /// A tenant's `run()` callback instead of a transaction: the tenant model; the block runs
        /// in the tenant (`crate::bridge::run_in`).
        tenant: Option<E>,
    },
    /// `$m->field = $value` / `+=` / `-=` on a model variable: the attribute changes in memory;
    /// `save()` writes it.
    SetField {
        var: String,
        field: String,
        op: &'static str,
        value: E,
    },
    /// The attribute's value before the first change since the model was read or saved (PHP's
    /// `original`), for `save()`'s dirty check.
    Snapshot { var: String, field: String },
    /// `$m->save()`: when a changed attribute differs from its original, the changed ones and
    /// `updated_at` (`touch`) are written, as Eloquent's `performUpdate` writes the dirty ones,
    /// and the `updated` observers run.
    Save {
        var: String,
        model: String,
        fields: Vec<(String, super::upsert::Cmp)>,
        touch: Option<E>,
        on_updated: Vec<E>,
        /// `getChanges()` for the `updated` observers (v0.12, `body_changes.rs`): bound as
        /// `cognate_changes` after the update, with a flag per compared field.
        changes: Option<E>,
    },
    /// `$m->refresh()`: the model read again by its key (PHP's `firstOrFail()`, so a row that is
    /// gone is `ModelNotFoundException` for `class`, without a key).
    Refresh {
        var: String,
        model: String,
        class: String,
    },
    /// `$x = Model::create(..)` / `firstOrCreate(..)` / a query, where the body reads
    /// `$x->wasRecentlyCreated`: the model and whether this call created it.
    LetCreated {
        name: String,
        value: E,
        mutable: bool,
    },
    /// A job dispatched by PHP's rules (`crate::queueing::dispatch`): the job's Rust path and its
    /// fields, `afterCommit` as the job sets it (`None`: the connection decides), the connection
    /// and queue it names, and where PHP dispatches it.
    Dispatch {
        path: String,
        fields: Vec<(String, E)>,
        after_commit: Option<bool>,
        connection: Option<String>,
        queue: Option<String>,
        site: String,
        /// stancl/tenancy's `QueueTenancyBootstrapper` (`tx::queue_tenancy`): the job carries the
        /// key of the tenant it was dispatched in (`tenant_id`).
        tenant: bool,
    },
    /// `try { .. } catch (..) { .. }` (`body_try.rs`).
    Try(Box<super::try_::TryS>),
    /// `foreach` over an array value whose body needs the body rules (`body_loops.rs`).
    ForEachJson(Box<super::loops::ForEachJson>),
    /// `$a[k1][k2] = $v` / `$a[] = $v` on an array variable, by PHP's rules
    /// (`crate::php::json_set`): the keys as JSON values (`None`: `[]`, the next integer key).
    JsonSet {
        var: String,
        keys: Vec<Option<E>>,
        value: E,
    },
    /// `while (cond) { .. }` (and `for`, which the parser writes as one) whose body needs the
    /// body rules.
    While { cond: E, body: Vec<S> },
    /// `$x->m(..)` that writes a model that may be null (`->first()`, generators v0.10): the
    /// body runs on it, PHP's `Error` ("Call to a member function m() on null") when it's null.
    MustSome {
        var: String,
        method: String,
        body: Vec<S>,
    },
    /// `$m = ..->firstOrNew(..)`: the found row or a new model (`body_upsert.rs`).
    DraftNew(Box<super::upsert::DraftNew>),
    /// `$m->save()` of a model `firstOrNew()` gave.
    DraftSave(Box<super::upsert::DraftSave>),
    /// `$m->update([...])`: Eloquent's `fill()->save()`; the values written (with how each is
    /// compared with the attribute it replaces) only when one changed, with `updated_at`
    /// (`touch`), then the `updated` observers.
    Fill {
        var: String,
        model: String,
        sets: Vec<(String, E, super::upsert::Cmp)>,
        touch: Option<E>,
        on_updated: Vec<E>,
        /// As `Save`'s (v0.12).
        changes: Option<E>,
        /// The fields filled only when the request sent them.
        sent: super::mass::Sent,
        /// It fires no event (`saveQuietly()`).
        quiet: bool,
    },
}

impl T<'_, '_> {
    /// What the `unique` rules of the input `name` leave out, as text: a model stands for its key.
    pub(super) fn ignored(&mut self, line: u32, name: &str) -> Option<Vec<E>> {
        let list = self
            .app()
            .and_then(|a| a.ignored.borrow().get(name).cloned());
        let mut out = Vec::new();
        for e in list.unwrap_or_default() {
            let (e, by) = match e {
                Expr::Call(name, args) if name == crate::inputs::IGNORED_BY => match &args[..] {
                    [value, column] => match &column.value {
                        Expr::Str(column) => (value.value.clone(), Some(column.clone())),
                        _ => return None,
                    },
                    _ => return None,
                },
                e => (e, None),
            };
            let model = match &e {
                Expr::Var(v) => match self.vars.get(v) {
                    Some(Ty::Model(m)) => self.app().and_then(|a| a.model(m)),
                    _ => None,
                },
                _ => None,
            };
            let e = match (e, model, by) {
                // Laravel leaves no row out for a value PHP takes as false.
                (e, model, Some(column)) => {
                    let value = if model.is_some() {
                        Expr::Prop {
                            object: Box::new(e),
                            name: column,
                            nullsafe: false,
                        }
                    } else {
                        e
                    };
                    Expr::Ternary {
                        cond: Box::new(Expr::Unary(UnOp::CastString, Box::new(value))),
                        then: None,
                        otherwise: Box::new(Expr::Str("NULL".to_owned())),
                    }
                }
                // The rule compares the model's key with `id`.
                (_, Some(m), None) if m.fields.iter().any(|f| f.key && column_of(f) != "id") => {
                    let what = format!("a key other than `id` of `{}`", m.name);
                    self.app_gap(line, "the row a `unique` rule leaves out", what);
                    return None;
                }
                (e, _, None) => e,
            };
            let e = match e {
                Expr::Var(ref v) => match self.vars.get(v) {
                    Some(Ty::Model(m))
                        if self
                            .app()
                            .and_then(|a| a.model(m))
                            .is_some_and(|m| !m.fields.iter().any(|f| f.key)) =>
                    {
                        Expr::Prop {
                            object: Box::new(Expr::Var(v.clone())),
                            name: "id".to_owned(),
                            nullsafe: false,
                        }
                    }
                    Some(Ty::Int | Ty::Str) => e,
                    _ => {
                        self.app_gap(line, "the row a `unique` rule leaves out", format!("${v}"));
                        return None;
                    }
                },
                _ => e,
            };
            let text = Expr::Binary(
                BinOp::Concat,
                Box::new(Expr::Str(String::new())),
                Box::new(e),
            );
            out.push(self.expr(line, &text)?.0);
        }
        Some(out)
    }

    pub(super) fn app(&self) -> Option<&AppCtx<'_>> {
        self.ctx.app
    }

    pub(super) fn app_gap(&mut self, line: u32, construct: &str, evidence: String) {
        self.gap(line, GapClass::NotYet, construct, evidence);
    }

    /// A model given to a view as `key`: the time columns without a date cast the view shows
    /// (`$key->column` among its `reads`), and those of a relation it reads (`$key->relation`,
    /// whose own reads the view's list doesn't name): a gap each, `true` when there is one.
    pub(super) fn view_uncast_times(
        &mut self,
        line: u32,
        model: &str,
        key: &str,
        reads: &BTreeSet<(String, String)>,
    ) -> bool {
        let Some(app) = self.app() else {
            return false;
        };
        let Some(m) = app.model(model).cloned() else {
            return false;
        };
        let mut found: Vec<String> = Vec::new();
        let mut floats: Vec<String> = Vec::new();
        let mut reals: Vec<String> = Vec::new();
        for (var, prop) in reads {
            if var != key {
                continue;
            }
            if let Some(f) = m.fields.iter().find(|f| column_of(f) == prop.as_str())
                && f.uncast_time.is_some()
            {
                found.push(format!("`${key}->{prop}`"));
                continue;
            }
            if let Some(f) = m.fields.iter().find(|f| column_of(f) == prop.as_str())
                && (f.version_read.is_some() || f.real4)
            {
                if let Some(why) = &f.version_read {
                    floats.push(format!("`${key}->{prop}`: `{}.{prop}`: {why}", m.table));
                }
                if f.real4 {
                    reals.push(format!(
                        "`${key}->{prop}`: `{}.{prop}`: {}",
                        m.table,
                        crate::models::REAL4_WHY
                    ));
                }
                continue;
            }
            for r in m.relations.iter().filter(|r| r.php_name == *prop) {
                let targets: Vec<String> = if app.model(&r.target).is_some() {
                    vec![r.target.clone()]
                } else {
                    app.models.keys().cloned().collect()
                };
                for t in targets {
                    for c in self.uncast_time_serialized(&t) {
                        found.push(format!("`${key}->{prop}`: {c}"));
                    }
                    for c in self.version_read_serialized(&t) {
                        floats.push(format!("`${key}->{prop}`: {c}"));
                    }
                    for c in self.real4_serialized(&t) {
                        reals.push(format!("`${key}->{prop}`: {c}"));
                    }
                }
            }
        }
        for what in &found {
            self.app_gap(
                line,
                "view read of a time column without a date cast",
                format!("{what}: PHP shows the text as stored, and the generated model holds a point in time"),
            );
        }
        for what in &floats {
            self.app_gap(line, VERSION_READ_VIEW, what.clone());
        }
        for what in &reals {
            self.app_gap(line, REAL4_VIEW, what.clone());
        }
        !found.is_empty() || !floats.is_empty() || !reals.is_empty()
    }

    /// The gaps of a use of the value of a column PHP fetches by PHP version
    /// ([`ir::Field::version_read`]) and of a PostgreSQL `real` column ([`ir::Field::real4`]):
    /// `what` is the use (`read`, `pluck()`, ...).
    pub(super) fn version_read_gap(&mut self, line: u32, what: &str, m: &ir::Model, f: &ir::Field) {
        if let Some(why) = &f.version_read {
            self.app_gap(
                line,
                &format!("{what} of a float column PHP fetches by PHP version"),
                format!("`{}.{}`: {why}", m.table, column_of(f)),
            );
        }
        self.real4_gap(line, what, m, f);
    }

    /// The gap of a write, a read or a value in a query of a PostgreSQL `real` column
    /// ([`ir::Field::real4`]): `what` is the use. `true` when there is one.
    pub(super) fn real4_gap(
        &mut self,
        line: u32,
        what: &str,
        m: &ir::Model,
        f: &ir::Field,
    ) -> bool {
        if !f.real4 {
            return false;
        }
        self.app_gap(
            line,
            &format!("{what} of a PostgreSQL real column"),
            format!(
                "`{}.{}`: {}",
                m.table,
                column_of(f),
                crate::models::REAL4_WHY
            ),
        );
        true
    }

    /// The gap of a use of a time column the model can't hold as PHP does
    /// ([`ir::Field::uncast_time`]): `what` is the use (`read`, `JSON`, `pluck()`, ...).
    pub(super) fn uncast_time_gap(&mut self, line: u32, what: &str, m: &ir::Model, f: &ir::Field) {
        let Some(u) = &f.uncast_time else {
            return;
        };
        let column = column_of(f);
        let (kind, holds) = if u.date {
            ("date", "a date")
        } else {
            ("time", "a point in time")
        };
        match &u.unknown {
            Some(why) => self.app_gap(
                line,
                &format!("{what} of a {kind} column whose cast status is unknown"),
                format!("`{}.{column}`: cast status unknown: {why}", m.table),
            ),
            None => self.app_gap(
                line,
                &format!("{what} of a {kind} column without a date cast"),
                format!(
                    "`{}.{column}`: PHP shows the text as stored; the generated model holds {holds}",
                    m.table
                ),
            ),
        }
    }

    /// A statement this module translates, or `None` to leave it to the handler rules.
    pub(super) fn app_stmt(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        self.app()?;
        let line = s.line();
        // A query's `delete()`, rows written in the code, `each()` over a query (v0.11,
        // `body_console.rs`).
        if let Some(out) = self.console_stmt(s) {
            return Some(out);
        }
        if let Some(out) = self.mass_stmt(s) {
            return Some(out);
        }
        if let Some(out) = self.try_stmt(s) {
            return Some(out);
        }
        if let Some(out) = self.unrolled_foreach(s) {
            return Some(out);
        }
        if let Some(out) = self.json_set(s) {
            return Some(out);
        }
        if let Some(out) = self.counter_stmt(s) {
            return Some(out);
        }
        if let Some(out) = self.while_stmt(s) {
            return Some(out);
        }
        if let Some(out) = self.event_stmt(s) {
            return Some(out);
        }
        if let Some(out) = self.json_foreach(s) {
            return Some(out);
        }
        if let Some(out) = self.coll_stmt(s) {
            return Some(out);
        }
        // `DB::transaction(..)`, a `return` inside its closure, a dispatched job (`body_tx.rs`).
        if let Some(out) = self.tx_stmt(s) {
            return Some(out);
        }
        if let Some(out) = self.tenant_run_stmt(s) {
            return Some(out);
        }
        if let Some(out) = self.tenancy_central_stmt(s) {
            return Some(out);
        }
        if let Some(out) = self.tx_return(s) {
            return Some(out);
        }
        if let Some(out) = self.dispatch_stmt(s) {
            return Some(out);
        }
        if let Some(out) = self.draft_stmt(s) {
            return Some(out);
        }
        if let Some(out) = self.observed_create_stmt(s) {
            return Some(out);
        }
        if let Some(out) = self.delete_stmt(s) {
            return Some(out);
        }
        if let Some(out) = self.model_attr_stmt(s) {
            return Some(out);
        }
        if let Some(out) = self.fold_stmt(line, s) {
            return Some(out);
        }
        // A middleware before `$next` keeps its own rules; after it (the request is gone) the
        // app's rules apply as in a handler (v0.11).
        if self.ctx.mode == Mode::Middleware && self.response_var.is_none() {
            return None;
        }
        match s {
            Stmt::Expr(
                _,
                Expr::MethodCall {
                    object,
                    method,
                    args,
                    nullsafe: false,
                },
            ) if self.ctx.mode == Mode::Handler && method == "merge" && self.is_request(object) => {
                Some(self.merge_input(line, args))
            }
            // `$data = $request->validate([...])` anywhere.
            Stmt::Expr(_, Expr::Assign { target, value, .. }) if matches!(&**value, Expr::MethodCall { method, object, .. } if method == "validate" && self.is_request(object)) =>
            {
                let Expr::Var(var) = &**target else {
                    return None;
                };
                let key = format!("{}:{line}", self.ctx.file);
                let found = self.app()?.inputs.borrow().get(&key).cloned();
                let Some((module, name, fields)) = found else {
                    self.app_gap(line, "validate() whose rules weren't translated", key);
                    return Some(None);
                };
                self.needs_request = true;
                let ignored = self.ignored(line, &name)?;
                self.input_fields.extend(fields);
                self.vars.insert(var.clone(), Ty::Input(name.clone()));
                let mut out = vec![S::Let {
                    name: var.clone(),
                    value: E::App(Box::new(AppE::Validated {
                        path: format!("crate::http::inputs::{module}::{name}"),
                        ignored,
                    })),
                    mutable: false,
                }];
                out.extend(self.mass_input(var, &name));
                Some(Some(out))
            }
            Stmt::Expr(_, Expr::Throw(x)) => {
                let ex = self.exception(line, x)?;
                Some(Some(vec![S::App(Box::new(AppS::Throw(ex)))]))
            }
            Stmt::Return(_, value) if self.ctx.mode == Mode::Function => {
                let ret = self.ctx.returns.clone().unwrap_or(Ty::Null);
                match value {
                    None if ret == Ty::Null => Some(Some(vec![S::App(Box::new(AppS::ReturnVoid))])),
                    Some(v) if ret == Ty::Response => {
                        let r = self.response(line, v)?;
                        Some(Some(vec![S::App(Box::new(AppS::ReturnResponse(r)))]))
                    }
                    Some(v) => {
                        let (x, ty) = self.expr(line, v)?;
                        self.held_return(&x);
                        let x = self.coerce_declared(line, x, &ty, &ret)?;
                        Some(Some(vec![S::App(Box::new(AppS::Return(x)))]))
                    }
                    None => {
                        self.app_gap(
                            line,
                            "`return;` in a function that returns a value",
                            String::new(),
                        );
                        Some(None)
                    }
                }
            }
            Stmt::If {
                branches,
                otherwise: Some(otherwise),
                ..
            } => self.if_with_assignments(line, branches, otherwise),
            // `if ($x === null) { throw/return }`, `if (! $x || ...) {..}`: from here `$x` is the
            // value.
            Stmt::If {
                branches,
                otherwise: None,
                ..
            } if branches.len() == 1 && super::php_leaves(&branches[0].1) => {
                self.narrow(line, &branches[0].0, &branches[0].1)
            }
            // `abort_unless($x !== null, ..)` / `abort_if($x === null, ..)`: from here `$x` is the
            // value.
            Stmt::Expr(_, Expr::Call(name, args))
                if (name == "abort_if" || name == "abort_unless")
                    && (args.len() == 2 || args.len() == 3)
                    && self.null_guard(name, Expr::positional(args, 0)).is_some() =>
            {
                let var = self.null_guard(name, Expr::positional(args, 0))?;
                let Some(Expr::Int(code)) = Expr::positional(args, 1) else {
                    return None;
                };
                let abort = match Expr::positional(args, 2) {
                    None => S::Abort(*code as u16),
                    Some(msg) => {
                        let (m, mt) = self.expr(line, msg)?;
                        if mt != Ty::Str {
                            return None;
                        }
                        // PHP makes the message before it asks the condition.
                        if !super::lazy::unnoticed(&m) {
                            self.app_gap(
                                line,
                                "abort_if() of a null value with a message that runs code",
                                String::new(),
                            );
                            return Some(None);
                        }
                        S::AbortWith(*code as u16, m)
                    }
                };
                let inner = match self.vars.get(&var)? {
                    Ty::OptModel(m) => Ty::Model(m.clone()),
                    Ty::Opt(t) => (**t).clone(),
                    _ => return None,
                };
                let value = E::Var(names::ident(&var), self.vars[&var].clone());
                self.vars.insert(var.clone(), inner);
                Some(Some(vec![S::LetSome {
                    name: var,
                    value,
                    truthy_text: false,
                    otherwise: vec![abort],
                    mutable: false,
                }]))
            }
            // `abort_if($cond, $status, $message)` / `abort_unless(..)`.
            Stmt::Expr(_, Expr::Call(name, args))
                if (name == "abort_if" || name == "abort_unless") && args.len() == 3 =>
            {
                let (Some(cond), Some(Expr::Int(code)), Some(msg)) = (
                    Expr::positional(args, 0),
                    Expr::positional(args, 1),
                    Expr::positional(args, 2),
                ) else {
                    return None;
                };
                let (c, ct) = self.expr(line, cond)?;
                let c = self.truthy(line, c, &ct)?;
                let (m, mt) = self.expr(line, msg)?;
                if mt != Ty::Str {
                    self.app_gap(
                        line,
                        "abort_if() with a message that isn't text",
                        String::new(),
                    );
                    return Some(None);
                }
                let not = |c: E| {
                    if name == "abort_unless" {
                        E::Not(Box::new(c))
                    } else {
                        c
                    }
                };
                // PHP makes a call's arguments before the call: the message too, whatever the
                // condition is.
                if !super::lazy::unnoticed(&m) {
                    let (asked, message) = (
                        format!("cognate_asked_{line}"),
                        format!("cognate_message_{line}"),
                    );
                    let held = |name: &String, value: E| S::Let {
                        name: name.clone(),
                        value,
                        mutable: false,
                    };
                    return Some(Some(vec![
                        held(&asked, c),
                        held(&message, m),
                        S::If {
                            branches: vec![(
                                not(E::Var(asked, Ty::Bool)),
                                vec![S::AbortWith(*code as u16, E::Var(message, Ty::Str))],
                            )],
                            otherwise: None,
                        },
                    ]));
                }
                Some(Some(vec![S::If {
                    branches: vec![(not(c), vec![S::AbortWith(*code as u16, m)])],
                    otherwise: None,
                }]))
            }
            // `$x ??= $y`.
            Stmt::Expr(
                _,
                Expr::Assign {
                    op: php::AssignOp::Coalesce,
                    target,
                    value,
                },
            ) => {
                let Expr::Var(name) = &**target else {
                    return None;
                };
                let rewritten = Expr::Binary(BinOp::Coalesce, target.clone(), value.clone());
                let (v, ty) = self.expr(line, &rewritten)?;
                self.assigned(name, &v);
                let prev = self.vars.get(name).cloned();
                // `$locale ??= app()->getLocale();` on a nullable parameter (v0.11): from here on
                // the variable holds the value, never null; at the body's top level a new binding
                // of the value's type carries it, as PHP's variable does for the rest of the body.
                if let Some(Ty::Opt(inner)) = &prev
                    && **inner == ty
                    && self.scopes.len() <= 1
                    && self.tx.is_none()
                {
                    self.vars.insert(name.clone(), ty);
                    return Some(Some(vec![S::Let {
                        name: name.clone(),
                        value: v,
                        mutable: self.reassigned(name),
                    }]));
                }
                if prev.as_ref() != Some(&ty) {
                    self.app_gap(
                        line,
                        "??= that changes the variable's type",
                        format!("`${name}`"),
                    );
                    return Some(None);
                }
                Some(Some(vec![S::Assign {
                    name: name.clone(),
                    value: v,
                }]))
            }
            // `$model->load(..)` / `loadMissing(..)`. One that isn't translated is left out where
            // that changes nothing PHP would show: relation reads query where they stand.
            Stmt::Expr(
                _,
                Expr::MethodCall {
                    object,
                    method,
                    args,
                    ..
                },
            ) if matches!(method.as_str(), "load" | "loadMissing")
                && matches!(&**object, Expr::Var(v) if matches!(self.vars.get(v), Some(Ty::Model(_)))) =>
            {
                if !args.iter().all(php::Arg::plain) {
                    self.named_load(line);
                    return Some(None);
                }
                if let Expr::Var(v) = &**object
                    && let Some(Ty::Model(model)) = self.vars.get(v).cloned()
                    && let Some(unknown) = self.unknown_relation(&model, args)
                {
                    self.app_gap(
                        line,
                        "load() of something that isn't a relation of the model",
                        format!("`{model}::{unknown}`"),
                    );
                    return Some(None);
                }
                if let Expr::Var(v) = &**object {
                    let gaps = self.gaps.len();
                    match self.load_statement(line, v, method, args) {
                        Some(out) => return Some(Some(out)),
                        None if self.gaps.len() > gaps => return Some(None),
                        None => {}
                    }
                }
                let constrained = |a: &php::Arg| match &a.value {
                    Expr::Array(items) => items.iter().any(|i| i.key.is_some()),
                    _ => false,
                };
                if args.iter().any(constrained) {
                    self.app_gap(line, "load() with a constraint", format!("`{method}()`"));
                    return Some(None);
                }
                // Names in a variable or a call's result may carry a condition, and `author:id`
                // leaves the other columns out of the related model.
                let whole = |e: &Expr| matches!(e, Expr::Str(p) if !p.contains(':'));
                let named = |a: &php::Arg| match &a.value {
                    Expr::Array(items) => items.iter().all(|i| whole(&i.value)),
                    e => whole(e),
                };
                if !args.iter().all(named) {
                    self.app_gap(
                        line,
                        "load() of something other than whole relations by name",
                        format!("`{method}()`"),
                    );
                    return Some(None);
                }
                if let Expr::Var(v) = &**object {
                    self.load_statements.insert(v.clone());
                }
                if let Expr::Var(v) = &**object
                    && !self.reassigned(v)
                {
                    let scope = self.scopes.last().copied().unwrap_or(0);
                    let names = args.iter().flat_map(|a| match &a.value {
                        Expr::Array(items) => items.iter().map(|i| &i.value).collect(),
                        one => vec![one],
                    });
                    let names: Vec<String> = names
                        .filter_map(|n| n.as_str().map(str::to_owned))
                        .collect();
                    self.php_loaded
                        .extend(names.into_iter().map(|n| (v.clone(), scope, n)));
                }
                Some(Some(Vec::new()))
            }
            Stmt::Expr(_, e) => {
                if let Some(arg) = super::tenancy_initialize(s)
                    && self.ctx.mode != Mode::Middleware
                {
                    let _ = arg;
                    return None;
                }
                if let Some(out) = self.model_write(line, e) {
                    return Some(out);
                }
                // A call whose result is dropped: a helper, a write, a service.
                let is_call = matches!(
                    e,
                    Expr::MethodCall { .. } | Expr::StaticCall { .. } | Expr::Call(..)
                );
                if !is_call {
                    return None;
                }
                if !self.app_call_shape(e) {
                    return None;
                }
                let mark = self.gaps.len();
                let Some((x, _)) = self.expr(line, e) else {
                    // `upsert` named what it refuses. The rules after this one don't know the
                    // call, and the last of them would name it again without a reason.
                    let find_or_create = matches!(
                        e,
                        Expr::StaticCall { method, .. } | Expr::MethodCall { method, .. }
                            if matches!(method.as_str(), "firstOrCreate" | "updateOrCreate")
                    );
                    let named = find_or_create
                        && self.classify(e).1.is_empty()
                        && self.gaps[mark..]
                            .iter()
                            .any(|g| g.construct != self.describe(e));
                    return named.then_some(None);
                };
                Some(Some(vec![S::App(Box::new(AppS::Effect(x)))]))
            }
            _ => None,
        }
    }

    /// Statements every mode shares: values known at translation time (a global middleware's
    /// `$request->hasSession()`) and the branches on them, assignments that widen a variable
    /// (`?string` to `string`), and `App::setLocale()` of a value that may be null.
    fn fold_stmt(&mut self, line: u32, s: &Stmt) -> Option<Option<Vec<S>>> {
        match s {
            Stmt::Expr(
                _,
                Expr::Assign {
                    op: php::AssignOp::Assign,
                    target,
                    value,
                },
            ) => {
                let Expr::Var(name) = &**target else {
                    return None;
                };
                if self.foldable.contains(name)
                    && let Some(c) = self.const_bool(value)
                {
                    self.consts.insert(name.clone(), c);
                    return Some(Some(Vec::new()));
                }
                // `$x = <value of another type>` on a variable that exists: widened to it.
                let prev = self.vars.get(name).cloned()?;
                let (v, ty) = self.expr(line, value)?;
                self.assigned(name, &v);
                if ty == prev {
                    return Some(Some(vec![S::Assign {
                        name: name.clone(),
                        value: v,
                    }]));
                }
                let v = self.coerce(line, v, &ty, &prev)?;
                Some(Some(vec![S::Assign {
                    name: name.clone(),
                    value: v,
                }]))
            }
            Stmt::If {
                branches,
                otherwise,
                ..
            } if branches.iter().any(|(c, _)| self.const_bool(c).is_some()) => {
                // Drop the branches that can't run; the first one that always runs ends the chain.
                let mut kept: Vec<(Expr, Vec<Stmt>)> = Vec::new();
                let mut tail: Option<Vec<Stmt>> = otherwise.clone();
                for (c, b) in branches {
                    match self.const_bool(c) {
                        Some(false) => {}
                        Some(true) => {
                            tail = Some(b.clone());
                            break;
                        }
                        None => kept.push((c.clone(), b.clone())),
                    }
                }
                if kept.is_empty() {
                    return Some(match tail {
                        Some(b) => self.block(&b),
                        None => Some(Vec::new()),
                    });
                }
                let folded = Stmt::If {
                    line,
                    branches: kept,
                    otherwise: tail,
                };
                Some(self.stmt(&folded))
            }
            Stmt::Expr(_, e) if super::set_locale_arg(e).is_some() => {
                let arg = super::set_locale_arg(e)?;
                let (v, ty) = self.expr(line, arg)?;
                let v = match ty {
                    Ty::Str => v,
                    Ty::Opt(ref t) if **t == Ty::Str => E::App(Box::new(AppE::Php {
                        op: "must_some",
                        args: vec![v, E::Str("setLocale".to_owned())],
                    })),
                    _ => return None,
                };
                if self.ctx.mode == Mode::Middleware {
                    return Some(Some(vec![S::App(Box::new(AppS::SetRequestLocale(v)))]));
                }
                self.uses_locale = true;
                self.sets_locale = true;
                Some(Some(vec![S::SetLocale(v)]))
            }
            _ => None,
        }
    }

    /// A value known at translation time: a variable set to one, or `$request->hasSession()` in a
    /// global middleware (it runs before routing, so before the `web` group starts the session:
    /// Laravel 13 `Foundation\Http\Kernel::sendRequestThroughRouter`).
    fn const_bool(&self, e: &Expr) -> Option<bool> {
        match e {
            Expr::Var(v) => self.consts.get(v).copied(),
            Expr::Bool(b) => Some(*b),
            Expr::Unary(UnOp::Not, x) => self.const_bool(x).map(|b| !b),
            Expr::MethodCall {
                object,
                method,
                args,
                ..
            } if method == "hasSession"
                && args.is_empty()
                && self.is_request(object)
                && self.ctx.global =>
            {
                Some(false)
            }
            _ => None,
        }
    }

    /// The variable an `abort_unless($x !== null)` / `abort_if($x === null)` guard narrows.
    fn null_guard(&self, name: &str, cond: Option<&Expr>) -> Option<String> {
        let Expr::Binary(op, l, r) = cond? else {
            return None;
        };
        let wanted = if name == "abort_unless" {
            BinOp::NotIdentical
        } else {
            BinOp::Identical
        };
        if *op != wanted {
            return None;
        }
        let v = match (&**l, &**r) {
            (Expr::Var(v), Expr::Null) | (Expr::Null, Expr::Var(v)) => v,
            _ => return None,
        };
        matches!(self.vars.get(v), Some(Ty::OptModel(_) | Ty::Opt(_))).then(|| v.clone())
    }

    /// `if (<cond on $x>) { <leaves> }` where the condition says `$x` is null (`$x === null`,
    /// `null === $x`, `! $x` on a model), alone or first in `||`: the body runs when it is, and
    /// after the `if` `$x` holds the value.
    fn narrow(&mut self, line: u32, cond: &Expr, body: &[Stmt]) -> Option<Option<Vec<S>>> {
        let (head, rest) = match cond {
            Expr::Binary(BinOp::Or, l, r) => (&**l, Some(&**r)),
            other => (other, None),
        };
        let var = match head {
            Expr::Binary(BinOp::Identical, a, b) => match (&**a, &**b) {
                (Expr::Var(v), Expr::Null) | (Expr::Null, Expr::Var(v)) => v,
                _ => return None,
            },
            Expr::Unary(UnOp::Not, x) => match &**x {
                Expr::Var(v) if matches!(self.vars.get(v), Some(Ty::OptModel(_))) => v,
                _ => return None,
            },
            _ => return None,
        };
        let inner = match self.vars.get(var)? {
            Ty::OptModel(m) => Ty::Model(m.clone()),
            Ty::Opt(t) => (**t).clone(),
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
            truthy_text: false,
            otherwise: otherwise.clone(),
            mutable: false,
        }];
        if let Some(rest) = rest {
            let (c, ty) = self.expr(line, rest)?;
            let c = self.truthy(line, c, &ty)?;
            out.push(S::If {
                branches: vec![(c, otherwise)],
                otherwise: None,
            });
        }
        Some(Some(out))
    }

    /// `tenancy()->initialize($tenant)` in a handler or a function returning a response: the rest
    /// of the block runs in the tenant (the PHP app resolves it through the bridge, the queries use
    /// its connection, `tenant()` is it). `None` when `s` isn't that call.
    pub(super) fn tenant_rest(&mut self, s: &Stmt, rest: &[Stmt]) -> Option<Option<Vec<S>>> {
        self.app()?;
        if self.ctx.mode == Mode::Middleware {
            return None;
        }
        let arg = super::tenancy_initialize(s)?;
        let line = s.line();
        // app-fn-tenant: in a callback other than a tenant's `run()`, PHP keeps the tenant after the callback
        // (after `DB::transaction()`; after `tenancy()->central()` when no tenant was initialized
        // before it; after a collection's callback), where the generated code's tenant ends with
        // the callback.
        if self.tx.as_ref().is_some_and(|t| !t.run) {
            self.app_gap(
                line,
                TENANT_IN_CALLBACK_GAP,
                "stancl keeps it after `DB::transaction()`, after `tenancy()->central()` when no tenant was initialized before it, and after a collection's callback; the generated code's ends with the callback".to_owned(),
            );
            return Some(None);
        }
        if self.ctx.mode == Mode::Function && self.ctx.returns != Some(Ty::Response) {
            self.app_gap(
                line,
                "tenancy()->initialize() in a function that doesn't return a response",
                String::new(),
            );
            return Some(None);
        }
        let (tenant, ty) = self.expr(line, arg)?;
        if let Some(app) = self.ctx.app.filter(|a| a.driver == Some(ir::Driver::MySql))
            && let Some((construct, evidence)) =
                crate::mysql_queries::refused_value(&tenant, &self.numbers, app)
        {
            self.app_gap(line, construct, evidence);
            return Some(None);
        }
        let Ty::Model(model) = ty else {
            self.app_gap(
                line,
                "tenancy()->initialize() with something other than a found tenant model",
                "check it against null first".to_owned(),
            );
            return Some(None);
        };
        let has_id = self
            .ctx
            .fields
            .get(&model)
            .is_some_and(|f| f.iter().any(|(n, _, _)| n == "id"));
        if !has_id {
            self.app_gap(
                line,
                "tenant model without an `id` key",
                format!("`{model}`"),
            );
            return Some(None);
        }
        self.credit_stmt(s);
        self.uses.tenant = true;
        if let Some(app) = self.ctx.app {
            app.tenant_used.set(true);
        }
        // Outside a callback the tenant outlives the function: its caller goes on in it.
        // In a `$tenant->run()` or `tenancy()->central()` callback stancl gives the tenant before
        // it back; in a `DB::transaction()` callback it stays, which the targets don't carry yet.
        if self.tx.is_none() {
            self.starts_tenant = true;
        }
        // The rest of the block, statement by statement: when it can't be translated in full, its
        // guard prefix (nothing in it writes) runs in the tenant and answers 501 where it stops.
        let gaps_at = self.gaps.len();
        let mut body = Vec::new();
        let mut stop: Option<(u32, &'static str)> = None;
        let outer_rest = std::mem::replace(&mut self.in_tenant_rest, true);
        for st in rest {
            if super::php_writes(st, &self.ctx.effectful_injected()) && stop.is_none() {
                // Translated in full or not at all from here: a write is never behind a cut.
                let (at, before) = (body.len(), self.gaps.len());
                match self.stmt(st) {
                    Some(v) => {
                        self.credit_stmt(st);
                        body.extend(v);
                        continue;
                    }
                    None => {
                        body.truncate(at);
                        let _ = before;
                        stop = Some((st.line(), "write"));
                        break;
                    }
                }
            }
            match self.stmt(st) {
                Some(v) => {
                    self.credit_stmt(st);
                    body.extend(v);
                }
                None => {
                    stop = Some((st.line(), "gap"));
                    break;
                }
            }
        }
        self.in_tenant_rest = outer_rest;
        if let Some((at_line, reason)) = stop {
            let gaps: Vec<Gap> = self.gaps.drain(gaps_at..).collect();
            if body.is_empty() || super::leaves(&body) || self.wrote {
                self.gaps.extend(gaps);
                return Some(None);
            }
            body.push(S::NotTranslated(format!("{}:{at_line}", self.ctx.file)));
            if self.inherited_cut.is_none() {
                self.inherited_cut = Some(super::Cut {
                    location: format!("{}:{at_line}", self.ctx.file),
                    reason,
                    gaps,
                });
            }
        }
        if !super::leaves(&body) {
            body.push(S::Return(E::NoContent));
        }
        Some(Some(vec![S::App(Box::new(AppS::InTenant {
            tenant,
            body,
        }))]))
    }

    /// Whether an expression is a call this module translates (so a statement of it is an
    /// effect).
    fn app_call_shape(&self, e: &Expr) -> bool {
        match e {
            Expr::MethodCall { object, method, .. } => {
                (php::is_this(object) && self.this_method(method).is_some())
                    || matches!(&**object, Expr::Prop { object: o, name, .. } if php::is_this(o) && self.ctx.injected.contains_key(name))
                    // `app(Exporter::class)->run($x);` and a resolved parameter's method.
                    || matches!(&**object, Expr::Call(n, a) if n == "app" && a.len() == 1 && matches!(&a[0].value, Expr::ClassName(_)))
                    || matches!(&**object, Expr::Var(v) if self.injected_vars.contains_key(v))
                    || self.app_query_shape(e)
                    || self.pivot_shape(e)
                    || self.model_method_shape(e)
            }
            Expr::StaticCall { class, method, .. } => {
                self.ctx.structs.contains_key(class)
                    // `Ledger::record(..);`: a static method of one of the app's other classes.
                    || ((class.starts_with("App\\") || class.starts_with("Modules\\"))
                        && self.static_method(class, method))
                    || ((class == "self" || class == "static")
                        && (self.self_class.is_some() || self.ctx.class.is_some()))
            }
            _ => false,
        }
    }

    pub(super) fn is_request(&self, e: &Expr) -> bool {
        matches!(e, Expr::Var(v) if Some(v) == self.request_var.as_ref())
            || crate::inputs::is_request(e)
    }

    /// `if (..) { $x = ..; } else { $x = ..; }`: a variable every branch assigns is declared
    /// before the `if`, with the type the branches agree on (text and JSON give JSON).
    fn if_with_assignments(
        &mut self,
        line: u32,
        branches: &[(Expr, Vec<Stmt>)],
        otherwise: &[Stmt],
    ) -> Option<Option<Vec<S>>> {
        let saved = self.vars.clone();
        let mut outs: Vec<Branch> = Vec::new();
        let all: Vec<(Option<&Expr>, &[Stmt])> = branches
            .iter()
            .map(|(c, b)| (Some(c), b.as_slice()))
            .chain(std::iter::once((None, otherwise)))
            .collect();
        for (cond, body) in &all {
            self.vars = saved.clone();
            let c = match cond {
                Some(c) => {
                    let (c, ty) = self.expr(line, c)?;
                    Some(self.truthy(line, c, &ty)?)
                }
                None => None,
            };
            let b = self.block(body);
            let Some(b) = b else {
                self.vars = saved;
                return Some(None);
            };
            outs.push((c, b, self.vars.clone()));
        }
        self.vars = saved.clone();
        // Variables every branch that falls through defines.
        let mut common: Option<BTreeSet<String>> = None;
        for (_, b, vars) in &outs {
            if super::leaves(b) {
                continue;
            }
            let new: BTreeSet<String> = vars
                .keys()
                .filter(|k| !saved.contains_key(*k))
                .cloned()
                .collect();
            common = Some(match common {
                None => new,
                Some(c) => c.intersection(&new).cloned().collect(),
            });
        }
        let common = common.unwrap_or_default();
        if common.is_empty() {
            // Nothing to hoist: the plain `if` rules (no variable outlives its branch).
            return None;
        }
        let mut out = Vec::new();
        let mut types = BTreeMap::new();
        for name in &common {
            let tys: Vec<Ty> = outs
                .iter()
                .filter(|(_, b, _)| !super::leaves(b))
                .map(|(_, _, v)| v[name].clone())
                .collect();
            // A validated input in one branch, an array in another: both are PHP arrays.
            let arrays = tys.iter().all(|t| matches!(t, Ty::Json | Ty::Input(_)));
            let ty = unify(&tys).or_else(|| arrays.then_some(Ty::Json));
            let Some(ty) = ty else {
                self.app_gap(
                    line,
                    "variable assigned values of different types in the branches",
                    format!("`${name}`"),
                );
                return Some(None);
            };
            out.push(S::App(Box::new(AppS::Declare {
                name: name.clone(),
                ty: ty.clone(),
                mutable: false,
            })));
            types.insert(name.clone(), ty);
        }
        let mut converted = Vec::new();
        for (c, b, vars) in outs {
            let mut nb = Vec::new();
            for st in b {
                match st {
                    S::Let { name, value, .. } if types.contains_key(&name) => {
                        let from = vars.get(&name).cloned().unwrap_or(Ty::Null);
                        let to = types[&name].clone();
                        let v = self.coerce(line, value, &from, &to)?;
                        nb.push(S::Assign { name, value: v });
                    }
                    other => nb.push(other),
                }
            }
            converted.push((c, nb));
        }
        let mut brs = Vec::new();
        let mut other = None;
        for (c, b) in converted {
            match c {
                Some(c) => brs.push((c, b)),
                None => other = Some(b),
            }
        }
        out.push(S::If {
            branches: brs,
            otherwise: other,
        });
        for (n, t) in types {
            self.vars.insert(n, t);
        }
        Some(Some(out))
    }

    /// A condition: booleans as they are, PHP's truthiness of JSON and optional text.
    pub(super) fn truthy(&mut self, line: u32, c: E, ty: &Ty) -> Option<E> {
        match ty {
            Ty::Bool => Some(c),
            Ty::Json => Some(E::JsonTruthy(Box::new(c))),
            Ty::Opt(inner) if **inner == Ty::Str => Some(E::App(Box::new(AppE::Php {
                op: "opt_text_truthy",
                args: vec![c],
            }))),
            Ty::Str => Some(E::Func("php_truthy".to_owned(), vec![c])),
            Ty::OptModel(_) => Some(E::IsNull(Box::new(c), false)),
            _ => {
                self.app_gap(
                    line,
                    "condition that isn't a boolean",
                    "PHP truthiness of this type isn't translated".to_owned(),
                );
                None
            }
        }
    }

    /// The fields of the validated input that `only()` names, in its order, or that `except()`
    /// leaves, in the rules' order.
    fn validated_pick(&mut self, line: u32, only: bool, args: &[php::Arg]) -> Option<(E, Ty)> {
        let (of, ty) = self.expr(line, Expr::positional(args, 0)?)?;
        let Ty::Input(name) = &ty else {
            self.app_gap(line, "fields of a validated input", String::new());
            return None;
        };
        let rules = self.app()?.input_keys.borrow().get(name).cloned()?;
        let named: Vec<&str> = args[1..].iter().filter_map(|a| a.value.as_str()).collect();
        let under = |key: &str, of: &str| {
            key == of
                || key
                    .strip_prefix(of)
                    .is_some_and(|rest| rest.starts_with('.'))
        };
        let left: Vec<String> = if only {
            named
                .iter()
                .flat_map(|n| rules.iter().filter(move |k| under(k, n)))
                .cloned()
                .collect()
        } else {
            rules
                .iter()
                .filter(|k| !named.iter().any(|n| under(k, n)))
                .cloned()
                .collect()
        };
        if let Some(key) = left.iter().find(|k| k.contains(['.', '*'])) {
            self.app_gap(
                line,
                "a validated input with nested keys as an array",
                key.clone(),
            );
            return None;
        }
        Some((
            E::App(Box::new(AppE::ValidatedPick {
                of: Box::new(of),
                keys: left,
            })),
            Ty::Json,
        ))
    }

    /// A value given to a parameter, or returned, whose declared type is `to`: without
    /// `strict_types` PHP makes text of a number or a bool for a `string` one.
    fn coerce_declared(&mut self, line: u32, v: E, from: &Ty, to: &Ty) -> Option<E> {
        let op = match to {
            Ty::Str => "loose_text",
            Ty::Opt(inner) if **inner == Ty::Str => "loose_opt_text",
            _ => return self.coerce(line, v, from, to),
        };
        if *from != Ty::Json || self.strict_types() {
            return self.coerce(line, v, from, to);
        }
        Some(E::App(Box::new(AppE::Php { op, args: vec![v] })))
    }

    /// A value of type `from` where `to` is expected.
    pub(super) fn coerce(&mut self, line: u32, v: E, from: &Ty, to: &Ty) -> Option<E> {
        if from == to {
            return Some(v);
        }
        if let (Ty::Exc(a), Ty::Exc(b)) = (from, to)
            && self.exc_widens(a, b)
        {
            return Some(v);
        }
        match (from, to) {
            // The variable that holds it.
            (Ty::Input(_), Ty::Json) if matches!(v, E::Var(..)) => {
                Some(E::App(Box::new(AppE::Php {
                    op: "valid_all",
                    args: vec![v],
                })))
            }
            (Ty::Input(name), Ty::Json) => {
                let E::App(a) = &v else {
                    self.app_gap(line, "a validated input as an array", String::new());
                    return None;
                };
                let AppE::Validated { path, ignored } = &**a else {
                    self.app_gap(line, "a validated input as an array", String::new());
                    return None;
                };
                let keys = self.app()?.input_keys.borrow().get(name).cloned()?;
                self.uses.input = true;
                Some(E::App(Box::new(AppE::ValidatedJson {
                    path: path.clone(),
                    keys,
                    ignored: ignored.clone(),
                })))
            }
            // On MySQL the callee may compare a column with it, a JSON number as a number.
            (Ty::Str | Ty::Opt(_), Ty::Json)
                if !matches!(v, E::InputField(..))
                    && self.app()?.driver == Some(ir::Driver::MySql)
                    && v.input_raw(true).is_some() =>
            {
                v.input_raw(true)
            }
            (_, Ty::Json) => Some(self.to_json(v, from)),
            (Ty::Model(a), Ty::OptModel(b)) if a == b => Some(E::Some(Box::new(v))),
            // Where PHP knows the value is there (a branch after a null check).
            (Ty::OptModel(a), Ty::Model(b)) if a == b => Some(E::App(Box::new(AppE::Php {
                op: "must_some",
                args: vec![v, E::Str("return".to_owned())],
            }))),
            (Ty::Null, Ty::OptModel(_)) | (Ty::Null, Ty::Opt(_)) => {
                Some(E::App(Box::new(AppE::Php {
                    op: "none",
                    args: vec![],
                })))
            }
            (t, Ty::Opt(inner)) if **inner == *t => Some(E::Some(Box::new(v))),
            (Ty::Json, Ty::Str) => Some(E::App(Box::new(AppE::Php {
                op: "strict_text",
                args: vec![v],
            }))),
            (Ty::Json, Ty::Opt(inner)) if **inner == Ty::Str => Some(E::App(Box::new(AppE::Php {
                op: "strict_opt_text",
                args: vec![v],
            }))),
            _ => {
                self.app_gap(
                    line,
                    "value of another type than expected",
                    format!("{from:?} where {to:?} is expected"),
                );
                None
            }
        }
    }

    /// A typed value as PHP's array value (JSON).
    pub(super) fn to_json(&self, v: E, ty: &Ty) -> E {
        match ty {
            Ty::Json => v,
            // As the request sent it.
            _ if matches!(v, E::InputField(..)) => self.json(v, ty),
            // A nullable service value needs the same check as a direct
            // response before the generic optional writer erases its type.
            Ty::Opt(_) if ty.service_class().is_some() => self.json(v, ty),
            Ty::Opt(inner) => E::App(Box::new(AppE::Php {
                op: match **inner {
                    Ty::Str => "opt_text_json",
                    Ty::Int => "opt_int_json",
                    Ty::Time => "opt_time_json",
                    _ => "opt_json",
                },
                args: vec![v],
            })),
            Ty::Time => E::App(Box::new(AppE::Php {
                op: "time_json",
                args: vec![v],
            })),
            Ty::Null => E::App(Box::new(AppE::Php {
                op: "null_json",
                args: vec![],
            })),
            // A PHP value as `json_encode` writes it (v0.11).
            Ty::Php(_) => E::Console(Box::new(super::console::ConsoleE::PhpJson(v))),
            _ => self.json(v, ty),
        }
    }

    fn note_comparison(&self, left: &Ty, right: &Ty) {
        if matches!(left, Ty::Null) || matches!(right, Ty::Null) {
            return;
        }
        if left.carries_object() || right.carries_object() {
            self.comparisons.compare_objects();
        } else if matches!((left, right), (Ty::Json, Ty::Json)) {
            self.comparisons.compare_values();
        }
    }

    /// An expression this module translates, or `None` to leave it to the handler rules.
    pub(super) fn app_expr(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        if let Some(q) = crate::mysql::upsert(e, self.app()?) {
            return Some(Some((E::App(Box::new(AppE::Query(Box::new(q)))), Ty::Int)));
        }
        if let Some(out) = self.record_expr(line, e) {
            return Some(out);
        }
        if let Some(out) = self.mass_expr(line, e) {
            return Some(out);
        }
        if let Some(out) = self.pivot_write(line, e) {
            return Some(out);
        }
        if let Some(out) = self.upload_expr(line, e) {
            return Some(out);
        }
        if let Some(out) = self.draft_prop(line, e) {
            return Some(out);
        }
        if let Some(out) = self.shared_expr(line, e) {
            return Some(out);
        }
        if let Some(out) = self.guard_call(line, e) {
            return Some(out);
        }
        if self.ctx.mode == Mode::Middleware && self.response_var.is_none() {
            return self.middleware_expr(line, e);
        }
        // Each longer case is a function of its own. An unoptimized build gives a function's frame
        // room for the values of all its cases, and this one is on the stack once for each level the
        // app's code nests.
        match e {
            // `$this->helper(..)`.
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if php::is_this(object) && self.this_method(method).is_some() => {
                let (class, _) = self.this_method(method)?;
                Some(self.call_app(line, &class, method, args, None))
            }
            // `$this->service->method(..)` on an app class the services translator can't run
            // (Eloquent, models in its signature).
            Expr::MethodCall {
                object,
                nullsafe: false,
                ..
            } if matches!(&**object, Expr::Prop { object: o, name, .. } if php::is_this(o) && self.ctx.injected.contains_key(name)) => {
                self.injected_service_call(line, e)
            }
            // `$this->registry`, `app(Registry::class)`: a container singleton the app's service
            // providers fill, as they left it.
            Expr::Prop {
                object,
                name,
                nullsafe: false,
            } if php::is_this(object) && self.ctx.injected.contains_key(name) => {
                let class = self.ctx.injected[name].clone();
                self.booted(&class).map(Some)
            }
            // `app($x)` / `resolve($x)`: a class computed at run time, proved or asked
            // (`body_resolve.rs`).
            Expr::Call(f, args)
                if (f == "app" || f == "resolve")
                    && args.len() == 1
                    && !matches!(&args[0].value, Expr::ClassName(_) | Expr::Str(_)) =>
            {
                Some(self.computed_resolution(line, &args[0].value))
            }
            Expr::Call(f, args)
                if f == "app"
                    && args.len() == 1
                    && matches!(&args[0].value, Expr::ClassName(_)) =>
            {
                let Expr::ClassName(class) = &args[0].value else {
                    return None;
                };
                let class = class.trim_start_matches('\\').to_owned();
                self.booted(&class).map(Some)
            }
            // A handler parameter resolved from the container (`TokenIssuer $tokens`).
            Expr::MethodCall {
                object,
                nullsafe: false,
                ..
            } if matches!(&**object, Expr::Var(v) if self.injected_vars.contains_key(v)) => {
                self.injected_var_call(line, e)
            }
            // `config('file.key')`: the value PHP's config files give it (`php_config`).
            Expr::Call(name, args)
                if name == crate::form_request::ONLY || name == crate::form_request::EXCEPT =>
            {
                Some(self.validated_pick(line, name == crate::form_request::ONLY, args))
            }
            Expr::Call(name, args) if name == "config" && args.len() == 1 => {
                self.config_value(line, e)
            }
            Expr::Unary(UnOp::CastString, _) => self.string_cast_of_app_value(line, e),
            // `app(Class::class)->method(..)`.
            Expr::MethodCall {
                object,
                nullsafe: false,
                ..
            } if matches!(&**object, Expr::Call(n, a) if n == "app" && a.len() == 1 && matches!(&a[0].value, Expr::ClassName(_))) => {
                self.resolved_service_call(line, e)
            }
            // The request: attributes, input, query.
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if matches!(&**object, Expr::Prop { object: r, name, nullsafe: false } if name == "attributes" && self.is_request(r)) => {
                Some(self.request_attribute(line, method, args))
            }
            Expr::MethodCall {
                object,
                method,
                nullsafe: false,
                ..
            } if self.is_request(object)
                && matches!(method.as_str(), "input" | "query")
                && self.ctx.mode != Mode::Middleware =>
            {
                self.request_input(line, e)
            }
            // `$request->key` (`Request::__get()`): the input's value, else the uploaded file's,
            // else the route's parameter of the name. `input_value` answers 501 where a file may
            // be there.
            Expr::Prop {
                object,
                name,
                nullsafe: false,
            } if self.is_request(object)
                && self.ctx.mode != Mode::Middleware
                && !crate::form_request::OF_REQUEST.contains(&name.as_str())
                && (self.route_names.as_ref())
                    .is_some_and(|route| !route.iter().any(|p| p == name)) =>
            {
                if let Some(app) = self.app() {
                    app.request_properties.borrow_mut().insert(name.clone());
                }
                self.needs_request = true;
                self.uses.input = true;
                Some(Some((E::Input(name.clone()), Ty::Opt(Box::new(Ty::Str)))))
            }
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if self.ctx.mode == Mode::Handler
                && self.is_request(object)
                && method == "all"
                && args.is_empty() =>
            {
                self.needs_request = true;
                self.uses.input = true;
                Some(Some((
                    E::App(Box::new(AppE::Php {
                        op: "request_all",
                        args: vec![],
                    })),
                    Ty::Json,
                )))
            }
            // `$request->boolean('key')`: `filter_var($request->input('key', false),
            // FILTER_VALIDATE_BOOLEAN)` (Laravel 13 `InteractsWithInput::boolean`), on the input as
            // the global `TrimStrings` and `ConvertEmptyStringsToNull` leave it. A missing, empty
            // or non-scalar value is `false`, as PHP's filter gives for `false`, `null` and arrays.
            Expr::MethodCall {
                object,
                method,
                nullsafe: false,
                ..
            } if self.is_request(object)
                && method == "boolean"
                && self.ctx.mode != Mode::Middleware =>
            {
                self.request_boolean(line, e)
            }
            // `$request->integer('key', $default)` (Laravel 13 `InteractsWithData::integer`):
            // `intval($request->input($key, $default))`, the input as the global `TrimStrings` and
            // `ConvertEmptyStringsToNull` leave it.
            Expr::MethodCall {
                object,
                method,
                nullsafe: false,
                ..
            } if self.is_request(object)
                && method == "integer"
                && self.ctx.mode != Mode::Middleware =>
            {
                self.request_integer(line, e)
            }
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if self.is_request(object)
                && method == "float"
                && self.ctx.mode != Mode::Middleware =>
            {
                Some(self.request_float(line, args))
            }
            // `$request->filled('key')` (Laravel 13 `InteractsWithData::filled`): the request has the
            // key, with a value that isn't null or blank text.
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if self.is_request(object)
                && method == "filled"
                && self.ctx.mode != Mode::Middleware =>
            {
                Some(self.request_filled(line, args))
            }
            // `$request->route('name')`: the matched route's parameter as text (PHP's route
            // parameters are the decoded path segments; no binding is registered for them).
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if self.is_request(object)
                && method == "route"
                && args.len() == 1
                && matches!(Expr::positional(args, 0), Some(Expr::Str(_))) =>
            {
                let Some(Expr::Str(name)) = Expr::positional(args, 0) else {
                    return Some(None);
                };
                self.needs_request = true;
                Some(Some((
                    E::App(Box::new(AppE::RouteParam(name.clone()))),
                    Ty::Opt(Box::new(Ty::Str)),
                )))
            }
            // `url($path)`: the request's scheme and host and the path, slashes at its ends
            // trimmed (laravel-rust's `url::to` follows PHP's `UrlGenerator::to`).
            Expr::Call(name, args)
                if name == "url"
                    && args.len() == 1
                    && !args[0].spread
                    && args[0].name.is_none() =>
            {
                self.url_of_path(line, e)
            }
            // `request()->ip()` / `request()?->ip()` in one of the app's functions: the client's
            // address of the request the function runs in (`crate::request_context`; none outside
            // a request). `request()` is never null in Laravel, so `?->` changes nothing.
            Expr::MethodCall {
                object,
                method,
                args,
                ..
            } if self.ctx.mode == Mode::Function
                && method == "ip"
                && args.is_empty()
                && matches!(&**object, Expr::Call(n, a) if n == "request" && a.is_empty()) =>
            {
                self.app()?.request_context.set(true);
                Some(Some((
                    E::App(Box::new(AppE::Php {
                        op: "context_ip",
                        args: vec![],
                    })),
                    Ty::Opt(Box::new(Ty::Str)),
                )))
            }
            // `$request->ip()`: the client's address (the peer, or what a trusted proxy reports).
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if self.is_request(object) && method == "ip" && args.is_empty() => {
                self.needs_request = true;
                Some(Some((
                    E::App(Box::new(AppE::ClientIp)),
                    Ty::Opt(Box::new(Ty::Str)),
                )))
            }
            Expr::Binary(BinOp::Identical | BinOp::NotIdentical, l, r)
                if matches!(&**r, Expr::Null) || matches!(&**l, Expr::Null) =>
            {
                self.app_null_test(line, e)
            }
            Expr::Binary(BinOp::Identical | BinOp::NotIdentical, _, _) => {
                self.app_identity(line, e)
            }
            // `&&`, `||`, `!` and `?:` on values PHP calls true or false.
            Expr::Binary(BinOp::And | BinOp::Or, _, _) => self.app_logic(line, e),
            Expr::Unary(UnOp::Not, x) => {
                let (v, ty) = self.expr(line, x)?;
                let v = self.truthy(line, v, &ty)?;
                Some(Some((E::Not(Box::new(v)), Ty::Bool)))
            }
            Expr::Ternary { then: Some(_), .. } => self.app_ternary(line, e),
            // `$tenant->getTenantKey()` on a stancl/tenancy tenant model (v0.11): stancl's
            // `Tenant::getTenantKey()` is `$this->getAttribute($this->getTenantKeyName())`, and
            // `getTenantKeyName()` is `'id'` (vendor/stancl/tenancy/src/Database/Models/Tenant.php
            // :37-45), so it reads the `id` attribute, unless the app's class overrides either.
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if method == "getTenantKey"
                && args.is_empty()
                && matches!(&**object, Expr::Var(v) if matches!(self.vars.get(v), Some(Ty::Model(m)) if self.tenant_key_is_id(m))) =>
            {
                self.model_tenant_key(line, e)
            }
            // stancl/tenancy's `tenant()?->getTenantKey()` / `tenant('id')` and
            // `tenancy()->initialized`: the tenant the bridge put around the request.
            // `tenant()->getTenantKey()` without `?->` is PHP's `Error` ("Call to a member
            // function getTenantKey() on null") when there is none (v0.12).
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe,
            } if method == "getTenantKey"
                && args.is_empty()
                && matches!(&**object, Expr::Call(n, a) if n == "tenant" && a.is_empty()) =>
            {
                self.uses.tenant_read = true;
                let key = E::App(Box::new(AppE::Php {
                    op: "current_tenant_key",
                    args: vec![],
                }));
                if *nullsafe {
                    return Some(Some((key, Ty::Opt(Box::new(Ty::Str)))));
                }
                Some(Some((
                    E::App(Box::new(AppE::Php {
                        op: "must_some",
                        args: vec![key, E::Str("getTenantKey".to_owned())],
                    })),
                    Ty::Str,
                )))
            }
            // `implode($separator, $array)` (v0.11): each value as PHP's string conversion gives
            // it (`crate::php::implode`).
            Expr::Call(name, args)
                if name == "implode"
                    && args.len() == 2
                    && args.iter().all(|a| a.name.is_none() && !a.spread) =>
            {
                self.implode_call(line, e)
            }
            Expr::Prop { object, name, .. }
                if name == "initialized"
                    && matches!(&**object, Expr::Call(n, a) if n == "tenancy" && a.is_empty()) =>
            {
                self.uses.tenant_read = true;
                Some(Some((
                    E::App(Box::new(AppE::Php {
                        op: "tenancy_initialized",
                        args: vec![],
                    })),
                    Ty::Bool,
                )))
            }
            Expr::Call(name, args)
                if name == "in_array" && (args.len() == 2 || args.len() == 3) =>
            {
                self.in_array_call(line, e)
            }
            Expr::Empty(_) => self.empty_test(line, e),
            Expr::Unary(UnOp::CastInt, _) => self.app_int_cast(line, e),
            Expr::Unary(UnOp::CastFloat, x) => self.float_cast(line, x),
            Expr::Binary(BinOp::Coalesce, l, r) => self.coalesce(line, l, r),
            Expr::Binary(BinOp::Add, _, _) => self.app_sum(line, e),
            Expr::Call(name, args) if name == "bin2hex" && args.len() == 1 => {
                self.bin2hex_call(line, e)
            }
            Expr::Call(name, args) if name == "now" && args.is_empty() => {
                Some(Some((E::Now, Ty::Time)))
            }
            // PHP's `count($models)` calls the collection's own `count()`.
            Expr::Call(name, args) if name == "count" && args.len() == 1 && !args[0].spread => {
                let of = Expr::MethodCall {
                    object: Box::new(args[0].value.clone()),
                    method: "count".to_owned(),
                    args: Vec::new(),
                    nullsafe: false,
                };
                let mark = self.gaps.len();
                let counted = self.coll_chain(line, &of);
                // Not for a value that may be null, on which it throws.
                if matches!(counted, Some(Some((_, Ty::Int)))) {
                    return counted;
                }
                self.gaps.truncate(mark);
                None
            }
            Expr::Call(name, args) if name == "collect" && args.is_empty() => Some(Some((
                E::App(Box::new(AppE::Php {
                    op: "empty_list",
                    args: vec![],
                })),
                Ty::Json,
            ))),
            Expr::Call(name, args) if (name == "max" || name == "min") && args.len() == 2 => {
                self.min_max_call(line, e)
            }
            Expr::MethodCall {
                method,
                args,
                nullsafe: false,
                ..
            } if method == "format" && args.len() == 1 => self.date_format_call(line, e),
            Expr::MethodCall {
                method,
                args,
                nullsafe: false,
                ..
            } if (method == "isPast" || method == "isFuture") && args.is_empty() => {
                self.past_or_future(line, e)
            }
            // Model fields and relations.
            Expr::Prop {
                object,
                name,
                nullsafe,
            } if !php::is_this(object) => self.prop(line, object, name, *nullsafe),
            Expr::MethodCall {
                method,
                args,
                nullsafe: false,
                ..
            } if method == "fresh" && args.is_empty() => self.fresh_model(line, e),
            // `$model->fresh()->loadMissing(..)` / `->load(..)` as a value, before the query rules
            // read `fresh()` as the start of a chain (`load_value`).
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if matches!(method.as_str(), "load" | "loadMissing")
                && matches!(&**object, Expr::MethodCall { method: f, args: a, nullsafe: false, .. } if f == "fresh" && a.is_empty()) =>
            {
                Some(self.load_value(line, object, method, args))
            }
            // `$model->getKey()`: `getAttribute($this->getKeyName())`, the key attribute as a
            // property read gives it.
            Expr::MethodCall {
                method,
                args,
                nullsafe: false,
                ..
            } if method == "getKey" && args.is_empty() => self.model_key_value(line, e),
            // `$model->getAttributes()` in an observer the create calls: the raw attributes it left.
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if method == "getAttributes"
                && args.is_empty()
                && matches!(&**object, Expr::Var(v) if matches!(self.vars.get(v), Some(Ty::Model(_))))
                && self.vars.get(RAW_ATTRIBUTES) == Some(&Ty::Json) =>
            {
                Some(Some((
                    E::Var(RAW_ATTRIBUTES.to_owned(), Ty::Json),
                    Ty::Json,
                )))
            }
            // `$model->getChanges()` in an `updated` observer the write calls: what it changed.
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if method == "getChanges"
                && args.is_empty()
                && matches!(&**object, Expr::Var(v) if matches!(self.vars.get(v), Some(Ty::Model(_))))
                && self.vars.get(RAW_CHANGES) == Some(&Ty::Json) =>
            {
                Some(Some((E::Var(RAW_CHANGES.to_owned(), Ty::Json), Ty::Json)))
            }
            // `$model->getAttribute('name')`: what `$model->name` reads; `null` for an attribute the
            // model doesn't have (no column, no accessor, no relation).
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if method == "getAttribute"
                && args.len() == 1
                && args[0].plain()
                && matches!(&args[0].value, Expr::Str(_))
                && matches!(&**object, Expr::Var(v) if matches!(self.vars.get(v), Some(Ty::Model(_)))) =>
            {
                self.model_attribute(line, e)
            }
            // A guard user's `getAuthIdentifier()`, `getAttribute('name')` and `->name`.
            Expr::MethodCall {
                object,
                method,
                nullsafe: false,
                ..
            } if matches!(method.as_str(), "getAuthIdentifier" | "getAttribute")
                && matches!(&**object, Expr::Var(v) if self.vars.get(v) == Some(&Ty::PhpUser)) =>
            {
                self.php_user_value(line, e)
            }
            Expr::Prop {
                object,
                name,
                nullsafe: false,
            } if matches!(&**object, Expr::Var(v) if self.vars.get(v) == Some(&Ty::PhpUser)) => {
                let (o, _) = self.expr(line, object)?;
                Some(self.guard_attribute(line, o, name))
            }
            // `get_class($model)` (and `$model::class`): the model's PHP class.
            Expr::Call(name, args) if name == "get_class" && args.len() == 1 => {
                self.get_class_call(line, e)
            }
            // Collections of models: `->map(fn)->values()->all()`.
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if method == "all" && args.is_empty() => self.collection(line, object),
            Expr::MethodCall { .. } | Expr::StaticCall { .. } if self.app_query_shape(e) => {
                Some(self.app_query(line, e))
            }
            // `Model::staticMethod(..)` of the app's model class.
            Expr::StaticCall {
                class,
                method,
                args,
            } if self.ctx.structs.contains_key(class) && self.static_method(class, method) => {
                Some(self.call_app(line, &class.clone(), method, args, None))
            }
            // A static method of one of the app's other classes that the services rules don't
            // translate in full (it queries models, say): translated by these rules instead.
            Expr::StaticCall {
                class,
                method,
                args,
            } if (class.starts_with("App\\") || class.starts_with("Modules\\"))
                && self.static_method(class, method)
                && !self
                    .ctx
                    .services
                    .and_then(|c| c.world.as_ref())
                    .is_some_and(|w| w.fully_translated(class, method)) =>
            {
                Some(self.call_app(line, &class.clone(), method, args, None))
            }
            Expr::StaticCall {
                class,
                method,
                args,
            } if (class == "self" || class == "static")
                && (self.self_class.is_some() || self.ctx.class.is_some()) =>
            {
                let cls = self.self_class.clone().or_else(|| self.ctx.class.clone())?;
                Some(self.call_app(line, &cls, method, args, None))
            }
            _ => None,
        }
    }

    /// `$request->header('X-Role') !== $role`: an optional text against a text.
    fn middleware_expr(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        match e {
            Expr::Binary(op @ (BinOp::Identical | BinOp::NotIdentical), l, r)
                if !matches!(&**r, Expr::Null) && !matches!(&**l, Expr::Null) =>
            {
                let Some((lv, lt)) = self.expr(line, l) else {
                    return Some(None);
                };
                let Some((rv, rt)) = self.expr(line, r) else {
                    return Some(None);
                };
                let (lv, rv, t) = match (&lt, &rt) {
                    (Ty::Opt(a), b) if **a == *b && matches!(b, Ty::Str | Ty::Int | Ty::Bool) => {
                        (lv, E::Some(Box::new(rv)), lt.clone())
                    }
                    (a, Ty::Opt(b)) if **b == *a && matches!(a, Ty::Str | Ty::Int | Ty::Bool) => {
                        (E::Some(Box::new(lv)), rv, rt.clone())
                    }
                    (Ty::Opt(a), Ty::Opt(b)) if a == b => (lv, rv, lt.clone()),
                    (a, b) if a == b && matches!(a, Ty::Str | Ty::Int | Ty::Float | Ty::Bool) => {
                        (lv, rv, lt.clone())
                    }
                    _ => {
                        self.app_gap(
                            line,
                            "comparison of different or non-scalar types",
                            format!("{lt:?} and {rt:?}"),
                        );
                        return Some(None);
                    }
                };
                Some(Some((
                    E::Binary(*op, Box::new(lv), Box::new(rv), t),
                    Ty::Bool,
                )))
            }
            Expr::Call(name, args) if name == "now" && args.is_empty() => {
                Some(Some((E::Now, Ty::Time)))
            }
            _ => None,
        }
    }

    fn injected_service_call(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } = e
        else {
            return None;
        };
        let Expr::Prop { name, .. } = &**object else {
            return None;
        };
        let class = self.ctx.injected[name].clone();
        let php_rt_ok = self
            .ctx
            .services
            .and_then(|c| c.classes.get(&class))
            .and_then(|c| c.methods.get(&method.to_ascii_lowercase()))
            .is_some_and(|m| m.translated);
        if php_rt_ok {
            return None;
        }
        Some(self.call_app(line, &class, method, args, None))
    }

    fn injected_var_call(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } = e
        else {
            return None;
        };
        let Expr::Var(v) = &**object else {
            return None;
        };
        let class = self.injected_vars[v].clone();
        let php_rt_ok = self
            .ctx
            .services
            .and_then(|c| c.classes.get(&class))
            .and_then(|c| c.methods.get(&method.to_ascii_lowercase()))
            .is_some_and(|m| m.translated);
        if php_rt_ok {
            return Some(self.service_call_class(
                line,
                class,
                format!("${v}->{method}()"),
                method,
                args,
            ));
        }
        Some(self.call_app(line, &class, method, args, None))
    }

    fn config_value(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::Call(_, args) = e else {
            return None;
        };
        let Some(Expr::Str(key)) = Expr::positional(args, 0) else {
            self.app_gap(line, "config() with a computed key", String::new());
            return Some(None);
        };
        if self.ctx.services.is_none() {
            self.app_gap(
                line,
                "config() in an app without translated services",
                format!("`{key}`"),
            );
            return Some(None);
        }
        self.app()?.config_keys.borrow_mut().insert(key.clone());
        Some(Some((
            E::App(Box::new(AppE::Php {
                op: "config_json",
                args: vec![E::Str(key.clone())],
            })),
            Ty::Json,
        )))
    }

    fn string_cast_of_app_value(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::Unary(UnOp::CastString, x) = e else {
            return None;
        };
        let (v, ty) = self.expr(line, x)?;
        if let Some(text) = self.sent_as_text(&v) {
            return Some(Some((text, Ty::Str)));
        }
        match ty {
            Ty::Json => Some(Some((
                E::App(Box::new(AppE::Php {
                    op: "json_text",
                    args: vec![v],
                })),
                Ty::Str,
            ))),
            Ty::Opt(ref t) if **t == Ty::Str => Some(Some((
                E::App(Box::new(AppE::Php {
                    op: "opt_text_or_empty",
                    args: vec![v],
                })),
                Ty::Str,
            ))),
            _ => None,
        }
    }

    fn resolved_service_call(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } = e
        else {
            return None;
        };
        let Expr::Call(_, a) = &**object else {
            return None;
        };
        let Expr::ClassName(class) = &a[0].value else {
            return None;
        };
        // A container singleton (or value class) whose method the services rules
        // translate in full: the island reads it (`cognate_booted()`), as for an injected
        // one.
        let class = class.trim_start_matches('\\').to_owned();
        let php_rt_ok = self.ctx.services.is_some_and(|c| {
            c.world.as_ref().is_some_and(|w| {
                (w.booted(&class) || w.value_class(&class))
                    && w.fully_translated(&class, &method.to_ascii_lowercase())
            })
        });
        if php_rt_ok {
            return None;
        }
        Some(self.call_app(line, &class, method, args, None))
    }

    fn merge_input(&mut self, line: u32, args: &[php::Arg]) -> Option<Vec<S>> {
        let [
            php::Arg {
                name: None,
                value: Expr::Array(items),
                spread: false,
            },
        ] = args
        else {
            self.app_gap(
                line,
                "$request->merge() without a literal array",
                String::new(),
            );
            return None;
        };
        let mut values: Vec<(String, E)> = Vec::new();
        for item in items {
            let Some(Expr::Str(key)) = &item.key else {
                self.app_gap(line, "$request->merge() with a computed key", String::new());
                return None;
            };
            if item.spread
                || key.is_empty()
                || key.contains(['.', '*', '[', ']'])
                || key.parse::<i64>().is_ok()
                || values.iter().any(|(k, _)| k == key)
            {
                self.app_gap(
                    line,
                    "$request->merge() with a repeated, nested or numeric key",
                    key.clone(),
                );
                return None;
            }
            let (value, ty) = self.expr(line, &item.value)?;
            let value = match value.input_raw(true) {
                Some(raw) => raw,
                None if matches!(ty, Ty::Str | Ty::Int | Ty::Bool | Ty::Null) => value,
                None => {
                    self.app_gap(
                        line,
                        "$request->merge() with a non-scalar value",
                        key.clone(),
                    );
                    return None;
                }
            };
            values.push((key.clone(), value));
        }
        self.needs_request = true;
        self.uses.input = true;
        Some(vec![S::App(Box::new(AppS::MergeInput(E::JsonObject(
            values,
        ))))])
    }

    fn request_input(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::MethodCall {
            method,
            args,
            nullsafe: false,
            ..
        } = e
        else {
            return None;
        };
        let Some(Expr::Str(key)) = Expr::positional(args, 0) else {
            self.app_gap(line, "$request->input() with a computed key", String::new());
            return Some(None);
        };
        if key.contains('.') || key.contains('*') || args.len() > 2 {
            self.app_gap(
                line,
                "$request->input() with a dotted key or a default",
                String::new(),
            );
            return Some(None);
        }
        self.needs_request = true;
        self.uses.input = true;
        let base = if method == "input" {
            E::Input(key.clone())
        } else {
            E::App(Box::new(AppE::QueryParam(key.clone())))
        };
        // `input('key', $default)`: the default only when the request doesn't have the key. A key
        // sent empty or null is there, and PHP gives null.
        if method == "input"
            && let Some(d) = Expr::positional(args, 1)
        {
            let (op, d, ty) = match d {
                Expr::Str(d) => (
                    "input_text_or",
                    E::Str(d.clone()),
                    Ty::Opt(Box::new(Ty::Str)),
                ),
                Expr::Int(n) => ("sent_or_int", E::Int(*n), Ty::Json),
                Expr::Array(items) if items.is_empty() => {
                    return Some(Some((
                        E::App(Box::new(AppE::Php {
                            op: "sent_or_list",
                            args: vec![E::App(Box::new(AppE::InputValue(key.clone())))],
                        })),
                        Ty::Json,
                    )));
                }
                _ => {
                    self.app_gap(
                        line,
                        "$request->input() with a computed default",
                        String::new(),
                    );
                    return Some(None);
                }
            };
            return Some(Some((
                E::App(Box::new(AppE::Php {
                    op,
                    args: vec![E::App(Box::new(AppE::InputValue(key.clone()))), d],
                })),
                ty,
            )));
        }
        match Expr::positional(args, 1) {
            None => Some(Some((base, Ty::Opt(Box::new(Ty::Str))))),
            Some(Expr::Str(d)) => Some(Some((
                E::UnwrapOr(Box::new(base), Box::new(E::Str(d.clone()))),
                Ty::Str,
            ))),
            Some(_) => {
                self.app_gap(
                    line,
                    "$request->input() with a computed default",
                    String::new(),
                );
                Some(None)
            }
        }
    }

    fn request_boolean(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::MethodCall {
            args,
            nullsafe: false,
            ..
        } = e
        else {
            return None;
        };
        let key = match (Expr::positional(args, 0), Expr::positional(args, 1)) {
            (Some(Expr::Str(k)), None | Some(Expr::Bool(false)))
                if args.len() <= 2 && !k.contains('.') && !k.contains('*') =>
            {
                k.clone()
            }
            _ => {
                self.app_gap(
                    line,
                    "$request->boolean() with a computed or dotted key, or a default other than false",
                    String::new(),
                );
                return Some(None);
            }
        };
        self.needs_request = true;
        self.uses.input = true;
        Some(Some((
            E::App(Box::new(AppE::Php {
                op: "filter_bool",
                args: vec![E::Input(key)],
            })),
            Ty::Bool,
        )))
    }

    fn request_integer(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::MethodCall {
            args,
            nullsafe: false,
            ..
        } = e
        else {
            return None;
        };
        let key = match Expr::positional(args, 0) {
            Some(Expr::Str(k)) if args.len() <= 2 && !k.contains('.') && !k.contains('*') => {
                k.clone()
            }
            _ => {
                self.app_gap(
                    line,
                    "$request->integer() with a computed or dotted key",
                    String::new(),
                );
                return Some(None);
            }
        };
        let default = match Expr::positional(args, 1) {
            None => E::Int(0),
            Some(d) => {
                let Some((v, t)) = self.expr(line, d) else {
                    return Some(None);
                };
                if t != Ty::Int {
                    self.app_gap(
                        line,
                        "$request->integer() with a default that isn't an integer",
                        String::new(),
                    );
                    return Some(None);
                }
                v
            }
        };
        self.needs_request = true;
        self.uses.input = true;
        Some(Some((
            E::App(Box::new(AppE::Php {
                op: "input_integer",
                args: vec![E::App(Box::new(AppE::InputValue(key))), default],
            })),
            Ty::Int,
        )))
    }

    fn request_filled(&mut self, line: u32, args: &[php::Arg]) -> Option<(E, Ty)> {
        let key = match Expr::positional(args, 0) {
            Some(Expr::Str(k)) if args.len() == 1 && !k.contains('.') && !k.contains('*') => {
                k.clone()
            }
            _ => {
                self.app_gap(
                    line,
                    "$request->filled() with several keys, or a computed or dotted one",
                    String::new(),
                );
                return None;
            }
        };
        self.needs_request = true;
        self.uses.input = true;
        Some((
            E::App(Box::new(AppE::Php {
                op: "input_filled",
                args: vec![E::App(Box::new(AppE::InputValue(key)))],
            })),
            Ty::Bool,
        ))
    }

    fn url_of_path(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::Call(_, args) = e else {
            return None;
        };
        let (v, ty) = self.expr(line, &args[0].value)?;
        if ty != Ty::Str {
            self.app_gap(line, "url() of something other than text", String::new());
            return Some(None);
        }
        Some(Some((E::App(Box::new(AppE::Url(Box::new(v)))), Ty::Str)))
    }

    fn app_null_test(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::Binary(op @ (BinOp::Identical | BinOp::NotIdentical), l, r) = e else {
            return None;
        };
        let other = if matches!(&**r, Expr::Null) { l } else { r };
        let is_null = *op == BinOp::Identical;
        // `$m->f === null` uses no value of `f` but its nullness.
        self.null_test =
            matches!(&**other, Expr::Prop { object, .. } if matches!(&**object, Expr::Var(_)));
        let read = self.expr(line, other);
        self.null_test = false;
        let (v, ty) = read?;
        match ty {
            Ty::Opt(_) | Ty::OptModel(_) => Some(Some((E::IsNull(Box::new(v), is_null), Ty::Bool))),
            Ty::Json => {
                let test = E::App(Box::new(AppE::Php {
                    op: "json_is_null",
                    args: vec![v],
                }));
                Some(Some((
                    if is_null {
                        test
                    } else {
                        E::Not(Box::new(test))
                    },
                    Ty::Bool,
                )))
            }
            // A value that can't be null: the comparison is constant, as in PHP.
            Ty::Str | Ty::Int | Ty::Float | Ty::Bool | Ty::Model(_) | Ty::Time => {
                Some(Some((E::Bool(!is_null), Ty::Bool)))
            }
            _ => None,
        }
    }

    fn app_identity(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::Binary(op @ (BinOp::Identical | BinOp::NotIdentical), l, r) = e else {
            return None;
        };
        // An optional value against a value of its type: `null !== $x` holds.
        let (lv, lt) = self.expr(line, l)?;
        let (rv, rt) = self.expr(line, r)?;
        self.note_comparison(&lt, &rt);
        let (lv, rv, t) = match (&lt, &rt) {
            (Ty::Opt(a), b) if **a == *b && matches!(b, Ty::Str | Ty::Int | Ty::Bool) => {
                (lv, E::Some(Box::new(rv)), lt.clone())
            }
            (a, Ty::Opt(b)) if **b == *a && matches!(a, Ty::Str | Ty::Int | Ty::Bool) => {
                (E::Some(Box::new(lv)), rv, rt.clone())
            }
            (Ty::Opt(a), Ty::Opt(b)) if a == b => (lv, rv, lt.clone()),
            (Ty::Json, other) | (other, Ty::Json)
                if matches!(other, Ty::Str | Ty::Int | Ty::Bool | Ty::Json) =>
            {
                let (a, b) = (self.to_json(lv, &lt), self.to_json(rv, &rt));
                let test = E::App(Box::new(AppE::Php {
                    op: "identical_json",
                    args: vec![a, b],
                }));
                return Some(Some((
                    if *op == BinOp::Identical {
                        test
                    } else {
                        E::Not(Box::new(test))
                    },
                    Ty::Bool,
                )));
            }
            (a, b) if a == b && matches!(a, Ty::Str | Ty::Int | Ty::Float | Ty::Bool) => {
                return Some(Some((
                    E::Binary(*op, Box::new(lv), Box::new(rv), lt),
                    Ty::Bool,
                )));
            }
            _ => return None,
        };
        Some(Some((
            E::Binary(*op, Box::new(lv), Box::new(rv), t),
            Ty::Bool,
        )))
    }

    fn app_logic(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::Binary(op @ (BinOp::And | BinOp::Or), l, r) = e else {
            return None;
        };
        let (lv, lt) = self.expr(line, l)?;
        let lv = self.truthy(line, lv, &lt)?;
        let (rv, rt) = self.expr(line, r)?;
        let rv = self.truthy(line, rv, &rt)?;
        Some(Some((
            E::Binary(*op, Box::new(lv), Box::new(rv), Ty::Bool),
            Ty::Bool,
        )))
    }

    fn app_ternary(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::Ternary {
            cond,
            then: Some(then),
            otherwise,
        } = e
        else {
            return None;
        };
        if let Some(out) = self.narrowing_ternary(line, cond, then, otherwise) {
            return Some(out);
        }
        let (c, ct) = self.expr(line, cond)?;
        let c = self.truthy(line, c, &ct)?;
        let (mut a, mut at) = self.expr(line, then)?;
        let (mut b2, mut bt) = self.expr(line, otherwise)?;
        // `$x ? $query->get() : collect()` (or `[]`): the empty branch is an empty list of
        // the other branch's models.
        let empty_list = |e: &Expr| {
            matches!(e, Expr::Call(n, a) if n == "collect" && a.is_empty())
                || matches!(e, Expr::Array(items) if items.is_empty())
        };
        if let Ty::Models(m) = &at
            && empty_list(otherwise)
        {
            b2 = E::App(Box::new(AppE::Php {
                op: "empty_vec",
                args: vec![],
            }));
            bt = Ty::Models(m.clone());
        } else if let Ty::Models(m) = &bt
            && empty_list(then)
        {
            a = E::App(Box::new(AppE::Php {
                op: "empty_vec",
                args: vec![],
            }));
            at = Ty::Models(m.clone());
        }
        let ty = if at == bt {
            at.clone()
        } else {
            match unify(&[at.clone(), bt.clone()]) {
                Some(t) => t,
                None => match (&at, &bt) {
                    (Ty::Model(m), Ty::Null) | (Ty::Null, Ty::Model(m)) => Ty::OptModel(m.clone()),
                    // `$ok ? now() : null` (a nullable timestamp column's value).
                    (Ty::Time, Ty::Null) | (Ty::Null, Ty::Time) => Ty::Opt(Box::new(Ty::Time)),
                    _ => {
                        self.app_gap(
                            line,
                            "ternary with branches of different types",
                            format!("{at:?} / {bt:?}"),
                        );
                        return Some(None);
                    }
                },
            }
        };
        let a = self.coerce(line, a, &at, &ty)?;
        let b2 = self.coerce(line, b2, &bt, &ty)?;
        Some(Some((
            E::IfElse(Box::new(c), Box::new(a), Box::new(b2)),
            ty,
        )))
    }

    fn model_tenant_key(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::MethodCall {
            object,
            nullsafe: false,
            ..
        } = e
        else {
            return None;
        };
        let read = Expr::Prop {
            object: object.clone(),
            name: "id".to_owned(),
            nullsafe: false,
        };
        Some(self.expr(line, &read))
    }

    fn implode_call(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::Call(_, args) = e else {
            return None;
        };
        let (sep, st) = self.expr(line, &args[0].value)?;
        let (arr, at) = self.expr(line, &args[1].value)?;
        if st != Ty::Str || at != Ty::Json {
            self.app_gap(
                line,
                "implode() of something other than text and an array",
                format!("{st:?}, {at:?}"),
            );
            return Some(None);
        }
        Some(Some((
            E::App(Box::new(AppE::Php {
                op: "implode",
                args: vec![sep, arr],
            })),
            Ty::Str,
        )))
    }

    /// Whether PHP's answer for `in_array()` of a value of type `ty` in `list`, without `strict`,
    /// depends on opcache ([`written_list`]). Only texts are looked up another way.
    fn depends_on_opcache(&self, ty: &Ty, list: &Expr) -> bool {
        let text = |e: &Expr| match e {
            Expr::Var(v) => self.vars.get(v).is_none_or(may_be_text),
            _ => true,
        };
        may_be_text(ty)
            && written_list::depends_on_opcache(list, text, || {
                self.app()
                    .and_then(|a| a.facts.parse(&self.ctx.file))
                    .is_none_or(|f| written_list::writes_numbers(&f))
            })
    }

    fn in_array_call(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::Call(_, args) = e else {
            return None;
        };
        let Some(strict) = strict_argument(args) else {
            self.app_gap(
                line,
                "in_array() with a computed third argument",
                String::new(),
            );
            return Some(None);
        };
        let (n, nt) = self.expr(line, Expr::positional(args, 0)?)?;
        let (h, ht) = self.expr(line, Expr::positional(args, 1)?)?;
        self.note_comparison(&nt, &ht);
        if ht != Ty::Json {
            self.app_gap(
                line,
                "in_array() on something other than an array",
                String::new(),
            );
            return Some(None);
        }
        if !strict && self.depends_on_opcache(&nt, Expr::positional(args, 1)?) {
            self.app_gap(line, written_list::GAP, written_list::EVIDENCE.to_owned());
            return Some(None);
        }
        let n = self.to_json(n, &nt);
        Some(Some((
            E::App(Box::new(AppE::Php {
                op: if strict {
                    "in_array_strict"
                } else {
                    "in_array_loose"
                },
                args: vec![n, h],
            })),
            Ty::Bool,
        )))
    }

    fn empty_test(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::Empty(x) = e else {
            return None;
        };
        let (v, ty) = self.expr(line, x)?;
        let (v, ty) = match v.input_raw(true) {
            Some(raw) => (raw, Ty::Json),
            None => (v, ty),
        };
        let op = match ty {
            Ty::Json => "json_empty",
            Ty::Opt(ref i) if **i == Ty::Int => "opt_int_empty",
            Ty::Opt(ref i) if **i == Ty::Str => "opt_text_empty",
            Ty::Str => "text_empty",
            Ty::Int => "int_empty",
            _ => {
                self.app_gap(line, "empty() of this type", String::new());
                return Some(None);
            }
        };
        Some(Some((
            E::App(Box::new(AppE::Php { op, args: vec![v] })),
            Ty::Bool,
        )))
    }

    fn app_int_cast(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::Unary(UnOp::CastInt, x) = e else {
            return None;
        };
        let (v, ty) = self.expr(line, x)?;
        let (v, ty) = match v.input_raw(false) {
            Some(raw) => (raw, Ty::Json),
            None => (v, ty),
        };
        match ty {
            Ty::Int => Some(Some((v, Ty::Int))),
            Ty::Json => Some(Some((
                E::App(Box::new(AppE::Php {
                    op: "json_int",
                    args: vec![v],
                })),
                Ty::Int,
            ))),
            _ => None,
        }
    }

    fn app_sum(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::Binary(BinOp::Add, l, r) = e else {
            return None;
        };
        // `$array + [...]`: PHP's array union.
        let (lv, lt) = self.expr(line, l)?;
        if lt != Ty::Json {
            return None;
        }
        let (rv, rt) = self.expr(line, r)?;
        let rv = self.to_json(rv, &rt);
        Some(Some((
            E::App(Box::new(AppE::Php {
                op: "json_union",
                args: vec![lv, rv],
            })),
            Ty::Json,
        )))
    }

    fn bin2hex_call(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::Call(_, args) = e else {
            return None;
        };
        match Expr::positional(args, 0) {
            Some(Expr::Call(r, a)) if r == "random_bytes" && a.len() == 1 => {
                let (n, nt) = self.expr(line, Expr::positional(a, 0)?)?;
                if nt != Ty::Int {
                    return None;
                }
                Some(Some((
                    E::App(Box::new(AppE::Php {
                        op: "random_hex",
                        args: vec![n],
                    })),
                    Ty::Str,
                )))
            }
            _ => None,
        }
    }

    fn min_max_call(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::Call(name, args) = e else {
            return None;
        };
        let (a, at) = self.expr(line, Expr::positional(args, 0)?)?;
        let (b, bt) = self.expr(line, Expr::positional(args, 1)?)?;
        if at == Ty::Int && bt == Ty::Int {
            return Some(Some((E::Func(name.clone(), vec![a, b]), Ty::Int)));
        }
        None
    }

    fn date_format_call(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::MethodCall {
            object,
            args,
            nullsafe: false,
            ..
        } = e
        else {
            return None;
        };
        let (o, ot) = self.expr(line, object)?;
        if ot != Ty::Time {
            return None;
        }
        let Some(Expr::Str(fmt)) = Expr::positional(args, 0) else {
            self.app_gap(line, "format() with a computed format", String::new());
            return Some(None);
        };
        if let Some(c) = fmt
            .chars()
            .find(|c| c.is_ascii_alphabetic() && !PHP_DATE_LETTERS.contains(*c))
        {
            self.app_gap(
                line,
                "date format letter not translated yet",
                format!("`{c}` in `{fmt}`"),
            );
            return Some(None);
        }
        Some(Some((
            E::App(Box::new(AppE::Clock {
                op: "format",
                args: vec![o, E::Str(fmt.clone())],
            })),
            Ty::Str,
        )))
    }

    fn past_or_future(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::MethodCall {
            object,
            method,
            nullsafe: false,
            ..
        } = e
        else {
            return None;
        };
        let (o, ot) = self.expr(line, object)?;
        let o = match ot {
            Ty::Time => o,
            // Called on a value that may be null: PHP's `Error` when it is.
            Ty::Opt(ref t) if **t == Ty::Time => E::App(Box::new(AppE::Php {
                op: "must_some",
                args: vec![o, E::Str(method.to_string())],
            })),
            _ => return None,
        };
        Some(Some((
            E::App(Box::new(AppE::Clock {
                op: if method == "isPast" {
                    "is_past"
                } else {
                    "is_future"
                },
                args: vec![o],
            })),
            Ty::Bool,
        )))
    }

    fn fresh_model(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::MethodCall {
            object,
            nullsafe: false,
            ..
        } = e
        else {
            return None;
        };
        let (o, ty) = self.expr(line, object)?;
        let Ty::Model(m) = ty else {
            return None;
        };
        Some(Some((
            E::App(Box::new(AppE::Fresh {
                model: m.clone(),
                of: Box::new(o),
            })),
            Ty::OptModel(m),
        )))
    }

    fn model_key_value(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::MethodCall {
            object,
            nullsafe: false,
            ..
        } = e
        else {
            return None;
        };
        let Some((o, ty)) = self.expr(line, object) else {
            return Some(None);
        };
        if ty == Ty::PhpUser {
            return Some(Some((
                E::App(Box::new(AppE::GuardUserGet {
                    of: Box::new(o),
                    what: "key",
                    name: String::new(),
                })),
                Ty::Json,
            )));
        }
        let Ty::Model(m) = ty else {
            return None;
        };
        let model = self.app()?.model(&m).cloned()?;
        let key = model
            .fields
            .iter()
            .find(|f| f.key)
            .map_or_else(|| "id".to_owned(), |f| column_of(f).to_owned());
        self.prop(line, object, &key, false)
    }

    fn model_attribute(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::MethodCall {
            object,
            args,
            nullsafe: false,
            ..
        } = e
        else {
            return None;
        };
        let Expr::Str(attr) = &args[0].value else {
            return None;
        };
        let Some(Ty::Model(m)) = self
            .vars
            .get(match &**object {
                Expr::Var(v) => v,
                _ => return None,
            })
            .cloned()
        else {
            return None;
        };
        let model = self.app()?.model(&m).cloned()?;
        let known = model.fields.iter().any(|f| column_of(f) == attr.as_str())
            || model.relations.iter().any(|r| r.php_name == *attr);
        if !known {
            if self.has_accessor(&model.class, attr) {
                self.app_gap(
                    line,
                    "getAttribute() of an accessor",
                    format!("`{}::{attr}`", model.name),
                );
                return Some(None);
            }
            // A column the model leaves out: nothing holds its value (as `$m->col`).
            if let Some((column, why)) = model.left_out.iter().find(|(c, _)| c == attr) {
                self.app_gap(
                    line,
                    "read of a column the model leaves out",
                    format!("`{}.{column}` ({why})", model.table),
                );
                return Some(None);
            }
            return Some(Some((
                E::App(Box::new(AppE::Php {
                    op: "null_json",
                    args: vec![],
                })),
                Ty::Json,
            )));
        }
        self.prop(line, object, attr, false)
    }

    fn php_user_value(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } = e
        else {
            return None;
        };
        let (o, _) = self.expr(line, object)?;
        if method == "getAuthIdentifier" && args.is_empty() {
            return Some(Some((
                E::App(Box::new(AppE::GuardUserGet {
                    of: Box::new(o),
                    what: "key",
                    name: String::new(),
                })),
                Ty::Json,
            )));
        }
        let Some(Expr::Str(attr)) = Expr::positional(args, 0).filter(|_| args.len() == 1) else {
            self.app_gap(
                line,
                "getAttribute() with a computed name on a PHP user",
                String::new(),
            );
            return Some(None);
        };
        Some(self.guard_attribute(line, o, attr))
    }

    fn get_class_call(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::Call(_, args) = e else {
            return None;
        };
        let Some((o, ty)) = self.expr(line, &args[0].value) else {
            return Some(None);
        };
        if ty == Ty::PhpUser {
            return Some(Some((
                E::App(Box::new(AppE::GuardUserGet {
                    of: Box::new(o),
                    what: "class",
                    name: String::new(),
                })),
                Ty::Str,
            )));
        }
        let Ty::Model(m) = ty else {
            return None;
        };
        let class = self.app()?.model(&m)?.class.clone();
        Some(Some((E::Str(class), Ty::Str)))
    }

    /// Expressions every mode shares (middleware included).
    fn shared_expr(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        match e {
            // After `$next`, in a middleware that didn't start the tenant itself: a tenant the
            // handler started stays initialized for the rest of the PHP request, but ends with
            // the handler's future in the Rust app (`crate::bridge::in_tenant`).
            Expr::Prop { object, name, .. }
            | Expr::MethodCall {
                object,
                method: name,
                ..
            } if self.response_var.is_some()
                && !self.uses.tenant
                && !self.kept_tenant
                && (name == "initialized" || name == "getTenantKey")
                && matches!(&**object, Expr::Call(n, a) if (n == "tenancy" || n == "tenant") && a.is_empty()) =>
            {
                self.app_gap(
                    line,
                    "stancl/tenancy's tenant after `$next`",
                    "PHP middleware can read the handler's current tenant after `$next` returns. The translation cannot establish which tenant is active at this point.".to_owned(),
                );
                Some(None)
            }
            Expr::Var(v) if self.consts.contains_key(v) => {
                Some(Some((E::Bool(self.consts[v]), Ty::Bool)))
            }
            Expr::Ternary {
                cond,
                then: Some(then),
                otherwise,
            } if self.const_bool(cond).is_some() => {
                let pick = if self.const_bool(cond)? {
                    then
                } else {
                    otherwise
                };
                Some(self.expr(line, pick))
            }
            Expr::Binary(BinOp::Coalesce, l, r)
                if matches!(&**l, Expr::Ternary { cond, .. } if self.const_bool(cond).is_some())
                    || matches!(&**l, Expr::Null) =>
            {
                let (lv, lt) = self.expr(line, l)?;
                if lt == Ty::Null {
                    return Some(self.expr(line, r));
                }
                let (rv, rt) = self.expr(line, r)?;
                Some(self.unwrap_or(line, lv, lt, rv, rt))
            }
            Expr::Binary(BinOp::Coalesce, l, r)
                if self.ctx.mode == Mode::Middleware
                    && matches!(&**l, Expr::MethodCall { method, .. } if method == "query") =>
            {
                let (lv, lt) = self.expr(line, l)?;
                let (rv, rt) = self.expr(line, r)?;
                Some(self.unwrap_or(line, lv, lt, rv, rt))
            }
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if self.is_request(object)
                && method == "query"
                && self.ctx.mode == Mode::Middleware =>
            {
                let Some(Expr::Str(key)) = Expr::positional(args, 0) else {
                    self.app_gap(line, "$request->query() with a computed key", String::new());
                    return Some(None);
                };
                if args.len() > 1 {
                    self.app_gap(line, "$request->query() with a default", String::new());
                    return Some(None);
                }
                self.uses.query = true;
                Some(Some((
                    E::App(Box::new(AppE::QueryParam(key.clone()))),
                    Ty::Opt(Box::new(Ty::Str)),
                )))
            }
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if self.is_request(object) && method == "getPreferredLanguage" && args.len() == 1 => {
                let (list, lt) = self.expr(line, Expr::positional(args, 0)?)?;
                if lt != Ty::Json {
                    self.app_gap(
                        line,
                        "getPreferredLanguage() of something other than a list",
                        String::new(),
                    );
                    return Some(None);
                }
                Some(Some((
                    E::App(Box::new(AppE::PreferredLanguage(Box::new(list)))),
                    Ty::Str,
                )))
            }
            Expr::Call(name, args) if name == "is_string" && args.len() == 1 => {
                let (v, ty) = self.expr(line, Expr::positional(args, 0)?)?;
                let out = match ty {
                    Ty::Str => E::Bool(true),
                    Ty::Opt(ref t) if **t == Ty::Str => E::IsNull(Box::new(v), false),
                    Ty::Json => E::App(Box::new(AppE::Php {
                        op: "json_is_string",
                        args: vec![v],
                    })),
                    _ => E::Bool(false),
                };
                Some(Some((out, Ty::Bool)))
            }
            Expr::ClassConst(class, name) if name != "class" => {
                let app = self.app()?;
                let class = match class.as_str() {
                    "self" | "static" => {
                        self.self_class.clone().or_else(|| self.ctx.class.clone())?
                    }
                    c => c.trim_start_matches('\\').to_owned(),
                };
                let (_, parsed) = app.facts.class(&class)?;
                let c = parsed.class(&class)?;
                let (_, value) = c.constants.iter().find(|(n, _)| n == name)?.clone();
                if !matches!(
                    value,
                    Expr::Array(_) | Expr::Str(_) | Expr::Int(_) | Expr::Bool(_)
                ) {
                    return None;
                }
                Some(self.expr(line, &value))
            }
            Expr::Call(name, args)
                if name == "in_array"
                    && (args.len() == 2 || args.len() == 3)
                    && self.ctx.mode == Mode::Middleware =>
            {
                let Some(strict) = strict_argument(args) else {
                    self.app_gap(
                        line,
                        "in_array() with a computed third argument",
                        String::new(),
                    );
                    return Some(None);
                };
                let (n, nt) = self.expr(line, Expr::positional(args, 0)?)?;
                let (h, ht) = self.expr(line, Expr::positional(args, 1)?)?;
                self.note_comparison(&nt, &ht);
                if ht != Ty::Json {
                    self.app_gap(
                        line,
                        "in_array() on something other than an array",
                        String::new(),
                    );
                    return Some(None);
                }
                if !strict && self.depends_on_opcache(&nt, Expr::positional(args, 1)?) {
                    self.app_gap(line, written_list::GAP, written_list::EVIDENCE.to_owned());
                    return Some(None);
                }
                let n = self.to_json(n, &nt);
                Some(Some((
                    E::App(Box::new(AppE::Php {
                        op: if strict {
                            "in_array_strict"
                        } else {
                            "in_array_loose"
                        },
                        args: vec![n, h],
                    })),
                    Ty::Bool,
                )))
            }
            _ => None,
        }
    }

    /// The method `$this->name()` calls: on the current class or one of its app parents.
    fn this_method(&self, name: &str) -> Option<(String, php::FunctionLike)> {
        let app = self.app()?;
        let mut class = self.ctx.class.clone()?;
        for _ in 0..8 {
            let (_, parsed) = app.facts.class(&class)?;
            let c = parsed.class(&class)?;
            if let Some(m) = c.method(name) {
                return Some((class, m.clone()));
            }
            class = c.extends.clone()?.trim_start_matches('\\').to_owned();
            if !(class.starts_with("App\\") || class.starts_with("Modules\\")) {
                return None;
            }
        }
        None
    }

    /// Whether `Class::method` is a static method the app's model class declares.
    fn static_method(&self, class: &str, method: &str) -> bool {
        let Some(app) = self.app() else {
            return false;
        };
        app.facts
            .class(class)
            .and_then(|(_, p)| {
                p.class(class)
                    .and_then(|c| c.method(method).map(|m| m.is_static))
            })
            .unwrap_or(false)
    }

    /// `$request->attributes->get/has('name')`.
    fn request_attribute(&mut self, line: u32, method: &str, args: &[php::Arg]) -> Option<(E, Ty)> {
        let Some(Expr::Str(name)) = Expr::positional(args, 0) else {
            self.app_gap(
                line,
                "request attribute with a computed name",
                String::new(),
            );
            return None;
        };
        self.needs_request = true;
        match method {
            "has" if args.len() == 1 => {
                Some((E::App(Box::new(AppE::HasAttribute(name.clone()))), Ty::Bool))
            }
            "get" if args.len() == 1 => {
                let ty = self.app()?.attributes.borrow().get(name).cloned();
                let Some(Some(ty)) = ty else {
                    self.app_gap(
                        line,
                        "request attribute no translated middleware sets",
                        format!("`{name}`"),
                    );
                    return None;
                };
                let out = match &ty {
                    Ty::Model(m) => Ty::OptModel(m.clone()),
                    Ty::Json => Ty::Json,
                    other => Ty::Opt(Box::new(other.clone())),
                };
                Some((
                    E::App(Box::new(AppE::Attribute {
                        name: name.clone(),
                        ty,
                    })),
                    out,
                ))
            }
            _ => {
                self.app_gap(
                    line,
                    &format!("$request->attributes->{method}()"),
                    String::new(),
                );
                None
            }
        }
    }

    /// `$a ?? $b` beyond the handler rules: JSON with any default, optional values with a
    /// default of their type, `?->` chains.
    fn coalesce(&mut self, line: u32, l: &Expr, r: &Expr) -> Option<Option<(E, Ty)>> {
        // `$json['key'] ?? <default>`.
        if let Expr::Index(arr, Some(k)) = l
            && let Expr::Str(key) = &**k
        {
            // A key of an array of attributes (`body_mass.rs`).
            if self.mass_changed(arr) {
                let (lv, lt) = self.expr(line, l)?;
                let (rv, rt) = self.expr(line, r)?;
                return Some(self.unwrap_or(line, lv, lt, rv, rt));
            }
            let (a, at) = self.expr(line, arr)?;
            // A JSON column that may be null: `null['key'] ?? $d` is `$d` in PHP (no warning).
            let (a, at) = match &at {
                Ty::Opt(t) if **t == Ty::Json => (self.to_json(a, &at), Ty::Json),
                _ => (a, at),
            };
            if at == Ty::Json {
                let get = E::JsonGet {
                    value: Box::new(a),
                    key: key.clone(),
                    strict: false,
                };
                if matches!(r, Expr::Null) {
                    return Some(Some((get, Ty::Json)));
                }
                let (d, dt) = self.expr(line, r)?;
                let d = self.to_json(d, &dt);
                return Some(Some((
                    E::App(Box::new(AppE::Php {
                        op: "json_or",
                        args: vec![get, d],
                    })),
                    Ty::Json,
                )));
            }
            if let Ty::Input(_) = at {
                // An input field that may be null.
                let (lv, lt) = self.expr(line, l)?;
                // A list may be missing or null, whatever its rules.
                if lt == Ty::Json {
                    let (d, dt) = self.expr(line, r)?;
                    let d = self.to_json(d, &dt);
                    return Some(Some((
                        E::App(Box::new(AppE::Php {
                            op: "json_or",
                            args: vec![lv.input_as(InputRead::Exact, true), d],
                        })),
                        Ty::Json,
                    )));
                }
                // A required one is there: the default is never read.
                if !matches!(lt, Ty::Opt(_)) {
                    return Some(Some((lv, lt)));
                }
                let lv = lv.input_as(InputRead::Exact, true);
                let (rv, rt) = self.expr(line, r)?;
                return Some(self.unwrap_or(line, lv, lt, rv, rt));
            }
            return None;
        }
        // `$json[$key] ?? <default>` with a computed key.
        if let Expr::Index(arr, Some(k)) = l
            && !matches!(&**k, Expr::Str(_))
        {
            let (a, at) = self.expr(line, arr)?;
            let a = match &at {
                Ty::Json => a,
                Ty::Opt(t) if **t == Ty::Json => self.to_json(a, &at),
                _ => return None,
            };
            let (kv, kt) = self.expr(line, k)?;
            // A key that may be null is PHP's `""` key when it is.
            let key_ok = match &kt {
                Ty::Str | Ty::Int | Ty::Json => true,
                Ty::Opt(t) => matches!(**t, Ty::Str | Ty::Int),
                _ => false,
            };
            if !key_ok {
                return None;
            }
            let kv = self.to_json(kv, &kt);
            let get = E::App(Box::new(AppE::Php {
                op: "json_get_key",
                args: vec![a, kv],
            }));
            if matches!(r, Expr::Null) {
                return Some(Some((get, Ty::Json)));
            }
            let (d, dt) = self.expr(line, r)?;
            let d = self.to_json(d, &dt);
            return Some(Some((
                E::App(Box::new(AppE::Php {
                    op: "json_or",
                    args: vec![get, d],
                })),
                Ty::Json,
            )));
        }
        let (lv, lt) = self.expr(line, l)?;
        // `$models ?? collect()`: the list, or an empty one.
        if matches!(r, Expr::Call(n, a) if n == "collect" && a.is_empty())
            && let Ty::Opt(inner) = &lt
            && let Ty::Models(m) = &**inner
        {
            return Some(Some((
                E::App(Box::new(AppE::Php {
                    op: "unwrap_or_default",
                    args: vec![lv],
                })),
                Ty::Models(m.clone()),
            )));
        }
        let (rv, rt) = self.expr(line, r)?;
        Some(self.unwrap_or(line, lv, lt, rv, rt))
    }

    fn unwrap_or(&mut self, line: u32, lv: E, lt: Ty, rv: E, rt: Ty) -> Option<(E, Ty)> {
        // `$request->input('key') ?? 5`: the value as the request sent it, or the default.
        if let Ty::Opt(inner) = &lt
            && !matches!(&rt, Ty::Null | Ty::Opt(_))
            && **inner != rt
            && let Some(raw) = lv.input_raw(true)
        {
            let d = self.to_json(rv, &rt);
            return Some((
                E::App(Box::new(AppE::Php {
                    op: "json_or",
                    args: vec![raw, d],
                })),
                Ty::Json,
            ));
        }
        match (&lt, &rt) {
            (Ty::Json, _) => {
                let d = self.to_json(rv, &rt);
                Some((
                    E::App(Box::new(AppE::Php {
                        op: "json_or",
                        args: vec![lv, d],
                    })),
                    Ty::Json,
                ))
            }
            (Ty::Opt(inner), _) if **inner == rt => {
                Some((E::UnwrapOr(Box::new(lv), Box::new(rv)), rt))
            }
            (Ty::Opt(inner), Ty::Null) => Some((lv, Ty::Opt(inner.clone()))),
            (Ty::Opt(inner), Ty::Opt(r)) if inner == r => Some((
                E::App(Box::new(AppE::Php {
                    op: "or_else",
                    args: vec![lv, rv],
                })),
                lt.clone(),
            )),
            (Ty::OptModel(m), Ty::Model(n)) if m == n => {
                Some((E::UnwrapOr(Box::new(lv), Box::new(rv)), rt))
            }
            (Ty::Opt(inner), Ty::Json) => {
                let l = self.to_json(lv, &Ty::Opt(inner.clone()));
                Some((
                    E::App(Box::new(AppE::Php {
                        op: "json_or",
                        args: vec![l, rv],
                    })),
                    Ty::Json,
                ))
            }
            (a, b) if a == b => Some((lv, lt)),
            _ => {
                self.app_gap(
                    line,
                    "?? with a default of another type",
                    format!("{lt:?} ?? {rt:?}"),
                );
                None
            }
        }
    }

    /// `$x->field`, `$x?->field`, `$x->relation` on models.
    fn prop(
        &mut self,
        line: u32,
        object: &Expr,
        name: &str,
        nullsafe: bool,
    ) -> Option<Option<(E, Ty)>> {
        let null_test = std::mem::take(&mut self.null_test);
        let (o, ty) = self.expr(line, object)?;
        let (model, optional) = match &ty {
            Ty::Model(m) => (m.clone(), false),
            Ty::OptModel(m) => (m.clone(), true),
            _ => return None,
        };
        let app = self.app()?;
        let m = app.model(&model).cloned()?;
        let fname = names::ident(name);
        let _ = &fname;
        // A column the model leaves out: nothing holds its value.
        if let Some((column, why)) = m.left_out.iter().find(|(c, _)| c == name) {
            self.app_gap(
                line,
                "read of a column the model leaves out",
                format!("`{}.{column}` ({why})", m.table),
            );
            return Some(None);
        }
        if let Some(f) = m.fields.iter().find(|f| column_of(f) == name) {
            let fname = f.name.clone();
            let secure = self.secure_cast_of(&m, name);
            if let Some((kind, label)) = &secure
                && *kind == crate::models::SecureCast::NotModelled
            {
                self.secure_gap(line, "read", &m, name, label);
                return Some(None);
            }
            // The cast's read: `encrypted` decrypts; `hashed` reads the hash's text.
            let cast_op = match secure.as_ref().map(|(k, _)| *k) {
                Some(crate::models::SecureCast::Encrypted) => Some(("decrypt", "decrypt_opt")),
                Some(crate::models::SecureCast::Hashed) => Some(("hash_text", "hash_text_opt")),
                _ => None,
            };
            let cast = |e: E, t: Ty| -> (E, Ty) {
                match cast_op {
                    Some((one, opt)) => (
                        E::App(Box::new(AppE::Php {
                            op: if matches!(t, Ty::Opt(_)) { opt } else { one },
                            args: vec![e],
                        })),
                        t,
                    ),
                    None if f.sqlite_tiny || f.mysql_float => (
                        E::App(Box::new(AppE::Php {
                            op: if matches!(t, Ty::Opt(_)) {
                                "opt_tiny_read"
                            } else {
                                "tiny_read"
                            },
                            args: vec![e],
                        })),
                        t,
                    ),
                    None => (e, t),
                }
            };
            if f.hidden && !matches!(f.ty, FieldType::Text | FieldType::PasswordHash) {
                self.app_gap(
                    line,
                    "read of a hidden model field",
                    format!("`{model}::{name}`"),
                );
                return Some(None);
            }
            self.held_field(&o, name);
            if f.sqlite_tiny {
                self.sqlite_tiny_reads
                    .borrow_mut()
                    .push(format!("`{}.{name}`", m.table));
            }
            // A time column without a date cast: PHP's attribute is the text, the model holds a
            // point in time. Only a comparison with null reads it.
            if f.uncast_time.is_some() && !null_test {
                self.uncast_time_gap(line, "read", &m, f);
                return Some(None);
            }
            // A column PHP fetches by PHP version where the app's PHP range doesn't settle it, or a
            // PostgreSQL `real` column. Only a comparison with null reads it.
            if (f.version_read.is_some() || f.real4) && !null_test {
                self.version_read_gap(line, "read", &m, f);
                return Some(None);
            }
            let base = match &f.ty {
                FieldType::Timestamp | FieldType::DateTime => Some(Ty::Time),
                FieldType::PasswordHash => Some(Ty::Str),
                ft => field_ty(ft),
            };
            let Some(base) = base else {
                self.app_gap(
                    line,
                    "read of a model field of an unsupported type",
                    format!("`{model}::{name}`"),
                );
                return Some(None);
            };
            let widen = matches!(f.ty, FieldType::I16 | FieldType::I32);
            let copy = matches!(base, Ty::Int | Ty::Float | Ty::Bool | Ty::Time);
            let time = base == Ty::Time;
            let json = base == Ty::Json;
            if optional {
                if !nullsafe {
                    let t = if f.nullable {
                        Ty::Opt(Box::new(base))
                    } else {
                        base
                    };
                    return Some(Some(cast(
                        E::App(Box::new(AppE::MustField {
                            of: Box::new(o),
                            field: fname,
                            widen,
                            copy,
                            nullable: f.nullable,
                            time,
                            json,
                        })),
                        t,
                    )));
                }
                return Some(Some(cast(
                    E::App(Box::new(AppE::OptField {
                        of: Box::new(o),
                        field: fname,
                        nullable: f.nullable,
                        widen,
                        time,
                        json,
                    })),
                    Ty::Opt(Box::new(base)),
                )));
            }
            let t = if f.nullable {
                Ty::Opt(Box::new(base.clone()))
            } else {
                base.clone()
            };
            // PHP's `encrypted` cast decrypts on read, with the app key; `hashed` reads the hash.
            if cast_op.is_some() {
                let read = E::Field(Box::new(o), fname, t.clone());
                return Some(Some(cast(read, t)));
            }
            let read = E::Field(Box::new(o), fname, t.clone());
            let (read, _) = cast(read, t.clone());
            let read = if widen {
                E::App(Box::new(AppE::Widen(Box::new(read), f.nullable)))
            } else {
                read
            };
            // Checked against null by the enclosing `if` (`T::narrowed_fields`): its value.
            if f.nullable
                && let Expr::Var(v) = object
                && self.narrowed_fields.contains(&(v.clone(), name.to_owned()))
            {
                return Some(Some((
                    E::App(Box::new(AppE::Php {
                        op: "checked",
                        args: vec![read],
                    })),
                    base,
                )));
            }
            return Some(Some((read, t)));
        }
        // A belongs-to or has-one relation, read with a query (Laravel Rust panics on a
        // relation that wasn't loaded; PHP loads it lazily, so the query runs where it does).
        let Some(rel) = m.relations.iter().find(|r| r.php_name == name).cloned() else {
            let kept = self.ctx.app.and_then(|a| a.kept_relation(&model, name));
            match kept {
                Some(why) => self.app_gap(line, "read of a relation to a model PHP keeps", why),
                None => self.app_gap(
                    line,
                    "read of a model accessor or unknown property",
                    format!("`{model}->{name}`"),
                ),
            }
            return Some(None);
        };
        // A relation an eager load (`with()`) filled (v0.11): PHP reads what the eager query
        // loaded (`select .. where fk in (..)`, every parent's keys at once, in that query's row
        // order), not a query of its own; laravel-rust's eager load runs the same query shape
        // (laravel-rust-database 0.1.5 `src/model/relation.rs` `related_rows`, `is_in(keys)`).
        if self
            .loaded_of(object)
            .is_some_and(|paths| paths.contains(name))
            && matches!(
                rel.kind,
                RelationKind::BelongsTo | RelationKind::HasOne | RelationKind::HasMany
            )
        {
            let many = rel.kind == RelationKind::HasMany;
            let target = rel.target.clone();
            if optional && !nullsafe {
                self.app_gap(
                    line,
                    "loaded relation read on a model that may be null, without `?->`",
                    format!("`{model}->{name}`"),
                );
                return Some(None);
            }
            let wrap = !many && !rel.optional;
            let inner = if many {
                Ty::Models(target)
            } else {
                Ty::OptModel(target)
            };
            let ty = if optional && many {
                Ty::Opt(Box::new(inner))
            } else {
                inner
            };
            return Some(Some((
                E::App(Box::new(AppE::Loaded {
                    of: Box::new(o),
                    of_optional: optional,
                    field: rel.field.clone(),
                    many,
                    wrap,
                })),
                ty,
            )));
        }
        // A has-many relation read as a property: PHP loads it lazily with `$m->rel()->get()`,
        // which the query rules translate (through `?->` too).
        if rel.kind == RelationKind::HasMany {
            let query = Expr::MethodCall {
                object: Box::new(Expr::MethodCall {
                    object: Box::new(object.clone()),
                    method: name.to_owned(),
                    args: Vec::new(),
                    nullsafe,
                }),
                method: "get".to_owned(),
                args: Vec::new(),
                nullsafe: false,
            };
            return Some(self.expr(line, &query));
        }
        let Some((fk_col, other_col)) = rel.keys.clone() else {
            self.app_gap(
                line,
                "read of a relation of this kind",
                format!("`{model}->{name}` ({:?})", rel.kind),
            );
            return Some(None);
        };
        // `$x->relation` on a model that may be null, without `?->`: PHP's warning when it is.
        let (o, optional) = if optional && !nullsafe {
            (
                E::App(Box::new(AppE::Php {
                    op: "must",
                    args: vec![o, E::Str(name.to_owned())],
                })),
                false,
            )
        } else {
            (o, optional)
        };
        let target = rel.target.clone();
        let target_model = app.model(&target).cloned()?;
        if self
            .connection_is_known(line, &target_model.class)
            .is_none()
        {
            return Some(None);
        }
        // Models of a connection of their own are related on that one.
        let connection = self.pinned_connection(&target_model.class);
        let on = |related: AppE| match connection {
            Some(name) => E::OnConnection(name, Box::new(E::App(Box::new(related)))),
            None => E::App(Box::new(related)),
        };
        match rel.kind {
            RelationKind::BelongsTo => {
                let fk = m.fields.iter().find(|f| column_of(f) == fk_col)?;
                let owner = target_model
                    .fields
                    .iter()
                    .find(|f| column_of(f) == other_col)?;
                Some(Some((
                    on(AppE::Related {
                        of: Box::new(o),
                        of_optional: optional,
                        target: target.clone(),
                        kind: RelationKind::BelongsTo,
                        fk: fk.name.clone(),
                        fk_nullable: fk.nullable,
                        other: owner.name.clone(),
                        soft: target_model.soft,
                    }),
                    Ty::OptModel(target),
                )))
            }
            RelationKind::HasOne => {
                let fk = target_model
                    .fields
                    .iter()
                    .find(|f| column_of(f) == fk_col)?;
                let local = m.fields.iter().find(|f| column_of(f) == other_col)?;
                Some(Some((
                    on(AppE::Related {
                        of: Box::new(o),
                        of_optional: optional,
                        target: target.clone(),
                        kind: RelationKind::HasOne,
                        fk: fk.name.clone(),
                        fk_nullable: fk.nullable,
                        other: local.name.clone(),
                        soft: target_model.soft,
                    }),
                    Ty::OptModel(target),
                )))
            }
            _ => {
                self.app_gap(
                    line,
                    "read of a to-many relation as a property",
                    format!("`{model}->{name}`"),
                );
                Some(None)
            }
        }
    }

    /// `->all()` at the end of a collection chain over models.
    fn collection(&mut self, line: u32, object: &Expr) -> Option<Option<(E, Ty)>> {
        // `X->map(fn)->values()->all()` or `X->map(fn)->all()`.
        let mut cur = object;
        let mut reindexed = false;
        if let Expr::MethodCall {
            object: o,
            method,
            args,
            ..
        } = cur
            && method == "values"
            && args.is_empty()
        {
            cur = o;
            reindexed = true;
        }
        let Expr::MethodCall {
            object: list,
            method,
            args,
            nullsafe: false,
        } = cur
        else {
            return None;
        };
        if method == "pluck" {
            return Some(self.app_query(line, cur));
        }
        if method != "map" || args.len() != 1 || !args[0].plain() {
            return None;
        }
        let Expr::Closure(f) = &args[0].value else {
            self.app_gap(
                line,
                "map() with something other than a closure",
                String::new(),
            );
            return Some(None);
        };
        // `->get(['a', 'b'])` whose callback reads only those columns: the models (v0.11,
        // `columns_only_callback`).
        let narrowed = self.columns_only_callback(list, "map", args);
        let list: &Expr = narrowed.as_ref().unwrap_or(list);
        // The list: models from a query, or `?? collect()` around one.
        let (l, lt) = self.expr(line, list)?;
        let (model, l) = match lt {
            Ty::Models(m) => (m, l),
            // An array (a `pluck()`ed column, say): the collection's `map` is PHP's `array_map`
            // (keys kept), `values()` its `array_values`, by the services rules (an island).
            Ty::Json => {
                let arg = |value: Expr| php::Arg {
                    name: None,
                    value,
                    spread: false,
                };
                let mapped = Expr::Call(
                    "array_map".to_owned(),
                    vec![arg(Expr::Closure(f.clone())), arg(list.clone())],
                );
                let e = if reindexed {
                    Expr::Call("array_values".to_owned(), vec![arg(mapped)])
                } else {
                    mapped
                };
                return Some(self.expr(line, &e));
            }
            _ => {
                self.app_gap(
                    line,
                    "map() over something other than a list of models",
                    format!("{lt:?}"),
                );
                return Some(None);
            }
        };
        if f.params.len() != 1 || !f.uses.is_empty() && !f.arrow {
            self.app_gap(line, "map() with a closure of another shape", String::new());
            return Some(None);
        }
        let var = f.params[0].name.clone();
        let Some(Stmt::Return(_, Some(body))) = f.body.first() else {
            self.app_gap(line, "map() closure with statements", String::new());
            return Some(None);
        };
        let saved = self.vars.clone();
        self.vars.insert(var.clone(), Ty::Model(model.clone()));
        let b = self.expr(line, body);
        self.vars = saved;
        let (b, bt) = b?;
        let b = self.to_json(b, &bt);
        Some(Some((
            E::App(Box::new(AppE::MapModels {
                list: Box::new(l),
                var,
                body: Box::new(b),
            })),
            Ty::Json,
        )))
    }

    /// A guarded model has no ordinary struct binding. Its projected table is
    /// available only to an entire scalar query on its safe columns.
    fn aggregate_table(&self, class: &str, e: &Expr) -> Option<&ir::Model> {
        let app = self.app()?;
        app.kept_models.get(class)?;
        let table = app.query_only.iter().find(|m| m.class == class)?;
        scalar_aggregate(e, |column| {
            table.fields.iter().any(|f| column_of(f) == column)
        })
        .then_some(table)
    }

    /// Whether an expression is a query this module translates.
    pub(super) fn app_query_shape(&self, e: &Expr) -> bool {
        let mut cur = e;
        let mut n = 0;
        loop {
            match cur {
                Expr::MethodCall { object, method, .. }
                    if n == 0
                        && matches!(
                            method.as_str(),
                            "delete" | "update" | "forceDelete" | "restore"
                        )
                        && matches!(
                            &**object,
                            Expr::MethodCall { .. } | Expr::StaticCall { .. }
                        ) =>
                {
                    // `Model::query()->..->delete()` / `->update([..])` (v0.11): the query's own
                    // write. `$model->update([..])` on a variable stays the model's.
                    n += 1;
                    cur = object;
                }
                Expr::MethodCall { object, method, .. } => {
                    // `$model->relation()` (or `$a->b?->relation()`) starts the chain.
                    let starts = match &**object {
                        Expr::Var(v) => {
                            matches!(self.vars.get(v), Some(Ty::Model(_) | Ty::OptModel(_)))
                        }
                        Expr::Prop { object: o, .. } => !php::is_this(o),
                        _ => false,
                    };
                    if starts && !APP_QUERY.contains(&method.as_str()) {
                        return n >= 1;
                    }
                    if !APP_QUERY.contains(&method.as_str()) && self.scope_of(cur).is_none() {
                        return false;
                    }
                    n += 1;
                    // `$model->relation()` starts a query.
                    if let Expr::Var(v) = &**object
                        && matches!(self.vars.get(v), Some(Ty::Model(_)))
                    {
                        return n >= 2 || method != "fresh";
                    }
                    if matches!(&**object, Expr::Prop { .. })
                        && let Expr::MethodCall { .. } = cur
                    {
                        // `$x->rel?->items()` and the like start from a model expression.
                        return n >= 2;
                    }
                    cur = object;
                }
                Expr::StaticCall { class, method, .. } => {
                    // `Model::count()` and the other methods that run the query stand alone.
                    let class = &self.own_model_class(class).unwrap_or_else(|| class.clone());
                    return (self.ctx.structs.contains_key(class)
                        || self.aggregate_table(class, e).is_some())
                        && (APP_QUERY.contains(&method.as_str())
                            || method == "query"
                            || method == "on"
                            || n >= 1 && self.static_scope(class, method))
                        && (n >= 1
                            || matches!(
                                method.as_str(),
                                "create"
                                    | "firstOrCreate"
                                    | "updateOrCreate"
                                    | "firstOrNew"
                                    | "with"
                                    | "withCount"
                                    | "find"
                                    | "findOrFail"
                                    | "count"
                                    | "exists"
                                    | "first"
                                    | "firstOrFail"
                                    | "get"
                                    | "pluck"
                            ));
                }
                _ => return false,
            }
        }
    }

    /// A local scope (`scopeInSeason`) the chain calls, on the model the chain is about.
    fn scope_of(&self, e: &Expr) -> Option<String> {
        let Expr::MethodCall { method, .. } = e else {
            return None;
        };
        let mut models = self.ctx.structs.keys();
        models
            .find(|class| self.local_scope(class, method).is_ok())
            .cloned()
    }
}

/// The column a field stands for.
/// The condition of a column `AppS::Fill` sets when it changes another one, whose field is the
/// argument. Only the write itself knows it: [`fill_changed`].
const FILL_CHANGED: &str = "fill_changed";

/// The field whose change is the condition `sent` of a column of `AppS::Fill`.
pub fn fill_changed(sent: &E) -> Option<&str> {
    let E::App(a) = sent else {
        return None;
    };
    match &**a {
        AppE::Php { op, args } if *op == FILL_CHANGED => match args.as_slice() {
            [E::Str(field)] => Some(field),
            _ => None,
        },
        _ => None,
    }
}

pub(super) fn column_of(f: &ir::Field) -> &str {
    f.column.as_deref().unwrap_or(&f.name)
}

/// Only a static query with plain filters and a zero-argument scalar terminal.
/// Never grant access merely because a longer chain ends in count() or exists().
fn scalar_aggregate(e: &Expr, allowed: impl Fn(&str) -> bool) -> bool {
    let mut current = e;
    let mut terminal = true;
    loop {
        let (method, args, inner) = match current {
            Expr::StaticCall { method, args, .. } => (method.as_str(), args, None),
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } => (method.as_str(), args, Some(object.as_ref())),
            _ => return false,
        };
        let valid = if terminal {
            matches!(method, "count" | "exists") && args.is_empty()
        } else if method == "where" && matches!(args.len(), 2 | 3) {
            // PHP rewrites inequality with null to IS NOT NULL. The ordinary
            // optional-key guard returns zero or false instead. Only equality
            // can use that guard when the filter value might be absent.
            let safe_value = args.len() == 2
                || matches!(Expr::positional(args, 1), Some(Expr::Str(op)) if op == "=")
                || matches!(
                    Expr::positional(args, 2),
                    Some(Expr::Int(_) | Expr::Float(_))
                );
            safe_value
                && matches!(Expr::positional(args, 0), Some(Expr::Str(column)) if allowed(column))
        } else {
            inner.is_none() && method == "query" && args.is_empty()
        };
        if !valid {
            return false;
        }
        let Some(next) = inner else {
            return true;
        };
        terminal = false;
        current = next;
    }
}

/// A query's filters: `(field, op, value)`.
pub(super) type Filters = Vec<(String, &'static str, E)>;

/// Raw attributes: (attribute, Rust field, how PHP holds it).
type RawAttrsList = Vec<(String, String, &'static str)>;

/// The variable that carries a created model's raw attributes into an observer.
pub const RAW_ATTRIBUTES: &str = "cognate_attributes";

/// The variable that carries an updated model's changes (`getChanges()`) into an `updated`
/// observer (generators v0.10).
pub const RAW_CHANGES: &str = "cognate_changes";

/// Whether a method's body calls `->getChanges()`.
fn reads_changes(body: &[Stmt]) -> bool {
    let mut hit = false;
    for s in body {
        php::visit_stmt(s, &mut |e| {
            if matches!(e, Expr::MethodCall { method, args, .. } if method == "getChanges" && args.is_empty())
            {
                hit = true;
            }
        });
    }
    hit
}

/// The PHP attribute name of a Rust field.
pub(super) fn column_of_name(m: &ir::Model, field: &str) -> String {
    m.fields
        .iter()
        .find(|f| f.name == field)
        .map_or_else(|| field.to_owned(), |f| column_of(f).to_owned())
}

/// The evidence of a write to a column `m` doesn't map: the column, and for a column of the table
/// the model leaves out, why (its type, or its cast: `models::column_cast`).
pub(super) fn unmapped_column(m: &ir::Model, column: &str) -> String {
    match m.left_out.iter().find(|(c, _)| c == column) {
        Some((_, why)) => format!("`{}::{column}`: the model leaves it out ({why})", m.name),
        None => format!("`{}::{column}`", m.name),
    }
}

/// The relation paths an eager load (`with()`) loads on the models a translated query gives
/// (v0.11): `a.b` also loads `a`. `None` for anything else.
pub(super) fn eager_paths(v: &E) -> Option<std::collections::BTreeSet<String>> {
    let E::App(a) = v else {
        return None;
    };
    let AppE::Query(q) = &**a else {
        return None;
    };
    if q.with.is_empty()
        || q.with_rust.len() != q.with.len()
        || !matches!(
            q.end,
            QEnd::Get | QEnd::Page(..) | QEnd::First | QEnd::FirstOrFail | QEnd::Find(..)
        )
        || !q.guards.is_empty()
    {
        return None;
    }
    let mut out = std::collections::BTreeSet::new();
    for p in &q.with {
        let parts: Vec<&str> = p.split('.').collect();
        for i in 1..=parts.len() {
            out.insert(parts[..i].join("."));
        }
    }
    Some(out)
}

/// `AppS::Write`'s operator for a column the row gets and the model variable doesn't.
pub const ROW_ONLY: &str = "row=";

/// Whether a method's body calls `->getAttributes()`.
pub(super) fn reads_attributes(body: &[Stmt]) -> bool {
    let mut hit = false;
    for s in body {
        php::visit_stmt(s, &mut |e| {
            if matches!(e, Expr::MethodCall { method, args, .. } if method == "getAttributes" && args.is_empty())
            {
                hit = true;
            }
        });
    }
    hit
}

/// Whether a method's body reads attributes of a model without their casts, `getAttributes()`
/// aside ([`reads_attributes`]).
pub(super) fn reads_raw(body: &[Stmt]) -> bool {
    const RAW: [&str; 4] = ["getChanges", "getDirty", "getPrevious", "getRawOriginal"];
    let mut hit = false;
    for s in body {
        php::visit_stmt(s, &mut |e| {
            hit |= matches!(e, Expr::MethodCall { method, .. } if RAW.contains(&method.as_str()));
        });
    }
    hit
}

/// Whether the column holds days or points in time.
fn time_column(f: &ir::Field) -> bool {
    matches!(
        f.ty,
        FieldType::Date | FieldType::Timestamp | FieldType::DateTime
    )
}

/// The type every branch's value fits: the same type, or JSON for text, numbers and JSON.
fn unify(tys: &[Ty]) -> Option<Ty> {
    let first = tys.first()?.clone();
    if tys.iter().all(|t| *t == first) {
        return Some(first);
    }
    let jsonable = |t: &Ty| {
        matches!(
            t,
            Ty::Json | Ty::Str | Ty::Int | Ty::Float | Ty::Bool | Ty::Null
        ) || matches!(t, Ty::Opt(i) if matches!(**i, Ty::Str | Ty::Int))
    };
    if tys.iter().all(jsonable) {
        return Some(Ty::Json);
    }
    None
}

/// The letters `crate::clock::php_format` writes like PHP.
pub const PHP_DATE_LETTERS: &str = "djDlSmnMFYyHGhgisAauvUPO";

/// Query builder methods this module translates.
const APP_QUERY: &[&str] = &[
    "withTrashed",
    "onlyTrashed",
    "withoutTrashed",
    "query",
    "when",
    "where",
    "whereKey",
    "whereNull",
    "whereNotNull",
    "whereIn",
    "whereNotIn",
    "orWhere",
    "orWhereNull",
    "orWhereNotNull",
    "orderBy",
    "orderByDesc",
    "latest",
    "oldest",
    "limit",
    "take",
    "lockForUpdate",
    "sharedLock",
    "lock",
    "with",
    "withCount",
    "get",
    "first",
    "firstOrFail",
    "count",
    "exists",
    "find",
    "findOrFail",
    "pluck",
    "create",
    "firstOrCreate",
    "updateOrCreate",
    "firstOrNew",
    "cursor",
    "lazy",
];

/// The gap of a call of a method that may start a tenant where the code after it can't go on in
/// the tenant.
pub(crate) const TENANT_CALL_GAP: &str =
    "call of a method that starts a tenant, where the code after it can't go on in the tenant";

/// The gap of `tenancy()->initialize()` in a callback other than a tenant's `run()`.
pub(crate) const TENANT_IN_CALLBACK_GAP: &str =
    "tenancy()->initialize() inside a callback whose tenant the generated code can't carry";

impl T<'_, '_> {
    /// Why a call of a method that may leave a tenant initialized (`AppFn::tenant`, app-fn-tenant) isn't
    /// translated here, or `None` when it is. PHP keeps the tenant for the rest of the request;
    /// the targets carry it to the code after the call only for a call in a handler's or a
    /// function's own block (not a nested block, a callback, a `try` or the rest of the body's
    /// own `tenancy()->initialize()`), where the code after it is the rest of that block.
    fn tenant_call_refused(&self) -> Option<&'static str> {
        if !matches!(self.ctx.mode, Mode::Handler | Mode::Function) {
            return Some("outside a route action or one of the app's methods");
        }
        if self.tx.is_some() {
            return Some(
                "inside a callback (`DB::transaction()`, `$tenant->run()`, `tenancy()->central()`)",
            );
        }
        if !self.scopes.is_empty() {
            return Some("inside a block (an `if`, a loop, a `try`, a callback)");
        }
        if self.in_tenant_rest {
            return Some("after the body's own `tenancy()->initialize()`");
        }
        None
    }

    /// A call of the app's PHP method `class::method`: translated once into `src/app_code.rs`.
    pub(super) fn call_app(
        &mut self,
        line: u32,
        class: &str,
        method: &str,
        args: &[php::Arg],
        _recv: Option<E>,
    ) -> Option<(E, Ty)> {
        self.app()?;
        // Eloquent's `Model` parameters take the caller's models: the method is translated once
        // for each set of model classes it is called with (`class::method<Board>`).
        let generic = self.model_args(line, class, method, args)?;
        let app = self.app()?;
        let key = if generic.is_empty() {
            format!("{class}::{method}")
        } else {
            let models: Vec<String> = generic
                .values()
                .map(|t| match t {
                    Ty::Model(m) | Ty::OptModel(m) => m.clone(),
                    Ty::PhpUser => "PhpUser".to_owned(),
                    _ => String::new(),
                })
                .collect();
            format!("{class}::{method}<{}>", models.join(","))
        };
        if app.busy.borrow().contains(&key) {
            self.app_gap(
                line,
                "recursive call between the app's methods",
                format!("`{key}`"),
            );
            return None;
        }
        let known = app.fns.borrow().get(&key).cloned();
        let f = match known {
            Some(f) => f,
            None => {
                let f = self.translate_fn(class, method, &key, &generic)?;
                self.ctx
                    .app?
                    .fns
                    .borrow_mut()
                    .insert(key.clone(), f.clone());
                f
            }
        };
        if let Err(gaps) = &f.body {
            let first = gaps.first();
            self.gap(
                line,
                first.map_or(GapClass::NotYet, |g| g.class),
                &format!(
                    "call of `{}::{method}()`, not translated",
                    names::basename(class)
                ),
                first
                    .map(|g| {
                        format!(
                            "{} at {}{}",
                            g.construct,
                            g.location.clone().unwrap_or_default(),
                            if g.evidence.is_empty() {
                                String::new()
                            } else {
                                format!(": {}", g.evidence)
                            }
                        )
                    })
                    .unwrap_or_default(),
            );
            return None;
        }
        if args.iter().any(|a| a.name.is_some() || a.spread) {
            self.app_gap(
                line,
                "call with named or spread arguments",
                format!("`{key}`"),
            );
            return None;
        }
        // A function translated up to a guard prefix: the caller answers 501 where it does, so
        // nothing may have been written before the call.
        if let Some(cut) = &f.cut {
            if self.wrote {
                self.app_gap(
                    line,
                    "call of a partly translated function after a write",
                    format!("`{key}` stops at {}", cut.location),
                );
                return None;
            }
            if self.inherited_cut.is_none() {
                self.inherited_cut = Some(cut.clone());
            }
        }
        if f.params.iter().any(|p| p.name == RAW_CHANGES)
            && self.vars.get(RAW_CHANGES) != Some(&Ty::Json)
        {
            let why = self.changes_why.take().unwrap_or_else(|| {
                "it isn't an `updated` observer of a write whose changes are followed (an increment or decrement, or the update of a row a query read: `update([..])`, `save()`, `updateOrCreate()`, a found `firstOrNew()` model's `save()`)".to_owned()
            });
            self.app_gap(
                line,
                "getChanges() of a model the caller didn't just change",
                format!("`{key}`: {why}"),
            );
            return None;
        }
        if f.params.iter().any(|p| p.name == RAW_ATTRIBUTES)
            && self.vars.get(RAW_ATTRIBUTES) != Some(&Ty::Json)
        {
            let why = match self.created_raw.take() {
                Some(Err(why)) => why,
                _ => "it isn't called right after a create".to_owned(),
            };
            self.app_gap(
                line,
                "getAttributes() of a model the caller didn't just create",
                format!("`{key}`: {why}"),
            );
            return None;
        }
        // PHP ignores an argument the function has no parameter for, but computes it.
        let ignored = args.iter().skip(f.params.len()).any(|a| {
            !matches!(
                a.value,
                Expr::Var(_)
                    | Expr::Str(_)
                    | Expr::Int(_)
                    | Expr::Float(_)
                    | Expr::Bool(_)
                    | Expr::Null
            ) && !matches!(&a.value, Expr::Array(items) if items.is_empty())
        });
        if ignored {
            self.app_gap(
                line,
                "call with a computed argument the function has no parameter for",
                format!("`{key}`"),
            );
            return None;
        }
        let mut out = Vec::new();
        for (i, p) in f.params.iter().enumerate() {
            if p.request {
                match args.get(i).map(|a| &a.value) {
                    Some(a) if self.is_request(a) => {
                        self.needs_request = true;
                        continue;
                    }
                    _ => {
                        self.app_gap(
                            line,
                            "a Request argument other than the request",
                            format!("`{key}`"),
                        );
                        return None;
                    }
                }
            }
            match args.get(i) {
                Some(a) if p.by_ref => {
                    // PHP passes the object: the callee's writes are the caller's model's.
                    let (Expr::Var(var), Ty::Model(m)) = (&a.value, &p.ty) else {
                        self.app_gap(
                            line,
                            "a model a function writes, passed as something other than a variable",
                            format!("`{key}` `${}`", p.name),
                        );
                        return None;
                    };
                    if !self.vars.contains_key(var) {
                        // Not bound (an earlier statement wasn't translated): the ordinary rules
                        // name the gap.
                        self.expr(line, &a.value)?;
                        return None;
                    }
                    if self.vars.get(var) != Some(&Ty::Model(m.clone())) {
                        self.app_gap(
                            line,
                            "a model a function writes, passed as a value of another type",
                            format!("`{key}` `${}`", p.name),
                        );
                        return None;
                    }
                    self.force_mut.insert(var.clone());
                    self.passed(line, &p.name, &f.loads, &a.value)?;
                    let passed = E::App(Box::new(AppE::RefMut {
                        var: var.clone(),
                        model: m.clone(),
                    }));
                    self.held_passed(p, &f, &passed);
                    self.order_passed(p, &f, &passed);
                    out.push(passed);
                }
                Some(a) => {
                    let (v, ty) = self.expr(line, &a.value)?;
                    self.passed(line, &p.name, &f.loads, &a.value)?;
                    self.held_passed(p, &f, &v);
                    self.order_passed(p, &f, &v);
                    let v = self.coerce_declared(line, v, &ty, &p.ty)?;
                    out.push(v);
                }
                None => match &p.default {
                    Some(d) => out.push(d.clone()),
                    None => {
                        self.app_gap(
                            line,
                            "call without a required argument",
                            format!("`{key}` `${}`", p.name),
                        );
                        return None;
                    }
                },
            }
        }
        if args.len() > f.params.len() {
            self.app_gap(
                line,
                "call with more arguments than parameters",
                format!("`{key}`"),
            );
            return None;
        }
        if f.tenant {
            if let Some(why) = self.tenant_call_refused() {
                self.app_gap(line, TENANT_CALL_GAP, format!("`{key}`: {why}"));
                return None;
            }
            self.tenant_calls += 1;
            self.starts_tenant = true;
        }
        if f.locale {
            self.uses_locale = true;
        }
        for g in &f.runtime_gaps {
            if !self.runtime_gaps.contains(g) {
                self.runtime_gaps.push(g.clone());
            }
        }
        // Called inside a transaction, the callee's conditional paths are this body's; called by
        // another function, they stay conditional; a handler's own call runs outside one.
        for g in &f.tx_runtime_gaps {
            let into = if self.in_transaction() {
                &mut self.runtime_gaps
            } else if matches!(self.ctx.mode, Mode::Function | Mode::Job) {
                &mut self.tx_runtime_gaps
            } else {
                continue;
            };
            if !into.contains(g) {
                into.push(g.clone());
            }
        }
        Some((
            E::App(Box::new(AppE::Call {
                function: f.rust.clone(),
                args: out,
                request: f.request,
                locale: f.locale,
                tenant: f.tenant,
            })),
            f.ret.clone(),
        ))
    }

    /// The models a call passes to the method's Eloquent `Model` parameters: parameter name ->
    /// the model type it is translated with. `None` (with a gap) when such an argument isn't a
    /// model variable.
    fn model_args(
        &mut self,
        line: u32,
        class: &str,
        method: &str,
        args: &[php::Arg],
    ) -> Option<BTreeMap<String, Ty>> {
        let mut out = BTreeMap::new();
        let Some(m) = self.find_method(class, method) else {
            return Some(out);
        };
        for (i, p) in m.params.iter().enumerate() {
            let hint = p.hint.as_deref().unwrap_or("").trim_start_matches('\\');
            let (nullable, hint) = match hint.strip_prefix('?') {
                Some(h) => (true, h.trim_start_matches('\\')),
                None => (p.nullable, hint),
            };
            if hint != ELOQUENT_MODEL {
                continue;
            }
            let ty = match args.get(i).map(|a| &a.value) {
                Some(Expr::Var(v)) => self.vars.get(v).cloned(),
                // No model to translate the method for: the parameter stays a gap there.
                Some(Expr::Null) | None => continue,
                Some(_) => {
                    self.app_gap(
                        line,
                        "argument for an Eloquent `Model` parameter that isn't a model variable",
                        format!("`{class}::{method}` `${}`", p.name),
                    );
                    return None;
                }
            };
            let bound = match ty {
                Some(Ty::Model(m)) if nullable => Ty::OptModel(m),
                Some(Ty::Model(m)) => Ty::Model(m),
                Some(Ty::OptModel(m)) if nullable => Ty::OptModel(m),
                // A PHP guard user (a model only the PHP app loads).
                Some(Ty::PhpUser) if !nullable => Ty::PhpUser,
                other => {
                    self.app_gap(
                        line,
                        "argument for an Eloquent `Model` parameter that isn't one of the app's models",
                        format!("`{class}::{method}` `${}`: {other:?}", p.name),
                    );
                    return None;
                }
            };
            out.insert(p.name.clone(), bound);
        }
        Some(out)
    }

    /// The PHP method `class::method`, on the class or one of its app parents. Not a parent's
    /// where a trait may have one: PHP takes the trait's.
    pub(super) fn find_method(&self, class: &str, method: &str) -> Option<php::FunctionLike> {
        let app = self.ctx.app?;
        let mut owner = class.to_owned();
        for _ in 0..8 {
            let (_, parsed) = app.facts.class(&owner)?;
            let c = parsed.class(&owner)?;
            if let Some(m) = c.method(method) {
                return Some(m.clone());
            }
            if hooks::in_traits(app.facts, c, method, hooks::MODEL) {
                return None;
            }
            match c.extends.clone() {
                Some(p) if p.trim_start_matches('\\').starts_with("App\\") => {
                    owner = p.trim_start_matches('\\').to_owned();
                }
                _ => return None,
            }
        }
        None
    }

    /// Translates the PHP method `class::method` (found on the class or an app parent), once for
    /// `key`: `generic` gives the model types of its Eloquent `Model` parameters.
    fn translate_fn(
        &mut self,
        class: &str,
        method: &str,
        key: &str,
        generic: &BTreeMap<String, Ty>,
    ) -> Option<AppFn> {
        let app = self.ctx.app?;
        let key = key.to_owned();
        // The declaring class: the class or one of its app parents.
        let mut owner = class.to_owned();
        let mut found = app.overrides.borrow().get(&key).cloned();
        for _ in 0..8 {
            if found.is_some() {
                break;
            }
            let Some((file, parsed)) = app.facts.class(&owner) else {
                break;
            };
            let Some(c) = parsed.class(&owner) else {
                break;
            };
            if let Some(m) = c.method(method) {
                found = Some((file, c.clone(), m.clone()));
                break;
            }
            if hooks::in_traits(app.facts, c, method, hooks::MODEL) {
                break;
            }
            match c.extends.clone() {
                Some(p) if p.trim_start_matches('\\').starts_with("App\\") => {
                    owner = p.trim_start_matches('\\').to_owned();
                }
                _ => break,
            }
        }
        let Some((file, c, m)) = found else {
            self.app_gap(
                m_line(self),
                "call of a method that isn't in the app's code",
                format!("`{key}`"),
            );
            return None;
        };
        let rust = {
            let mut names_ = app.names.borrow_mut();
            let mut base = format!(
                "{}_{}",
                names::snake(names::basename(&owner)),
                names::snake(method)
            );
            for t in generic.values() {
                if let Ty::Model(m) | Ty::OptModel(m) = t {
                    base.push('_');
                    base.push_str(&names::snake(m));
                }
            }
            names::unique(base, &mut names_)
        };
        let source = format!("{file}:{}", m.line);
        let mut gaps = Vec::new();
        let gap = |construct: &str, evidence: String| Gap {
            class: GapClass::NotYet,
            construct: construct.to_owned(),
            location: Some(format!("{file}:{}", m.line)),
            evidence,
            bridge: None,
        };
        // A class whose methods change its own properties isn't a set of functions.
        let stateful = c.methods.iter().any(|mm| {
            mm.name != "__construct"
                && mm.body.iter().any(|s| {
                    let mut hit = false;
                    php::visit_stmt(s, &mut |e| {
                        if let Expr::Assign { target, .. } = e
                            && matches!(&**target, Expr::Prop { object, .. } | Expr::Index(object, _) if php::is_this(object) || matches!(&**object, Expr::Prop { object: o, .. } if php::is_this(o)))
                        {
                            hit = true;
                        }
                    });
                    hit
                })
        });
        if stateful {
            gaps.push(gap(
                "method of a class that keeps state between calls",
                format!("`{owner}`"),
            ));
        }
        // Default-deny (`attributes::unread_in_chain`): the class (the app parent declaring the
        // method included) carries an attribute the generator doesn't read.
        for why in crate::attributes::unread_in_chain(app.facts, class, crate::attributes::ALLOWED)
        {
            gaps.push(gap(
                crate::attributes::CONSTRUCT,
                crate::attributes::evidence(&why),
            ));
        }
        // The signature.
        let mut params = Vec::new();
        let mut request = None;
        let mut vars = BTreeMap::new();
        let mut request_var = None;
        for (i, p) in m.params.iter().enumerate() {
            let hint = p.hint.as_deref().unwrap_or("").trim_start_matches('\\');
            if hint == "Illuminate\\Http\\Request" {
                request = Some(i);
                request_var = Some(p.name.clone());
                params.push(FnParam {
                    name: p.name.clone(),
                    ty: Ty::Null,
                    by_ref: false,
                    default: None,
                    request: true,
                });
                continue;
            }
            let ty = match generic.get(&p.name) {
                Some(t) => Some(t.clone()),
                None => self.hint_ty(hint, p.nullable),
            };
            let Some(ty) = ty else {
                gaps.push(gap(
                    "parameter of an unsupported type",
                    format!("`{hint} ${}`", p.name),
                ));
                continue;
            };
            let default = match &p.default {
                None => None,
                Some(Expr::Null) => Some(E::App(Box::new(AppE::Php {
                    op: "none",
                    args: vec![],
                }))),
                Some(Expr::Str(s)) => Some(match &ty {
                    Ty::Opt(_) => E::Some(Box::new(E::Str(s.clone()))),
                    _ => E::Str(s.clone()),
                }),
                Some(Expr::Int(n)) => Some(E::Int(*n)),
                Some(Expr::Bool(b)) => Some(E::Bool(*b)),
                // `array $x = []`: an empty array (`json_encode([])` is a list).
                Some(Expr::Array(items)) if items.is_empty() && ty == Ty::Json => {
                    Some(E::App(Box::new(AppE::Php {
                        op: "empty_list",
                        args: vec![],
                    })))
                }
                Some(_) => {
                    gaps.push(gap(
                        "parameter with a computed default",
                        format!("`${}`", p.name),
                    ));
                    None
                }
            };
            vars.insert(p.name.clone(), ty.clone());
            params.push(FnParam {
                name: p.name.clone(),
                ty,
                by_ref: false,
                default,
                request: false,
            });
        }
        // `$model->getAttributes()` on the one model parameter: the raw attributes the caller's
        // create left (`cognate_attributes`, which the caller binds before it calls the observer).
        if reads_attributes(&m.body)
            && params
                .iter()
                .filter(|p| matches!(p.ty, Ty::Model(_)))
                .count()
                == 1
        {
            vars.insert(RAW_ATTRIBUTES.to_owned(), Ty::Json);
            params.push(FnParam {
                name: RAW_ATTRIBUTES.to_owned(),
                ty: Ty::Json,
                by_ref: false,
                default: Some(E::Var(RAW_ATTRIBUTES.to_owned(), Ty::Json)),
                request: false,
            });
        }
        if reads_changes(&m.body)
            && params
                .iter()
                .filter(|p| matches!(p.ty, Ty::Model(_)))
                .count()
                == 1
        {
            vars.insert(RAW_CHANGES.to_owned(), Ty::Json);
            params.push(FnParam {
                name: RAW_CHANGES.to_owned(),
                ty: Ty::Json,
                by_ref: false,
                default: Some(E::Var(RAW_CHANGES.to_owned(), Ty::Json)),
                request: false,
            });
        }
        let ret = match m.returns.as_deref().map(|r| r.trim_start_matches('\\')) {
            None | Some("void") => Ty::Null,
            Some(r) => {
                let (nullable, r) = match r.strip_prefix('?') {
                    Some(r) => (true, r),
                    None => (false, r),
                };
                // A date a method gives is a value of its own, as `Ty::Time` is.
                let date = super::carbon::is_carbon(r).then(|| match nullable {
                    true => Ty::Opt(Box::new(Ty::Time)),
                    false => Ty::Time,
                });
                match date.or_else(|| self.hint_ty(r, nullable)) {
                    Some(t) => t,
                    None => {
                        gaps.push(gap("return type not translated", format!("`{r}`")));
                        Ty::Null
                    }
                }
            }
        };
        if !gaps.is_empty() {
            return Some(AppFn {
                key,
                rust,
                source,
                params,
                ret,
                request,
                locale: false,
                body: Err(gaps),
                cut: None,
                runtime_gaps: Vec::new(),
                tx_runtime_gaps: Vec::new(),
                parts: Vec::new(),
                tenant: false,
                loads: super::loads::Loads::default(),
                counts: Counts::default(),
            });
        }
        let injected = super::injected(&c);
        let ctx = Ctx {
            structs: self.ctx.structs,
            fields: self.ctx.fields.clone(),
            relations: self.ctx.relations.clone(),
            route_names: self.ctx.route_names,
            views: self.ctx.views,
            mode: Mode::Function,
            this_props: BTreeMap::new(),
            file: file.clone(),
            lang: self.ctx.lang,
            services: self.ctx.services,
            injected,
            app: self.ctx.app,
            class: Some(owner.clone()),
            returns: Some(ret.clone()),
            global: false,
            // Shared by every caller: a tenant may be current.
            tenant_routes: true,
            host_params: Vec::new(),
        };
        app.busy.borrow_mut().insert(key.clone());
        let writes = super::mass::rewritten_body(&m, &ctx);
        let m = writes.as_ref().unwrap_or(&m);
        let mut t = T::new(&ctx, vars);
        t.created_reads = super::tx::created_reads(&m.body);
        t.mass_vars = super::mass::mass_vars(&m.body);
        t.shown_models = super::mass::shown(&m.body, &t.number_columns());
        t.touched = super::loads::touched(&m.body);
        t.load_uses = super::loads::uses(&m.body);
        t.foldable = super::foldable_vars(&m.body);
        t.filled = super::loops::filled(&m.body);
        t.request_var = request_var;
        t.originals = super::stmt_addresses(&m.body);
        t.compared = crate::mysql_queries::compared(&m.body);
        t.named = super::named::of(&ctx, &m.body);
        // A private method's text parameters bound to the literals its calls pass (v0.12).
        t.param_values = super::views::param_literals(&c, m, &file);
        t.declared = (
            format!("{owner}::{}", m.name),
            m.returns.clone().unwrap_or_default(),
        );
        for s in &m.body {
            php::visit_stmt(s, &mut |_| t.counts.expressions += 1);
        }
        // Statement by statement, as a handler: a body that can't be translated in full may keep
        // its guard prefix (nothing before it writes) and answer 501 from there.
        let mut stmts = Vec::new();
        let mut ok = true;
        let mut first_write: Option<(u32, usize, usize)> = None;
        let mut first_gap: Option<(u32, usize, usize)> = None;
        let mut after_write: Option<super::reads::AfterWrite> = None;
        let mut marks: Vec<super::reads::Mark> = Vec::new();
        let mut parts = Vec::new();
        let late = super::reads::validates_late(&m.body);
        for (i, s) in m.body.iter().enumerate() {
            if first_write.is_none() && super::php_writes(s, &t.ctx.effectful_injected()) {
                first_write = Some((s.line(), stmts.len(), t.gaps.len()));
            }
            if let Some((_, line)) = late.filter(|(at, _)| *at == i) {
                t.gaps.push(super::late_validate_gap(&file, line));
                if first_gap.is_none() {
                    first_gap = Some((line, stmts.len(), t.gaps.len() - 1));
                }
                ok = false;
                continue;
            }
            if let Some(r) = t.tenant_rest(s, &m.body[i + 1..]) {
                if let Some((_, line)) = late {
                    t.gaps.push(super::late_validate_gap(&file, line));
                }
                match r.filter(|_| late.is_none()) {
                    Some(v) => {
                        let at = stmts.len();
                        after_write = after_write.or(Some(super::reads::AfterWrite {
                            write: at,
                            reads: at,
                        }));
                        marks.push(super::reads::mark(s, at, &t.ctx.effectful_injected(), true));
                        stmts.extend(v);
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
                Some(v) => {
                    after_write = after_write.or_else(|| {
                        let source = std::slice::from_ref(s);
                        let package = t.package_calls > calls;
                        super::reads::after_write(
                            source,
                            &v,
                            at,
                            &t.ctx.effectful_injected(),
                            package,
                        )
                    });
                    marks.push(super::reads::mark(
                        s,
                        at,
                        &t.ctx.effectful_injected(),
                        t.package_calls > calls,
                    ));
                    t.credit_stmt(s);
                    stmts.extend(v);
                }
                None => {
                    if first_gap.is_none() {
                        first_gap = Some((s.line(), at, before));
                    }
                    ok = false;
                }
            }
        }
        app.busy.borrow_mut().remove(&key);
        if ok && t.gaps.is_empty() {
            t.astray(m.line, &stmts);
        }
        let counts = t.counts;
        let mut loads = t.body_loads(&params, &m.body);
        t.held_loads(&params, &mut loads);
        let tenant = t.starts_tenant;
        let locale = t.uses_locale;
        let runtime_gaps = t.runtime_gaps.clone();
        let tx_runtime_gaps = t.tx_runtime_gaps.clone();
        let mut cut = t.inherited_cut.clone();
        let written_params = super::tx::written_models(&stmts, &t.force_mut, &mut params);
        if let Err(g) = written_params {
            t.gaps.push(Gap {
                class: GapClass::NotYet,
                construct: g.0,
                location: Some(format!("{file}:{}", m.line)),
                evidence: g.1,
                bridge: None,
            });
            ok = false;
        }
        let body = if ok && t.gaps.is_empty() && !t.sets_locale {
            super::mark_mutable_with(&mut stmts, &t.force_mut);
            if ret == Ty::Null && !super::leaves(&stmts) {
                stmts.push(S::App(Box::new(AppS::ReturnVoid)));
            }
            let args: Vec<String> = m.params.iter().map(|p| p.name.clone()).collect();
            t.settle_sums(&mut stmts);
            parts = super::reads::parts(&stmts, &marks, None, after_write, &args);
            if let Some(after) = after_write {
                super::reads::check_first(&mut stmts, None, after, &args);
            }
            if ret != Ty::Null && !super::leaves(&stmts) {
                Err(vec![gap(
                    "function that can end without returning its value",
                    String::new(),
                )])
            } else {
                Ok(stmts)
            }
        } else if !t.sets_locale
            && let Some((mut prefix, c)) =
                super::guard_prefix(&ctx, &mut t, stmts.clone(), first_write, first_gap)
        {
            super::mark_mutable_with(&mut prefix, &t.force_mut);
            cut = Some(c);
            Ok(prefix)
        } else {
            let mut g = t.gaps;
            if g.is_empty() {
                g.push(gap("statement not translated", String::new()));
            }
            Err(g)
        };
        Some(AppFn {
            key,
            rust,
            source,
            params,
            ret,
            request,
            locale,
            body,
            cut,
            runtime_gaps,
            tx_runtime_gaps,
            parts,
            tenant,
            loads,
            counts,
        })
    }

    /// `$q = Model::query()->..;` (a builder that doesn't run) whose later statements read `$q`
    /// once on every path (one read, or one in each branch of a single ternary), as the start of
    /// a chain: the rest with the builder in `$q`'s place (generators v0.10). PHP's builder is
    /// mutable, so a second chain on it would see the first one's `where()`: then it isn't
    /// inlined. Nor when a variable the builder reads is assigned before the use.
    pub(super) fn query_var_inline(&self, s: &Stmt, rest: &[Stmt]) -> Option<Vec<Stmt>> {
        self.ctx.app?;
        let Stmt::Expr(
            _,
            Expr::Assign {
                op: php::AssignOp::Assign,
                target,
                value,
            },
        ) = s
        else {
            return None;
        };
        let Expr::Var(var) = &**target else {
            return None;
        };
        if self.vars.contains_key(var) {
            return None;
        }
        let Expr::MethodCall { method, .. } = &**value else {
            return None;
        };
        if QUERY_RUNS.contains(&method.as_str()) || !self.app_query_shape(value) {
            return None;
        }
        // The builder's own reads aren't assigned before the use.
        let mut reads = BTreeSet::new();
        php::visit_expr(value, &mut |x| {
            if let Expr::Var(v) = x {
                reads.insert(v.clone());
            }
        });
        for st in rest {
            let mut clash = false;
            php::visit_stmt(st, &mut |x| {
                if let Expr::Assign { target, .. } = x
                    && let Expr::Var(v) = &**target
                    && (reads.contains(v) || v == var)
                {
                    clash = true;
                }
            });
            if clash {
                return None;
            }
        }
        // One read on every path.
        let mut total = 0;
        for st in rest {
            php::visit_stmt(st, &mut |x| {
                if matches!(x, Expr::Var(v) if v == var) {
                    total += 1;
                }
            });
        }
        let once = total == 1 || {
            let mut split = false;
            for st in rest {
                php::visit_stmt(st, &mut |x| {
                    if let Expr::Ternary {
                        then: Some(t),
                        otherwise,
                        cond,
                    } = x
                        && var_reads(t, var) == 1
                        && var_reads(otherwise, var) == 1
                        && var_reads(cond, var) == 0
                    {
                        split = true;
                    }
                });
            }
            split && total == 2
        };
        if !once {
            return None;
        }
        replace_var_stmts(rest, var, value)
    }

    /// The record PHP class `fqn` is, when it is one ([`RecordDef`]).
    pub(super) fn record_def(&self, fqn: &str) -> Option<RecordDef> {
        let app = self.ctx.app?;
        let fqn = fqn.trim_start_matches('\\');
        if let Some(d) = app.records.borrow().get(fqn) {
            return Some(d.clone());
        }
        let (_, parsed) = app.facts.class(fqn)?;
        let c = parsed.class(fqn)?;
        // A class carrying an attribute the generator doesn't read (`attributes::unread`)
        // isn't a record: its uses are what any other class's are.
        if c.kind != php::ClassKind::Class
            || c.extends.is_some()
            || !c.traits.is_empty()
            || !c.properties.is_empty()
            || c.modifiers.iter().any(|m| m == "abstract")
            || !crate::attributes::unread(c, crate::attributes::ALLOWED).is_empty()
        {
            return None;
        }
        let ctor = c.method("__construct")?;
        if !ctor.body.is_empty()
            || ctor.params.is_empty()
            || ctor
                .params
                .iter()
                .any(|p| p.promoted.is_none() || p.variadic || p.by_ref)
        {
            return None;
        }
        let mut fields = Vec::new();
        let mut holds_models = false;
        for p in &ctor.params {
            let hint = p.hint.as_deref().unwrap_or("").trim_start_matches('\\');
            let ty = match hint {
                "Illuminate\\Support\\Collection"
                | "Illuminate\\Database\\Eloquent\\Collection" => {
                    let model = collection_model(
                        ctor.doc.as_deref().unwrap_or(""),
                        &p.name,
                        self.ctx.structs,
                    )?;
                    holds_models = true;
                    Ty::KeyedModels(model)
                }
                h if self.ctx.structs.contains_key(h) => {
                    holds_models = true;
                    let m = self.ctx.structs[h].clone();
                    if p.nullable {
                        Ty::OptModel(m)
                    } else {
                        Ty::Model(m)
                    }
                }
                h if h == fqn => return None,
                h => self.hint_ty(h, p.nullable)?,
            };
            fields.push(RecordField {
                php: p.name.clone(),
                rust: names::ident(&p.name),
                ty,
            });
        }
        if !holds_models {
            return None;
        }
        let def = RecordDef {
            fqn: fqn.to_owned(),
            name: names::type_name(names::basename(fqn)),
            fields,
        };
        app.records.borrow_mut().insert(fqn.to_owned(), def.clone());
        Some(def)
    }

    /// `new X(..)`, `$x->prop` and `$x->method(..)` of a record.
    fn record_expr(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let record_var = |t: &Self, o: &Expr| match o {
            Expr::Var(v) => match t.vars.get(v) {
                Some(Ty::Record(c)) => Some(c.clone()),
                _ => None,
            },
            _ => None,
        };
        match e {
            Expr::New { class, args } => {
                let def = self.record_def(class)?;
                let mut values: Vec<Option<&Expr>> = vec![None; def.fields.len()];
                for (i, a) in args.iter().enumerate() {
                    let at = match &a.name {
                        Some(n) => def.fields.iter().position(|f| &f.php == n),
                        None => (i < def.fields.len()).then_some(i),
                    };
                    match at {
                        Some(at) if !a.spread => values[at] = Some(&a.value),
                        _ => {
                            self.app_gap(
                                line,
                                "record built with an argument its constructor doesn't take",
                                format!("`new {class}`"),
                            );
                            return Some(None);
                        }
                    }
                }
                let mut fields = Vec::new();
                for (f, v) in def.fields.iter().zip(values) {
                    let Some(v) = v else {
                        self.app_gap(
                            line,
                            "record built without a required argument",
                            format!("`{class}` `${}`", f.php),
                        );
                        return Some(None);
                    };
                    let Some((x, ty)) = self.expr(line, v) else {
                        return Some(None);
                    };
                    let x = if ty == f.ty {
                        x
                    } else {
                        match self.coerce(line, x, &ty, &f.ty) {
                            Some(x) => x,
                            None => return Some(None),
                        }
                    };
                    fields.push((f.rust.clone(), x));
                }
                Some(Some((
                    E::App(Box::new(AppE::RecordNew {
                        ty: record_type(&def.fqn),
                        fields,
                    })),
                    Ty::Record(def.fqn.clone()),
                )))
            }
            Expr::Prop {
                object,
                name,
                nullsafe: false,
            } => {
                let class = record_var(self, object)?;
                let def = self.record_def(&class)?;
                let Some(f) = def.fields.iter().find(|f| &f.php == name) else {
                    self.app_gap(
                        line,
                        "property a record doesn't have",
                        format!("`{class}::${name}`"),
                    );
                    return Some(None);
                };
                let Some((base, _)) = self.expr(line, object) else {
                    return Some(None);
                };
                Some(Some((
                    E::App(Box::new(AppE::RecordField {
                        base: Box::new(base),
                        field: f.rust.clone(),
                    })),
                    f.ty.clone(),
                )))
            }
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } => {
                let class = record_var(self, object)?;
                let app = self.ctx.app?;
                let (_, parsed) = app.facts.class(&class)?;
                let c = parsed.class(&class)?;
                let Some(m) = c.method(method).filter(|m| !m.is_static) else {
                    self.app_gap(
                        line,
                        "method a record doesn't have",
                        format!("`{class}::{method}()`"),
                    );
                    return Some(None);
                };
                let [Stmt::Return(_, Some(body))] = m.body.as_slice() else {
                    self.app_gap(
                        line,
                        "method of a record that isn't one `return` expression",
                        format!("`{class}::{method}()`"),
                    );
                    return Some(None);
                };
                // The arguments go in as written: only plain values (a variable, a literal, a
                // property of a variable), so none is evaluated twice or out of order.
                let plain = |x: &Expr| match x {
                    Expr::Var(_)
                    | Expr::Str(_)
                    | Expr::Int(_)
                    | Expr::Float(_)
                    | Expr::Bool(_)
                    | Expr::Null => true,
                    Expr::Prop { object, .. } => matches!(&**object, Expr::Var(v) if v != "this"),
                    _ => false,
                };
                let mut map = BTreeMap::new();
                map.insert("this".to_owned(), (**object).clone());
                for (i, p) in m.params.iter().enumerate() {
                    let given = args
                        .iter()
                        .enumerate()
                        .find(|(j, a)| match &a.name {
                            Some(n) => n == &p.name,
                            None => *j == i,
                        })
                        .map(|(_, a)| a.value.clone())
                        .or_else(|| p.default.clone());
                    match given {
                        Some(v) if plain(&v) => {
                            map.insert(p.name.clone(), v);
                        }
                        _ => {
                            self.app_gap(
                                line,
                                "record method call with an argument that isn't a plain value",
                                format!("`{class}::{method}()` `${}`", p.name),
                            );
                            return Some(None);
                        }
                    }
                }
                let Some(inlined) = substitute(body, &map) else {
                    self.app_gap(
                        line,
                        "method of a record that can't be inlined",
                        format!("`{class}::{method}()`"),
                    );
                    return Some(None);
                };
                Some(self.expr(line, &inlined))
            }
            _ => None,
        }
    }

    /// An object the container gives a body: a singleton the app's service providers fill
    /// (`cognate_booted()`, a copy of their state), or a new object of one of the app's value
    /// classes whose constructor takes nothing (`new()`) and is translated in full.
    fn booted(&self, class: &str) -> Option<(E, Ty)> {
        let catalog = self.ctx.services?;
        let entry = catalog.classes.get(class)?;
        let world = catalog.world.as_ref()?;
        if entry.booted && world.changes(class) {
            return None;
        }
        if !entry.booted {
            let ctor = entry.constructor.as_ref()?;
            if !(ctor.translated
                && ctor.params.is_empty()
                && world.value_class(class)
                && world.fully_translated(class, "__construct"))
            {
                return None;
            }
        }
        Some((
            E::App(Box::new(AppE::Booted {
                class: entry.class.clone(),
                booted: entry.booted,
            })),
            Ty::Obj(
                class.to_owned(),
                super::ObjTy::Service(world.class_ref_of(class)?),
            ),
        ))
    }

    /// A PHP type hint as a body type.
    pub(super) fn hint_ty(&self, hint: &str, nullable: bool) -> Option<Ty> {
        let hint = hint.trim_start_matches('\\');
        let (nullable, hint) = match hint.strip_prefix('?') {
            Some(h) => (true, h),
            None => (nullable, hint),
        };
        let base = match hint {
            "string" => Ty::Str,
            "int" => Ty::Int,
            "float" => Ty::Float,
            "bool" => Ty::Bool,
            "array" => return Some(Ty::Json),
            "mixed" => return Some(Ty::Json),
            "Illuminate\\Contracts\\View\\View"
            | "Illuminate\\View\\View"
            | "Illuminate\\Http\\JsonResponse"
            | "Illuminate\\Http\\Response"
            | "Illuminate\\Http\\RedirectResponse"
            | "Symfony\\Component\\HttpFoundation\\Response" => return Some(Ty::Response),
            c if !self.ctx.structs.contains_key(c) && self.exception_hint(c) => {
                Ty::Exc(c.to_owned())
            }
            c if !self.ctx.structs.contains_key(c) && self.record_def(c).is_some() => {
                Ty::Record(c.to_owned())
            }
            c if !self.ctx.structs.contains_key(c) => {
                // One of the app's value objects (the services translator's struct).
                let world = self.ctx.services?.world.as_ref()?;
                if !world.value_class(c) {
                    return None;
                }
                Ty::Obj(c.to_owned(), super::ObjTy::Service(world.class_ref_of(c)?))
            }
            c => {
                let m = self.ctx.structs.get(c)?;
                return Some(if nullable {
                    Ty::OptModel(m.clone())
                } else {
                    Ty::Model(m.clone())
                });
            }
        };
        Some(if nullable {
            Ty::Opt(Box::new(base))
        } else {
            base
        })
    }

    /// `throw new X(..)` / `throw X::factory(..)` of one of the app's exception classes.
    fn exception(&mut self, line: u32, x: &Expr) -> Option<E> {
        if let Expr::StaticCall {
            class,
            method,
            args,
        } = x
            && class.trim_start_matches('\\') == "Illuminate\\Validation\\ValidationException"
            && method == "withMessages"
        {
            return self.validation_messages(line, args);
        }
        // The caught exception again, an exception value (`body_try.rs`).
        if !matches!(x, Expr::New { .. } | Expr::StaticCall { .. })
            && let Some(out) = self.throw_value(line, x)
        {
            return out;
        }
        let app = self.app()?;
        let (class, args, factory) = match x {
            Expr::New { class, args } => (class.clone(), args.clone(), None),
            Expr::StaticCall {
                class,
                method,
                args,
            } => (class.clone(), args.clone(), Some(method.clone())),
            _ => {
                self.app_gap(line, "throw of a computed exception", String::new());
                return None;
            }
        };
        let e = match crate::exceptions::app_exception(app.facts, &class) {
            Ok(e) => e,
            Err(why) => {
                self.app_gap(
                    line,
                    "throw of an exception class that isn't translated",
                    format!("`{class}`: {why}"),
                );
                return None;
            }
        };
        let args = match &factory {
            None => args,
            Some(name) => {
                let Some((params, inner)) = e.factories.get(name).cloned() else {
                    self.app_gap(
                        line,
                        "throw from a static method that isn't a factory",
                        format!("`{class}::{name}()`"),
                    );
                    return None;
                };
                if !params.is_empty() || !args.is_empty() {
                    self.app_gap(
                        line,
                        "exception factory with parameters",
                        format!("`{class}::{name}()`"),
                    );
                    return None;
                }
                inner
            }
        };
        let mut lit_arg = |v: &Expr, hint: &str| -> Option<crate::exceptions::ExcLit> {
            match (v, hint) {
                (Expr::Str(s), "string" | "" | "?string") => {
                    Some(crate::exceptions::ExcLit::Str(s.clone()))
                }
                (Expr::Int(n), "int" | "" | "?int") => Some(crate::exceptions::ExcLit::Int(*n)),
                _ => None,
            }
        };
        match crate::exceptions::construct(&e, &args, &mut lit_arg) {
            Ok(new) => Some(E::App(Box::new(AppE::Exception(new)))),
            // Computed arguments (`body_try.rs`).
            Err(_) if factory.is_none() => self.throw_value(line, x)?,
            Err(why) => {
                self.app_gap(
                    line,
                    "exception built from computed arguments",
                    format!("`{class}`: {why}"),
                );
                None
            }
        }
    }

    /// `$model->update([...])`, `$model->increment('col', n)`, `->decrement(..)`.
    fn model_write(&mut self, line: u32, e: &Expr) -> Option<Option<Vec<S>>> {
        let Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } = e
        else {
            return None;
        };
        if !matches!(method.as_str(), "update" | "increment" | "decrement") {
            return None;
        }
        let Expr::Var(var) = &**object else {
            return None;
        };
        let (model, optional) = match self.vars.get(var).cloned() {
            Some(Ty::Model(model)) => (model, false),
            Some(Ty::OptModel(model)) => (model, true),
            _ => return None,
        };
        let app = self.app()?;
        let m = app.model(&model)?.clone();
        if !args.iter().all(php::Arg::plain) {
            self.app_gap(
                line,
                &format!("{method}() with named or spread arguments"),
                String::new(),
            );
            return Some(None);
        }
        // Inside the write the model is there (`AppS::MustSome` unwraps it).
        if optional {
            self.vars.insert(var.clone(), Ty::Model(model.clone()));
        }
        let out = self.model_write_body(line, var, method, args, &model, &m);
        if optional {
            self.vars.insert(var.clone(), Ty::OptModel(model.clone()));
            return Some(out?.map(|body| {
                vec![S::App(Box::new(AppS::MustSome {
                    var: var.clone(),
                    method: method.clone(),
                    body,
                }))]
            }));
        }
        out
    }

    fn model_write_body(
        &mut self,
        line: u32,
        var: &str,
        method: &str,
        args: &[php::Arg],
        model: &str,
        m: &ir::Model,
    ) -> Option<Option<Vec<S>>> {
        let model = model.to_owned();
        let m = m.clone();
        let var_owned = var.to_owned();
        let var = &var_owned;
        let write = if method == "update" {
            Write::Save
        } else {
            Write::Query
        };
        if self.write_rules_gap(line, &m, write) {
            return Some(None);
        }
        // `update([...])` is Eloquent's `fill()->save()` (`saving`; when a value changed,
        // `updating`, the update, `updated`; `saved`); `increment()` runs `updating`, the update,
        // `updated`.
        let kind = if method == "update" {
            super::tx::WriteKind::Fill
        } else {
            super::tx::WriteKind::Increment
        };
        let Some(calls) = self.write_observers(line, &m.class, kind) else {
            return Some(None);
        };
        let mut sets = Vec::new();
        match method {
            "update" => {
                let Some((items, sent, _)) =
                    self.write_items(line, &m, "update()", Expr::positional(args, 0))
                else {
                    return Some(None);
                };
                let Some(filled) = self.fill_items(line, &m, "update()", &items) else {
                    return Some(None);
                };
                let items = &filled;
                let mut sent = Self::sent_fields(&m, &sent, items);
                for item in items {
                    let Some(Expr::Str(k)) = &item.key else {
                        self.app_gap(line, "update() with a computed key", String::new());
                        return Some(None);
                    };
                    // PHP's change check compares the decrypted values; not modelled yet.
                    if let Some((kind, label)) = self.secure_cast_of(&m, k)
                        && kind != crate::models::SecureCast::Hashed
                    {
                        self.secure_gap(line, "update()", &m, k, &label);
                        return Some(None);
                    }
                    let writing = self.writing.replace(kind);
                    let written = self.column_value(line, &m, k, &item.value);
                    self.writing = writing;
                    let (f, v) = written?;
                    sets.push((f, "=", v));
                }
                for arg in args.iter().skip(1) {
                    let Some((asked, items)) = super::mass::changed_sets(&arg.value) else {
                        self.app_gap(line, "update() with options", String::new());
                        return Some(None);
                    };
                    let field = m.fields.iter().find(|f| column_of(f) == asked);
                    let Some(asked) = field
                        .map(|f| f.name.clone())
                        .filter(|f| sets.iter().any(|(x, _, _)| x == f))
                    else {
                        self.app_gap(
                            line,
                            "isDirty() of a column the fill() before it doesn't set",
                            format!("`{}::{asked}`", m.name),
                        );
                        return Some(None);
                    };
                    for item in items {
                        let k = item.key.as_ref().and_then(Expr::as_str)?;
                        if let Some((_, label)) = self.secure_cast_of(&m, k) {
                            self.secure_gap(line, "update()", &m, k, &label);
                            return Some(None);
                        }
                        let writing = self.writing.replace(kind);
                        let written = self.column_value(line, &m, k, &item.value);
                        self.writing = writing;
                        let (f, v) = written?;
                        if sets.iter().any(|(x, _, _)| *x == f) {
                            self.app_gap(
                                line,
                                "a column set by fill() and again before save()",
                                format!("`{}::{f}`", m.name),
                            );
                            return Some(None);
                        }
                        sent.push((
                            f.clone(),
                            E::App(Box::new(AppE::Php {
                                op: FILL_CHANGED,
                                args: vec![E::Str(asked.clone())],
                            })),
                        ));
                        sets.push((f, "=", v));
                    }
                }
                if self.pending.contains_key(var) {
                    self.app_gap(
                        line,
                        "update() of a model with attributes set and not saved",
                        format!("`${var}`: PHP's `fill()->save()` writes those too"),
                    );
                    return Some(None);
                }
                // Nothing to fill: `save()` writes nothing, and still fires `saved`.
                if sets.is_empty() {
                    let saved: Vec<_> = calls.into_iter().filter(|(_, e)| e != "updated").collect();
                    return Some(self.observer_effects(line, var, &saved));
                }
                if !self.refill_sent(var, &m, &sent) {
                    self.app_gap(
                        line,
                        "JSON of a model whose update() sets a column only when another one changed",
                        format!("`{}`", m.name),
                    );
                    return Some(None);
                }
                // The change check, when every value is compared as PHP compares it.
                let mut fill = Vec::new();
                let mut why = None;
                for (f, _, v) in &sets {
                    let field = m.fields.iter().find(|x| x.name == *f)?.clone();
                    let encrypted = matches!(v, E::App(a) if matches!(&**a, AppE::Column { col, .. } if col.encrypted));
                    match self.fill_compare(&m, &field, v) {
                        Ok(Some(c)) if !encrypted => {
                            fill.push((f.clone(), v.clone(), c));
                        }
                        Ok(_) => {
                            why.get_or_insert_with(|| {
                                format!(
                                    "`{}::{f}` ({:?}): written encrypted or in another type than its column's",
                                    m.name, field.ty
                                )
                            });
                        }
                        Err(w) => {
                            why.get_or_insert(w);
                        }
                    }
                }
                let (updated, saved): (Vec<_>, Vec<_>) =
                    calls.into_iter().partition(|(_, e)| e == "updated");
                match why {
                    None => {
                        let touch = (m.stamps("updated_at")
                            && !fill.iter().any(|(f, _, _)| f == "updated_at"))
                        .then(|| self.now_for(&m, "updated_at"));
                        // `getChanges()` in an `updated` observer (v0.12): what the update
                        // changed, in the row's column order.
                        if !sent.is_empty() && self.updated_reads_changes(&updated) {
                            self.app_gap(
                                line,
                                "getChanges() after a key the request may leave out",
                                format!("`{}`", m.name),
                            );
                            return Some(None);
                        }
                        let changes = if self.updated_reads_changes(&updated) {
                            let mut kinds = Ok(Vec::new());
                            for item in items {
                                let (Ok(list), Some(Expr::Str(k))) = (&mut kinds, &item.key) else {
                                    break;
                                };
                                match self.raw_kind(line, &m, k, &item.value) {
                                    Ok((_, field, kind)) => list.push((field, kind)),
                                    Err(why) => kinds = Err(why),
                                }
                            }
                            match kinds
                                .and_then(|k| self.read_row_changes(&m, var, &k, touch.is_some()))
                            {
                                Ok(e) => Some(e),
                                Err(why) => {
                                    self.changes_why = Some(why);
                                    None
                                }
                            }
                        } else {
                            None
                        };
                        let outer = self.bind_changes(changes.is_some());
                        let mut on_updated = Vec::new();
                        for (o, event) in &updated {
                            let arg = php::Arg {
                                name: None,
                                value: Expr::Var(var.clone()),
                                spread: false,
                            };
                            let Some((e, _)) =
                                self.call_app(line, o, event, std::slice::from_ref(&arg), None)
                            else {
                                self.restore_changes(outer);
                                return Some(None);
                            };
                            on_updated.push(e);
                        }
                        self.restore_changes(outer);
                        let mut out = vec![S::App(Box::new(AppS::Fill {
                            var: var.clone(),
                            model,
                            sets: fill,
                            touch,
                            on_updated,
                            changes,
                            sent,
                            quiet: false,
                        }))];
                        match self.observer_effects(line, var, &saved) {
                            Some(effects) => out.extend(effects),
                            None => return Some(None),
                        }
                        return Some(Some(out));
                    }
                    Some(w) if !updated.is_empty() => {
                        self.app_gap(
                            line,
                            "update() of a model whose `updated` observers run only when a value changed",
                            w,
                        );
                        return Some(None);
                    }
                    // Eloquent writes only when a value changed (`isDirty()`): every value and
                    // `updated_at` written anyway would be a write PHP doesn't make.
                    Some(w) => {
                        self.app_gap(
                            line,
                            "update() of a value whose change check isn't generated",
                            w,
                        );
                        return Some(None);
                    }
                }
            }
            _ => {
                let Some(Expr::Str(col)) = Expr::positional(args, 0) else {
                    self.app_gap(line, "increment() of a computed column", String::new());
                    return Some(None);
                };
                // The third argument's columns: PHP writes them to the row and sets them on the
                // model, through its casts and `updating` observers.
                if let Some(extra) = Expr::positional(args, 2)
                    && !matches!(extra, Expr::Array(items) if items.is_empty())
                {
                    self.app_gap(
                        line,
                        "increment() that writes other columns too",
                        format!("`{method}(..)`'s third argument"),
                    );
                    return Some(None);
                }
                let by = match Expr::positional(args, 1) {
                    None => E::Int(1),
                    Some(x) => {
                        let (v, t) = self.expr(line, x)?;
                        if t != Ty::Int {
                            self.app_gap(line, "increment() by a non-integer", String::new());
                            return Some(None);
                        }
                        v
                    }
                };
                let f = m.fields.iter().find(|f| column_of(f) == col.as_str())?;
                if f.sqlite_tiny {
                    self.app_gap(
                        line,
                        "increment of a SQLite tinyint(1) field",
                        col.to_owned(),
                    );
                    return Some(None);
                }
                if !matches!(f.ty, FieldType::I16 | FieldType::I32 | FieldType::I64) {
                    self.app_gap(
                        line,
                        "increment() of a non-integer column",
                        format!("`{col}`"),
                    );
                    return Some(None);
                }
                let col_ty = ColTy {
                    ty: f.ty.clone(),
                    nullable: false,
                    from_opt: false,
                    encrypted: false,
                };
                // A nullable column: the database computes `col + n` (NULL stays NULL), the model
                // PHP's `null + n` (`+=?`, `keyed_update`). `!`: PostgreSQL refuses a sum the column
                // doesn't hold, before the model's own matters.
                let refused = self.ctx.app.is_some_and(|a| {
                    a.facts.php_answers && a.driver == Some(crate::ir::Driver::Postgres)
                });
                sets.push((
                    f.name.clone(),
                    match (method == "increment", f.nullable, refused) {
                        (true, false, false) => "+=",
                        (false, false, false) => "-=",
                        (true, true, false) => "+=?",
                        (false, true, false) => "-=?",
                        (true, false, true) => "+=!",
                        (false, false, true) => "-=!",
                        (true, true, true) => "+=?!",
                        (false, true, true) => "-=?!",
                    },
                    E::App(Box::new(AppE::Column {
                        value: Box::new(by),
                        col: col_ty,
                    })),
                ));
            }
        }
        if m.stamps("updated_at") && !sets.iter().any(|(f, _, _)| f == "updated_at") {
            // Eloquent's query sets the column in the row only: the model keeps the value it had
            // (Laravel 13 `Builder::increment`, `addUpdatedAtColumn`).
            sets.push((
                "updated_at".to_owned(),
                ROW_ONLY,
                self.now_for(&m, "updated_at"),
            ));
        }
        let mut out = vec![S::App(Box::new(AppS::Write {
            var: var.to_owned(),
            model,
            sets,
        }))];
        // An `updated` observer that reads `getChanges()`: what the write changed.
        let reads = calls.iter().any(|(o, event)| {
            event == "updated"
                && self
                    .find_method(o, event)
                    .is_some_and(|f| reads_changes(&f.body))
        });
        let mut bound = false;
        if reads {
            match self.write_changes(&m, method, args) {
                Ok(attrs) => {
                    out.push(S::Let {
                        name: RAW_CHANGES.to_owned(),
                        value: E::App(Box::new(AppE::RawAttributes {
                            var: var.to_owned(),
                            attrs,
                            when: Vec::new(),
                        })),
                        mutable: false,
                    });
                    bound = true;
                }
                Err(why) => self.changes_why = Some(why),
            }
        }
        let outer = self.bind_changes(bound);
        let effects = self.observer_effects(line, var, &calls);
        self.restore_changes(outer);
        match effects {
            Some(effects) => out.extend(effects),
            None => return Some(None),
        }
        Some(Some(out))
    }

    /// The changes (`getChanges()`) a write leaves (Laravel 13 `Model::incrementOrDecrement`):
    /// the column it moved, as its new value, when the amount isn't 0. `update()` changes only
    /// the attributes whose value differs, which isn't followed yet.
    fn write_changes(
        &self,
        m: &ir::Model,
        method: &str,
        args: &[php::Arg],
    ) -> Result<RawAttrsList, String> {
        if method == "update" {
            return Err(
                "getChanges() after update() (its dirty attributes) isn't followed yet".to_owned(),
            );
        }
        let Some(Expr::Str(col)) = Expr::positional(args, 0) else {
            return Err("a computed column".to_owned());
        };
        match Expr::positional(args, 1) {
            None => {}
            Some(Expr::Int(n)) if *n != 0 => {}
            Some(_) => {
                return Err(
                    "an amount that isn't a non-zero literal (a zero amount changes nothing)"
                        .to_owned(),
                );
            }
        }
        let Some(f) = m.fields.iter().find(|f| column_of(f) == col.as_str()) else {
            return Err(format!("`{col}` isn't a column"));
        };
        let kind = if f.nullable { "opt_int" } else { "int" };
        Ok(vec![(col.clone(), f.name.clone(), kind)])
    }

    /// Text written to a date column is parsed like Eloquent's `fromDateTime()`
    /// (`crate::php::date_from_text`): the calendar and ISO 8601 forms are translated; text only
    /// Carbon's full `strtotime()` grammar reads (`tomorrow`, `+1 day`, ...) answers 501 there,
    /// a path of this body that isn't translated.
    /// Text `v` for a time column without a date cast (`f`, `opt`: nullable text), written or
    /// compared: `crate::php::uncast_time_text` of it, its runtime gap noted. A column type the
    /// time table doesn't cover, and a model with a connection of its own (the runtime check
    /// reads the default connection's driver), are a gap.
    pub(super) fn uncast_text_op(
        &mut self,
        line: u32,
        m: &ir::Model,
        f: &ir::Field,
        v: E,
        opt: bool,
    ) -> Option<E> {
        let u = f.uncast_time.as_ref()?;
        let column = column_of(f);
        if !u.proven {
            self.app_gap(
                line,
                "text for a time column without a date cast, of a type the time table doesn't cover",
                format!(
                    "`{}.{column}` is `{}`: PHP binds the text as given; the time table (php/tests/fixtures/time-writes.json) proves SQLite's `datetime` and PostgreSQL's `timestamp(0) without time zone` only",
                    m.table, u.sql_type
                ),
            );
            return None;
        }
        if self.source_prop(&m.class, "connection").is_some() {
            self.app_gap(
                line,
                "text for a time column without a date cast on a model with a connection of its own",
                format!(
                    "`{}::{column}`: the generated code checks the default connection's driver",
                    m.name
                ),
            );
            return None;
        }
        let g = Gap {
            class: GapClass::NotYet,
            construct:
                "text for a time column without a date cast in a form the time table doesn't prove"
                    .to_owned(),
            location: Some(format!("{}:{line}", self.ctx.file)),
            evidence: format!(
                "`{}.{column}`: PHP binds the text as given (SQLite keeps it, PostgreSQL's `timestamp(0) without time zone` parses it); the generated code takes exactly `Y-m-d H:i:s` text naming a real second the app's zone has (not in a DST gap), which the column holds byte for byte, and answers 501 for other text",
                m.table
            ),
            bridge: None,
        };
        if !self.runtime_gaps.contains(&g) {
            self.runtime_gaps.push(g);
        }
        let driver = match u.driver {
            ir::Driver::Sqlite => "sqlite",
            ir::Driver::Postgres => "pgsql",
            ir::Driver::MySql => "mysql",
        };
        Some(E::App(Box::new(AppE::Php {
            op: if opt {
                "opt_uncast_time_text"
            } else {
                "uncast_time_text"
            },
            args: vec![v, E::Str(driver.to_owned())],
        })))
    }

    fn date_text_gap(&mut self, line: u32, column: &str) {
        let g = Gap {
            class: GapClass::NotYet,
            construct: "text written to a date column in a form only strtotime() reads".to_owned(),
            location: Some(format!("{}:{line}", self.ctx.file)),
            evidence: format!(
                "`{column}`: Eloquent's `fromDateTime()` (Laravel 13 `HasAttributes::asDateTime`) takes `Y-m-d`, `Y-m-d H:i:s`, then anything Carbon's parser reads; the generated code reads common numeric dates, English months, 12-hour times and ISO timestamps. Eight-digit numeric strings are Unix seconds on write. Other forms can answer 501"
            ),
            bridge: None,
        };
        if !self.runtime_gaps.contains(&g) {
            self.runtime_gaps.push(g);
        }
    }

    /// `foreach (['name', 'title'] as $attr) { .. $model->getAttribute($attr) .. }`: a loop over a
    /// literal list whose value names something PHP looks up at run time (an attribute, a
    /// property). Each value is a constant, so the loop is unrolled: the body once per value, in
    /// order, with the value in place of the variable. `break` and `continue` aren't.
    fn unrolled_foreach(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        let Stmt::Foreach {
            line,
            subject: Expr::Array(items),
            key: None,
            value: Expr::Var(var),
            body,
        } = s
        else {
            return None;
        };
        let line = *line;
        if items.is_empty()
            || items.iter().any(|i| {
                i.key.is_some() || i.spread || !matches!(i.value, Expr::Str(_) | Expr::Int(_))
            })
        {
            return None;
        }
        let mut names_it = false;
        for st in body {
            php::visit_stmt(st, &mut |e| match e {
                Expr::MethodCall { method, args, .. }
                    if method == "getAttribute"
                        && matches!(args.first().map(|a| &a.value), Some(Expr::Var(v)) if v == var) =>
                {
                    names_it = true;
                }
                _ => {}
            });
        }
        if !names_it
            || body
                .iter()
                .any(|b| matches!(b, Stmt::Break(_) | Stmt::Continue(_)))
        {
            return None;
        }
        let mut out = Vec::new();
        // One pass per item, on copies of the body: the body's expressions count once (v0.12).
        let counted = self.counts.translated;
        for item in items {
            let mut copy = body.clone();
            for st in copy.iter_mut() {
                php::rewrite_stmt(st, &mut |e| {
                    if matches!(e, Expr::Var(v) if v == var) {
                        *e = item.value.clone();
                    }
                });
            }
            let saved: BTreeSet<String> = self.vars.keys().cloned().collect();
            let b = self.block(&copy);
            self.vars.retain(|k, _| saved.contains(k));
            let Some(b) = b else {
                return Some(None);
            };
            // Each pass in its own scope, as each iteration's variables are its own.
            out.push(S::If {
                branches: vec![(E::Bool(true), b)],
                otherwise: None,
            });
        }
        let mut n = 0;
        for st in body.iter() {
            php::visit_stmt(st, &mut |_| n += 1);
        }
        self.counts.translated = counted + n;
        let _ = line;
        Some(Some(out))
    }

    /// `$i++`, `++$i`, `$i--`, `--$i`, `$i += $n` and `$i -= $n` on an integer variable.
    fn counter_stmt(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        let Stmt::Expr(line, e) = s else {
            return None;
        };
        let line = *line;
        let (name, op, by) = match e {
            Expr::Unary(op @ (UnOp::PostInc | UnOp::PreInc | UnOp::PostDec | UnOp::PreDec), x) => {
                let Expr::Var(name) = &**x else {
                    return None;
                };
                let op = if matches!(op, UnOp::PostInc | UnOp::PreInc) {
                    BinOp::Add
                } else {
                    BinOp::Sub
                };
                (name, op, None)
            }
            Expr::Assign {
                op: op @ (php::AssignOp::Add | php::AssignOp::Sub),
                target,
                value,
            } => {
                let Expr::Var(name) = &**target else {
                    return None;
                };
                let op = if *op == php::AssignOp::Add {
                    BinOp::Add
                } else {
                    BinOp::Sub
                };
                (name, op, Some(&**value))
            }
            _ => return None,
        };
        if self.vars.get(name) != Some(&Ty::Int) {
            return None;
        }
        let by = match by {
            None => E::Int(1),
            Some(v) => {
                let (v, ty) = self.expr(line, v)?;
                if ty != Ty::Int {
                    return None;
                }
                v
            }
        };
        Some(Some(vec![S::Assign {
            name: name.clone(),
            value: E::Binary(
                op,
                Box::new(E::Var(names::ident(name), Ty::Int)),
                Box::new(by),
                Ty::Int,
            ),
        }]))
    }

    /// `while (cond) { .. }` on a condition the body rules read as a boolean.
    fn while_stmt(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        let Stmt::While { line, cond, body } = s else {
            return None;
        };
        let line = *line;
        let (c, ct) = self.expr(line, cond)?;
        let c = self.truthy(line, c, &ct)?;
        let saved: BTreeSet<String> = self.vars.keys().cloned().collect();
        // A Rust `while`: its body's `break` / `continue` are this loop's (v0.12).
        self.jump_ok = true;
        let b = self.block(body);
        // A variable the loop's body declares doesn't outlive an iteration in Rust.
        self.vars.retain(|k, _| saved.contains(k));
        let Some(b) = b else {
            return Some(None);
        };
        Some(Some(vec![S::App(Box::new(AppS::While {
            cond: c,
            body: b,
        }))]))
    }

    /// An attribute of a PHP guard user, which the bridge must send
    /// (`cognate-bridge.auth.attributes`); `$hidden` attributes it never sends, so reading one is
    /// a gap.
    fn guard_attribute(&mut self, line: u32, of: E, attr: &str) -> Option<(E, Ty)> {
        let app = self.app()?;
        let classes = app.guard_classes.borrow().clone();
        let hidden = app.models.values().any(|m| {
            classes.contains(&m.class)
                && m.fields
                    .iter()
                    .any(|f| f.hidden && (f.column.as_deref() == Some(attr) || f.name == attr))
        });
        if hidden {
            self.app_gap(
                line,
                "read of a hidden attribute of a PHP user",
                format!("`{attr}`: the bridge never sends a model's `$hidden` attributes"),
            );
            return None;
        }
        app.guard_attributes.borrow_mut().insert(attr.to_owned());
        Some((
            E::App(Box::new(AppE::GuardUserGet {
                of: Box::new(of),
                what: "attribute",
                name: attr.to_owned(),
            })),
            Ty::Json,
        ))
    }

    /// `$x ? A : B` on a model that may be null (a model is always truthy), and `$x !== null ? A :
    /// B` on any optional value: `A` reads `$x` as the value it holds. `None` when the condition
    /// isn't one of those.
    fn narrowing_ternary(
        &mut self,
        line: u32,
        cond: &Expr,
        then: &Expr,
        otherwise: &Expr,
    ) -> Option<Option<(E, Ty)>> {
        let (var, null_check) = match cond {
            Expr::Var(v) => (v, false),
            Expr::Binary(BinOp::NotIdentical, l, r) => match (&**l, &**r) {
                (Expr::Var(v), Expr::Null) | (Expr::Null, Expr::Var(v)) => (v, true),
                _ => return None,
            },
            _ => return None,
        };
        // `$text ? A : B` on optional text: PHP calls `""` and `"0"` false too.
        let mut truthy_text = false;
        let inner = match self.vars.get(var)? {
            Ty::OptModel(m) => Ty::Model(m.clone()),
            Ty::Opt(t) if null_check => (**t).clone(),
            Ty::Opt(t) if **t == Ty::Str => {
                truthy_text = true;
                Ty::Str
            }
            _ => return None,
        };
        let saved = self.vars.get(var).cloned()?;
        self.vars.insert(var.clone(), inner);
        let a = self.expr(line, then);
        self.vars.insert(var.clone(), saved);
        let Some((a, at)) = a else {
            return Some(None);
        };
        let Some((b, bt)) = self.expr(line, otherwise) else {
            return Some(None);
        };
        let ty = if at == bt {
            at.clone()
        } else {
            match unify(&[at.clone(), bt.clone()]) {
                Some(t) => t,
                None => match (&at, &bt) {
                    (Ty::Model(m), Ty::Null) => Ty::OptModel(m.clone()),
                    (t, Ty::Null) if !matches!(t, Ty::Opt(_)) => Ty::Opt(Box::new(t.clone())),
                    _ => {
                        self.app_gap(
                            line,
                            "ternary with branches of different types",
                            format!("{at:?} / {bt:?}"),
                        );
                        return Some(None);
                    }
                },
            }
        };
        let a = match (&at, &ty) {
            (Ty::Model(_), Ty::OptModel(_)) => E::Some(Box::new(a)),
            (t, Ty::Opt(inner)) if **inner == *t => E::Some(Box::new(a)),
            _ => self.coerce(line, a, &at, &ty)?,
        };
        let b = match (&bt, &ty) {
            (Ty::Null, Ty::Opt(_) | Ty::OptModel(_)) => E::App(Box::new(AppE::Php {
                op: "none",
                args: vec![],
            })),
            _ => self.coerce(line, b, &bt, &ty)?,
        };
        Some(Some((
            E::App(Box::new(AppE::MatchSome {
                var: names::ident(var),
                some: Box::new(a),
                none: Box::new(b),
                truthy_text,
            })),
            ty,
        )))
    }

    /// Whether the model class, one of its traits or a parent defines an accessor for `attr`, or
    /// may: a `get<Attr>Attribute()` method or an `Attribute`-returning `<attr>()` method.
    fn has_accessor(&self, class: &str, attr: &str) -> bool {
        let studly: String = attr
            .split('_')
            .map(|p| {
                let mut c = p.chars();
                match c.next() {
                    Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                    None => String::new(),
                }
            })
            .collect();
        let mut camel = studly.clone();
        if let Some(f) = camel.get(..1) {
            camel = f.to_lowercase() + &camel[1..];
        }
        self.app().is_none_or(|app| {
            [&format!("get{studly}Attribute"), &camel]
                .into_iter()
                .any(|name| {
                    let method = hooks::Member::Method(name);
                    hooks::find(app.facts, class, method, hooks::MODEL) != hooks::Found::Absent
                })
        })
    }

    /// The attributes PHP's model holds when the `created` observers of a `firstOrCreate()` /
    /// `updateOrCreate()` run (v0.11), when one of them reads `$model->getAttributes()`: `None`
    /// when none does. Laravel 13 creates it with `create(array_merge($attributes, $values))`
    /// (`Builder::createOrFirst`; through a relation `HasOneOrMany::createOrFirst`, whose
    /// `create()` fills the model, then `setForeignAttributesForCreate`): the find's keys in
    /// order, then the values' new keys (a key given in both keeps its place and takes the
    /// value), then a relation's foreign key, then `performInsert`'s `updated_at`, `created_at`
    /// and the new key, as a `create()` leaves them.
    pub(super) fn upsert_raw(
        &mut self,
        line: u32,
        m: &ir::Model,
        find: &[php::ArrayItem],
        values: &[php::ArrayItem],
        fk: &[String],
    ) -> Option<Result<RawAttrsList, String>> {
        if !self.observers_read_attributes(&m.class) {
            return None;
        }
        if self.model_has_default_attributes(&m.class) {
            return Some(Err(
                "the model's `$attributes` defaults come before the given ones".to_owned(),
            ));
        }
        let mut out: RawAttrsList = Vec::new();
        for item in find.iter().chain(values) {
            let Some(Expr::Str(k)) = &item.key else {
                return Some(Err("a computed key".to_owned()));
            };
            // `array_merge`: a key the values give again keeps the find's place.
            if out.iter().any(|(c, _, _)| c == k) {
                let later = values
                    .iter()
                    .rev()
                    .find(|i| matches!(&i.key, Some(Expr::Str(x)) if x == k));
                if let Some(i) = later {
                    match self.raw_kind(line, m, k, &i.value) {
                        Ok(e) => {
                            if let Some(slot) = out.iter_mut().find(|(c, _, _)| c == k) {
                                *slot = e;
                            }
                        }
                        Err(why) => return Some(Err(why)),
                    }
                }
                continue;
            }
            match self.raw_kind(line, m, k, &item.value) {
                Ok(e) => out.push(e),
                Err(why) => return Some(Err(why)),
            }
        }
        for f in fk {
            if out.iter().any(|(_, x, _)| x == f) {
                continue;
            }
            let kind = match m.fields.iter().find(|x| x.name == *f).map(|x| &x.ty) {
                Some(FieldType::I64 | FieldType::I32 | FieldType::I16) => "int",
                Some(FieldType::Text | FieldType::Uuid) => "text",
                _ => return Some(Err(format!("the foreign key `{f}`'s type"))),
            };
            out.push((column_of_name(m, f), f.clone(), kind));
        }
        for ts in ["updated_at", "created_at"] {
            if m.stamps(ts)
                && let Some(f) = m.fields.iter().find(|f| f.name == ts)
                && !out.iter().any(|(_, x, _)| x == ts)
            {
                // A stamp without a date cast holds what Eloquent set, not its text.
                if f.uncast_time.is_some() {
                    return Some(Err(format!("`{ts}`, a time column without a date cast")));
                }
                out.push((ts.to_owned(), ts.to_owned(), "opt_time"));
            }
        }
        if let Some(key) = m.fields.iter().find(|f| f.name == "id")
            && matches!(key.ty, FieldType::I64 | FieldType::I32)
            && !out.iter().any(|(_, x, _)| x == "id")
        {
            out.push(("id".to_owned(), "id".to_owned(), "int"));
        }
        Some(Ok(out))
    }

    /// Whether the model's class, one of its traits or a parent declares
    /// `protected $attributes = [..]` with defaults, or may: they come first in
    /// `getAttributes()`.
    pub(super) fn model_has_default_attributes(&self, class: &str) -> bool {
        let Some(app) = self.app() else {
            return true;
        };
        let attributes = hooks::Member::Property("attributes");
        let found = hooks::find(app.facts, class, attributes, hooks::MODEL);
        matches!(found, hooks::Found::Unknown(_)) || found.places().iter().any(|p| !p.inert)
    }

    /// An observer's method (or one it inherits from an app class), for the rules that look at
    /// its body before calling it (v0.12, `body_hooks.rs`).
    pub(super) fn observer_method(&self, class: &str, method: &str) -> Option<php::FunctionLike> {
        self.find_method(class, method)
    }

    /// `ValidationException::withMessages(['field' => 'message' | ['message', ..], ..])` (v0.12):
    /// Laravel 13's factory adds each message to a validator's bag in order
    /// (Validation/ValidationException.php `withMessages`) and the exception's message is
    /// `summarize()`'s: the first message, then "(and N more error(s))". laravel-rust 0.1.5's
    /// `InvalidInput` keeps the messages by field in order, writes the same summary
    /// (src/validation/invalid_input.rs:136-153) and renders as a failed `validate()` (422 JSON
    /// with `message` and `errors`, or a redirect back with the errors). Each message must be
    /// text; keys must be literals.
    fn validation_messages(&mut self, line: u32, args: &[php::Arg]) -> Option<E> {
        let Some(Expr::Array(items)) = Expr::positional(args, 0).filter(|_| args.len() == 1) else {
            self.app_gap(
                line,
                "ValidationException::withMessages() of a computed array",
                String::new(),
            );
            return None;
        };
        let mut pairs = Vec::new();
        for item in items {
            let Some(Expr::Str(field)) = &item.key else {
                self.app_gap(
                    line,
                    "ValidationException::withMessages() with a computed key",
                    String::new(),
                );
                return None;
            };
            let messages: Vec<&Expr> = match &item.value {
                Expr::Array(list) if list.iter().all(|i| i.key.is_none() && !i.spread) => {
                    list.iter().map(|i| &i.value).collect()
                }
                other => vec![other],
            };
            for m in messages {
                let (v, ty) = self.expr(line, m)?;
                if ty != Ty::Str {
                    self.app_gap(
                        line,
                        "ValidationException::withMessages() with a message that isn't text",
                        format!("`{field}`: {ty:?}"),
                    );
                    return None;
                }
                if pairs
                    .chunks(2)
                    .any(|p: &[E]| p[0] == E::Str(field.clone()) && p[1] == v)
                {
                    // MessageBag::add keeps a message once per key.
                    continue;
                }
                pairs.push(E::Str(field.clone()));
                pairs.push(v);
            }
        }
        Some(E::App(Box::new(AppE::Php {
            op: "validation_error",
            args: pairs,
        })))
    }

    /// Whether one of the `updated` observer calls reads `$model->getChanges()` (v0.12).
    pub(super) fn updated_reads_changes(&self, calls: &[(String, String)]) -> bool {
        calls.iter().any(|(o, event)| {
            event == "updated"
                && self
                    .find_method(o, event)
                    .is_some_and(|f| reads_changes(&f.body))
        })
    }

    /// Whether one of the model's `updated` observers reads `$model->getChanges()` (v0.12).
    pub(super) fn model_updated_reads_changes(&self, class: &str) -> bool {
        self.observer_calls_split(class, super::tx::WriteKind::Fill)
            .is_ok_and(|(_, calls)| self.updated_reads_changes(&calls))
    }

    /// Whether one of the model's `created` observers reads `$model->getAttributes()`.
    pub(super) fn observers_read_attributes(&self, class: &str) -> bool {
        // The observers after the insert; v0.12 runs the ones before it too (`body_hooks.rs`).
        let Ok((_, calls)) = self.observer_calls_split(class, super::tx::WriteKind::Create) else {
            return false;
        };
        calls.iter().any(|(o, event)| {
            self.find_method(o, event)
                .is_some_and(|m| reads_attributes(&m.body))
        })
    }

    /// How PHP holds one attribute a create sets (`$model->getAttributes()`): the value as given,
    /// which the created model's field gives back only when the value's type is the column's, or
    /// a date's `fromDateTime()` text. `Err`: a value PHP keeps as given in another type (text
    /// into an integer column), an array or decimal cast, a date column without a date cast.
    pub(super) fn raw_kind(
        &mut self,
        line: u32,
        m: &ir::Model,
        column: &str,
        value: &Expr,
    ) -> Result<(String, String, &'static str), String> {
        let Some(f) = m.fields.iter().find(|f| column_of(f) == column).cloned() else {
            return Err(format!("`{column}` isn't a column"));
        };
        let mark = self.gaps.len();
        let probe = self.expr(line, value);
        self.gaps.truncate(mark);
        let Some((_, ty)) = probe else {
            return Err(format!("`{column}`'s value"));
        };
        let cast = self.field_cast(m, column)?;
        // A date attribute (Laravel 13 `HasAttributes::isDateAttribute`): the timestamps of
        // `getDates()`, or a `date`, `datetime`, `immutable_date` or `immutable_datetime` cast
        // (`isDateCastable`; a cast with its own format isn't one). A time column without a date
        // cast, or whose cast status is unknown, never is.
        let date_cast = f.uncast_time.is_none()
            && (matches!(column, "created_at" | "updated_at")
                || cast.as_deref().is_some_and(|c| {
                    matches!(
                        c.to_ascii_lowercase().as_str(),
                        "date" | "datetime" | "immutable_date" | "immutable_datetime"
                    )
                }));
        let opt = |t: &Ty, base: &Ty| matches!(t, Ty::Opt(i) if **i == *base);
        let kind = match (&f.ty, &ty) {
            (_, Ty::Null) if f.nullable => "null",
            (FieldType::Text | FieldType::Uuid, Ty::Str) => "text",
            (FieldType::Text | FieldType::Uuid, t) if opt(t, &Ty::Str) => "opt_text",
            (FieldType::I64 | FieldType::I32 | FieldType::I16, Ty::Int) => "int",
            (FieldType::I64 | FieldType::I32 | FieldType::I16, t) if opt(t, &Ty::Int) => "opt_int",
            (FieldType::Bool, Ty::Bool) => "bool",
            // A `hashed` column holds the hash the cast made (v0.11, `crate::php::hashed_cast`).
            (FieldType::PasswordHash, Ty::Str) if !f.nullable => "hashed",
            (FieldType::Bool, t) if opt(t, &Ty::Bool) => "opt_bool",
            // A nullable field holds an `Option`, whatever the value given: it renders as one.
            (FieldType::Timestamp | FieldType::DateTime, Ty::Time) if date_cast => {
                if f.nullable {
                    "opt_time"
                } else {
                    "time"
                }
            }
            (FieldType::Timestamp | FieldType::DateTime, Ty::Str) if date_cast => {
                if f.nullable {
                    "opt_wall"
                } else {
                    "wall"
                }
            }
            (FieldType::Timestamp | FieldType::DateTime, t) if date_cast && opt(t, &Ty::Time) => {
                "opt_time"
            }
            (FieldType::Timestamp | FieldType::DateTime, t) if date_cast && opt(t, &Ty::Str) => {
                "opt_wall"
            }
            // An array cast keeps `json_encode()`'s text (Laravel 13 `castAttributeAsJson`, no
            // flags) (v0.11).
            (FieldType::Json, Ty::Json)
                if cast.as_deref().is_some_and(|c| {
                    matches!(
                        c.to_ascii_lowercase().as_str(),
                        "array" | "json" | "object" | "collection"
                    )
                }) =>
            {
                if f.nullable {
                    "opt_json_cast"
                } else {
                    "json_cast"
                }
            }
            (ft, t) => {
                return Err(match cast.as_deref() {
                    Some(c) if sets_through_cast(c) => format!(
                        "`{column}` (cast `{c}`): PHP keeps what the cast makes of a {t:?} given to a {ft:?} column, which isn't generated here"
                    ),
                    _ => format!("`{column}`: PHP keeps a {t:?} given to a {ft:?} column as given"),
                });
            }
        };
        Ok((column.to_owned(), f.name.clone(), kind))
    }

    /// `a.b.c` on `model` as laravel-rust relation steps: `(struct, field)` per segment.
    pub(super) fn relation_steps(&self, model: &str, path: &str) -> Option<Vec<(String, String)>> {
        let app = self.app()?;
        let mut cur = model.to_owned();
        let mut out = Vec::new();
        for seg in path.split('.') {
            let m = app.model(&cur)?;
            let rel = m.relations.iter().find(|r| r.php_name == seg)?;
            out.push((cur.clone(), rel.field.clone()));
            cur = rel.target.clone();
        }
        Some(out)
    }

    /// The relation paths loaded on what `e` holds (v0.11): a variable a query with `with()`
    /// gave, or a relation read of a loaded relation on one (its paths under that relation).
    pub(super) fn loaded_of(&self, e: &Expr) -> Option<std::collections::BTreeSet<String>> {
        match e {
            Expr::Var(v) => self.loaded.get(v).cloned(),
            Expr::Prop { object, name, .. } => {
                let paths = self.loaded_of(object)?;
                if !paths.contains(name) {
                    return None;
                }
                let prefix = format!("{name}.");
                let sub: std::collections::BTreeSet<String> = paths
                    .iter()
                    .filter_map(|p| p.strip_prefix(&prefix).map(str::to_owned))
                    .collect();
                Some(sub)
            }
            _ => None,
        }
    }

    /// The orders of the relations on `paths`, as their definitions give them, for
    /// [`AppE::ViewLoad`]. `None` with a gap for one on a column the model doesn't map.
    pub(super) fn relation_orders(&mut self, line: u32, paths: &[LoadPath]) -> Option<LoadClauses> {
        let mut out = LoadClauses::new();
        for path in paths {
            for n in 1..=path.len() {
                if out.iter().any(|(p, _)| p == &path[..n]) {
                    continue;
                }
                if let Some(q) = self.relation_clauses(line, &path[n - 1], None)? {
                    out.push((path[..n].to_vec(), q));
                }
            }
        }
        Some(out)
    }

    /// The query of the relation `step` names: its definition's order, then what the closure `f`
    /// of a `load()` adds. `Some(None)` when it has neither.
    fn relation_clauses(
        &mut self,
        line: u32,
        step: &(String, String),
        f: Option<&php::FunctionLike>,
    ) -> Option<Option<AppQuery>> {
        let (rel, target) = {
            let app = self.app()?;
            let mut rels = app.model(&step.0)?.relations.iter();
            let rel = rels.find(|r| r.field == step.1)?.clone();
            let target = app.model(&rel.target).cloned();
            (rel, target)
        };
        let soft = target.as_ref().is_some_and(|m| m.soft);
        if rel.order.is_empty() && f.is_none() && !soft {
            return Some(None);
        }
        let known = matches!(
            rel.kind,
            RelationKind::HasMany | RelationKind::HasOne | RelationKind::BelongsTo
        );
        let (Some(m), true) = (target, known) else {
            let at = format!("`{}::{}`", step.0, rel.php_name);
            self.app_gap(
                line,
                "load() with a constraint on a relation of this kind",
                at,
            );
            return None;
        };
        // A related row that is deleted is null in PHP: the field has to be optional.
        if soft && rel.kind != RelationKind::HasMany && !rel.optional {
            self.app_gap(
                line,
                "read of a model PHP soft-deletes that may show deleted rows",
                format!("`{}` (`{}::{}`)", m.name, step.0, rel.php_name),
            );
            return None;
        }
        let mut q = AppQuery::of(&m.name, &m.class);
        if soft {
            q.hide_deleted();
        }
        for (col, desc) in &rel.order {
            let Some(f) = m.fields.iter().find(|f| column_of(f) == *col) else {
                self.app_gap(
                    line,
                    "relation ordered by a column the model doesn't map",
                    format!("`{}::{col}`", m.name),
                );
                return None;
            };
            q.order.push((f.name.clone(), *desc));
        }
        if let Some(f) = f {
            const LINKS: &[&str] = &[
                "where",
                "whereNull",
                "whereNotNull",
                "orderBy",
                "orderByDesc",
                "latest",
                "oldest",
            ];
            let links = closure_links(f).filter(|links| {
                links.iter().all(|(name, args)| {
                    LINKS.contains(name)
                        && args.iter().all(|a| {
                            matches!(
                                a.value,
                                Expr::Str(_) | Expr::Int(_) | Expr::Bool(_) | Expr::Null
                            )
                        })
                })
            });
            let Some(links) = links else {
                self.app_gap(
                    line,
                    "load() with a constraint of another shape",
                    format!("`{}::{}`", step.0, rel.php_name),
                );
                return None;
            };
            for (name, args) in links {
                self.query_link(
                    line,
                    &m,
                    &mut q,
                    name,
                    args,
                    false,
                    &mut false,
                    &mut None,
                    &mut Ty::Models(m.name.clone()),
                )?;
            }
            if !q.guards.is_empty() {
                self.app_gap(
                    line,
                    "load() with a constraint of another shape",
                    format!("`{}::{}`", step.0, rel.php_name),
                );
                return None;
            }
        }
        Some(Some(q))
    }

    /// `load(relations: ..)`: Laravel takes the names from the arguments in their places.
    pub(super) fn named_load(&mut self, line: u32) {
        self.app_gap(line, "load() with named or spread arguments", String::new());
    }

    /// The first name `load()` is given that isn't a relation of `model`, nor of the model a
    /// relation before it reaches: Laravel throws a `RelationNotFoundException`.
    fn unknown_relation(&self, model: &str, args: &[php::Arg]) -> Option<String> {
        let app = self.app()?;
        let unknown = |path: &str| {
            let mut class = app.model(model)?.class.clone();
            for name in path.split('.') {
                let name = name.split(':').next().unwrap_or(name);
                let shown = app.facts.models.iter().find(|m| m.class == class)?;
                match shown.relations.iter().find(|r| r.name == name) {
                    Some(r) => class = r.related.clone(),
                    None => return Some(name.to_owned()),
                }
            }
            None
        };
        args.iter().find_map(|a| match &a.value {
            Expr::Str(path) => unknown(path),
            Expr::Array(items) => items.iter().find_map(|i| match (&i.key, &i.value) {
                (Some(Expr::Str(path)), _) | (None, Expr::Str(path)) => unknown(path),
                _ => None,
            }),
            _ => None,
        })
    }

    /// `$var->load(..)` / `loadMissing(..)` as a statement of a handler: the variable with the
    /// relations loaded, as PHP's JSON shows them and its later reads find them. `None` when it
    /// isn't translated (a relation the generated model doesn't have).
    fn load_statement(
        &mut self,
        line: u32,
        var: &str,
        method: &str,
        args: &[php::Arg],
    ) -> Option<Vec<S>> {
        let Some(Ty::Model(model)) = self.vars.get(var).cloned() else {
            return None;
        };
        if self.ctx.mode != Mode::Handler {
            return None;
        }
        let mut wanted: Vec<(String, Option<&php::FunctionLike>)> = Vec::new();
        for a in args {
            match &a.value {
                Expr::Str(p) => wanted.push((p.clone(), None)),
                Expr::Array(items) => {
                    for i in items {
                        wanted.push(match (&i.key, &i.value) {
                            (None, Expr::Str(p)) => (p.clone(), None),
                            (Some(Expr::Str(p)), Expr::Closure(f)) => (p.clone(), Some(f)),
                            _ => return None,
                        });
                    }
                }
                _ => return None,
            }
        }
        let (before, unsure) = self.loaded_before(var);
        // PHP's `loadMissing()` leaves a relation that is loaded as it is, whatever the condition.
        if method == "loadMissing" {
            wanted.retain(|(p, _)| !before.contains(p));
            if wanted.is_empty() {
                return Some(Vec::new());
            }
        }
        if let Some((p, _)) = (wanted.iter()).find(|(p, f)| f.is_some() && unsure(p)) {
            self.app_gap(
                line,
                "load() with a constraint of a relation that may be loaded before",
                format!("`{p}` on `${var}`"),
            );
            return None;
        }
        if let Some((construct, evidence)) = self.narrowed_load(line, var, method, &wanted, &before)
        {
            self.app_gap(line, construct, evidence);
            return None;
        }
        // A second load of a relation reads what was written since the first.
        if method == "load"
            && wanted.iter().any(|(p, _)| {
                before.contains(p) || self.php_loaded.iter().any(|(v, _, q)| v == var && q == p)
            })
        {
            self.app_gap(
                line,
                "load() of a relation loaded before",
                format!("`${var}`"),
            );
            return None;
        }
        // PHP registers what a branch loaded for the rest of the body only when it ran.
        let top = self.scopes.is_empty();
        if !top && wanted.iter().any(|(_, f)| f.is_some()) {
            return None;
        }
        let mut paths = Vec::new();
        for (p, _) in &wanted {
            let steps = self.relation_steps(&model, p)?;
            for (m, field) in &steps {
                let mut rels = self.app()?.model(m)?.relations.iter();
                let r = rels.find(|r| &r.field == field)?;
                if !matches!(
                    r.kind,
                    RelationKind::HasMany | RelationKind::HasOne | RelationKind::BelongsTo
                ) {
                    return None;
                }
            }
            paths.push(steps);
        }
        let mut clauses = Vec::new();
        for ((_, f), path) in wanted.iter().zip(&paths) {
            if let (Some(f), Some(step)) = (f, path.last())
                && let Some(q) = self.relation_clauses(line, step, Some(f))?
            {
                clauses.push((path.clone(), q));
            }
        }
        for (path, q) in self.relation_orders(line, &paths)? {
            if !clauses.iter().any(|(p, _)| *p == path) {
                clauses.push((path, q));
            }
        }
        let scope = self.scopes.last().copied().unwrap_or_default();
        for (p, f) in &wanted {
            self.php_loaded.push((var.to_owned(), scope, p.clone()));
            if f.is_some() {
                let on = self.narrowed.entry(names::ident(var)).or_default();
                on.insert(p.clone());
            }
        }
        if top {
            let loaded = self.loaded.entry(var.to_owned()).or_default();
            for (p, _) in &wanted {
                let parts: Vec<&str> = p.split('.').collect();
                loaded.extend((1..=parts.len()).map(|n| parts[..n].join(".")));
            }
            let names: Vec<String> = wanted.iter().map(|(p, _)| p.clone()).collect();
            self.loaded_here(var, &names, &paths);
        }
        Some(vec![S::Assign {
            name: var.to_owned(),
            value: E::App(Box::new(AppE::ViewLoad {
                value: Box::new(E::Var(var.to_owned(), Ty::Model(model))),
                many: false,
                paths,
                clauses,
            })),
        }])
    }

    /// Whether `a.b.c` names a relation of `model`, then one of the related model, and so on,
    /// none of them defined with an order (an eager load by `with()` would lose it, v0.11).
    pub(super) fn relation_path(&self, model: &str, path: &str) -> bool {
        self.relation_reach(model, path)
            && self.relation_steps(model, path).is_some_and(|steps| {
                steps.iter().all(|(m, field)| {
                    self.app().and_then(|a| a.model(m)).is_some_and(|m| {
                        m.relations
                            .iter()
                            .any(|r| r.field == *field && r.order.is_empty())
                    })
                })
            })
    }

    /// Whether `a.b.c` names a relation of `model`, then one of the related model, and so on.
    pub(super) fn relation_reach(&self, model: &str, path: &str) -> bool {
        let Some(app) = self.app() else {
            return false;
        };
        let mut cur = model.to_owned();
        let segments: Vec<&str> = path.split('.').collect();
        for (i, seg) in segments.iter().enumerate() {
            let Some(m) = app.model(&cur) else {
                return false;
            };
            let Some(r) = m.relations.iter().find(|x| x.php_name == *seg) else {
                return false;
            };
            if r.kind == RelationKind::MorphTo && i + 1 < segments.len() {
                return false;
            }
            cur = r.target.clone();
        }
        true
    }

    /// `$a[k1][k2] = $v` (and `$a[] = $v`) where `$a` is an array variable of the body: PHP's
    /// write into nested arrays (`crate::php::json_set`), a value the body rules translate. A
    /// statement over plain PHP values goes to an island first (exact PHP semantics); this one
    /// takes what an island can't (a value only the body rules read: a translation, a model's
    /// field, a helper's result).
    fn json_set(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        let Stmt::Expr(
            line,
            Expr::Assign {
                op: php::AssignOp::Assign,
                target,
                value,
            },
        ) = s
        else {
            return None;
        };
        let line = *line;
        let mut keys_rev: Vec<Option<&Expr>> = Vec::new();
        let mut base = &**target;
        while let Expr::Index(inner, key) = base {
            keys_rev.push(key.as_deref());
            base = inner;
        }
        if keys_rev.is_empty() {
            return None;
        }
        let Expr::Var(var) = base else {
            return None;
        };
        if self.vars.get(var) != Some(&Ty::Json) {
            return None;
        }
        if let Some(out) = self.island_stmt(s) {
            return Some(Some(out));
        }
        let mut keys = Vec::new();
        for k in keys_rev.into_iter().rev() {
            match k {
                None => keys.push(None),
                Some(k) => {
                    let (kv, kt) = self.expr(line, k)?;
                    let kv = match kt {
                        Ty::Str | Ty::Int | Ty::Json => self.to_json(kv, &kt),
                        other => {
                            self.app_gap(
                                line,
                                "array key of a type other than text or an integer",
                                format!("{other:?}"),
                            );
                            return Some(None);
                        }
                    };
                    keys.push(Some(kv));
                }
            }
        }
        let (v, vt) = self.expr(line, value)?;
        let v = self.to_json(v, &vt);
        Some(Some(vec![S::App(Box::new(AppS::JsonSet {
            var: var.clone(),
            keys,
            value: v,
        }))]))
    }

    /// The clock as the value of a timestamp column.
    pub(super) fn now_for(&self, m: &ir::Model, field: &str) -> E {
        let f = m.fields.iter().find(|f| f.name == field);
        E::App(Box::new(AppE::Column {
            value: Box::new(E::Now),
            col: ColTy {
                ty: f.map_or(FieldType::Timestamp, |f| f.ty.clone()),
                nullable: f.is_some_and(|f| f.nullable),
                from_opt: false,
                encrypted: false,
            },
        }))
    }

    fn tiny_parameter(v: E, f: &ir::Field, optional: bool) -> E {
        // PHP's model shows the number it was given; the generated one the row's. They agree
        // where the column keeps every digit.
        let v = match f.scale {
            Some(scale) => E::App(Box::new(AppE::Php {
                op: if optional {
                    "opt_fits_decimal"
                } else {
                    "fits_decimal"
                },
                args: vec![v, E::Int(i64::from(scale))],
            })),
            None if f.mysql_char => E::App(Box::new(AppE::Php {
                op: if optional {
                    "opt_fits_char"
                } else {
                    "fits_char"
                },
                args: vec![v],
            })),
            None => v,
        };
        if !f.sqlite_tiny && !f.mysql_float {
            return v;
        }
        E::App(Box::new(AppE::Php {
            op: if optional {
                "opt_sqlite_tiny"
            } else {
                "sqlite_tiny"
            },
            args: vec![v],
        }))
    }

    /// `$model->forceFill([...])->saveQuietly()`: `update([...])` past `$fillable` and without the
    /// model's events. PHP writes nothing, `updated_at` included, when no value changed.
    pub(super) fn quiet_fill(
        &mut self,
        line: u32,
        var: &str,
        m: &ir::Model,
        items: &[php::ArrayItem],
    ) -> Option<Option<Vec<S>>> {
        if self.pending.contains_key(var) {
            self.app_gap(
                line,
                "forceFill() of a model with attributes set and not saved",
                format!("`${var}`: PHP's `saveQuietly()` writes those too"),
            );
            return Some(None);
        }
        if !m.fields.iter().any(|f| f.name == "id") {
            self.app_gap(
                line,
                "forceFill() of a model without an `id` key",
                format!("`{}`", m.name),
            );
            return Some(None);
        }
        let mut sets = Vec::new();
        for item in items {
            let Some(Expr::Str(key)) = &item.key else {
                self.app_gap(line, "forceFill() with a computed key", String::new());
                return Some(None);
            };
            // PHP's change check compares the decrypted values; not modelled yet.
            if let Some((kind, label)) = self.secure_cast_of(m, key)
                && kind != crate::models::SecureCast::Hashed
            {
                self.secure_gap(line, "forceFill()", m, key, &label);
                return Some(None);
            }
            let Some((name, value)) = self.column_value(line, m, key, &item.value) else {
                return Some(None);
            };
            let field = m.fields.iter().find(|x| x.name == name)?.clone();
            let why = match self.fill_compare(m, &field, &value) {
                Ok(Some(c)) => {
                    sets.push((name, value, c));
                    continue;
                }
                Ok(_) => format!(
                    "`{}::{name}` ({:?}): written in another type than its column's",
                    m.name, field.ty
                ),
                Err(why) => why,
            };
            self.app_gap(
                line,
                "forceFill() of a value whose change check isn't generated",
                why,
            );
            return Some(None);
        }
        if sets.is_empty() {
            return Some(Some(Vec::new()));
        }
        let touch = (m.stamps("updated_at") && !sets.iter().any(|(f, _, _)| f == "updated_at"))
            .then(|| self.now_for(m, "updated_at"));
        Some(Some(vec![S::App(Box::new(AppS::Fill {
            var: var.to_owned(),
            model: m.name.clone(),
            sets,
            touch,
            on_updated: Vec::new(),
            changes: None,
            sent: Vec::new(),
            quiet: true,
        }))]))
    }

    /// A value written to a column: (field, the value in the column's Rust type).
    pub(super) fn column_value(
        &mut self,
        line: u32,
        m: &ir::Model,
        column: &str,
        value: &Expr,
    ) -> Option<(String, E)> {
        let Some(f) = m.fields.iter().find(|f| column_of(f) == column).cloned() else {
            self.app_gap(
                line,
                "write of a column the model doesn't map",
                unmapped_column(m, column),
            );
            return None;
        };
        if self.real4_gap(line, "write", m, &f) {
            return None;
        }
        if let Some((kind, label)) = self.secure_cast_of(m, column)
            && kind == crate::models::SecureCast::NotModelled
        {
            self.secure_gap(line, "write", m, column, &label);
            return None;
        }
        let encrypted = match self.field_cast(m, column) {
            Ok(cast) => cast
                .as_deref()
                .is_some_and(|c| c.to_ascii_lowercase().starts_with("encrypted")),
            Err(why) => {
                self.app_gap(line, "write of a column whose cast can't be told", why);
                return None;
            }
        };
        if let FieldType::Enum(_) = &f.ty {
            let v = self.enum_write(line, m, &f, value)?;
            return Some((f.name.clone(), v));
        }
        // `"7"` is written to an integer column as 7, but PHP's model keeps the text until the
        // row is read again: see `written_value`.
        let (v, ty, shown) = self.written_value(line, m, column, value)?;
        let (v, ty) = match self.sent_value(m, &f, encrypted, &v, shown) {
            Some(sent) => sent,
            None => (v, ty),
        };
        if f.number.is_some() && !encrypted {
            let (v, from_opt) = self.number_value(line, m, &f, (v, ty), shown)?;
            return Some((
                f.name.clone(),
                E::App(Box::new(AppE::Column {
                    value: Box::new(v),
                    col: ColTy {
                        ty: f.ty.clone(),
                        nullable: f.nullable,
                        from_opt,
                        encrypted,
                    },
                })),
            ));
        }
        // Text into a `date`-cast attribute (v0.12): PostgreSQL's `date` column keeps the day of
        // the `Y-m-d H:i:s` text Eloquent stores; on another driver the generated code fails
        // closed at run time (`crate::php::date_cast_from_text`). A model pinned to a
        // connection of its own keeps the gap (the check reads the default connection). A `date`
        // column without a date cast takes the rule below.
        if f.ty == FieldType::Date
            && f.uncast_time.is_none()
            && self.source_prop(&m.class, "connection").is_none()
        {
            let op = match &ty {
                Ty::Str => Some(("date_cast_from_text", false)),
                Ty::Opt(inner) if **inner == Ty::Str && f.nullable => {
                    Some(("opt_date_cast_from_text", true))
                }
                _ => None,
            };
            if let Some((op, from_opt)) = op {
                self.date_text_gap(line, column);
                let mysql = self
                    .app()
                    .is_some_and(|app| app.driver == Some(ir::Driver::MySql));
                let g = Gap {
                    class: GapClass::NotYet,
                    construct:
                        "text written to a `date`-cast attribute on a driver other than PostgreSQL"
                            .to_owned(),
                    location: Some(format!("{}:{line}", self.ctx.file)),
                    evidence: format!(
                        "`{}::{column}`: Eloquent stores `fromDateTime()`'s `Y-m-d H:i:s` text (Laravel 13 `HasAttributes::setAttribute`); a PostgreSQL `date` column keeps its day, as the generated `Date` does, another driver keeps the text: the generated code checks the connection's driver and fails closed off PostgreSQL",
                        m.name
                    ),
                    bridge: None,
                };
                if !mysql && !self.runtime_gaps.contains(&g) {
                    self.runtime_gaps.push(g);
                }
                return Some((
                    f.name.clone(),
                    E::App(Box::new(AppE::Column {
                        value: Box::new(E::App(Box::new(AppE::Php { op, args: vec![v] }))),
                        col: ColTy {
                            ty: f.ty.clone(),
                            nullable: f.nullable,
                            from_opt,
                            encrypted,
                        },
                    })),
                ));
            }
        }
        // A time column without a date cast: PHP keeps the value as given. Text is written
        // where the time table proves the bytes (`crate::php::uncast_time_text`); a point in
        // time is written as its wall clock, as PHP formats a Carbon. A column whose cast status
        // is unknown isn't written.
        if let Some(u) = &f.uncast_time
            && !matches!(ty, Ty::Null)
        {
            if u.unknown.is_some() {
                self.uncast_time_gap(line, "write", m, &f);
                return None;
            }
            // A `date` column: PHP binds the value as given (a Carbon as its `Y-m-d H:i:s`
            // text), which the time table has no rows for.
            if u.date {
                self.app_gap(
                    line,
                    "write of a date column without a date cast",
                    format!(
                        "`{}.{}`: PHP binds the value as given (a Carbon as its `Y-m-d H:i:s` text); the time table has no rows for a `{}` column",
                        m.table,
                        column_of(&f),
                        u.sql_type
                    ),
                );
                return None;
            }
            let text = match &ty {
                Ty::Str => Some(false),
                Ty::Opt(inner) if **inner == Ty::Str && f.nullable => Some(true),
                _ => None,
            };
            if let Some(from_opt) = text {
                let value = self.uncast_text_op(line, m, &f, v, from_opt)?;
                return Some((
                    f.name.clone(),
                    E::App(Box::new(AppE::Column {
                        value: Box::new(value),
                        col: ColTy {
                            ty: f.ty.clone(),
                            nullable: f.nullable,
                            from_opt,
                            encrypted,
                        },
                    })),
                ));
            }
        }
        let want = match &f.ty {
            FieldType::Timestamp | FieldType::DateTime => Ty::Time,
            // Text into a `uuid` column, as PHP binds it (`crate::php::to_uuid`).
            FieldType::Uuid => Ty::Str,
            // Text into a `hashed` column: PHP's cast hashes it on set (v0.11,
            // `crate::php::hashed_cast`).
            FieldType::PasswordHash => Ty::Str,
            ft => match field_ty(ft) {
                Some(t) => t,
                None => {
                    self.app_gap(
                        line,
                        "write of a column of an unsupported type",
                        format!("`{}::{column}`", m.name),
                    );
                    return None;
                }
            },
        };
        if f.json_text
            && !(matches!(&ty, Ty::Str | Ty::Null)
                || matches!(&ty, Ty::Opt(inner) if **inner == Ty::Str))
        {
            self.app_gap(
                line,
                "write of a value that isn't text into a JSON column without a cast",
                format!("`{}::{column}`", m.name),
            );
            return None;
        }
        let (v, from_opt) = match &ty {
            t if *t == want => (v, false),
            Ty::Opt(inner) if **inner == want && f.nullable => (v, true),
            // Null into a nullable column: the column's own null (`crate::php::none()`).
            Ty::Null if f.nullable => (
                E::App(Box::new(AppE::Php {
                    op: "none",
                    args: vec![],
                })),
                true,
            ),
            Ty::Json if want == Ty::Json => (v, false),
            other if want == Ty::Json => (self.to_json(v, other), false),
            // An array value into an integer or text column: what PDO binds and the database
            // reads (`crate::php::bind_*`).
            Ty::Json if matches!(want, Ty::Int | Ty::Str) => {
                let op = match (&want, f.nullable) {
                    (Ty::Int, true) => "bind_opt_int",
                    (Ty::Int, false) => "bind_int",
                    (_, true) => "bind_opt_text",
                    (_, false) => "bind_text",
                };
                (
                    E::App(Box::new(AppE::Php { op, args: vec![v] })),
                    f.nullable,
                )
            }
            // PHP binds `true` as 1, and the model goes on holding `true`.
            Ty::Bool if want == Ty::Int && !shown => (
                E::App(Box::new(AppE::Php {
                    op: "bind_int",
                    args: vec![self.to_json(v, &ty)],
                })),
                false,
            ),
            Ty::Opt(inner) if **inner == Ty::Bool && want == Ty::Int && f.nullable && !shown => (
                E::App(Box::new(AppE::Php {
                    op: "bind_opt_int",
                    args: vec![self.to_json(v, &ty)],
                })),
                true,
            ),
            // Text no rule says is a number (`exists:categories,id` alone) into an integer
            // column: the number it spells (`crate::php::int_from_text`).
            Ty::Str if want == Ty::Int && !shown => (int_from_text(v, "int_from_text"), false),
            Ty::Opt(inner) if **inner == Ty::Str && want == Ty::Int && f.nullable && !shown => {
                (int_from_text(v, "opt_int_from_text"), true)
            }
            // Text into a date column: Eloquent's `fromDateTime()` parses it
            // (`crate::php::date_from_text`).
            Ty::Str if want == Ty::Time => {
                self.date_text_gap(line, column);
                (
                    E::App(Box::new(AppE::Php {
                        op: "date_from_text",
                        args: vec![v],
                    })),
                    false,
                )
            }
            Ty::Opt(inner) if **inner == Ty::Str && want == Ty::Time && f.nullable => {
                self.date_text_gap(line, column);
                (
                    E::App(Box::new(AppE::Php {
                        op: "opt_date_from_text",
                        args: vec![v],
                    })),
                    true,
                )
            }
            Ty::Model(_) | Ty::OptModel(_) => {
                self.app_gap(
                    line,
                    "write of a model into a column",
                    format!("`{column}`"),
                );
                return None;
            }
            other => {
                self.app_gap(
                    line,
                    "write of a value of another type than its column",
                    format!("`{}::{column}`: {other:?} into {want:?}", m.name),
                );
                return None;
            }
        };
        if !f.nullable && from_opt {
            self.app_gap(
                line,
                "write of a value that may be null into a NOT NULL column",
                format!("`{column}`"),
            );
            return None;
        }
        Some((
            f.name.clone(),
            E::App(Box::new(AppE::Column {
                value: Box::new(Self::tiny_parameter(v, &f, from_opt)),
                col: ColTy {
                    ty: f.ty.clone(),
                    nullable: f.nullable,
                    from_opt,
                    encrypted,
                },
            })),
        ))
    }

    /// `$request->input('key')`, with a text as its default or none, written straight into an integer, text or boolean column: the
    /// request's own value (JSON's `false`, `7`), bound as PDO binds it (`crate::php::sent_*`).
    /// `None` leaves the value to the rules of its type. The last argument asks for a value of
    /// the column's own type (501 otherwise): where the model has no cast and the body shows it,
    /// PHP keeps the value as sent until the row is read again, and a boolean column without a
    /// cast is compared by `===`.
    /// So does an observer that reads what the model holds (`kept`, `T::written_value`).
    fn sent_value(
        &self,
        m: &ir::Model,
        f: &ir::Field,
        encrypted: bool,
        v: &E,
        kept: bool,
    ) -> Option<(E, Ty)> {
        let read = match v {
            E::Input(_) => true,
            E::App(a) => matches!(
                &**a,
                AppE::Php {
                    op: "input_text_or",
                    ..
                }
            ),
            _ => false,
        };
        if !read || encrypted || f.json_text {
            return None;
        }
        let raw = v.input_raw(false)?;
        let cast = self.field_cast(m, column_of(f)).ok()?;
        let cast = cast.as_deref().map(str::to_ascii_lowercase);
        let want = field_ty(&f.ty)?;
        let (op, own) = match (&want, cast.as_deref(), f.nullable) {
            (Ty::Int, None | Some("int" | "integer"), true) => ("sent_opt_int", false),
            (Ty::Int, None | Some("int" | "integer"), false) => ("sent_int", false),
            (Ty::Str, None | Some("string"), true) => ("sent_opt_text", false),
            (Ty::Str, None | Some("string"), false) => ("sent_text", false),
            (Ty::Bool, None | Some("bool" | "boolean"), true) => ("sent_opt_bool", true),
            (Ty::Bool, None | Some("bool" | "boolean"), false) => ("sent_bool", true),
            _ => return None,
        };
        let own = kept || cast.is_none() && (own || self.shows_write);
        let ty = if f.nullable {
            Ty::Opt(Box::new(want))
        } else {
            want
        };
        Some((
            E::App(Box::new(AppE::Php {
                op,
                args: vec![raw, E::Bool(own)],
            })),
            ty,
        ))
    }

    /// A property's default as the model's own source declares it (`protected $connection =
    /// 'x';`), if it declares one.
    pub(super) fn source_prop(&self, class: &str, name: &str) -> Option<Expr> {
        let app = self.app()?;
        let (_, parsed) = app.facts.class(class)?;
        let c = parsed.class(class)?;
        c.properties
            .iter()
            .find(|p| p.name == name)
            .and_then(|p| p.default.clone())
    }

    /// A column's cast as the model's own source declares it (`casts()` or `$casts`, a string
    /// value): only the guard of [`Self::field_cast`] reads it.
    pub(super) fn source_cast(&self, class: &str, column: &str) -> Option<String> {
        let app = self.app()?;
        let (_, parsed) = app.facts.class(class)?;
        crate::models::declared_cast(&parsed, class, column, false)
    }

    /// The cast every rule reads for `model`'s `column`: the field's (`Field::cast`: model:show's,
    /// or for a column model:show didn't list the one the model's provable cast set gives). A
    /// cast the model takes from a trait or a parent class is the field's like any other: the
    /// model's own source doesn't declare it, model:show reports it. That source only guards the
    /// field's cast: one that declares another cast, or a cast where the field has none, says the
    /// facts are stale, and which of the two PHP runs can't be told, so that is `Err`, naming both.
    pub(super) fn field_cast(&self, m: &ir::Model, column: &str) -> Result<Option<String>, String> {
        let Some(f) = m.fields.iter().find(|f| column_of(f) == column) else {
            return Err(format!(
                "`{}::{column}` isn't a column the model maps",
                m.name
            ));
        };
        let source = self.source_cast(&m.class, column);
        match (f.cast.as_deref(), source.as_deref()) {
            (Some(shown), Some(declared)) if !declared.eq_ignore_ascii_case(shown) => Err(format!(
                "`{}::{column}` ({:?}, cast `{shown}`): the model's source declares `{declared}`, so model:show's cast is stale",
                m.name, f.ty
            )),
            (None, Some(declared)) => Err(format!(
                "`{}::{column}` ({:?}, no cast): the model's source declares `{declared}`, which model:show didn't report",
                m.name, f.ty
            )),
            _ => Ok(f.cast.clone()),
        }
    }

    /// The security cast of `model`'s `column` (`Field::cast`: model:show's, or the model's
    /// provable cast set's for a column model:show didn't list) and how a report names it.
    pub(super) fn secure_cast_of(
        &self,
        model: &ir::Model,
        column: &str,
    ) -> Option<(crate::models::SecureCast, String)> {
        let f = model.fields.iter().find(|f| column_of(f) == column)?;
        let cast = f.cast.as_deref()?;
        let mut kind = crate::models::secure_cast(cast)?;
        // `encrypted` on a column the model doesn't keep as text (`json`/`jsonb`): not modelled.
        if kind == crate::models::SecureCast::Encrypted && f.ty != FieldType::Text {
            kind = crate::models::SecureCast::NotModelled;
        }
        Some((kind, format!("cast {}", crate::models::cast_label(cast))))
    }

    /// The `$hidden` columns of the model struct `name` a query may filter or order by, as
    /// (column, field). PHP's `$hidden` leaves a column out of `toArray()` and JSON only, so
    /// `where()` and `orderBy()` on one are plain SQL (Laravel 13
    /// `Eloquent\Concerns\HasAttributes::getArrayableAttributes`). A column the model keeps out of
    /// JSON for its security cast isn't one of them: its rules are its cast's (`secure_cast_of`).
    pub(super) fn hidden_query_columns(&self, name: &str) -> Vec<(String, String)> {
        let Some(m) = self.app().and_then(|a| a.model(name)).cloned() else {
            return Vec::new();
        };
        m.fields
            .iter()
            .filter(|f| {
                f.hidden
                    && f.ty != FieldType::PasswordHash
                    && self.secure_cast_of(&m, column_of(f)).is_none()
            })
            .map(|f| (column_of(f).to_owned(), f.name.clone()))
            .collect()
    }

    /// The gap of a security cast's column on a path not modelled exactly: `what` (`read`,
    /// `write`, ...) of `model`'s `column`, its cast named.
    pub(super) fn secure_gap(
        &mut self,
        line: u32,
        what: &str,
        model: &ir::Model,
        column: &str,
        label: &str,
    ) {
        self.app_gap(
            line,
            &format!("{what} of a column whose cast isn't modelled here yet"),
            format!("`{}::{column}` ({label})", model.name),
        );
    }

    /// The columns of model `name` whose value PHP serializes through a cast the model doesn't
    /// hold (`encrypted`, a cast not modelled yet) or doesn't serialize (`hashed`: laravel-rust
    /// never serializes a password hash), `$hidden` ones aside, as a report names them. A
    /// column model:show lists is hidden as it reports; one it didn't list, as the model's
    /// source visibility proves it (`models::visibility_set`, which the field was built from).
    pub(super) fn secure_serialized(&self, name: &str) -> Vec<String> {
        let Some(app) = self.app() else {
            return Vec::new();
        };
        let Some(m) = app.model(name).cloned() else {
            return Vec::new();
        };
        let php = app.facts.models.iter().find(|p| p.class == m.class);
        let shown = app
            .facts
            .class(&m.class)
            .and_then(|(_, file)| crate::models::visibility_set(&file, &m.class).ok());
        m.fields
            .iter()
            .filter_map(|f| {
                let column = column_of(f);
                let (kind, label) = self.secure_cast_of(&m, column)?;
                let _ = kind;
                let listed = php.and_then(|p| p.attributes.iter().find(|a| a.name == column));
                let hidden = match listed {
                    Some(a) => a.hidden,
                    None => shown.as_ref().is_some_and(|s| s.hides(column)),
                };
                if hidden {
                    return None;
                }
                Some(format!("`{}::{column}` ({label})", m.name))
            })
            .collect()
    }

    pub(super) fn sqlite_date_json_gap(&mut self, line: u32, column: String) {
        let gap = Gap {
            class: GapClass::NotYet,
            construct: super::SQLITE_DATE_GAP.to_owned(),
            location: Some(format!("{}:{line}", self.ctx.file)),
            evidence: format!(
                "{column}: Eloquent serializes the start of the day in the app's time zone. The generated model accepts null, Y-m-d and Y-m-d 00:00:00, and answers 501 for other cells when the value is visible."
            ),
            bridge: None,
        };
        if !self.runtime_gaps.contains(&gap) {
            self.runtime_gaps.push(gap);
        }
    }

    /// Whether PHP's JSON shows the column as a time where the column's own type is a day. SQLite's
    /// type of a day keeps the text it holds.
    fn dated(&self, f: &ir::Field) -> bool {
        f.ty == FieldType::Date
            && f.uncast_time.is_none()
            && self
                .app()
                .is_some_and(|app| app.driver != Some(ir::Driver::Sqlite))
    }

    fn sqlite_date_projection(&self, model: &ir::Model, field: &ir::Field) {
        if field.sqlite_tiny {
            self.sqlite_tiny_reads.borrow_mut().push(format!(
                "`{}.{}`",
                model.table,
                column_of(field)
            ));
        }
        if self.app().is_some_and(|app| app.sqlite_date_json) && field.ty == FieldType::Date {
            self.json_sqlite_dates.borrow_mut().push(format!(
                "`{}.{}`",
                model.table,
                column_of(field)
            ));
        }
    }

    /// A model value made JSON (`json()`), the relations an eager load put on it included: the
    /// columns its models leave out that PHP's JSON shows ([`Self::left_out_serialized`]) and
    /// those PHP shows through a security cast ([`Self::secure_serialized`]), noted for the
    /// statement, which answers 501 naming them.
    pub(super) fn note_left_out_json(&self, v: &E, ty: &Ty) {
        // A record of the app's value class: the models its fields hold, their loads unknown.
        if let Ty::Record(fqn) = ty {
            for f in self.record_def(fqn).map(|d| d.fields).unwrap_or_default() {
                if !matches!(f.ty, Ty::Record(_)) {
                    self.note_left_out_json(&E::Null, &f.ty);
                }
            }
            return;
        }
        let name = match ty {
            Ty::Model(m)
            | Ty::OptModel(m)
            | Ty::Models(m)
            | Ty::KeyedModels(m)
            | Ty::Groups(m)
            | Ty::Page(m) => m,
            Ty::Opt(inner) => return self.note_left_out_json(v, inner),
            _ => return,
        };
        let Some(app) = self.app() else {
            return;
        };
        // The models the JSON shows: the value's, and those of the relations loaded on it.
        // Laravel Rust loads a relation only eagerly. The loads are known for a query (its
        // `with()`, none without one) and for a variable a query with `with()` gave
        // (`self.loaded`, keyed by the PHP name); any other value (another variable, a loop's
        // item, `load()`, a call) may carry any relation, so every model reachable through
        // relations counts ("*").
        let every = || -> BTreeSet<String> { ["*".to_owned()].into_iter().collect() };
        let loads = match v {
            E::Var(var, _) => self
                .loaded
                .iter()
                .find(|(php, _)| names::ident(php) == *var)
                .map(|(_, paths)| paths.clone())
                .unwrap_or_else(every),
            E::App(a) => match (&**a, eager_paths(v)) {
                (_, Some(paths)) => paths,
                (AppE::Query(q), None) if q.with.is_empty() => BTreeSet::new(),
                _ => every(),
            },
            _ => every(),
        };
        let pivots = self.pivots_shown(v, ty).is_some();
        self.json_extras.borrow_mut().extend(
            self.relations_shown(v, name)
                .into_iter()
                .filter(|(gap, _)| !(pivots && *gap == super::loads::PIVOT_JSON)),
        );
        let mut shown: BTreeSet<String> = BTreeSet::from([name.clone()]);
        for path in &loads {
            let mut cur = vec![name.clone()];
            for seg in path.split('.') {
                let mut next = Vec::new();
                for m in &cur {
                    let Some(model) = app.model(m) else {
                        continue;
                    };
                    for r in &model.relations {
                        if seg != "*" && r.php_name != seg {
                            continue;
                        }
                        if app.model(&r.target).is_some() {
                            next.push(r.target.clone());
                        } else {
                            // A morph relation: any of the app's models.
                            next.extend(app.models.keys().cloned());
                        }
                    }
                }
                cur = next;
            }
            if path == "*" {
                // Every model reachable through relations.
                let mut todo: Vec<String> = vec![name.clone()];
                while let Some(m) = todo.pop() {
                    if let Some(model) = app.model(&m) {
                        for r in &model.relations {
                            let targets: Vec<String> = if app.model(&r.target).is_some() {
                                vec![r.target.clone()]
                            } else {
                                app.models.keys().cloned().collect()
                            };
                            for t in targets {
                                if shown.insert(t.clone()) {
                                    todo.push(t);
                                }
                            }
                        }
                    }
                }
            }
            shown.extend(cur);
        }
        let mut columns: Vec<String> = Vec::new();
        let mut extras: Vec<(&'static str, String)> = Vec::new();
        let mut times: Vec<String> = Vec::new();
        let secure: Vec<String> = shown
            .iter()
            .flat_map(|m| self.secure_serialized(m))
            .collect();
        if !secure.is_empty() {
            self.json_gaps.borrow_mut().push(secure.join(", "));
        }
        for m in &shown {
            for c in self.left_out_serialized(m) {
                if !columns.contains(&c) {
                    columns.push(c);
                }
            }
            for e in self.json_extras(m) {
                if !extras.contains(&e) {
                    extras.push(e);
                }
            }
            for c in self.uncast_time_serialized(m) {
                if !times.contains(&c) {
                    times.push(c);
                }
            }
            for c in self.version_read_serialized(m) {
                let e = (VERSION_READ_JSON, c);
                if !extras.contains(&e) {
                    extras.push(e);
                }
            }
            self.sqlite_tiny_reads
                .borrow_mut()
                .extend(self.read_serialized(m, |f| {
                    f.sqlite_tiny
                        .then(|| "INTEGER or NULL storage required".to_owned())
                }));
            if app.sqlite_date_json {
                self.json_sqlite_dates
                    .borrow_mut()
                    .extend(self.read_serialized(m, |f| {
                        (f.ty == FieldType::Date && f.uncast_time.is_none())
                            .then(|| "date cast".to_owned())
                    }));
            }
            // SQLite can return an integer, a float or text from the same
            // column. Neither a decimal string nor the driver's text gives
            // PHP's JSON for both raw attributes and decimal casts.
            if app.driver == Some(ir::Driver::Sqlite) {
                for c in self.read_serialized(m, |f| {
                    (f.ty == FieldType::Decimal).then(|| match &f.cast {
                        Some(cast) => format!("PHP applies `{cast}` to the stored value on access"),
                        None => "PHP preserves the stored value's JSON type".to_owned(),
                    })
                }) {
                    let e = (SQLITE_NUMERIC_JSON, c);
                    if !extras.contains(&e) {
                        extras.push(e);
                    }
                }
            }
            for c in self.real4_serialized(m) {
                let e = (REAL4_JSON, c);
                if !extras.contains(&e) {
                    extras.push(e);
                }
            }
        }
        if !columns.is_empty() {
            self.json_left_out.borrow_mut().push(columns.join(", "));
        }
        self.json_extras.borrow_mut().extend(extras);
        if !times.is_empty() {
            self.json_uncast_time.borrow_mut().push(times.join(", "));
        }
    }

    /// What PHP's JSON of model `name` shows beyond the values its columns hold, which the
    /// generated model can't give, as (gap construct, evidence): the attributes it appends
    /// (`$appends`, [`crate::models::appended`]), a serialization method its own source
    /// declares (`serializeDate()`, `toArray()`, ...), an override of one of Eloquent's
    /// visibility methods (`setHidden()`, `makeVisibleIf()`, ...:
    /// [`crate::models::VISIBILITY_METHODS`]), and a call in its own source that
    /// changes what it shows (`makeHidden()`, `append()`, ... on any object: a hook such as
    /// `booted()` runs it on the models a query gives). Its own source is the app's classes in
    /// [`crate::models::source_chain`]; a class outside the app's source isn't read.
    pub(super) fn json_extras(&self, name: &str) -> Vec<(&'static str, String)> {
        let Some(app) = self.app() else {
            return Vec::new();
        };
        let Some(m) = app.model(name) else {
            return Vec::new();
        };
        let facts = app.facts;
        let mut out = Vec::new();
        if let Some(why) = crate::models::own_json_names(facts, &m.class) {
            out.push((
                JSON_OWN_NAMES,
                format!("`{}`: `$snakeAttributes` isn't true: {why}", m.name),
            ));
        }
        if let Some(php) = facts.models.iter().find(|p| p.class == m.class) {
            for a in crate::models::appended(facts, php) {
                out.push((
                    JSON_APPENDED,
                    format!(
                        "`{}::{a}` (`$appends`): PHP's JSON shows what its accessor computes",
                        m.name
                    ),
                ));
            }
        }
        for (rel, class, file) in crate::models::source_chain(facts, &m.class) {
            let Some(k) = file.class(&class) else {
                continue;
            };
            for method in &k.methods {
                if let Some(own) = JSON_SERIALIZERS
                    .iter()
                    .find(|s| method.name.eq_ignore_ascii_case(s))
                {
                    out.push((
                        JSON_OWN_SERIALIZER,
                        format!(
                            "`{}::{own}()` ({rel}:{}): PHP's JSON of the model goes through it",
                            names::basename(&class),
                            method.line
                        ),
                    ));
                } else if let Some(own) = crate::models::VISIBILITY_METHODS
                    .iter()
                    .find(|s| method.name.eq_ignore_ascii_case(s))
                {
                    out.push((
                        JSON_CHANGED,
                        format!(
                            "`{}::{own}()` ({rel}:{}): it overrides Eloquent's, so which columns PHP's JSON of the model shows isn't provable",
                            names::basename(&class),
                            method.line
                        ),
                    ));
                }
            }
            let Ok(text) = std::fs::read_to_string(facts.app_dir.join(&rel)) else {
                out.push((
                    JSON_CHANGED,
                    format!(
                        "`{}`: `{rel}` isn't readable, so what it calls isn't known",
                        m.name
                    ),
                ));
                continue;
            };
            let (any, mine) = visibility_calls(&text, false);
            let first = match (any, mine) {
                (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
                (a, b) => a.or(b),
            };
            if let Some((line, what)) = first {
                out.push((JSON_CHANGED, format!("`{}`: {what} ({rel}:{line})", m.name)));
            }
        }
        out
    }

    /// The columns of model `name`'s table the model leaves out (`ir::Model::left_out`) that
    /// PHP's JSON of the model shows, as a report names them, with why each is left out. A
    /// column php-facts reports hidden (`$hidden`, or not in `$visible`) is shown only when
    /// something can make it visible at run time ([`Self::visibility_changes`]).
    pub(super) fn left_out_serialized(&self, name: &str) -> Vec<String> {
        let Some(app) = self.app() else {
            return Vec::new();
        };
        let Some(m) = app.model(name) else {
            return Vec::new();
        };
        self.shown_columns(m, &m.left_out)
    }

    /// The time columns of model `name` it can't show as PHP does (`ir::Field::uncast_time`)
    /// that PHP's JSON of the model shows, as [`Self::left_out_serialized`] names them: PHP
    /// shows the text the column holds, the generated model a point in time.
    pub(super) fn uncast_time_serialized(&self, name: &str) -> Vec<String> {
        let Some(app) = self.app() else {
            return Vec::new();
        };
        let Some(m) = app.model(name) else {
            return Vec::new();
        };
        let columns: Vec<(String, String)> = m
            .fields
            .iter()
            .filter_map(|f| {
                let u = f.uncast_time.as_ref()?;
                let why = match &u.unknown {
                    Some(why) => format!("cast status unknown: {why}"),
                    None => "no date cast".to_owned(),
                };
                Some((column_of(f).to_owned(), why))
            })
            .collect();
        self.shown_columns(m, &columns)
    }

    /// The columns of model `name` PHP fetches by PHP version where the app's PHP range doesn't
    /// settle it (`ir::Field::version_read`) that PHP's JSON of the model shows, as
    /// [`Self::left_out_serialized`] names them.
    pub(super) fn version_read_serialized(&self, name: &str) -> Vec<String> {
        self.read_serialized(name, |f| f.version_read.clone())
    }

    /// The PostgreSQL `real` columns of model `name` (`ir::Field::real4`) that PHP's JSON of
    /// the model shows, as [`Self::left_out_serialized`] names them.
    pub(super) fn real4_serialized(&self, name: &str) -> Vec<String> {
        self.read_serialized(name, |f| {
            f.real4.then(|| crate::models::REAL4_WHY.to_owned())
        })
    }

    /// The columns of model `name` `why` gives a reason for that PHP's JSON of the model shows.
    fn read_serialized(
        &self,
        name: &str,
        why: impl Fn(&ir::Field) -> Option<String>,
    ) -> Vec<String> {
        let Some(app) = self.app() else {
            return Vec::new();
        };
        let Some(m) = app.model(name) else {
            return Vec::new();
        };
        let columns: Vec<(String, String)> = m
            .fields
            .iter()
            .filter_map(|f| Some((column_of(f).to_owned(), why(f)?)))
            .collect();
        self.shown_columns(m, &columns)
    }

    /// Those of `columns` ((column, why)) of model `m` its JSON shows: a column php-facts
    /// reports hidden only when something can make it visible ([`Self::visibility_changes`]).
    fn shown_columns(&self, m: &ir::Model, columns: &[(String, String)]) -> Vec<String> {
        let Some(app) = self.app() else {
            return Vec::new();
        };
        if columns.is_empty() {
            return Vec::new();
        }
        let php = app.facts.models.iter().find(|p| p.class == m.class);
        let mut changes: Option<Option<String>> = None;
        let mut out = Vec::new();
        for (column, why) in columns {
            let hidden =
                php.is_some_and(|p| p.attributes.iter().any(|a| a.name == *column && a.hidden));
            if !hidden {
                out.push(format!("`{}.{column}` ({why})", m.table));
                continue;
            }
            let reason = changes.get_or_insert_with(|| self.visibility_changes(m));
            if let Some(reason) = reason {
                out.push(format!(
                    "`{}.{column}` ({why}; hidden from the model's JSON, but {reason})",
                    m.table
                ));
            }
        }
        out
    }

    /// What may show a hidden attribute of model `m` at run time, or `None` when nothing can: a
    /// call that changes what a model's JSON shows (`makeVisible()`, `setHidden()`,
    /// `append()`, ...) anywhere in the app's own PHP (the model's class, its scopes, accessors,
    /// relations and boot, and whatever a route calls), or one the generator can't name (a
    /// dynamic method call, `call_user_func()`, a statement it doesn't parse); and a class the
    /// model is built from (its parents and traits, the framework's aside) whose source isn't
    /// the app's.
    fn visibility_changes(&self, m: &ir::Model) -> Option<String> {
        let facts = self.app()?.facts;
        // The files of the classes the model is built from: what they call on `$this` runs on
        // the model's own instances.
        let own: BTreeSet<String> = match crate::models::app_lineage(facts, &m.class) {
            Ok(l) => l.into_iter().map(|(_, rel, _)| rel).collect(),
            Err(class) => {
                return Some(format!(
                    "`{class}`, which `{}` is built from, isn't the app's own source, so what it calls isn't known",
                    m.class
                ));
            }
        };
        for rel in facts.app_php_files() {
            let Ok(text) = std::fs::read_to_string(facts.app_dir.join(&rel)) else {
                return Some(format!(
                    "`{rel}` isn't readable, so what it calls isn't known"
                ));
            };
            let (any, mine) = visibility_calls(&text, true);
            let hit = match (any, mine) {
                (Some(a), _) => Some(a),
                (None, Some(o)) if own.contains(&rel) => Some(o),
                _ => None,
            };
            if let Some((line, what)) = hit {
                return Some(format!("{what} ({rel}:{line})"));
            }
        }
        None
    }

    /// A query chain on one of the app's models.
    fn app_query(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        self.rel_order.clear();
        // Unwind the chain.
        let mut links: Vec<(&str, &[php::Arg])> = Vec::new();
        let mut cur = e;
        let start: Option<QueryStart>;
        let mut projected = None;
        let mut connection = None;
        loop {
            match cur {
                Expr::MethodCall {
                    object,
                    method,
                    args,
                    nullsafe,
                } => {
                    // `$model->relation()`: the start.
                    let rel_start = match &**object {
                        Expr::MethodCall { .. } | Expr::StaticCall { .. } => None,
                        other => {
                            let probe = self.vars.clone();
                            let _ = probe;
                            match self.relation_start(line, other, method, *nullsafe) {
                                Some(r) => Some(r),
                                None => {
                                    if !self.gaps.is_empty() && matches!(other, Expr::Var(_)) {
                                        return None;
                                    }
                                    None
                                }
                            }
                        }
                    };
                    if let Some(r) = rel_start {
                        start = Some(r?);
                        break;
                    }
                    links.push((method.as_str(), args.as_slice()));
                    cur = object;
                }
                Expr::StaticCall {
                    class,
                    method,
                    args,
                } => {
                    // `static::query()` / `self::query()` in a model's own method (v0.11): the
                    // model itself, when no other model extends it (late static binding would
                    // name the subclass).
                    let class = self.own_model_class(class).unwrap_or_else(|| class.clone());
                    let model = self.ctx.structs.get(&class).cloned().or_else(|| {
                        let table = self.aggregate_table(&class, e)?;
                        projected = Some(table.clone());
                        Some(table.name.clone())
                    });
                    let Some(model) = model else {
                        let why = self.app().and_then(|a| a.kept_models.get(&class).cloned());
                        self.app_gap(
                            line,
                            "query on a class that isn't a generated model",
                            match why {
                                Some(why) => format!("`{class}`: PHP keeps the model: {why}"),
                                None => format!("`{class}`"),
                            },
                        );
                        return None;
                    };
                    match method.as_str() {
                        "query" => {}
                        "on" => match Expr::positional(args, 0) {
                            Some(Expr::Str(c)) => {
                                connection = Some(self.connection_read(line, &class, c)?);
                            }
                            _ => {
                                self.app_gap(
                                    line,
                                    "Model::on() with a computed connection",
                                    String::new(),
                                );
                                return None;
                            }
                        },
                        name if !APP_QUERY.contains(&name)
                            && self.local_scope(&class, name).is_ok()
                            && !self.static_scope(&class, name) =>
                        {
                            self.app_gap(
                                line,
                                "static call that isn't one of the model's scopes",
                                format!("`{class}::{name}()`"),
                            );
                            return None;
                        }
                        _ => links.push((method.as_str(), args.as_slice())),
                    }
                    start = Some((model, Vec::new(), None));
                    break;
                }
                _ => {
                    self.app_gap(line, "query that doesn't start at a model", String::new());
                    return None;
                }
            }
        }
        let (model, base, of) = start?;
        // The order an ordered relation's definition gives comes first (v0.11).
        let relation_order = std::mem::take(&mut self.rel_order);
        links.reverse();
        let app = self.app()?;
        let m = match projected {
            Some(table) => table,
            None => app.model(&model)?.clone(),
        };
        if connection.is_none() {
            self.connection_is_known(line, &m.class)?;
        }
        let mut q = AppQuery {
            model: model.clone(),
            class: m.class.clone(),
            connection: connection.or_else(|| self.pinned_connection(&m.class)),
            filters: base,
            groups: Vec::new(),
            whens: Vec::new(),
            order: Vec::new(),
            limit: None,
            lock: None,
            with: Vec::new(),
            with_rust: Vec::new(),
            end: QEnd::Get,
            guards: Vec::new(),
            find_key: None,
            soft: m.soft,
            soft_with: None,
            counts: Vec::new(),
        };
        // PHP's `SoftDeletingScope`, which `withTrashed()` and `onlyTrashed()` replace.
        let trashed = |l: &(&str, &[php::Arg])| {
            matches!(l.0, "withTrashed" | "onlyTrashed" | "withoutTrashed") && l.1.is_empty()
        };
        if m.soft {
            let asked: Vec<&str> = links.iter().filter(|l| trashed(l)).map(|l| l.0).collect();
            // `restore()` takes the scope off; `Builder::forceDelete()` runs the query without it.
            let every = links
                .last()
                .is_some_and(|l| matches!(l.0, "restore" | "forceDelete"));
            let op = match asked.as_slice() {
                [] if every => None,
                [] | ["withoutTrashed"] => Some("is_null"),
                ["withTrashed"] => None,
                ["onlyTrashed"] => Some("is_not_null"),
                _ => {
                    self.app_gap(
                        line,
                        "several of withTrashed(), onlyTrashed() and withoutTrashed()",
                        String::new(),
                    );
                    return None;
                }
            };
            if let Some(op) = op {
                q.filters
                    .push((super::soft::DELETED_AT.to_owned(), op, E::Null));
            }
            links.retain(|l| !trashed(l));
        }
        // An `or` in the chain: PHP's global scopes go around the conditions as a group. A
        // relation's own condition would be part of it, so that one stays a gap.
        let regrouped;
        let links = if of.is_none() && links.iter().any(|(m, _)| m.starts_with("orWhere")) {
            regrouped = super::scope::or_group(line, &links);
            regrouped
                .iter()
                .map(|(m, args)| (m.as_str(), args.as_slice()))
                .collect()
        } else {
            links
        };
        for (col, desc) in relation_order {
            let Some(f) = m.fields.iter().find(|f| column_of(f) == col) else {
                self.app_gap(
                    line,
                    "relation ordered by a column the model doesn't map",
                    format!("`{}::{col}`", m.name),
                );
                return None;
            };
            q.order.push((f.name.clone(), desc));
        }
        let mut ended = false;
        let mut create: Option<E> = None;
        let mut ty = Ty::Models(model.clone());
        let n = links.len();
        for (i, (meth, args)) in links.iter().enumerate() {
            let last = i + 1 == n;
            if ended {
                self.app_gap(
                    line,
                    "query method after the query ran",
                    format!("`->{meth}()`"),
                );
                return None;
            }
            self.query_link(
                line,
                &m,
                &mut q,
                meth,
                args,
                last,
                &mut ended,
                &mut create,
                &mut ty,
            )?;
        }
        if !ended {
            self.app_gap(
                line,
                "query builder kept as a value",
                "the query isn't run where it's built".to_owned(),
            );
            return None;
        }
        q.soft_with = self.soft_loads(&m.name, &q.with);
        if !self.counts_in_order(line, &m, &q) {
            return None;
        }
        if let Some(app) = self.app()
            && app.kept_models.contains_key(&m.class)
        {
            if create.is_some() || !matches!(q.end, QEnd::Count | QEnd::Exists) {
                self.app_gap(line, "model query requires a row", m.class.clone());
                return None;
            }
            app.aggregate_tables.borrow_mut().insert(m.class.clone());
        }
        if create.is_some() && !q.whens.is_empty() {
            self.app_gap(
                line,
                "when() of this shape on a query",
                "a query that creates".to_owned(),
            );
            return None;
        }
        let value = match create {
            Some(c) => c,
            None => E::App(Box::new(AppE::Query(Box::new(q)))),
        };
        // A relation reached through `?->` on a model that may be null: `None` when it is.
        match of {
            Some((of, true)) => Some((
                E::App(Box::new(AppE::OptChain {
                    of: Box::new(of),
                    body: Box::new(value),
                })),
                Ty::Opt(Box::new(ty)),
            )),
            _ => Some((value, ty)),
        }
    }

    /// The clauses of a grouped `where(fn ($q) => ...)` whose chain is `where*` then `orWhere*`
    /// (each a clause the query rules translate on its own), as one OR group. A chain that mixes
    /// `where` after the first clause, or takes the closure's `$q` otherwise, is a gap.
    fn where_group(
        &mut self,
        line: u32,
        m: &ir::Model,
        f: &php::FunctionLike,
    ) -> Option<Option<Filters>> {
        let gap = |t: &mut Self, why: &str| {
            t.app_gap(line, "grouped where() of another shape", why.to_owned());
        };
        let mut always_true = false;
        let [param] = f.params.as_slice() else {
            gap(self, "a closure without exactly one parameter");
            return None;
        };
        let body = match f.body.as_slice() {
            [Stmt::Return(_, Some(e))] | [Stmt::Expr(_, e)] => e,
            _ => {
                gap(self, "a closure with statements");
                return None;
            }
        };
        let mut links: Vec<(&str, &[php::Arg])> = Vec::new();
        let mut cur = body;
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
                Expr::Var(v) if *v == param.name => break,
                _ => {
                    gap(
                        self,
                        "a chain that doesn't start at the closure's parameter",
                    );
                    return None;
                }
            }
        }
        links.reverse();
        let mut clauses = Vec::new();
        for (i, (meth, args)) in links.iter().enumerate() {
            let plain = match (i, *meth) {
                (0, "where" | "whereNull" | "whereNotNull") => *meth,
                (_, "orWhere") => "where",
                (_, "orWhereNull") => "whereNull",
                (_, "orWhereNotNull") => "whereNotNull",
                _ => {
                    gap(self, &format!("`->{meth}()` in the group"));
                    return None;
                }
            };
            if args.iter().any(|a| matches!(a.value, Expr::Closure(_))) {
                gap(self, "a nested group");
                return None;
            }
            // `IS NULL` on a NOT NULL column is never true and `IS NOT NULL` always is: in an OR
            // group the first drops out and the second makes the group true, as in SQL.
            if matches!(plain, "whereNull" | "whereNotNull")
                && let [a] = &args[..]
                && let Expr::Str(col) = &a.value
                && let Some(f) = m.fields.iter().find(|f| column_of(f) == col.as_str())
                && !f.nullable
            {
                if plain == "whereNotNull" {
                    always_true = true;
                }
                continue;
            }
            let mut q = AppQuery::of(&m.name, &m.class);
            let (mut ended, mut create, mut ty) = (false, None, Ty::Models(m.name.clone()));
            self.query_link(
                line,
                m,
                &mut q,
                plain,
                args,
                false,
                &mut ended,
                &mut create,
                &mut ty,
            )?;
            if !q.guards.is_empty() || q.filters.len() != 1 {
                gap(self, "a clause on a value that may be null");
                return None;
            }
            if !matches!(
                q.filters[0].1,
                "eq" | "ne" | "lt" | "le" | "gt" | "ge" | "like" | "is_null" | "is_not_null"
            ) {
                gap(self, &format!("a `{}` clause in the group", q.filters[0].1));
                return None;
            }
            clauses.extend(q.filters);
        }
        if always_true {
            return Some(None);
        }
        if clauses.is_empty() {
            gap(self, "a group that is never true");
            return None;
        }
        Some(Some(clauses))
    }

    /// The connection a model always reads (`models::own_connection`), if it may be another than the
    /// current one. A name that is null or empty is none.
    pub(super) fn pinned_connection(&self, class: &str) -> Option<String> {
        let app = self.app()?;
        if !crate::models::pinned(app.facts, class) {
            return None;
        }
        match crate::models::own_connection(app.facts, class)? {
            OwnConnection::Method(Ok(name)) | OwnConnection::Property(name) => {
                (!name.is_empty()).then_some(name)
            }
            OwnConnection::Method(Err(key)) => {
                let name = format!("config:{key}");
                app.config_keys.borrow_mut().insert(key);
                Some(name)
            }
            OwnConnection::Unread(_) => None,
        }
    }

    /// A gap where the files don't say which connection the model has (code computes it, or the
    /// setting that names it may have no name when the application runs), or where it has one that
    /// the generated application doesn't set up.
    pub(super) fn connection_is_known(&mut self, line: u32, class: &str) -> Option<()> {
        let facts = self.app()?.facts;
        match crate::models::own_connection(facts, class) {
            Some(OwnConnection::Method(Err(key)))
                if config::connection_name(facts, &key) == ConnectionName::Unsure =>
            {
                self.app_gap(
                    line,
                    "a model whose connection may have no name",
                    format!(
                        "the files don't say what `config('{key}')` is when the application runs"
                    ),
                );
                None
            }
            Some(OwnConnection::Unread(at)) => {
                self.app_gap(
                    line,
                    "a model whose connection code computes",
                    format!("`{class}`: {at}"),
                );
                None
            }
            _ => match self.pinned_connection(class) {
                Some(name) => self.is_set_up(line, class, &name),
                None => Some(()),
            },
        }
    }

    /// `$model->relation()` (or `?->`): the related model and the filter that ties it.
    fn relation_start(
        &mut self,
        line: u32,
        object: &Expr,
        method: &str,
        nullsafe: bool,
    ) -> Option<Option<QueryStart>> {
        let (o, ty) = {
            let saved_gaps = self.gaps.len();
            let r = self.expr(line, object);
            if r.is_none() {
                self.gaps.truncate(saved_gaps);
                return None;
            }
            r?
        };
        let (model, optional) = match &ty {
            Ty::Model(m) => (m.clone(), false),
            Ty::OptModel(m) => (m.clone(), true),
            _ => return None,
        };
        // Not `self.app()`: its borrow of `self` would outlive the write to `rel_order`.
        let app = self.ctx.app?;
        let m = app.model(&model)?.clone();
        let Some(rel) = m.relations.iter().find(|r| r.php_name == method).cloned() else {
            let why = app.kept_relation(&model, method)?;
            self.app_gap(line, "query on a relation to a model PHP keeps", why);
            return Some(None);
        };
        self.rel_order = rel.order.clone();
        let Some((fk_col, local_col)) = rel.keys.clone() else {
            self.app_gap(
                line,
                "query on a relation of this kind",
                format!("`{model}::{method}()` ({:?})", rel.kind),
            );
            return Some(None);
        };
        if !matches!(rel.kind, RelationKind::HasMany | RelationKind::HasOne) {
            self.app_gap(
                line,
                "query on a relation of this kind",
                format!("`{model}::{method}()` ({:?})", rel.kind),
            );
            return Some(None);
        }
        let target = app.model(&rel.target)?.clone();
        let fk = target
            .fields
            .iter()
            .find(|f| column_of(f) == fk_col)?
            .clone();
        let local = m.fields.iter().find(|f| column_of(f) == local_col)?.clone();
        if app.driver == Some(ir::Driver::MySql)
            && !crate::mysql_queries::relation_joins(app, &m, &rel)
        {
            self.app_gap(
                line,
                "MySQL relation whose keys are of different types",
                format!("`{model}::{method}()`"),
            );
            return Some(None);
        }
        let Some(key) = field_ty(&local.ty) else {
            self.app_gap(
                line,
                "query on a relation keyed on a column of this type",
                format!("`{model}::{method}()`: `{local_col}`"),
            );
            return Some(None);
        };
        if local.nullable && !fk.nullable {
            self.app_gap(
                line,
                "query on a relation whose key may be null and whose foreign key may not",
                format!("`{model}::{method}()`: `{local_col}`"),
            );
            return Some(None);
        }
        // `$x->relation()` on a model that may be null, without `?->`: PHP's `Error` when it is.
        let (o, optional) = if optional && !nullsafe {
            (
                E::App(Box::new(AppE::Php {
                    op: "must_some",
                    args: vec![o, E::Str(method.to_owned())],
                })),
                false,
            )
        } else {
            (o, optional)
        };
        // `$x?->rel()->...`: the query runs on the model as `cognate_of`, when it is there.
        let base = if optional {
            E::Var("cognate_of".to_owned(), Ty::Model(model.clone()))
        } else {
            o.clone()
        };
        let key = if local.nullable {
            Ty::Opt(Box::new(key))
        } else {
            key
        };
        let parent_key = E::Field(Box::new(base), local.name.clone(), key);
        let value = E::App(Box::new(AppE::Column {
            value: Box::new(parent_key),
            col: ColTy {
                ty: fk.ty.clone(),
                nullable: local.nullable,
                from_opt: local.nullable,
                encrypted: false,
            },
        }));
        Some(Some((
            target.name.clone(),
            vec![(fk.name.clone(), "eq_raw", value)],
            Some((o, optional)),
        )))
    }

    /// On MySQL, the JSON text (or null) `find()` and `whereKey()` compare the key `f` of `m` with
    /// when they are given `x`. `Ok(None)`: `x` as it is; `Err`: a gap.
    pub(super) fn key_as_text(
        &mut self,
        line: u32,
        m: &ir::Model,
        f: &ir::Field,
        x: &E,
        xt: &Ty,
    ) -> Result<Option<E>, ()> {
        let scalar = |t: &Ty| matches!(t, Ty::Int | Ty::Float | Ty::Bool | Ty::Str | Ty::Json);
        let given = scalar(xt) || matches!(xt, Ty::Opt(t) if scalar(t));
        if !given || crate::mysql_queries::is_text(x, xt, &self.numbers) {
            return Ok(None);
        }
        match m.writes.text_key() {
            Some(true) => {
                let x = if *xt == Ty::Json {
                    x.clone()
                } else {
                    E::ToJson(Box::new(x.clone()))
                };
                Ok(Some(E::App(Box::new(AppE::Php {
                    op: "key_text",
                    args: vec![x],
                }))))
            }
            None if f.ty == FieldType::Text => {
                self.app_gap(
                    line,
                    "MySQL find() by a text key whose model's key type isn't known",
                    format!("`{}`: PHP compares with the value or with its text", m.name),
                );
                Err(())
            }
            _ => Ok(None),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn query_link(
        &mut self,
        line: u32,
        m: &ir::Model,
        q: &mut AppQuery,
        meth: &str,
        args: &[php::Arg],
        last: bool,
        ended: &mut bool,
        create: &mut Option<E>,
        ty: &mut Ty,
    ) -> Option<()> {
        let pos = |n: usize| Expr::positional(args, n);
        let field = |t: &mut Self, col: &Expr| -> Option<ir::Field> {
            let Expr::Str(c) = col else {
                t.app_gap(line, "query on a computed column", String::new());
                return None;
            };
            match m.fields.iter().find(|f| column_of(f) == c.as_str()) {
                Some(f) => Some(f.clone()),
                None => {
                    t.app_gap(
                        line,
                        "query on a column the model doesn't map",
                        format!("`{}::{c}`", m.name),
                    );
                    None
                }
            }
        };
        // A value in a filter's column's form (`x` of type `xt`, already translated).
        let to_column = |t: &mut Self, f: &ir::Field, x: E, xt: &Ty, op: &str| -> Option<E> {
            // A PostgreSQL `real` column: PHP binds the value as text the server reads as a
            // float4 there.
            if t.real4_gap(line, "query value", m, f) {
                return None;
            }
            // On MySQL the value goes to the server as PHP binds it, whatever the column is: a
            // number as a number, any other as its text. A date column is compared with the text
            // of a point in time (`Connection::prepareBindings`: `Y-m-d H:i:s`).
            let mysql = t.app()?.driver == Some(ir::Driver::MySql);
            let (x, xt) = if mysql && f.ty == FieldType::Date && *xt == Ty::Time {
                let text = AppE::Clock {
                    op: "format",
                    args: vec![x, E::Str("Y-m-d H:i:s".to_owned())],
                };
                (E::App(Box::new(text)), &Ty::Str)
            } else {
                (x, xt)
            };
            let given = match xt {
                Ty::Json => true,
                Ty::Int | Ty::Float | Ty::Bool | Ty::Str => field_ty(&f.ty).as_ref() != Some(xt),
                Ty::Opt(inner) => {
                    matches!(**inner, Ty::Int | Ty::Float | Ty::Bool | Ty::Str)
                        && field_ty(&f.ty).as_ref() != Some(&**inner)
                }
                _ => false,
            };
            if given && mysql && !f.json_text && !matches!(f.ty, FieldType::Json) {
                let x = if *xt == Ty::Json {
                    x
                } else {
                    E::ToJson(Box::new(x))
                };
                // No bits: a column of dates, which is compared with a date only.
                let bits = if time_column(f) { 0 } else { 64 };
                return Some(E::App(Box::new(AppE::Php {
                    op: "int_key",
                    args: vec![x, E::Int(bits), E::Str(op.to_owned())],
                })));
            }
            // A `date` column without a date cast: PHP binds the value as given and the column
            // holds the text as stored, which the time table has no rows for.
            if let Some(u) = f.uncast_time.as_ref().filter(|u| u.date) {
                t.app_gap(
                    line,
                    "query value of a date column without a date cast",
                    format!(
                        "`{}.{}`: PHP binds the value as given; the time table has no rows for a `{}` column",
                        m.table,
                        column_of(f),
                        u.sql_type
                    ),
                );
                return None;
            }
            let want = match &f.ty {
                FieldType::Timestamp | FieldType::DateTime => Ty::Time,
                FieldType::Enum(name) => {
                    t.app_gap(
                        line,
                        "query value of an enum column that isn't one of its cases",
                        format!("`{}`: {name}", f.name),
                    );
                    return None;
                }
                ft => field_ty(ft)?,
            };
            // Text, or an array value, compared with an integer column: PHP binds it as it is and
            // the database reads it (`crate::php::int_key`).
            let text = matches!(xt, Ty::Str | Ty::Json)
                || matches!(xt, Ty::Opt(inner) if **inner == Ty::Str);
            if want == Ty::Int && text && !f.sqlite_tiny {
                let bits = match f.ty {
                    FieldType::I16 => 16,
                    FieldType::I32 => 32,
                    _ => 64,
                };
                return Some(E::App(Box::new(AppE::Php {
                    op: "int_key",
                    args: vec![x, E::Int(bits), E::Str(op.to_owned())],
                })));
            }
            let (x, from_opt) = match xt {
                a if *a == want => (x, false),
                Ty::Opt(inner) if **inner == want => (x, true),
                // Text on SQLite's one-byte integer column: the integer it spells.
                Ty::Str if want == Ty::Int => (
                    E::App(Box::new(AppE::Php {
                        op: "text_int_key",
                        args: vec![x],
                    })),
                    false,
                ),
                // The same where the text may be null, `$request->input('key')`.
                Ty::Opt(inner) if **inner == Ty::Str && want == Ty::Int => (
                    E::App(Box::new(AppE::Php {
                        op: "where_opt_int_text",
                        args: vec![x],
                    })),
                    true,
                ),
                // An array value: bound as PHP binds it (`crate::php::where_opt_*`: null is
                // `whereNull()`, a bool 1 or 0, a number its text, an array 501).
                Ty::Json if matches!(want, Ty::Str | Ty::Int) => (
                    E::App(Box::new(AppE::Php {
                        op: if want == Ty::Str {
                            "where_opt_text"
                        } else {
                            "where_opt_int"
                        },
                        args: vec![x],
                    })),
                    true,
                ),
                // Text compared with a time column without a date cast: PHP binds it as given;
                // where the time table proves the bytes, the column's own text write binds them
                // (`crate::php::uncast_time_text`). A known cast's or an unknown status' text
                // stays a gap: no point in time is bound for text.
                Ty::Str
                    if want == Ty::Time
                        && f.uncast_time.as_ref().is_some_and(|u| u.unknown.is_none()) =>
                {
                    (t.uncast_text_op(line, m, f, x, false)?, false)
                }
                other => {
                    t.app_gap(
                        line,
                        "query value of another type than its column",
                        format!("`{}`: {other:?}", f.name),
                    );
                    return None;
                }
            };
            Some(E::App(Box::new(AppE::Column {
                value: Box::new(Self::tiny_parameter(x, f, from_opt)),
                col: ColTy {
                    ty: f.ty.clone(),
                    nullable: false,
                    from_opt,
                    encrypted: false,
                },
            })))
        };
        // `=` or `!=` of an enum column and one of its cases.
        let enum_case = |t: &Self, f: &ir::Field, v: &Expr| -> Option<E> {
            let parts = t.enum_case(m, f, v)?;
            Some(E::App(Box::new(AppE::Php {
                op: "enum_case",
                args: parts.into_iter().map(E::Str).collect(),
            })))
        };
        // `$request->input('key')` compared with an integer column: the database takes a number
        // as well as its text (`crate::php::int_key`).
        let number_or_text = |f: &ir::Field, x: &E| {
            matches!(x, E::Input(_)) && field_ty(&f.ty) == Some(Ty::Int) && !f.sqlite_tiny
        };
        let filter_value = |t: &mut Self, f: &ir::Field, v: &Expr, op: &str| -> Option<E> {
            let (x, xt) = t.expr(line, v)?;
            if (t.app()?.driver == Some(ir::Driver::MySql) || number_or_text(f, &x))
                && let Some(raw) = x.input_raw(true)
            {
                return to_column(t, f, raw, &Ty::Json, op);
            }
            to_column(t, f, x.for_column(), &xt, op)
        };
        // The value of `find()` or `whereKey()`: on MySQL the text of it where the model's key type
        // is `string`, as `Builder::whereKey()` casts it before it binds it.
        let key_value = |t: &mut Self, f: &ir::Field, x: E, xt: &Ty| -> Option<E> {
            if t.app()?.driver == Some(ir::Driver::MySql) {
                match t.key_as_text(line, m, f, &x, xt) {
                    Ok(Some(text)) => {
                        return Some(E::App(Box::new(AppE::Php {
                            op: "int_key",
                            args: vec![text, E::Int(64), E::Str("eq".to_owned())],
                        })));
                    }
                    Ok(None) => {}
                    Err(()) => return None,
                }
            }
            to_column(t, f, x.for_column(), xt, "eq")
        };
        // The request's own value as it was sent, where the key's text or a number is asked for.
        let key_given = |t: &mut Self, f: &ir::Field, v: &Expr| -> Option<(E, Ty)> {
            let (x, xt) = t.expr(line, v)?;
            let raw = match t.app()?.driver {
                Some(ir::Driver::MySql) => m.writes.text_key() == Some(true),
                _ => number_or_text(f, &x),
            };
            if raw && let Some(raw) = x.input_raw(true) {
                return Some((raw, Ty::Json));
            }
            Some((x, xt))
        };
        let guard = |q: &mut AppQuery, f: &ir::Field, v: E| -> E {
            match v {
                E::App(a) => match *a {
                    AppE::Column { value, col } if col.from_opt && !f.nullable => {
                        let binding = format!("cognate_key{}", q.guards.len());
                        let inner = field_ty(&f.ty).unwrap_or(Ty::Int);
                        q.guards.push((binding.clone(), *value, inner.clone()));
                        E::App(Box::new(AppE::Column {
                            value: Box::new(E::Var(binding, inner)),
                            col: ColTy {
                                from_opt: false,
                                ..col
                            },
                        }))
                    }
                    other => E::App(Box::new(other)),
                },
                other => other,
            }
        };
        if self.macro_before(line, meth) {
            return None;
        }
        // The model may have a scope of its own by that name, whose parameters are named.
        if !args.iter().all(php::Arg::plain) && self.local_scope(&m.class, meth).is_err() {
            self.app_gap(
                line,
                &format!("{meth}() with named or spread arguments"),
                String::new(),
            );
            return None;
        }
        match (meth, args.len()) {
            // `where(fn ($q) => $q->where(A)->orWhere(B)->orWhereNull(C))`: `(A OR B OR C)`.
            ("where", 1) if matches!(pos(0), Some(Expr::Closure(_))) => {
                let Some(Expr::Closure(f)) = pos(0) else {
                    return None;
                };
                // `None` inside: a clause that is always true (`whereNotNull` on a NOT NULL
                // column) makes the whole group true.
                if let Some(group) = self.where_group(line, m, f)? {
                    q.groups.push(group);
                }
            }
            ("where", 2) => {
                let f = field(self, pos(0)?)?;
                let v = match enum_case(self, &f, pos(1)?) {
                    Some(case) => case,
                    None => {
                        let v = filter_value(self, &f, pos(1)?, "eq")?;
                        guard(q, &f, v)
                    }
                };
                q.filters.push((f.name.clone(), "eq", v));
            }
            ("where", 3) => {
                let f = field(self, pos(0)?)?;
                if matches!(pos(1), Some(Expr::Str(o)) if o.eq_ignore_ascii_case("like")) {
                    // Laravel's grammars compare a text column with the pattern as it is.
                    let (v, vt) = self.expr(line, pos(2)?)?;
                    let v = v.for_column();
                    if f.ty != FieldType::Text || vt != Ty::Str || f.sqlite_tiny {
                        self.app_gap(
                            line,
                            "where() with `like` on other than text",
                            format!("`{}`: {vt:?}", f.name),
                        );
                        return None;
                    }
                    self.app()?.likes.set(true);
                    q.filters.push((f.name.clone(), "like", v));
                    return Some(());
                }
                let op = match pos(1) {
                    Some(Expr::Str(o)) => match o.as_str() {
                        "=" => "eq",
                        "!=" | "<>" => "ne",
                        "<" => "lt",
                        "<=" => "le",
                        ">" => "gt",
                        ">=" => "ge",
                        _ => {
                            self.app_gap(
                                line,
                                "where() with an unsupported operator",
                                format!("`{o}`"),
                            );
                            return None;
                        }
                    },
                    _ => {
                        self.app_gap(line, "where() with a computed operator", String::new());
                        return None;
                    }
                };
                let v = match enum_case(self, &f, pos(2)?) {
                    Some(case) if matches!(op, "eq" | "ne") => case,
                    _ => {
                        let v = filter_value(self, &f, pos(2)?, op)?;
                        guard(q, &f, v)
                    }
                };
                q.filters.push((f.name.clone(), op, v));
            }
            ("when", 2) => {
                let whens = self.when_link(line, m, pos(0)?, pos(1)?)?;
                q.whens.extend(whens);
            }
            ("whereKey", 1) => {
                let f = m.fields.iter().find(|f| f.name == "id" || f.key)?.clone();
                let (x, xt) = key_given(self, &f, pos(0)?)?;
                let v = match x.input_raw(true) {
                    Some(raw) if self.app()?.driver == Some(ir::Driver::MySql) => {
                        key_value(self, &f, raw, &Ty::Json)?
                    }
                    _ => key_value(self, &f, x, &xt)?,
                };
                let v = guard(q, &f, v);
                q.filters.push((f.name.clone(), "eq", v));
            }
            ("whereNull" | "whereNotNull", 1) => {
                let f = field(self, pos(0)?)?;
                if !f.nullable {
                    self.app_gap(
                        line,
                        "whereNull() on a NOT NULL column",
                        format!("`{}`", f.name),
                    );
                    return None;
                }
                q.filters.push((
                    f.name.clone(),
                    if meth == "whereNull" {
                        "is_null"
                    } else {
                        "is_not_null"
                    },
                    E::Null,
                ));
            }
            ("whereIn" | "whereNotIn", 2) => {
                let f = field(self, pos(0)?)?;
                let (v, vt) = self.expr(line, pos(1)?)?;
                let kind = match f.ty {
                    FieldType::Json => "",
                    _ if self.app()?.driver == Some(ir::Driver::MySql) && time_column(&f) => "",
                    // On MySQL each value goes to the server as PHP binds it, on any column.
                    _ if self.app()?.driver == Some(ir::Driver::MySql) && !f.json_text => "i64",
                    FieldType::Text => "text",
                    FieldType::I64 => "i64",
                    FieldType::I32 => "i32",
                    FieldType::I16 => "i16",
                    _ => "",
                };
                if vt != Ty::Json || kind.is_empty() {
                    self.app_gap(
                        line,
                        "whereIn() of something other than a list of text or integers",
                        String::new(),
                    );
                    return None;
                }
                let op = match (meth, kind) {
                    ("whereIn", "text") => "is_in_text",
                    (_, "text") => "is_not_in_text",
                    ("whereIn", "i64") => "is_in_i64",
                    (_, "i64") => "is_not_in_i64",
                    ("whereIn", "i32") => "is_in_i32",
                    (_, "i32") => "is_not_in_i32",
                    ("whereIn", _) => "is_in_i16",
                    _ => "is_not_in_i16",
                };
                q.filters.push((f.name.clone(), op, v));
            }
            ("orderBy", 1) => q.order.push((field(self, pos(0)?)?.name, false)),
            ("orderBy", 2) => {
                let Some(desc) = pos(1).and_then(descending) else {
                    self.app_gap(line, ORDER_DIRECTION, String::new());
                    return None;
                };
                q.order.push((field(self, pos(0)?)?.name, desc));
            }
            ("orderByDesc", 1) => q.order.push((field(self, pos(0)?)?.name, true)),
            ("latest" | "oldest", 0) => q.order.push((
                field(self, &Expr::Str("created_at".into()))?.name,
                meth == "latest",
            )),
            // `latest('id')`: that column, newest first.
            ("latest" | "oldest", 1) => {
                q.order.push((field(self, pos(0)?)?.name, meth == "latest"))
            }
            ("limit" | "take", 1) => match pos(0) {
                Some(Expr::Int(n)) => q.limit = Some(*n),
                _ => {
                    self.app_gap(line, "limit() with a computed count", String::new());
                    return None;
                }
            },
            // Laravel's grammar writes `lock(true)` as `for update`, `lock(false)` as `for share`
            // (MySQL: `lock in share mode`) and a string as it is; SQLite's writes nothing, as
            // laravel-rust's builder doesn't.
            ("lockForUpdate", 0) | ("lock", 0) => q.lock = Some(".lock_for_update()"),
            ("sharedLock", 0) => q.lock = Some(".shared_lock()"),
            ("lock", 1) => match pos(0) {
                Some(Expr::Bool(true)) => q.lock = Some(".lock_for_update()"),
                Some(Expr::Bool(false)) => q.lock = Some(".shared_lock()"),
                Some(Expr::Str(sql)) => match super::upsert::lock_clause(sql) {
                    Some(l) => q.lock = Some(l),
                    None => {
                        self.gap(
                            line,
                            GapClass::NoEquivalent,
                            "row lock the generator cannot express",
                            format!(
                                "The generator cannot map `lock('{sql}')`. It recognizes `for update` or `for share`, optionally followed by `nowait` or `skip locked`."
                            ),
                        );
                        return None;
                    }
                },
                _ => {
                    self.app_gap(line, "lock() with a computed clause", String::new());
                    return None;
                }
            },
            ("withCount", _) => {
                let counted = self.counted(line, m, args)?;
                q.counts.extend(counted);
            }
            // Eager loading: relation reads query where they stand in the generated code, so a
            // load ahead changes nothing PHP shows, nested (`items.product`) or not, as long as
            // every segment is a relation of the model before it. A constrained load (a closure)
            // changes what the relation returns: a gap.
            ("with", _) => {
                let paths = args.iter().flat_map(|a| match &a.value {
                    Expr::Array(items) if items.iter().all(|i| i.key.is_none() && !i.spread) => {
                        items.iter().map(|i| &i.value).collect()
                    }
                    value => vec![value],
                });
                for path in paths {
                    match path {
                        Expr::Str(r) if self.relation_path(&m.name, r) => {
                            q.with.push(r.clone());
                            if let Some(steps) = self.relation_steps(&m.name, r) {
                                q.with_rust.push(steps);
                            }
                        }
                        _ => {
                            // A segment whose relation points at a model PHP keeps: why.
                            let kept = match path {
                                Expr::Str(r) => self.ctx.app.and_then(|app| {
                                    let mut cur = m.name.clone();
                                    for seg in r.split('.') {
                                        match app
                                            .model(&cur)?
                                            .relations
                                            .iter()
                                            .find(|x| x.php_name == seg)
                                        {
                                            Some(rel) => cur = rel.target.clone(),
                                            None => return app.kept_relation(&cur, seg),
                                        }
                                    }
                                    None
                                }),
                                _ => None,
                            };
                            match kept {
                                Some(why) => self.app_gap(
                                    line,
                                    "with() of a relation to a model PHP keeps",
                                    why,
                                ),
                                None => self.app_gap(
                                    line,
                                    "with() of a nested, constrained or unknown relation",
                                    String::new(),
                                ),
                            }
                            return None;
                        }
                    }
                }
            }
            ("get", 0) if last => {
                q.end = QEnd::Get;
                *ty = Ty::Models(m.name.clone());
                *ended = true;
            }
            // `cursor()` / `lazy()` (v0.11): the same models in the same order as `get()`. PHP
            // reads them as the loop goes; the generated code reads them before it, which differs
            // only when the loop's own writes change which rows the query matches.
            ("cursor" | "lazy", 0) if last => {
                q.end = QEnd::Get;
                *ty = Ty::Models(m.name.clone());
                *ended = true;
            }
            ("get", 1) if last => {
                let Some(Expr::Array(items)) = pos(0) else {
                    self.app_gap(line, "get() with computed columns", String::new());
                    return None;
                };
                let mut cols = Vec::new();
                let mut alone = self.app()?.driver == Some(ir::Driver::MySql);
                for item in items {
                    let f = field(self, &item.value)?;
                    alone &= !f.json_text
                        && matches!(
                            f.ty,
                            FieldType::I16
                                | FieldType::I32
                                | FieldType::I64
                                | FieldType::F32
                                | FieldType::F64
                                | FieldType::Bool
                                | FieldType::Text
                                | FieldType::Decimal
                                | FieldType::Date
                                | FieldType::Timestamp
                                | FieldType::DateTime
                        );
                    // The models' JSON leaves a hidden column out (`$hidden`), or shows its
                    // cast's value (a security cast), not the column as it's stored.
                    if f.hidden {
                        self.app_gap(
                            line,
                            "get() of a hidden model column",
                            format!("`{}::{}`", m.name, column_of(&f)),
                        );
                        return None;
                    }
                    // Each row's JSON shows the column's text as stored.
                    if f.uncast_time.is_some() {
                        self.uncast_time_gap(line, "get() of the columns", m, &f);
                        return None;
                    }
                    if f.version_read.is_some() || f.real4 {
                        self.version_read_gap(line, "get() of the columns", m, &f);
                        return None;
                    }
                    self.sqlite_date_projection(m, &f);
                    let column = column_of(&f).to_owned();
                    let dated = self.dated(&f);
                    cols.push((f.name, column, dated));
                }
                // A row of laravel-rust's is a tuple of at most 16 columns.
                alone &= (1..=16).contains(&cols.len());
                q.end = QEnd::GetFields(cols, alone);
                *ty = Ty::Json;
                *ended = true;
            }
            ("first", 0) if last => {
                q.end = QEnd::First;
                *ty = Ty::OptModel(m.name.clone());
                *ended = true;
            }
            ("firstOrFail", 0) if last => {
                q.end = QEnd::FirstOrFail;
                *ty = Ty::Model(m.name.clone());
                *ended = true;
            }
            ("count", 0) if last => {
                // `select count(*) .. limit 5` has one row: the limit doesn't change the count.
                match q.limit {
                    Some(n) if n <= 0 => {
                        self.app_gap(
                            line,
                            "count() of a query without rows",
                            format!("limit {n}"),
                        );
                        return None;
                    }
                    _ => q.limit = None,
                }
                // `Query\Builder::setAggregate()` drops the order (PostgreSQL would refuse it).
                q.order.clear();
                q.end = QEnd::Count;
                *ty = Ty::Int;
                *ended = true;
            }
            ("exists", 0) if last => {
                q.end = QEnd::Exists;
                *ty = Ty::Bool;
                *ended = true;
            }
            ("find" | "findOrFail", 1) if last => {
                let f = m.fields.iter().find(|f| f.name == "id" || f.key)?.clone();
                let v = if meth == "findOrFail" {
                    // `ModelNotFoundException` prints the key as the app gave it: bound once
                    // (`FIND_KEY`), the query takes it in its column's form.
                    let (x, xt) = key_given(self, &f, pos(0)?)?;
                    let v = key_value(self, &f, E::Var(FIND_KEY.to_owned(), xt.clone()), &xt)?;
                    // Text of a number finds its row, and the message prints the same.
                    q.find_key = Some((x.for_column(), xt));
                    v
                } else {
                    let (x, xt) = key_given(self, &f, pos(0)?)?;
                    match x.input_raw(true) {
                        Some(raw) if self.app()?.driver == Some(ir::Driver::MySql) => {
                            key_value(self, &f, raw, &Ty::Json)?
                        }
                        _ => key_value(self, &f, x, &xt)?,
                    }
                };
                let v = guard(q, &f, v);
                q.end = QEnd::Find(v, meth == "findOrFail");
                *ty = if meth == "find" {
                    Ty::OptModel(m.name.clone())
                } else {
                    Ty::Model(m.name.clone())
                };
                *ended = true;
            }
            ("pluck", 1) => {
                let f = field(self, pos(0)?)?;
                let column = column_of(&f).to_owned();
                // The values are the column's text as stored.
                if f.uncast_time.is_some() {
                    self.uncast_time_gap(line, "pluck()", m, &f);
                    return None;
                }
                if f.version_read.is_some() || f.real4 {
                    self.version_read_gap(line, "pluck()", m, &f);
                    return None;
                }
                // Eloquent's pluck() casts each value: decrypted, or the hash's text.
                match self.secure_cast_of(m, &column) {
                    Some((crate::models::SecureCast::NotModelled, label)) => {
                        self.secure_gap(line, "pluck()", m, &column, &label);
                        return None;
                    }
                    Some((crate::models::SecureCast::Encrypted, _)) => {
                        q.end = QEnd::PluckCast(f.name.clone(), "decrypt")
                    }
                    Some((crate::models::SecureCast::Hashed, _)) => {
                        q.end = QEnd::PluckCast(f.name.clone(), "hash")
                    }
                    // A `$hidden` column's values: not translated until a PHP table proves them.
                    None if f.hidden => {
                        self.app_gap(
                            line,
                            "pluck() of a hidden model column",
                            format!("`{}::{column}`", m.name),
                        );
                        return None;
                    }
                    None if self.dated(&f) => q.end = QEnd::PluckCast(f.name.clone(), "date"),
                    None => q.end = QEnd::Pluck(f.name.clone()),
                }
                self.sqlite_date_projection(m, &f);
                *ty = Ty::Json;
                *ended = true;
            }
            // `->delete()` / `->update([...])` on a query (v0.11): Eloquent's `Builder::delete()`
            // and `update()` write every row the query matches in one statement, with no model
            // events and no casts (Laravel 13 `Eloquent\Builder::update`, `toBase()->update()`).
            ("delete", 0) if last => {
                self.mass_write_ok(line, q, "delete")?;
                // `SoftDeletingScope`'s `onDelete`: an update.
                q.end = if m.soft {
                    let now = Expr::Call("now".to_owned(), Vec::new());
                    QEnd::Update(self.mass_update_values(line, m, &super::soft::deleted(now))?)
                } else {
                    QEnd::Delete
                };
                *ty = Ty::Int;
                *ended = true;
            }
            ("forceDelete", 0) if last && m.soft => {
                self.mass_write_ok(line, q, "forceDelete")?;
                q.end = QEnd::Delete;
                *ty = Ty::Int;
                *ended = true;
            }
            ("restore", 0) if last && m.soft => {
                self.mass_write_ok(line, q, "restore")?;
                let sets = self.mass_update_values(line, m, &super::soft::deleted(Expr::Null))?;
                q.end = QEnd::Update(sets);
                *ty = Ty::Int;
                *ended = true;
            }
            ("update", 1) if last => {
                self.mass_write_ok(line, q, "update")?;
                let mut sets = self.mass_update_values(line, m, pos(0)?)?;
                if self.app()?.driver == Some(ir::Driver::MySql) {
                    // The server refuses a number its column can't hold, once a row matches.
                    for (_, v) in &mut sets {
                        if let E::App(a) = v
                            && let AppE::Column { col, .. } = &mut **a
                            && matches!(col.ty, FieldType::I16 | FieldType::I32)
                        {
                            col.ty = FieldType::I64;
                        }
                    }
                }
                q.end = QEnd::Update(sets);
                *ty = Ty::Int;
                *ended = true;
            }
            ("create", 1 | 2) if last => {
                self.observed_create(line, &m.class, false)?;
                if self.write_rules_gap(line, m, Write::Insert) {
                    return None;
                }
                let (items, sent, mut moved) = self.write_items(line, m, "create()", pos(0))?;
                let items = &self.fill_items(line, m, "create()", &items)?;
                // The attributes the body sets on the new model, one by one.
                let mut items = items.clone();
                if let Some(Expr::Array(set)) = pos(1) {
                    for i in set {
                        let key = i.key.as_ref().and_then(Expr::as_str).unwrap_or_default();
                        if let Some((_, there)) = sent.iter().find(|(k, _)| k == key) {
                            let before = items.iter().filter_map(|x| x.key.as_ref()?.as_str());
                            moved.push((
                                key.to_owned(),
                                before.map(str::to_owned).collect(),
                                there.clone(),
                            ));
                        }
                        match items.iter_mut().find(|x| x.key == i.key) {
                            Some(x) => *x = i.clone(),
                            None => items.push(i.clone()),
                        }
                    }
                }
                let sent: super::mass::Sent = sent
                    .into_iter()
                    .filter(|(k, _)| {
                        !matches!(pos(1), Some(Expr::Array(set)) if set.iter().any(|i| i.key.as_ref().and_then(Expr::as_str) == Some(k)))
                    })
                    .collect();
                let items = &items;
                let sent_fields = Self::sent_fields(m, &sent, items);
                let mut fields = Vec::new();
                // A relation's create sets the foreign key.
                for (f, op, v) in &q.filters {
                    if *op == "eq_raw" {
                        fields.push((f.clone(), v.clone()));
                    }
                }
                if q.filters
                    .iter()
                    .any(|(f, op, _)| *op != "eq_raw" && !(m.soft && f == super::soft::DELETED_AT))
                {
                    self.app_gap(line, "create() on a filtered query", String::new());
                    return None;
                }
                let wants_raw =
                    self.observe_into.is_some() && self.observers_read_attributes(&m.class);
                let mut raw: Result<Vec<(String, String, &'static str)>, String> = Ok(Vec::new());
                // A create among the values keeps its own.
                let outer = std::mem::take(&mut self.given);
                let outer_raw = std::mem::replace(&mut self.raw_given, wants_raw.then(Vec::new));
                for item in items {
                    let Some(Expr::Str(k)) = &item.key else {
                        self.app_gap(line, "create() with a computed key", String::new());
                        return None;
                    };
                    if wants_raw && let Ok(r) = &mut raw {
                        match self.raw_kind(line, m, k, &item.value) {
                            Ok(e) => r.push(e),
                            Err(why) => raw = Err(why),
                        }
                    }
                    let writing = self.writing.replace(super::tx::WriteKind::Create);
                    let written = self.column_value(line, m, k, &item.value);
                    self.writing = writing;
                    let (f, v) = written?;
                    // The relation's foreign key is set after the array's.
                    if fields.iter().any(|(x, _)| *x == f) && self.computes_nothing(&item.value) {
                        continue;
                    }
                    fields.push((f, v));
                }
                let fk: Vec<String> = q
                    .filters
                    .iter()
                    .filter(|(_, op, _)| *op == "eq_raw")
                    .map(|(f, _, _)| f.clone())
                    .collect();
                let mut held =
                    self.held_after_create(line, m, &items.iter().collect::<Vec<_>>(), &fk, false);
                let keys: Vec<String> = fk.iter().map(|f| column_of_name(m, f)).collect();
                held.given = std::mem::replace(&mut self.given, outer);
                held.given.retain(|(c, _)| !keys.contains(c));
                if let Ok(r) = &mut raw {
                    self.bind_given(r, &keys);
                }
                self.raw_given = outer_raw;
                held.sent = sent
                    .into_iter()
                    .filter(|(k, _)| {
                        held.columns.contains(k) && !fk.iter().any(|f| column_of_name(m, f) == *k)
                    })
                    .collect();
                held.moved = moved
                    .into_iter()
                    .filter(|(k, _, _)| {
                        held.columns.contains(k) && !fk.iter().any(|f| column_of_name(m, f) == *k)
                    })
                    .collect();
                if wants_raw && let Ok(r) = &mut raw {
                    // The foreign key a relation's create sets after the fill, then
                    // `performInsert`'s `updated_at`, `created_at` and the new key.
                    for (f, op, _) in &q.filters {
                        if *op == "eq_raw" && !r.iter().any(|(_, x, _)| x == f) {
                            let kind = match m.fields.iter().find(|x| x.name == *f).map(|x| &x.ty) {
                                Some(FieldType::I64 | FieldType::I32 | FieldType::I16) => "int",
                                Some(FieldType::Text | FieldType::Uuid) => "text",
                                _ => "",
                            };
                            if kind.is_empty() {
                                raw = Err(format!("the foreign key `{f}`'s type"));
                                break;
                            }
                            r.push((column_of_name(m, f), f.clone(), kind));
                        }
                    }
                }
                // A stamp without a date cast holds what Eloquent set, not its text.
                if wants_raw
                    && let Some(ts) = ["updated_at", "created_at"].into_iter().find(|ts| {
                        m.stamps(ts)
                            && m.fields
                                .iter()
                                .any(|f| f.name == *ts && f.uncast_time.is_some())
                            && raw
                                .as_ref()
                                .is_ok_and(|r| !r.iter().any(|(_, x, _)| x == ts))
                    })
                {
                    raw = Err(format!("`{ts}`, a time column without a date cast"));
                }
                if wants_raw && let Ok(r) = &mut raw {
                    for ts in ["updated_at", "created_at"] {
                        if m.stamps(ts) && !r.iter().any(|(_, x, _)| x == ts) {
                            r.push((ts.to_owned(), ts.to_owned(), "opt_time"));
                        }
                    }
                    if let Some(key) = m.fields.iter().find(|f| f.name == "id")
                        && matches!(key.ty, FieldType::I64 | FieldType::I32)
                        && !r.iter().any(|(_, x, _)| x == "id")
                    {
                        r.push(("id".to_owned(), "id".to_owned(), "int"));
                    }
                }
                if wants_raw && !sent_fields.is_empty() {
                    raw = Err("a key the request may leave out".to_owned());
                }
                if wants_raw {
                    self.created_raw = Some(raw);
                }
                for ts in ["created_at", "updated_at"] {
                    if m.stamps(ts) && !fields.iter().any(|(f, _)| f == ts) {
                        fields.push((ts.to_owned(), self.now_for(m, ts)));
                    }
                }
                if fields.is_empty() {
                    self.app_gap(line, "create() that sets no column", String::new());
                    return None;
                }
                // The insert names no connection. A central model's is a gap of its own.
                if let Some(on) = &q.connection
                    && !self.pinned(&m.name)
                {
                    self.app_gap(
                        line,
                        "create() on a named connection",
                        format!("`{}` on `{on}`", m.name),
                    );
                    return None;
                }
                *create = Some(E::App(Box::new(AppE::Create {
                    model: m.name.clone(),
                    fields,
                    held: Some(held),
                    sent: sent_fields,
                })));
                *ty = Ty::Model(m.name.clone());
                *ended = true;
            }
            ("firstOrCreate" | "updateOrCreate", 1 | 2) if last => {
                *create = Some(self.upsert(line, m, q, meth == "updateOrCreate", args)?);
                *ty = Ty::Model(m.name.clone());
                *ended = true;
            }
            ("firstOrNew", _) => {
                self.app_gap(
                    line,
                    "firstOrNew() outside `$var = ..->firstOrNew(..)`",
                    "the new model's attributes are tracked on the variable it is bound to"
                        .to_owned(),
                );
                return None;
            }
            (scope, _) => {
                // A local scope: its calls on the query, here.
                let inner = self.scope_links(line, m, scope, args)?;
                let saved_class = self.self_class.replace(m.class.clone());
                let mut ok = true;
                for (im, ia) in &inner {
                    let mut e2 = false;
                    let mut c2 = None;
                    let mut t2 = ty.clone();
                    if self
                        .query_link(line, m, q, im, ia, false, &mut e2, &mut c2, &mut t2)
                        .is_none()
                    {
                        ok = false;
                        break;
                    }
                    if e2 {
                        self.app_gap(
                            line,
                            "local scope that runs its query",
                            format!("`{scope}`"),
                        );
                        ok = false;
                        break;
                    }
                }
                self.self_class = saved_class;
                if !ok {
                    return None;
                }
            }
        }
        Some(())
    }
}

/// The line of the statement being translated, for gaps raised outside one.
fn m_line(t: &T<'_, '_>) -> u32 {
    let _ = t;
    0
}

/// A place in a PHP file: (line, what is there).
type Place = Option<(usize, String)>;

/// The gap of a JSON of a model with an attribute PHP appends to it (`$appends`).
const JSON_APPENDED: &str = "JSON of a model with an appended attribute";

/// The gap of a JSON of a model whose relations keep the names of their methods.
const JSON_OWN_NAMES: &str = "JSON of a model that keeps the names of its relations";

/// The gap of a JSON of a model with a column PHP fetches by PHP version
/// ([`ir::Field::version_read`]).
const VERSION_READ_JSON: &str = "JSON of a model with a float column PHP fetches by PHP version";

/// The gap of a view's read of such a column.
const VERSION_READ_VIEW: &str = "view read of a float column PHP fetches by PHP version";

const SQLITE_NUMERIC_JSON: &str = "JSON of a model with a SQLite numeric column";

/// The gap of a JSON of a model with a PostgreSQL `real` column (`ir::Field::real4`).
const REAL4_JSON: &str = "JSON of a model with a PostgreSQL real column";

/// The gap of a view's read of such a column.
const REAL4_VIEW: &str = "view read of a PostgreSQL real column";
/// The gap of a JSON of a model whose own source declares a serialization method.
const JSON_OWN_SERIALIZER: &str = "JSON of a model its own code serializes";
/// The gap of a JSON of a model whose own source changes what its JSON shows.
const JSON_CHANGED: &str = "JSON of a model whose own code changes what it shows";

/// Eloquent's methods that build a model's JSON: a model that declares one serializes itself.
const JSON_SERIALIZERS: &[&str] = &[
    "serializeDate",
    "toArray",
    "toJson",
    "jsonSerialize",
    "attributesToArray",
    "relationsToArray",
    "getArrayableAttributes",
    "getArrayableAppends",
    "getArrayableRelations",
    "getArrayableItems",
    "getHidden",
    "getVisible",
];

/// The first places in PHP source `text` that may change what a model's JSON shows at run
/// time, as (line, what): `.0` on any model, `.1` on the object itself only (`$this->..`,
/// `static::..`, which a model's own class, a parent or a trait calls on its own instances).
/// That is a call of Eloquent's `makeVisible()`, `makeHidden()`, `setVisible()`, `setHidden()`,
/// `mergeVisible()`, `mergeHidden()`, `append()`, `setAppends()`, `mergeAppends()` (their `..If`
/// forms too, and a callable naming one), or a call whose method the source doesn't name
/// (`->$name()`, `->{..}`, `$class::$name()`, `call_user_func()`), the last kind only with
/// `unnamed`. The text is read as it is, comments and strings included: a mention counts, which
/// only ever makes a JSON fail closed.
fn visibility_calls(text: &str, unnamed: bool) -> (Place, Place) {
    use std::sync::LazyLock;
    const NAMES: &str = "makeVisible|makeVisibleIf|makeHidden|makeHiddenIf|setVisible|setHidden|mergeVisible|mergeHidden|append|setAppends|mergeAppends";
    // Compiled once: every JSON of a model asks for the sources of its classes.
    static CALLS: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(&format!(r"(?i)(?:->|::)\s*({NAMES})\s*\(")).expect("a valid pattern")
    });
    static CALLABLES: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(&format!(r#"(?i)['"](?:{NAMES})['"]"#)).expect("a valid pattern")
    });
    static UNNAMED: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"->\s*\$\w+\s*\(|->\s*\{|::\s*\$\w+\s*\(|(?i)\bcall_user_func(?:_array)?\s*\(",
        )
        .expect("a valid pattern")
    });
    let line = |at: usize| text[..at].matches('\n').count() + 1;
    let earlier = |p: &mut Place, at: usize, what: String| {
        if p.as_ref().is_none_or(|(l, _)| line(at) < *l) {
            *p = Some((line(at), what));
        }
    };
    // `$this`, `static` or `self` right before the call, a whole word.
    let on_itself = |before: &str| {
        ["$this", "static", "self"].iter().any(|w| {
            let Some(cut) = before.len().checked_sub(w.len()) else {
                return false;
            };
            before.get(cut..).is_some_and(|t| t.eq_ignore_ascii_case(w))
                && !before[..cut]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_alphanumeric() || "_$>:\\".contains(c))
        })
    };
    let (mut any, mut own): (Place, Place) = (None, None);
    for c in CALLS.captures_iter(text) {
        let (Some(all), Some(name)) = (c.get(0), c.get(1)) else {
            continue;
        };
        let what = format!("a call of `{}()` may change what it shows", name.as_str());
        if on_itself(text[..all.start()].trim_end()) {
            earlier(&mut own, all.start(), what);
        } else {
            earlier(&mut any, all.start(), what);
        }
    }
    let others = [
        (&CALLABLES, "a callable naming"),
        (&UNNAMED, "a call whose method the source doesn't name,"),
    ];
    for (re, kind) in others.into_iter().take(if unnamed { 2 } else { 1 }) {
        if let Some(m) = re.find(text) {
            let what = format!("{kind} `{}`, may change what it shows", m.as_str().trim());
            earlier(&mut any, m.start(), what);
        }
    }
    (any, own)
}

/// Whether Eloquent's `setAttribute()` keeps what `cast` makes of a value it is set to rather
/// than the value (Laravel 13 `HasAttributes::setAttribute`): a date cast (`isDateAttribute`), a
/// JSON cast (`isJsonCastable`), `encrypted` and `encrypted:*`, `hashed`, an enum or a class
/// cast. `int`, `float`, `decimal:N`, `string`, `bool`, `timestamp` and a date cast with its own
/// format change a value only when it is read.
pub(super) fn sets_through_cast(cast: &str) -> bool {
    let c = cast.to_ascii_lowercase();
    let read_only = matches!(
        c.as_str(),
        "int"
            | "integer"
            | "real"
            | "float"
            | "double"
            | "string"
            | "bool"
            | "boolean"
            | "timestamp"
    ) || c.starts_with("decimal:")
        || [
            "date:",
            "datetime:",
            "immutable_date:",
            "immutable_datetime:",
        ]
        .iter()
        .any(|p| c.starts_with(p));
    !read_only
}

#[cfg(test)]
mod aggregate_tests {
    use super::*;

    #[test]
    fn only_scalar_aggregates_can_use_a_query_only_model() {
        let call = |method: &str| Expr::StaticCall {
            class: "Tide".into(),
            method: method.into(),
            args: Vec::new(),
        };
        let then = |object: Expr, method: &str, args: Vec<php::Arg>| Expr::MethodCall {
            object: Box::new(object),
            method: method.into(),
            args,
            nullsafe: false,
        };
        let arg = |value| php::Arg {
            name: None,
            value,
            spread: false,
        };
        let filter = |column: &str| {
            then(
                call("query"),
                "where",
                vec![arg(Expr::Str(column.into())), arg(Expr::Float(1.5))],
            )
        };
        let allowed = |e: Expr| scalar_aggregate(&e, |column| column == "weight");
        for terminal in ["count", "exists"] {
            assert!(allowed(call(terminal)));
            assert!(allowed(then(filter("weight"), terminal, vec![])));
            assert!(!allowed(then(filter("depth"), terminal, vec![])));
            let compare = |op: &str, value| {
                let args = vec![
                    arg(Expr::Str("weight".into())),
                    arg(Expr::Str(op.into())),
                    arg(value),
                ];
                let query = then(call("query"), "where", args);
                allowed(then(query, terminal, vec![]))
            };
            let optional = || Expr::Var("skip".into());
            assert!(compare("=", optional()));
            assert!(compare(">", Expr::Float(1.5)));
            for op in ["!=", "<>", "<", ">", "<=", ">="] {
                assert!(!compare(op, optional()), "{op} may receive null");
            }
            assert!(!allowed(then(call("get"), terminal, vec![])));
            assert!(!allowed(then(
                call("query"),
                terminal,
                vec![arg(Expr::Int(1))]
            )));
            assert!(!allowed(then(Expr::Var("tide".into()), terminal, vec![])));
        }
        for method in ["get", "first", "find", "create", "pluck", "delete"] {
            assert!(!allowed(then(filter("weight"), method, vec![])));
        }
    }
}
