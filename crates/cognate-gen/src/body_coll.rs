//! Laravel collections (generators v0.9): what a query's `get()`, a to-many relation read
//! (`$order->items`) or a `map()` gives, and the methods called on it, translated by PHP's rules
//! on the items it holds.
//!
//! A collection of models is a `Vec` of them while its keys are `0..n` (`Ty::Models`), and a list
//! of `(key, model)` pairs once a method keeps keys that may no longer be `0..n`
//! (`Ty::KeyedModels`: `filter()`, `take()`, `keyBy()`), as Laravel's `Collection` keeps PHP's
//! array keys. `values()` gives the list back. A collection of other values is the PHP array it
//! holds, a JSON value (`Ty::Json`): `map()` gives one, with the keys kept, and `filter()`,
//! `take()` and `values()` on it are PHP's `array_filter`, `array_slice(.., true)` and
//! `array_values` (`crate::php::coll_*`). `all()` gives what the collection holds.
//!
//! A chain behind `?->` (`$order?->items->map(..)`) stops at the first `null`, as PHP's nullsafe
//! operator skips the rest of the chain: the value is optional.
//!
//! Callbacks are closures with one parameter (the item) or two (the item and its key) whose body
//! is one `return`; the item of a collection of models is that model.

use super::{AppE, E, T, Ty};
use crate::names;
use crate::php::{self, Expr};
use crate::report::GapClass;

/// A collection method, in the generated code.
#[derive(Debug, Clone, PartialEq)]
pub enum CollOp {
    /// `filter(fn ($m) => ..)`: the models the callback keeps, with their keys. No callback: every
    /// model (a model is always truthy).
    Filter {
        list: E,
        keyed: bool,
        var: String,
        key_var: Option<String>,
        cond: Option<E>,
    },
    /// `values()` of keyed models: the list, reindexed.
    Values { list: E },
    /// `map(fn ($m) => ..)`: each model's value, with its key (a JSON list or object).
    Map {
        list: E,
        keyed: bool,
        var: String,
        key_var: Option<String>,
        body: E,
    },
    /// `map(function ($m) use (..) { .. })` with statements (v0.11): each model's value is what
    /// the callback's statements return (an async block, so a query or a bridge call may run in
    /// it; its `return`s end the block, not the function around it), with its key. `value` is the
    /// block's result (`cognate_v`, of type `ret`) as JSON.
    MapBlock {
        list: E,
        keyed: bool,
        var: String,
        key_var: Option<String>,
        body: Vec<super::S>,
        ret: Ty,
        falls_through: bool,
        value: E,
    },
    /// `keyBy('column')`: the models by that column's value as a PHP key (a later model with
    /// the same key replaces the earlier one in its place).
    KeyBy {
        list: E,
        keyed: bool,
        var: String,
        key: E,
    },
    /// `get($key)` on keyed models: the model under that PHP key, or `None`.
    Get { list: E, key: E },
    /// `first()`: the first model, or `None`.
    First { list: E, keyed: bool },
    /// `take($n)`: the first `n` models (the last `-n` for a negative `n`), with their keys.
    Take { list: E, keyed: bool, n: i64 },
    /// `filter()` (no callback) on an array value: PHP's `array_filter`, keys kept.
    JsonFilter(E),
    /// `take($n)` on an array value: `array_slice($a, 0, $n, true)` (`-n`: the last `n`).
    JsonTake(E, i64),
    /// `values()` on an array value: `array_values`.
    JsonValues(E),
    /// `count()` on an array value.
    JsonCount(E),
    /// `flatMap(fn ($m) => [..])` on models (v0.11): Laravel's `map()` then `collapse()`
    /// (`Arr::collapse`: the arrays the callback gave, merged by `array_merge`; a value that
    /// isn't an array is left out).
    FlatMap {
        list: E,
        keyed: bool,
        var: String,
        key_var: Option<String>,
        body: E,
    },
    /// `map(fn (string $x) => ..)` on an array value (v0.11): each value (typed by the callback's
    /// hint: `str`, PHP's `TypeError` under `strict_types` for another type, or `json` as it is),
    /// with its key.
    JsonMap {
        list: E,
        var: String,
        key_var: Option<String>,
        item: &'static str,
        body: E,
    },
    /// `unique()` on an array value (v0.11): `array_unique($items, SORT_REGULAR)`, the first of
    /// each group of loosely equal values keeping its key.
    JsonUnique(E),
}

/// A `map()` callback with statements: its item variable, its key variable, its statements, the
/// type its `return`s give and whether it can end without one.
type BlockCallback = (String, Option<String>, Vec<super::S>, Ty, bool);

/// The collection methods this module translates.
const METHODS: &[&str] = &[
    "filter",
    "values",
    "map",
    "keyBy",
    "get",
    "first",
    "take",
    "all",
    "isEmpty",
    "isNotEmpty",
    "count",
    "flatMap",
    "unique",
];

impl T<'_, '_> {
    /// A collection method on a collection value, or `None` to leave `e` to the other rules.
    pub(super) fn coll_chain(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } = e
        else {
            return None;
        };
        if !METHODS.contains(&method.as_str()) {
            return None;
        }
        self.ctx.app?;
        // `->get(['a', 'b'])->map(fn ($m) => ..)` (v0.11): when the callback reads only those
        // columns of its item (directly or through the model's own methods), the models a full
        // `get()` gives read the same values, so the callback runs on models.
        let narrowed;
        let object: &Expr = match self.columns_only_callback(object, method, args) {
            Some(full) => {
                narrowed = full;
                &narrowed
            }
            None => object,
        };
        let mark = self.gaps.len();
        let Some((recv, rt)) = self.expr(line, object) else {
            self.gaps.truncate(mark);
            return None;
        };
        let (inner, optional) = match &rt {
            Ty::Opt(t) => ((**t).clone(), true),
            t => (t.clone(), false),
        };
        if !matches!(inner, Ty::Models(_) | Ty::KeyedModels(_))
            && !(inner == Ty::Json && json_collection(object))
        {
            self.gaps.truncate(mark);
            return None;
        }
        let list = if optional {
            E::Var("cognate_of".to_owned(), inner.clone())
        } else {
            recv.clone()
        };
        // The callback's item holds what the collection's models hold: their eager loads too
        // (v0.11).
        let item_loaded = self.loaded_of(object);
        let item_var = match args.first().map(|a| &a.value) {
            Some(Expr::Closure(f)) => f.params.first().map(|p| p.name.clone()),
            _ => None,
        };
        if let Some(var) = &item_var {
            self.carry_item(var, object);
        }
        let saved_loaded = self.loaded.clone();
        if let (Some(paths), Some(var)) = (item_loaded, item_var) {
            self.loaded.insert(var, paths);
        }
        let done = self.coll_op(line, method, args, list, &inner);
        self.loaded = saved_loaded;
        let (out, ty) = match done {
            Some(r) => r,
            None => return Some(None),
        };
        if optional {
            if matches!(ty, Ty::Opt(_) | Ty::OptModel(_)) {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "collection method giving an optional value behind `?->`",
                    format!("`->{method}()`"),
                );
                return Some(None);
            }
            return Some(Some((
                E::App(Box::new(AppE::OptChain {
                    of: Box::new(recv),
                    body: Box::new(out),
                })),
                Ty::Opt(Box::new(ty)),
            )));
        }
        Some(Some((out, ty)))
    }

    fn coll_op(
        &mut self,
        line: u32,
        method: &str,
        args: &[php::Arg],
        list: E,
        ty: &Ty,
    ) -> Option<(E, Ty)> {
        if !args.iter().all(php::Arg::plain) {
            self.gap(
                line,
                GapClass::NotYet,
                "collection method with named or spread arguments",
                format!("`->{method}()`"),
            );
            return None;
        }
        let op = |o: CollOp| E::App(Box::new(AppE::ModelColl(Box::new(o))));
        let count = |c: super::loops::CollE| E::App(Box::new(AppE::Coll(Box::new(c))));
        match ty {
            Ty::Models(m) | Ty::KeyedModels(m) => {
                let keyed = matches!(ty, Ty::KeyedModels(_));
                let model = m.clone();
                match (method, args.len()) {
                    ("all", 0) => Some((list, ty.clone())),
                    ("values", 0) if keyed => {
                        Some((op(CollOp::Values { list }), Ty::Models(model)))
                    }
                    ("values", 0) => Some((list, ty.clone())),
                    ("isEmpty", 0) => Some((count(super::loops::CollE::IsEmpty(list)), Ty::Bool)),
                    ("isNotEmpty", 0) => {
                        Some((count(super::loops::CollE::IsNotEmpty(list)), Ty::Bool))
                    }
                    ("count", 0) => Some((count(super::loops::CollE::Count(list)), Ty::Int)),
                    ("first", 0) => Some((op(CollOp::First { list, keyed }), Ty::OptModel(model))),
                    ("take", 1) => {
                        let n = self.literal_int(line, &args[0].value, "take()")?;
                        Some((op(CollOp::Take { list, keyed, n }), Ty::KeyedModels(model)))
                    }
                    ("filter", 0) => Some((
                        op(CollOp::Filter {
                            list,
                            keyed,
                            var: "cognate_item".to_owned(),
                            key_var: None,
                            cond: None,
                        }),
                        Ty::KeyedModels(model),
                    )),
                    ("map", 1) if has_statements(&args[0].value) => {
                        let (var, key_var, body, ret, falls_through) =
                            self.coll_block_callback(line, &args[0].value, &model)?;
                        let value = self.to_json(E::Var("cognate_v".to_owned(), ret.clone()), &ret);
                        Some((
                            op(CollOp::MapBlock {
                                list,
                                keyed,
                                var,
                                key_var,
                                body,
                                ret,
                                falls_through,
                                value,
                            }),
                            Ty::Json,
                        ))
                    }
                    ("filter" | "map", 1) => {
                        let (var, key_var, body, bt) =
                            self.coll_callback(line, method, &args[0].value, &model)?;
                        if method == "filter" {
                            let cond = self.truthy(line, body, &bt)?;
                            Some((
                                op(CollOp::Filter {
                                    list,
                                    keyed,
                                    var,
                                    key_var,
                                    cond: Some(cond),
                                }),
                                Ty::KeyedModels(model),
                            ))
                        } else {
                            let body = self.to_json(body, &bt);
                            Some((
                                op(CollOp::Map {
                                    list,
                                    keyed,
                                    var,
                                    key_var,
                                    body,
                                }),
                                Ty::Json,
                            ))
                        }
                    }
                    ("flatMap", 1) => {
                        let (var, key_var, body, bt) =
                            self.coll_callback(line, method, &args[0].value, &model)?;
                        let body = self.to_json(body, &bt);
                        Some((
                            op(CollOp::FlatMap {
                                list,
                                keyed,
                                var,
                                key_var,
                                body,
                            }),
                            Ty::Json,
                        ))
                    }
                    ("keyBy", 1) => {
                        let Expr::Str(col) = &args[0].value else {
                            self.gap(
                                line,
                                GapClass::NotYet,
                                "keyBy() with something other than a column name",
                                String::new(),
                            );
                            return None;
                        };
                        let var = "cognate_item".to_owned();
                        let saved = self.vars.get(&var).cloned();
                        self.vars.insert(var.clone(), Ty::Model(model.clone()));
                        let read = Expr::Prop {
                            object: Box::new(Expr::Var(var.clone())),
                            name: col.clone(),
                            nullsafe: false,
                        };
                        let k = self.expr(line, &read);
                        match saved {
                            Some(t) => {
                                self.vars.insert(var.clone(), t);
                            }
                            None => {
                                self.vars.remove(&var);
                            }
                        }
                        let (k, kt) = k?;
                        let key = self.to_json(k, &kt);
                        Some((
                            op(CollOp::KeyBy {
                                list,
                                keyed,
                                var,
                                key,
                            }),
                            Ty::KeyedModels(model),
                        ))
                    }
                    ("get", 1) if keyed => {
                        let (k, kt) = self.expr(line, &args[0].value)?;
                        let key = self.to_json(k, &kt);
                        Some((op(CollOp::Get { list, key }), Ty::OptModel(model)))
                    }
                    _ => {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            &format!("collection ->{method}() on models"),
                            format!("{} argument(s)", args.len()),
                        );
                        None
                    }
                }
            }
            Ty::Json => match (method, args.len()) {
                ("all", 0) => Some((list, Ty::Json)),
                ("values", 0) => Some((op(CollOp::JsonValues(list)), Ty::Json)),
                ("filter", 0) => Some((op(CollOp::JsonFilter(list)), Ty::Json)),
                ("take", 1) => {
                    let n = self.literal_int(line, &args[0].value, "take()")?;
                    Some((op(CollOp::JsonTake(list, n)), Ty::Json))
                }
                ("count", 0) => Some((op(CollOp::JsonCount(list)), Ty::Int)),
                ("unique", 0) => Some((op(CollOp::JsonUnique(list)), Ty::Json)),
                ("map", 1) if !has_statements(&args[0].value) => {
                    let (var, key_var, item, body, bt) =
                        self.json_callback(line, &args[0].value)?;
                    let body = self.to_json(body, &bt);
                    Some((
                        op(CollOp::JsonMap {
                            list,
                            var,
                            key_var,
                            item,
                            body,
                        }),
                        Ty::Json,
                    ))
                }
                ("isEmpty" | "isNotEmpty", 0) => {
                    let n = op(CollOp::JsonCount(list));
                    let zero = E::Binary(
                        if method == "isEmpty" {
                            php::BinOp::Identical
                        } else {
                            php::BinOp::NotIdentical
                        },
                        Box::new(n),
                        Box::new(E::Int(0)),
                        Ty::Int,
                    );
                    Some((zero, Ty::Bool))
                }
                _ => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        &format!("collection ->{method}() on values"),
                        format!("{} argument(s)", args.len()),
                    );
                    None
                }
            },
            _ => None,
        }
    }

    /// A callback's item (and key) variable and its body's value, with the item bound to
    /// `model` while the body is translated.
    fn coll_callback(
        &mut self,
        line: u32,
        method: &str,
        f: &Expr,
        model: &str,
    ) -> Option<(String, Option<String>, E, Ty)> {
        let gap = |t: &mut Self, why: &str| {
            t.gap(
                line,
                GapClass::NotYet,
                &format!("{method}() with a callback of another shape"),
                why.to_owned(),
            );
        };
        let Expr::Closure(f) = f else {
            gap(self, "not a closure");
            return None;
        };
        if f.params.is_empty()
            || f.params.len() > 2
            || f.params.iter().any(|p| p.by_ref || p.variadic)
        {
            gap(self, "a callback takes the item and, optionally, its key");
            return None;
        }
        let body = match f.body.as_slice() {
            [php::Stmt::Return(_, Some(b))] => b,
            _ => {
                gap(self, "a callback with statements");
                return None;
            }
        };
        if !f.arrow && f.uses.iter().any(|u| !self.vars.contains_key(u)) {
            gap(self, "a closure that uses an unknown variable");
            return None;
        }
        let class = self
            .ctx
            .app
            .and_then(|a| a.models.get(model).map(|m| m.class.clone()));
        if let Some(hint) = f.params[0].hint.as_deref()
            && class.as_deref() != Some(hint.trim_start_matches('\\'))
            && !hint.ends_with("Eloquent\\Model")
        {
            gap(self, &format!("the item is declared `{hint}`"));
            return None;
        }
        let var = f.params[0].name.clone();
        let key_var = f.params.get(1).map(|p| p.name.clone());
        let saved = self.vars.clone();
        self.vars.insert(var.clone(), Ty::Model(model.to_owned()));
        if let Some(k) = &key_var {
            self.vars.insert(k.clone(), Ty::Json);
        }
        let b = self.expr(line, body);
        self.vars = saved;
        let (b, bt) = b?;
        Some((
            names::ident(&var),
            key_var.as_deref().map(names::ident),
            b,
            bt,
        ))
    }

    /// A callback over an array value's items (v0.11): `fn (string $x) => ..` (the item as text,
    /// PHP's `TypeError` for another type under `strict_types`) or untyped (the item as it is);
    /// one or two parameters (the item, its key); the body one expression.
    fn json_callback(
        &mut self,
        line: u32,
        f: &Expr,
    ) -> Option<(String, Option<String>, &'static str, E, Ty)> {
        let gap = |t: &mut Self, why: &str| {
            t.gap(
                line,
                GapClass::NotYet,
                "map() on values with a callback of another shape",
                why.to_owned(),
            );
        };
        let Expr::Closure(f) = f else {
            gap(self, "not a closure");
            return None;
        };
        if f.params.is_empty()
            || f.params.len() > 2
            || f.params
                .iter()
                .any(|p| p.by_ref || p.variadic || p.default.is_some())
        {
            gap(self, "a callback takes the item and, optionally, its key");
            return None;
        }
        let [php::Stmt::Return(_, Some(body))] = f.body.as_slice() else {
            gap(self, "a callback with statements");
            return None;
        };
        if !f.arrow && f.uses.iter().any(|u| !self.vars.contains_key(u)) {
            gap(self, "a closure that uses an unknown variable");
            return None;
        }
        let (item, ty) = match f.params[0]
            .hint
            .as_deref()
            .map(|h| h.trim_start_matches('\\'))
        {
            None | Some("mixed") => ("json", Ty::Json),
            Some("string") if !f.params[0].nullable && self.strict_types() => ("str", Ty::Str),
            Some(h) => {
                gap(
                    self,
                    &format!(
                        "the item is declared `{h}` (only `string` under strict_types, or no type)"
                    ),
                );
                return None;
            }
        };
        let var = f.params[0].name.clone();
        let key_var = f.params.get(1).map(|p| p.name.clone());
        let saved = self.vars.clone();
        if !f.arrow {
            self.vars.retain(|k, _| f.uses.iter().any(|u| u == k));
        }
        self.vars.insert(var.clone(), ty);
        if let Some(k) = &key_var {
            self.vars.insert(k.clone(), Ty::Json);
        }
        let b = self.expr(line, body);
        self.vars = saved;
        let (b, bt) = b?;
        if let Some(r) = f.returns.as_deref().map(|r| r.trim_start_matches('\\'))
            && !matches!(
                (r, &bt),
                ("string", Ty::Str)
                    | ("int", Ty::Int)
                    | ("bool", Ty::Bool)
                    | ("array" | "mixed", _)
            )
        {
            gap(
                self,
                &format!("a callback declared `{r}` whose value is {bt:?}"),
            );
            return None;
        }
        Some((
            names::ident(&var),
            key_var.as_deref().map(names::ident),
            item,
            b,
            bt,
        ))
    }

    /// A `map()` callback with statements (v0.11): its item (and key) variable, its statements
    /// translated as a block whose `return`s give the item's value, that value's type, and
    /// whether the block can end without a `return`. The block sees what the closure `use`s (an
    /// arrow function: every variable), as PHP's closure does.
    fn coll_block_callback(&mut self, line: u32, f: &Expr, model: &str) -> Option<BlockCallback> {
        let gap = |t: &mut Self, why: String| {
            t.gap(
                line,
                GapClass::NotYet,
                "map() with a callback of another shape",
                why,
            );
        };
        let Expr::Closure(f) = f else {
            gap(self, "not a closure".to_owned());
            return None;
        };
        if f.params.is_empty()
            || f.params.len() > 2
            || f.params.iter().any(|p| p.by_ref || p.variadic)
        {
            gap(
                self,
                "a callback takes the item and, optionally, its key".to_owned(),
            );
            return None;
        }
        if !f.arrow && f.uses.iter().any(|u| !self.vars.contains_key(u)) {
            gap(self, "a closure that uses an unknown variable".to_owned());
            return None;
        }
        let class = self
            .ctx
            .app
            .and_then(|a| a.models.get(model).map(|m| m.class.clone()));
        if let Some(hint) = f.params[0].hint.as_deref()
            && class.as_deref() != Some(hint.trim_start_matches('\\'))
            && !hint.ends_with("Eloquent\\Model")
        {
            gap(self, format!("the item is declared `{hint}`"));
            return None;
        }
        let declared = match f.returns.as_deref().map(|r| r.trim_start_matches('\\')) {
            None => None,
            Some(r) => match self.hint_ty(r, false) {
                Some(t) if t != Ty::Null && t != Ty::Response => Some(t),
                _ => {
                    gap(self, format!("the callback's return type `{r}`"));
                    return None;
                }
            },
        };
        let var = f.params[0].name.clone();
        let key_var = f.params.get(1).map(|p| p.name.clone());
        let saved = self.vars.clone();
        if !f.arrow {
            self.vars.retain(|k, _| f.uses.iter().any(|u| u == k));
        }
        self.vars.insert(var.clone(), Ty::Model(model.to_owned()));
        if let Some(k) = &key_var {
            self.vars.insert(k.clone(), Ty::Json);
        }
        let in_tx = self.in_transaction();
        let outer = self.tx.replace(super::tx::TxScope {
            declared: declared.clone(),
            returns: Vec::new(),
            held: Vec::new(),
            recent: Vec::new(),
            in_tx,
            run: false,
        });
        let body = self.block(&f.body);
        let scope = std::mem::replace(&mut self.tx, outer).unwrap_or_default();
        self.vars = saved;
        let body = body?;
        // PHP's `use ($x)` copies `$x`: an assignment to it inside the callback doesn't reach the
        // caller, where the Rust block would change the caller's variable.
        let mut assigned = Vec::new();
        super::tx::assigned(&body, &mut assigned);
        if let Some(n) = assigned.iter().find(|n| f.uses.contains(n) || **n == var) {
            gap(
                self,
                format!("`${n}`: the callback assigns a variable PHP passes it by value"),
            );
            return None;
        }
        let ret = match declared {
            Some(t) => t,
            None => {
                let mut kinds = scope.returns.clone();
                kinds.dedup();
                match kinds.as_slice() {
                    [one] if *one != Ty::Null => one.clone(),
                    _ => {
                        gap(self, format!("its returns give {kinds:?}"));
                        return None;
                    }
                }
            }
        };
        if matches!(ret, Ty::Model(_) | Ty::OptModel(_)) && scope.held.iter().any(Option::is_some) {
            gap(self, "it gives models the body creates".to_owned());
            return None;
        }
        let falls_through = !super::leaves(&body);
        if falls_through {
            // PHP's callback gives null when it ends without a `return`: only a JSON value
            // holds that.
            if ret != Ty::Json {
                gap(
                    self,
                    "a callback that can end without returning its value".to_owned(),
                );
                return None;
            }
        }
        Some((
            names::ident(&var),
            key_var.as_deref().map(names::ident),
            body,
            ret,
            falls_through,
        ))
    }

    /// `<query>->get(['a', 'b'])` followed by `map()`/`filter()` with a callback that reads only
    /// those columns of its item: the same query with `get()`, or `None` to leave it as it is.
    /// Laravel's `get($columns)` selects only those columns, so the models hold no other
    /// attribute (a read of another one is null, or `MissingAttributeException` with
    /// `Model::preventAccessingMissingAttributes()`); a callback that reads none of the others
    /// can't tell the two apart. Its reads: `$m->col`, and `$m->method()` of the model's own
    /// methods (its app parents' too), followed into the `$this->col` reads and `$this->m()`
    /// calls they make. Anything else that names the item (passing it on, `toArray()`, a
    /// relation, an accessor, a computed attribute) keeps the selection.
    pub(super) fn columns_only_callback(
        &self,
        object: &Expr,
        method: &str,
        args: &[php::Arg],
    ) -> Option<Expr> {
        if !matches!(method, "map" | "filter") || args.len() != 1 {
            return None;
        }
        let Expr::MethodCall {
            object: query,
            method: get,
            args: cols,
            nullsafe: false,
        } = object
        else {
            return None;
        };
        if get != "get" || cols.len() != 1 {
            return None;
        }
        let Expr::Array(items) = &cols[0].value else {
            return None;
        };
        let mut columns = std::collections::BTreeSet::new();
        for i in items {
            match (&i.key, &i.value, i.spread) {
                (None, Expr::Str(c), false) if !c.contains('.') && !c.contains(' ') && c != "*" => {
                    columns.insert(c.clone());
                }
                _ => return None,
            }
        }
        let Expr::Closure(f) = &args[0].value else {
            return None;
        };
        let item = &f.params.first()?.name;
        let class = self.query_model_class(query)?;
        let mut reads = std::collections::BTreeSet::new();
        let mut seen = std::collections::BTreeSet::new();
        for st in &f.body {
            if !self.item_reads(st, item, &class, &mut reads, &mut seen) {
                return None;
            }
        }
        if !reads.is_subset(&columns) {
            return None;
        }
        Some(Expr::MethodCall {
            object: query.clone(),
            method: "get".to_owned(),
            args: Vec::new(),
            nullsafe: false,
        })
    }

    /// The PHP model class a query chain ends on: `Model::query()->..` or `$m->relation()->..`
    /// on a model variable, through the generated model's relations.
    fn query_model_class(&self, e: &Expr) -> Option<String> {
        let app = self.ctx.app?;
        let mut cur = e;
        loop {
            match cur {
                Expr::MethodCall { object, method, .. } => {
                    // `$m->relation()` / `$m->rel->relation()`: the related model.
                    if let Some(owner) = self.model_of(object)
                        && let Some(rel) = app
                            .models
                            .get(&owner)
                            .and_then(|mm| mm.relations.iter().find(|r| &r.php_name == method))
                    {
                        return app.models.get(&rel.target).map(|m| m.class.clone());
                    }
                    cur = object;
                }
                Expr::StaticCall { class, .. } => {
                    let class = class.trim_start_matches('\\');
                    return self
                        .ctx
                        .structs
                        .contains_key(class)
                        .then(|| class.to_owned());
                }
                _ => return None,
            }
        }
    }

    /// The generated model a model variable, or a relation read on one, holds.
    fn model_of(&self, e: &Expr) -> Option<String> {
        let app = self.ctx.app?;
        match e {
            Expr::Var(v) => match self.vars.get(v) {
                Some(Ty::Model(m)) | Some(Ty::OptModel(m)) => Some(m.clone()),
                _ => None,
            },
            Expr::Prop { object, name, .. } => {
                let owner = self.model_of(object)?;
                app.models
                    .get(&owner)?
                    .relations
                    .iter()
                    .find(|r| &r.php_name == name)
                    .map(|r| r.target.clone())
            }
            _ => None,
        }
    }

    /// A method of the model's own class or of the app classes it extends.
    fn find_model_method(&self, class: &str, method: &str) -> Option<php::FunctionLike> {
        let app = self.ctx.app?;
        let mut owner = class.to_owned();
        for _ in 0..8 {
            let (_, parsed) = app.facts.class(&owner)?;
            let c = parsed.class(&owner)?;
            if let Some(m) = c.method(method) {
                return Some(m.clone());
            }
            match c.extends.as_deref().map(|p| p.trim_start_matches('\\')) {
                Some(p) if p.starts_with("App\\") || p.starts_with("Modules\\") => {
                    owner = p.to_owned()
                }
                _ => return None,
            }
        }
        None
    }

    /// The attributes a callback statement reads on its item `var` (of model class `class`):
    /// `false` when it names the item any other way.
    fn item_reads(
        &self,
        st: &php::Stmt,
        var: &str,
        class: &str,
        reads: &mut std::collections::BTreeSet<String>,
        seen: &mut std::collections::BTreeSet<String>,
    ) -> bool {
        let mut ok = true;
        let mut uses = 0usize;
        let mut accounted = 0usize;
        php::visit_stmt(st, &mut |e| match e {
            Expr::Var(v) if v == var => uses += 1,
            Expr::Prop {
                object,
                name,
                nullsafe: false,
            } if matches!(&**object, Expr::Var(v) if v == var) => {
                accounted += 1;
                reads.insert(name.clone());
            }
            Expr::MethodCall {
                object,
                method,
                nullsafe: false,
                ..
            } if matches!(&**object, Expr::Var(v) if v == var) => {
                accounted += 1;
                if !self.method_reads(class, method, reads, seen) {
                    ok = false;
                }
            }
            _ => {}
        });
        ok && uses == accounted
    }

    /// The `$this->col` reads of the model method `class::method` and of the model methods it
    /// calls on `$this`; `false` when it names `$this` any other way or isn't the model's own.
    fn method_reads(
        &self,
        class: &str,
        method: &str,
        reads: &mut std::collections::BTreeSet<String>,
        seen: &mut std::collections::BTreeSet<String>,
    ) -> bool {
        if !seen.insert(method.to_ascii_lowercase()) {
            return true;
        }
        let Some(m) = self.find_model_method(class, method) else {
            return false;
        };
        let mut ok = true;
        let mut calls = Vec::new();
        let mut uses = 0usize;
        let mut accounted = 0usize;
        for st in &m.body {
            php::visit_stmt(st, &mut |e| match e {
                Expr::Var(v) if v == "this" => uses += 1,
                Expr::Prop {
                    object,
                    name,
                    nullsafe: false,
                } if php::is_this(object) => {
                    accounted += 1;
                    reads.insert(name.clone());
                }
                Expr::MethodCall {
                    object,
                    method,
                    nullsafe: false,
                    ..
                } if php::is_this(object) => {
                    accounted += 1;
                    calls.push(method.clone());
                }
                Expr::Closure(_) => ok = false,
                _ => {}
            });
        }
        if !ok || uses != accounted {
            return false;
        }
        calls
            .iter()
            .all(|c| self.method_reads(class, c, reads, seen))
    }

    fn literal_int(&mut self, line: u32, e: &Expr, what: &str) -> Option<i64> {
        match e {
            Expr::Int(n) => Some(*n),
            Expr::Unary(php::UnOp::Neg, x) if matches!(**x, Expr::Int(_)) => {
                let Expr::Int(n) = **x else { return None };
                Some(-n)
            }
            _ => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    &format!("{what} with a computed count"),
                    String::new(),
                );
                None
            }
        }
    }
}

/// Whether a callback is a closure with statements, not one `return` (an arrow function never
/// has statements).
fn has_statements(f: &Expr) -> bool {
    let Expr::Closure(f) = f else {
        return false;
    };
    !f.arrow && !matches!(f.body.as_slice(), [php::Stmt::Return(_, Some(_))])
}

/// Whether a JSON receiver is a collection, not a plain array (a plain array has no methods
/// PHP would call): a `map()`, a collection method or `collect(..)` produced it.
fn json_collection(e: &Expr) -> bool {
    match e {
        Expr::MethodCall { method, .. } => METHODS.contains(&method.as_str()) || method == "pluck",
        Expr::Call(name, _) => name == "collect",
        _ => false,
    }
}
