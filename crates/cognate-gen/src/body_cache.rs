//! `Cache::` calls on the PHP app's own store (generators v0.12, design D): when the generator
//! proves the store is the PHP app's `database` store ([`crate::cache_store`]), the translated
//! call reads and writes the PHP app's `cache` table through `src/php_cache.rs`, so the Rust app
//! returns what PHP's store holds, stale or fresh, and PHP sees what the Rust app stores.
//!
//! - `return Cache::rememberForever($key, fn)` (`sear`; `remember($key, $ttl, fn)` with an
//!   integer or `null` time to live) in one of the app's functions: the closure runs only on a
//!   miss, its value is stored. The value must be plain (`null`, booleans, numbers, text, arrays
//!   of those): [`T::cache_plain`] proves it from the closure's PHP; an object (a model, a
//!   collection, a date, an enum case) would be `serialize()`d with its class, which the Rust app
//!   can't write or read, so it stays a gap.
//! - `Cache::forget($key)` as a statement: the key's row (and its `flexible()` marker) deleted.
//!
//! Outside D (a default store that isn't `database`) the v0.11 rule (A) stays (`body_console.rs`).
//! A listener of Laravel's cache events, or stancl/tenancy, makes every call a gap: the Rust app
//! fires no events, and a tenant's cache bootstrapper changes the store.

use std::collections::BTreeMap;

use super::console::ConsoleE;
use super::{AppS, E, Mode, S, T, Ty};
use crate::ir::{FieldType, RelationKind};
use crate::php::{self, BinOp, Expr, Stmt, UnOp};
use crate::report::GapClass;

const CACHE: &str = "Illuminate\\Support\\Facades\\Cache";

/// What a PHP value is, as far as `serialize()` cares.
#[derive(Debug, Clone, PartialEq)]
enum K {
    /// `null`, a boolean, a number, text, or an array of those.
    Plain,
    /// One of the app's models (PHP class).
    Model(String),
    /// A query or relation on a model (PHP class).
    Query(String),
    /// An `Illuminate\Support\Collection` of items.
    Coll(Box<K>),
    /// A backed enum case.
    Case,
    /// Anything else: why it isn't plain.
    Other(String),
}

type Env = BTreeMap<String, K>;

/// Casts whose value is plain (`HasAttributes::castAttribute`); any other cast (a date, a
/// collection, an object, an enum, a custom caster) gives an object.
fn plain_cast(cast: &str) -> bool {
    matches!(
        cast,
        "int"
            | "integer"
            | "real"
            | "float"
            | "double"
            | "string"
            | "bool"
            | "boolean"
            | "array"
            | "json"
            | "json:unicode"
            | "encrypted"
            | "encrypted:array"
            | "encrypted:json"
            | "hashed"
    ) || cast.starts_with("decimal:")
}

/// PHP functions whose result is a scalar whatever their arguments are.
const SCALAR_FNS: &[&str] = &[
    "count",
    "strlen",
    "mb_strlen",
    "trim",
    "ltrim",
    "rtrim",
    "strtolower",
    "strtoupper",
    "mb_strtolower",
    "mb_strtoupper",
    "ucfirst",
    "lcfirst",
    "ucwords",
    "sprintf",
    "number_format",
    "round",
    "floor",
    "ceil",
    "abs",
    "intval",
    "floatval",
    "boolval",
    "strval",
    "implode",
    "join",
    "str_replace",
    "substr",
    "mb_substr",
    "str_pad",
    "str_repeat",
    "md5",
    "sha1",
    "hash",
    "json_encode",
    "in_array",
    "array_key_exists",
    "is_null",
    "is_array",
    "is_string",
    "is_int",
    "is_numeric",
    "str_contains",
    "str_starts_with",
    "str_ends_with",
    "e",
    "__",
    "trans",
    "trans_choice",
    "intdiv",
    "max",
    "min",
    "array_sum",
    "strcmp",
    "nl2br",
    "htmlspecialchars",
];

/// PHP functions whose result is an array of their arguments' values.
const ARRAY_FNS: &[&str] = &[
    "array_values",
    "array_keys",
    "array_merge",
    "array_slice",
    "array_unique",
    "array_reverse",
    "array_combine",
    "array_fill_keys",
    "array_flip",
    "array_filter",
    "array_pad",
    "range",
    "explode",
    "str_split",
    "array_column",
];

impl T<'_, '_> {
    /// `$model->field->value` on a column cast to a string-backed enum (`FieldType::Enum`, the
    /// generated Rust enum serializes to its case's value): the case's value, as text. A nullable
    /// column is left to the other rules (`->value` on `null` is PHP's error).
    pub(super) fn enum_value_expr(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::Prop {
            object,
            name,
            nullsafe: false,
        } = e
        else {
            return None;
        };
        if name != "value" {
            return None;
        }
        let Expr::Prop {
            object: model,
            name: column,
            nullsafe: false,
        } = &**object
        else {
            return None;
        };
        let app = self.ctx.app?;
        let mark = self.gaps.len();
        let Some((m, Ty::Model(s))) = self.expr(line, model) else {
            self.gaps.truncate(mark);
            return None;
        };
        let field = app
            .models
            .get(&s)?
            .fields
            .iter()
            .find(|f| f.column.as_deref().unwrap_or(&f.name) == column)?;
        if !matches!(field.ty, FieldType::Enum(_)) || field.nullable {
            return None;
        }
        self.held_field(&m, column);
        Some(Some((
            E::Console(Box::new(ConsoleE::EnumValue {
                model: m,
                field: field.name.clone(),
                nullable: false,
            })),
            Ty::Str,
        )))
    }

    /// `$model->column` of a column cast to a string-backed enum, where only its JSON is wanted:
    /// `json_encode()` writes a case as its value. An enum with an interface may write itself
    /// another way (`JsonSerializable`), so it isn't read here.
    pub(super) fn enum_as_json(&self, model: E, name: &str, column: &str) -> Option<(E, Ty)> {
        let app = self.ctx.app?;
        let field = app
            .models
            .get(name)?
            .fields
            .iter()
            .find(|f| f.column.as_deref().unwrap_or(&f.name) == column)?;
        if !matches!(field.ty, FieldType::Enum(_)) {
            return None;
        }
        let cast = field.cast.as_deref()?.trim_start_matches('\\');
        let (_, file) = app.facts.class(cast)?;
        if !file.class(cast)?.enum_implements.is_empty() {
            return None;
        }
        let value = E::Console(Box::new(ConsoleE::EnumValue {
            model,
            field: field.name.clone(),
            nullable: field.nullable,
        }));
        Some(if field.nullable {
            (value, Ty::Opt(Box::new(Ty::Str)))
        } else {
            (value, Ty::Str)
        })
    }

    /// `Cache::` statements on the PHP app's own store, or `None` to leave them to rule (A).
    pub(super) fn cache_shared(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        let (line, method, args, forget) = match s {
            Stmt::Expr(
                line,
                Expr::StaticCall {
                    class,
                    method,
                    args,
                },
            ) if class.trim_start_matches('\\') == CACHE && method == "forget" => {
                (*line, method, args, true)
            }
            Stmt::Return(
                line,
                Some(Expr::StaticCall {
                    class,
                    method,
                    args,
                }),
            ) if class.trim_start_matches('\\') == CACHE
                && matches!(method.as_str(), "rememberForever" | "sear" | "remember")
                && self.ctx.mode == Mode::Function =>
            {
                (*line, method, args, false)
            }
            _ => return None,
        };
        let app = self.ctx.app?;
        let proof = &app.cache;
        if let Some((package, at)) = &proof.listener {
            let (class, what) = match package {
                Some(p) => (
                    GapClass::ThirdParty,
                    format!("`{p}` listens to Laravel's cache events ({at})"),
                ),
                None => (
                    GapClass::NotYet,
                    format!("the app listens to Laravel's cache events ({at})"),
                ),
            };
            self.gap(
                line,
                class,
                &format!("Cache::{method}() while cache events are listened to"),
                format!("{what}. PHP's `Repository` fires the events on every call (Repository.php `event()`). The generator does not reproduce those events."),
            );
            return Some(None);
        }
        if !proof.database() {
            return None;
        }
        if let Some(at) = &proof.tenancy {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("Cache::{method}() in an app that uses stancl/tenancy"),
                format!("{at}: the call may run inside a tenant, whose cache bootstrapper changes the store"),
            );
            return Some(None);
        }
        if args.iter().any(|a| a.name.is_some() || a.spread) {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("Cache::{method}() with named or spread arguments"),
                String::new(),
            );
            return Some(None);
        }
        let mut out = Vec::new();
        // From here on the call is this rule's: a part that isn't translated is a gap, never a
        // fall back to rule (A) (which would recompute what the shared store keeps).
        let Some(key) = self.cache_key(line, method, args.first().map(|a| &a.value), &mut out)
        else {
            return Some(None);
        };
        if forget {
            if args.len() != 1 {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "Cache::forget() with other arguments",
                    String::new(),
                );
                return Some(None);
            }
            out.push(S::Expr(E::Console(Box::new(ConsoleE::CacheForget(key)))));
            app.cache_used.set(true);
            return Some(Some(out));
        }
        let want = if method == "remember" { 3 } else { 2 };
        if args.len() != want {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("Cache::{method}() with other arguments"),
                String::new(),
            );
            return Some(None);
        }
        let ttl = if method == "remember" {
            match &args[1].value {
                Expr::Null => None,
                e => {
                    let mark = self.gaps.len();
                    match self.expr(line, e) {
                        Some((v, Ty::Int)) => {
                            out.push(S::Let {
                                name: "cognate_cache_ttl".to_owned(),
                                value: v,
                                mutable: false,
                            });
                            Some(E::Var("cognate_cache_ttl".to_owned(), Ty::Int))
                        }
                        Some(_) => {
                            self.gaps.truncate(mark);
                            self.gap(
                                line,
                                GapClass::NotYet,
                                "Cache::remember() with a time to live that isn't an integer",
                                "a date or an interval (`Repository::getSeconds`) isn't translated yet".to_owned(),
                            );
                            return Some(None);
                        }
                        None => return Some(None),
                    }
                }
            }
        } else {
            None
        };
        let Some(Expr::Closure(f)) = args.last().map(|a| &a.value) else {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("Cache::{method}() with a callback that isn't a closure"),
                String::new(),
            );
            return Some(None);
        };
        if !f.params.is_empty()
            || f.uses
                .iter()
                .any(|u| super::console::php_changes(&f.body, u))
        {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("Cache::{method}() with a closure of another shape"),
                String::new(),
            );
            return Some(None);
        }
        let ret = match self.ctx.returns.clone() {
            Some(t @ (Ty::Json | Ty::Str | Ty::Int | Ty::Float | Ty::Bool)) => t,
            Some(Ty::Opt(inner))
                if matches!(*inner, Ty::Json | Ty::Str | Ty::Int | Ty::Float | Ty::Bool) =>
            {
                Ty::Opt(inner)
            }
            other => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    &format!("Cache::{method}() in a function of another return type"),
                    format!("{other:?}"),
                );
                return Some(None);
            }
        };
        if let Err(why) = self.cache_plain(f) {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("Cache::{method}() whose value may not be a plain value"),
                format!("{why}. PHP's `serialize()` records the object's class. The generator cannot read or write that representation."),
            );
            return Some(None);
        }
        // The closure sees `$this` and what it `use`s; its `return`s are its value.
        let saved = self.vars.clone();
        self.vars
            .retain(|k, _| f.uses.contains(k) || k == "this" || k == "cognate_this");
        // `credit_stmt` counts the closure's expressions when it visits the enclosing `return`.
        let counted = self.counts.translated;
        let body = if f.arrow {
            match f.body.as_slice() {
                [Stmt::Return(l, Some(e))] => self.block(&[Stmt::Return(*l, Some(e.clone()))]),
                _ => None,
            }
        } else {
            self.block(&f.body)
        };
        self.counts.translated = counted;
        self.vars = saved;
        let Some(body) = body else {
            return Some(None);
        };
        if !super::leaves(&body) {
            self.gap(
                line,
                GapClass::NotYet,
                &format!(
                    "Cache::{method}() with a closure that can end without returning its value"
                ),
                String::new(),
            );
            return Some(None);
        }
        let (function, returns) = self.declared.clone();
        out.push(S::App(Box::new(AppS::Transaction {
            bind: Some("cognate_cached".to_owned()),
            assign: false,
            mutable: false,
            ret: ret.clone(),
            body,
            falls_through: false,
            tenant: Some(E::Console(Box::new(ConsoleE::CacheRemember {
                key,
                ttl,
                function,
                returns,
                strict: self.strict_types(),
            }))),
        })));
        out.push(S::App(Box::new(AppS::Return(E::Var(
            "cognate_cached".to_owned(),
            ret,
        )))));
        app.cache_used.set(true);
        Some(Some(out))
    }

    /// The key, evaluated first as PHP evaluates the call's arguments, bound to
    /// `cognate_cache_key` (text; an integer key is its decimal text).
    fn cache_key(
        &mut self,
        line: u32,
        method: &str,
        key: Option<&Expr>,
        out: &mut Vec<S>,
    ) -> Option<E> {
        let Some(key) = key else {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("Cache::{method}() without a key"),
                String::new(),
            );
            return None;
        };
        let mark = self.gaps.len();
        let Some((v, ty)) = self.expr(line, key) else {
            if self.gaps.len() == mark {
                self.gap(
                    line,
                    GapClass::NotYet,
                    &format!("Cache::{method}() with a key that isn't translated"),
                    String::new(),
                );
            }
            return None;
        };
        let value = match ty {
            Ty::Str => v,
            Ty::Int => E::Format(vec![v]),
            other => {
                self.gaps.truncate(mark);
                self.gap(
                    line,
                    GapClass::NotYet,
                    &format!("Cache::{method}() with a key that isn't text"),
                    format!("{other:?}"),
                );
                return None;
            }
        };
        out.push(S::Let {
            name: "cognate_cache_key".to_owned(),
            value,
            mutable: false,
        });
        Some(E::Var("cognate_cache_key".to_owned(), Ty::Str))
    }

    /// Whether the closure's value is plain, from its PHP: every `return` gives a plain value.
    fn cache_plain(&self, f: &php::FunctionLike) -> Result<(), String> {
        let mut env = Env::new();
        // `$this` (the translator reads a method's body with `$this` as `$cognate_this`).
        let this = match &self.ctx.class {
            Some(class) if self.model_struct(class).is_some() => K::Model(class.clone()),
            _ => self.var_kind("cognate_this"),
        };
        env.insert("this".to_owned(), this.clone());
        env.insert("cognate_this".to_owned(), this);
        for u in &f.uses {
            env.insert(u.clone(), self.var_kind(u));
        }
        let returns = self.plain_block(&f.body, &mut env, 0)?;
        match returns {
            K::Plain => Ok(()),
            K::Other(why) => Err(why),
            other => Err(format!("the closure returns {}", describe(&other))),
        }
    }

    /// A body variable's kind, from its translated type.
    fn var_kind(&self, name: &str) -> K {
        match self.vars.get(name) {
            Some(Ty::Str | Ty::Int | Ty::Float | Ty::Bool | Ty::Null) => K::Plain,
            Some(Ty::Model(s)) => match self.ctx.app.and_then(|a| a.models.get(s)) {
                Some(m) => K::Model(m.class.clone()),
                None => K::Other(format!("`${name}`")),
            },
            Some(Ty::Opt(inner)) if matches!(**inner, Ty::Str | Ty::Int | Ty::Float | Ty::Bool) => {
                K::Plain
            }
            _ => K::Other(format!("`${name}`")),
        }
    }

    fn model_struct(&self, class: &str) -> Option<&crate::ir::Model> {
        let app = self.ctx.app?;
        let s = self.ctx.structs.get(class.trim_start_matches('\\'))?;
        app.models.get(s)
    }

    /// The kind of every value a block `return`s (one kind for all, or why not).
    fn plain_block(&self, body: &[Stmt], env: &mut Env, depth: usize) -> Result<K, String> {
        let mut found: Option<K> = None;
        let mut add = |k: K| -> Result<(), String> {
            match &found {
                None => found = Some(k),
                Some(f) if *f == k => {}
                Some(f) => {
                    return Err(format!("returns {} and {}", describe(f), describe(&k)));
                }
            }
            Ok(())
        };
        self.plain_stmts(body, env, depth, &mut add)?;
        Ok(found.unwrap_or(K::Plain))
    }

    fn plain_stmts(
        &self,
        body: &[Stmt],
        env: &mut Env,
        depth: usize,
        add: &mut dyn FnMut(K) -> Result<(), String>,
    ) -> Result<(), String> {
        for s in body {
            match s {
                Stmt::Return(_, Some(e)) => add(self.kind(e, env, depth))?,
                Stmt::Return(_, None) => add(K::Plain)?,
                Stmt::Expr(_, Expr::Assign { op, target, value }) => {
                    let v = self.kind(value, env, depth);
                    match &**target {
                        Expr::Var(name) => {
                            let k = match op {
                                php::AssignOp::Assign => v,
                                _ if v == K::Plain && env.get(name) == Some(&K::Plain) => K::Plain,
                                _ => {
                                    K::Other(format!("`${name}` changed by a compound assignment"))
                                }
                            };
                            env.insert(name.clone(), k);
                        }
                        Expr::Index(base, _) => {
                            if let Expr::Var(name) = &**base {
                                let k = if v == K::Plain && env.get(name) == Some(&K::Plain) {
                                    K::Plain
                                } else {
                                    K::Other(format!("`${name}[..]` holds {}", describe(&v)))
                                };
                                env.insert(name.clone(), k);
                            }
                        }
                        _ => {}
                    }
                }
                Stmt::Expr(_, Expr::MethodCall { object, .. }) => {
                    // A call that may change a collection it is made on (`$list->push($x)`).
                    if let Expr::Var(name) = &**object
                        && !matches!(env.get(name), Some(K::Plain | K::Model(_)) | None)
                    {
                        env.insert(
                            name.clone(),
                            K::Other(format!("`${name}` changed by a call")),
                        );
                    }
                }
                Stmt::Expr(..)
                | Stmt::Echo(..)
                | Stmt::Break(_)
                | Stmt::Continue(_)
                | Stmt::Unset(..) => {}
                Stmt::If {
                    branches,
                    otherwise,
                    ..
                } => {
                    let before = env.clone();
                    let mut after: Vec<Env> = Vec::new();
                    for (_, b) in branches {
                        let mut e = before.clone();
                        self.plain_stmts(b, &mut e, depth, add)?;
                        after.push(e);
                    }
                    let mut e = before.clone();
                    if let Some(o) = otherwise {
                        self.plain_stmts(o, &mut e, depth, add)?;
                    }
                    after.push(e);
                    *env = merge(&after);
                }
                Stmt::Foreach {
                    subject,
                    key,
                    value,
                    body,
                    ..
                } => {
                    let item = match self.kind(subject, env, depth) {
                        K::Plain => K::Plain,
                        K::Coll(k) => *k,
                        other => K::Other(format!("a loop over {}", describe(&other))),
                    };
                    if let Some(Expr::Var(k)) = key {
                        env.insert(k.clone(), K::Plain);
                    }
                    if let Expr::Var(v) = value {
                        env.insert(v.clone(), item);
                    }
                    // Twice: a variable the body changes is seen changed on the next pass.
                    for _ in 0..2 {
                        let mut e = env.clone();
                        self.plain_stmts(body, &mut e, depth, add)?;
                        *env = merge(&[env.clone(), e]);
                    }
                }
                Stmt::While { body, .. } => {
                    for _ in 0..2 {
                        let mut e = env.clone();
                        self.plain_stmts(body, &mut e, depth, add)?;
                        *env = merge(&[env.clone(), e]);
                    }
                }
                Stmt::Try {
                    body,
                    catches,
                    finally,
                    ..
                } => {
                    let mut all = vec![];
                    let mut e = env.clone();
                    self.plain_stmts(body, &mut e, depth, add)?;
                    all.push(e);
                    for c in catches {
                        let mut e = env.clone();
                        if let Some(v) = &c.var {
                            e.insert(v.clone(), K::Other("an exception".to_owned()));
                        }
                        self.plain_stmts(&c.body, &mut e, depth, add)?;
                        all.push(e);
                    }
                    *env = merge(&all);
                    if let Some(f) = finally {
                        self.plain_stmts(f, env, depth, add)?;
                    }
                }
                Stmt::Unsupported(_, what) => return Err(what.clone()),
            }
        }
        Ok(())
    }

    /// A PHP expression's kind.
    fn kind(&self, e: &Expr, env: &Env, depth: usize) -> K {
        match e {
            Expr::Null
            | Expr::Bool(_)
            | Expr::Int(_)
            | Expr::Float(_)
            | Expr::Str(_)
            | Expr::Interp(_)
            | Expr::ClassName(_)
            | Expr::Const(_)
            | Expr::Isset(_)
            | Expr::Empty(_) => K::Plain,
            Expr::ClassConst(class, name) => self.const_kind(class, name),
            Expr::Array(items) => {
                for i in items {
                    let k = self.kind(&i.value, env, depth);
                    if k != K::Plain {
                        return K::Other(format!("an array that holds {}", describe(&k)));
                    }
                }
                K::Plain
            }
            Expr::Var(name) => env
                .get(name)
                .cloned()
                .unwrap_or_else(|| K::Other(format!("`${name}`"))),
            Expr::Prop { object, name, .. } => match self.kind(object, env, depth) {
                K::Model(class) => self.attr_kind(&class, name),
                K::Case if name == "value" || name == "name" => K::Plain,
                other => K::Other(format!("`->{name}` on {}", describe(&other))),
            },
            Expr::Index(base, Some(_)) => match self.kind(base, env, depth) {
                K::Plain => K::Plain,
                K::Coll(k) => *k,
                other => K::Other(format!("an index into {}", describe(&other))),
            },
            Expr::Binary(BinOp::Coalesce, l, r) => {
                let kl = self.kind(l, env, depth);
                if matches!(&**r, Expr::Call(n, a) if n == "collect" && a.is_empty())
                    && matches!(kl, K::Coll(_))
                {
                    return kl;
                }
                let kr = self.kind(r, env, depth);
                if kl == K::Plain && kr == K::Plain {
                    K::Plain
                } else {
                    K::Other(format!("`??` over {} and {}", describe(&kl), describe(&kr)))
                }
            }
            Expr::Binary(BinOp::Add, l, r) => {
                let (kl, kr) = (self.kind(l, env, depth), self.kind(r, env, depth));
                if kl == K::Plain && kr == K::Plain {
                    K::Plain
                } else {
                    K::Other("`+` over values that aren't plain".to_owned())
                }
            }
            Expr::Binary(..) => K::Plain,
            Expr::Unary(op, inner) => match op {
                UnOp::CastInt
                | UnOp::CastFloat
                | UnOp::CastString
                | UnOp::CastBool
                | UnOp::Not
                | UnOp::Neg
                | UnOp::Plus
                | UnOp::BitNot => K::Plain,
                UnOp::CastArray | UnOp::Silence => match self.kind(inner, env, depth) {
                    K::Plain => K::Plain,
                    other => K::Other(format!("a cast of {}", describe(&other))),
                },
                _ => K::Other("an operator the check doesn't read".to_owned()),
            },
            Expr::Ternary {
                cond,
                then,
                otherwise,
            } => {
                let a = match then {
                    Some(t) => self.kind(t, env, depth),
                    None => self.kind(cond, env, depth),
                };
                let b = self.kind(otherwise, env, depth);
                if a == K::Plain && b == K::Plain {
                    K::Plain
                } else {
                    K::Other(format!(
                        "a ternary over {} and {}",
                        describe(&a),
                        describe(&b)
                    ))
                }
            }
            Expr::Match { arms, .. } => {
                for a in arms {
                    let k = self.kind(&a.value, env, depth);
                    if k != K::Plain {
                        return K::Other(format!("a `match` arm that gives {}", describe(&k)));
                    }
                }
                K::Plain
            }
            Expr::Call(name, args) => {
                let all_plain = args
                    .iter()
                    .all(|a| self.kind(&a.value, env, depth) == K::Plain);
                match name.as_str() {
                    "collect" if args.is_empty() => K::Coll(Box::new(K::Plain)),
                    "collect" if all_plain => K::Coll(Box::new(K::Plain)),
                    n if SCALAR_FNS.contains(&n) => K::Plain,
                    n if ARRAY_FNS.contains(&n) && all_plain => K::Plain,
                    "config" => K::Plain,
                    n => K::Other(format!("`{n}()`")),
                }
            }
            Expr::StaticCall { class, method, .. } => {
                let class = class.trim_start_matches('\\');
                if self.model_struct(class).is_some()
                    && matches!(
                        method.as_str(),
                        "query" | "where" | "whereIn" | "orderBy" | "latest" | "oldest" | "with"
                    )
                {
                    K::Query(class.to_owned())
                } else {
                    K::Other(format!("`{class}::{method}()`"))
                }
            }
            Expr::MethodCall {
                object,
                method,
                args,
                ..
            } => {
                let on = self.kind(object, env, depth);
                self.method_kind(on, method, args, env, depth)
            }
            other => K::Other(short(other).to_owned()),
        }
    }

    fn method_kind(&self, on: K, method: &str, args: &[php::Arg], env: &Env, depth: usize) -> K {
        match on {
            K::Model(class) => {
                if let Some((_, target)) = self.relation(&class, method) {
                    return K::Query(target);
                }
                match method {
                    "getKey" => K::Plain,
                    _ => self.app_method_kind(&class, method, depth),
                }
            }
            K::Query(class) => match method {
                "get" | "all" => K::Coll(Box::new(K::Model(class))),
                "first" | "firstOrFail" | "sole" | "find" | "findOrFail" => K::Model(class),
                "count" | "exists" | "doesntExist" | "sum" | "max" | "min" | "avg" => K::Plain,
                "where" | "whereIn" | "whereNotIn" | "whereNull" | "whereNotNull" | "orderBy"
                | "orderByDesc" | "latest" | "oldest" | "limit" | "take" | "skip" | "offset"
                | "with" | "withCount" | "select" => K::Query(class),
                m => K::Other(format!("`->{m}()` on a query")),
            },
            K::Coll(item) => match method {
                "all" => match *item {
                    K::Plain => K::Plain,
                    other => K::Other(format!("`->all()` of a collection of {}", describe(&other))),
                },
                "values" | "sortBy" | "sortByDesc" | "sortKeys" | "sortKeysDesc" | "reverse"
                | "unique" | "take" | "skip" | "slice" | "filter" | "reject" | "where"
                | "whereIn" | "whereNotIn" | "whereNull" | "whereNotNull" | "keyBy" => {
                    K::Coll(item)
                }
                "groupBy" => K::Coll(Box::new(K::Coll(item))),
                "keys" => K::Coll(Box::new(K::Plain)),
                "first" | "last" => *item,
                "count" | "sum" | "avg" | "max" | "min" | "isEmpty" | "isNotEmpty" | "contains"
                | "implode" | "join" => K::Plain,
                "pluck" => match (&*item, args.first().map(|a| &a.value)) {
                    (K::Model(class), Some(Expr::Str(col))) => match self.attr_kind(class, col) {
                        K::Plain => K::Coll(Box::new(K::Plain)),
                        other => K::Other(format!("`->pluck('{col}')`: {}", describe(&other))),
                    },
                    (K::Plain, _) => K::Coll(Box::new(K::Plain)),
                    _ => K::Other("`->pluck()`".to_owned()),
                },
                "map" => match args.first().map(|a| &a.value) {
                    Some(Expr::Closure(f)) => {
                        let mut e = env.clone();
                        if let Some(p) = f.params.first() {
                            let k = match &p.hint {
                                Some(h) if self.model_struct(h).is_some() => {
                                    K::Model(h.trim_start_matches('\\').to_owned())
                                }
                                _ => (*item).clone(),
                            };
                            e.insert(p.name.clone(), k);
                        }
                        if let Some(p) = f.params.get(1) {
                            e.insert(p.name.clone(), K::Plain);
                        }
                        if !f.arrow {
                            for u in &f.uses {
                                e.insert(
                                    u.clone(),
                                    env.get(u).cloned().unwrap_or(K::Other(format!("`${u}`"))),
                                );
                            }
                        }
                        match self.plain_block(&f.body, &mut e, depth) {
                            Ok(k) => K::Coll(Box::new(k)),
                            Err(why) => K::Other(why),
                        }
                    }
                    _ => K::Other("`->map()` with a callback that isn't a closure".to_owned()),
                },
                m => K::Other(format!("`->{m}()` on a collection")),
            },
            other => K::Other(format!("`->{method}()` on {}", describe(&other))),
        }
    }

    /// A model attribute's kind: a column whose cast gives a plain value, a relation, an enum.
    fn attr_kind(&self, class: &str, name: &str) -> K {
        let Some(model) = self.model_struct(class) else {
            return K::Other(format!("`{class}::${name}`"));
        };
        if let Some((kind, target)) = self.relation(class, name) {
            return match kind {
                RelationKind::BelongsTo | RelationKind::HasOne | RelationKind::MorphOne => {
                    K::Model(target)
                }
                _ => K::Coll(Box::new(K::Model(target))),
            };
        }
        let field = model
            .fields
            .iter()
            .find(|f| f.column.as_deref().unwrap_or(&f.name) == name);
        let Some(field) = field else {
            return K::Other(format!(
                "`{class}::${name}` isn't a column the model maps (an accessor or an attribute set at run time)"
            ));
        };
        if matches!(name, "created_at" | "updated_at" | "deleted_at") {
            return K::Other(format!("`{class}::${name}` (a date: Carbon)"));
        }
        match &field.ty {
            FieldType::Enum(_) => return K::Case,
            FieldType::Timestamp | FieldType::Date | FieldType::Time | FieldType::DateTime => {
                return K::Other(format!("`{class}::${name}` (a date: Carbon)"));
            }
            _ => {}
        }
        // The field's cast (`field_cast`): one the model takes from a trait or a parent class
        // too; a source that contradicts model:show's is the gap.
        let cast = match self.field_cast(model, name) {
            Ok(cast) => cast,
            Err(why) => return K::Other(why),
        };
        match cast {
            Some(cast) if !plain_cast(&cast) => {
                K::Other(format!("`{class}::${name}` (cast `{cast}`)"))
            }
            // An array cast the generated model keeps as text (a `text` column on PostgreSQL,
            // models.rs): the translated read is the JSON text where PHP has the array.
            Some(cast)
                if matches!(
                    cast.as_str(),
                    "array" | "json" | "json:unicode" | "encrypted:array" | "encrypted:json"
                ) && field.ty != FieldType::Json =>
            {
                K::Other(format!(
                    "`{class}::${name}` (cast `{cast}`, kept as {:?} by the generated model: its value would be the JSON text, not PHP's array)",
                    field.ty
                ))
            }
            _ => K::Plain,
        }
    }

    /// A relation of a model by its PHP name: its kind and the related PHP class.
    fn relation(&self, class: &str, name: &str) -> Option<(RelationKind, String)> {
        let app = self.ctx.app?;
        let model = self.model_struct(class)?;
        let r = model.relations.iter().find(|r| r.php_name == name)?;
        let target = app.models.get(&r.target)?;
        Some((r.kind, target.class.clone()))
    }

    /// A method of the app's model: the kind of what it returns.
    fn app_method_kind(&self, class: &str, method: &str, depth: usize) -> K {
        if depth >= 4 {
            return K::Other(format!(
                "`{class}::{method}()` (calls nested too deep to read)"
            ));
        }
        let Some(app) = self.ctx.app else {
            return K::Other(format!("`{class}::{method}()`"));
        };
        let Some((_, parsed)) = app.facts.class(class) else {
            return K::Other(format!("`{class}::{method}()`"));
        };
        let Some(m) = parsed.class(class).and_then(|c| c.method(method)) else {
            return K::Other(format!("`{class}::{method}()` (not declared on the class)"));
        };
        let mut env = Env::new();
        env.insert("this".to_owned(), K::Model(class.to_owned()));
        env.insert("cognate_this".to_owned(), K::Model(class.to_owned()));
        for p in &m.params {
            let k = match p.hint.as_deref() {
                Some("int" | "string" | "bool" | "float") => K::Plain,
                _ => K::Other(format!("the parameter `${}`", p.name)),
            };
            env.insert(p.name.clone(), k);
        }
        match self.plain_block(&m.body, &mut env, depth + 1) {
            Ok(k) => k,
            Err(why) => K::Other(format!("`{class}::{method}()`: {why}")),
        }
    }

    /// A class constant: plain when the class declares it with a literal; an enum's case otherwise.
    fn const_kind(&self, class: &str, name: &str) -> K {
        let Some(app) = self.ctx.app else {
            return K::Other(format!("`{class}::{name}`"));
        };
        let class = class.trim_start_matches('\\');
        if let Some((_, parsed)) = app.facts.class(class)
            && let Some(c) = parsed.class(class)
            && let Some((_, v)) = c.constants.iter().find(|(n, _)| n == name)
            && matches!(
                v,
                Expr::Str(_) | Expr::Int(_) | Expr::Float(_) | Expr::Bool(_) | Expr::Null
            )
        {
            return K::Plain;
        }
        K::Other(format!(
            "`{class}::{name}` (an enum case or a computed constant)"
        ))
    }
}

/// The variables' kinds after branches: a variable that differs between them isn't known.
fn merge(envs: &[Env]) -> Env {
    let mut out = Env::new();
    let Some(first) = envs.first() else {
        return out;
    };
    for (name, k) in first {
        let same = envs.iter().all(|e| e.get(name) == Some(k));
        out.insert(
            name.clone(),
            if same {
                k.clone()
            } else {
                K::Other(format!("`${name}` set differently in branches"))
            },
        );
    }
    for e in &envs[1..] {
        for name in e.keys() {
            out.entry(name.clone())
                .or_insert_with(|| K::Other(format!("`${name}` set in one branch only")));
        }
    }
    out
}

fn describe(k: &K) -> String {
    match k {
        K::Plain => "a plain value".to_owned(),
        K::Model(c) => format!("a `{c}` model"),
        K::Query(c) => format!("a query on `{c}`"),
        K::Coll(item) => format!("a collection of {}", describe(item)),
        K::Case => "an enum case".to_owned(),
        K::Other(why) => why.clone(),
    }
}

fn short(e: &Expr) -> &'static str {
    match e {
        Expr::New { .. } => "an object (`new`)",
        Expr::Closure(_) => "a closure",
        Expr::Throw(_) => "`throw`",
        Expr::Assign { .. } => "an assignment",
        _ => "an expression the check doesn't read",
    }
}
