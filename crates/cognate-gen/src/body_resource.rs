//! API resources in a handler: `new XResource($model)`, `XResource::make()`, `XResource::collection()`,
//! `whenLoaded()`, the `data` wrapper and the status.
//!
//! A resource's `toArray()` is translated where the resource is built, as the JSON object it gives:
//! `$this->name` is the model's. What `whenLoaded()` leaves out is decided here, so the relations a
//! model holds must be known: [`T::held`] follows the variable through the handler's own statements,
//! and anything else that may have loaded one is a gap (laravel-framework 12.78 and 13.46,
//! `Http/Resources/Json/JsonResource.php`, `ConditionallyLoadsAttributes.php`, `ResourceResponse.php`).

use std::collections::BTreeSet;

use super::app::AppE;
use super::{E, GapClass, T, Ty};
use crate::php::{self, Expr, Stmt};

const BASE: &str = "Illuminate\\Http\\Resources\\Json\\JsonResource";
/// The variable a resource's model is bound to when the handler gives an expression.
const HOISTED: &str = "cognate_resource";
/// The model of a relation that may be missing (`AppE::OptChain`).
const OF: &str = "cognate_of";
/// One model of a collection.
const ITEM: &str = "cognate_item";
/// `JsonResource`'s conditional methods translated nowhere yet.
const CONDITIONAL: &[&str] = &[
    "when",
    "unless",
    "merge",
    "mergeWhen",
    "mergeUnless",
    "attributes",
    "whenHas",
    "whenNull",
    "whenNotNull",
    "whenAppended",
    "whenLoaded",
    "whenCounted",
    "whenAggregated",
    "whenExistsLoaded",
    "whenPivotLoaded",
    "whenPivotLoadedAs",
    "hasPivotLoaded",
    "hasPivotLoadedAs",
    "transform",
];

/// What a model variable holds where the handler returns it.
#[derive(Debug, Clone, Default)]
struct Held {
    /// The relation paths loaded on it.
    loads: BTreeSet<String>,
    /// Why another relation may be loaded too.
    unsure: Option<String>,
    /// `wasRecentlyCreated`; `None` when it isn't known.
    created: Option<bool>,
}

impl Held {
    /// The same for a relation of the model.
    fn of(&self, relation: &str) -> Held {
        let prefix = format!("{relation}.");
        Held {
            loads: self
                .loads
                .iter()
                .filter_map(|p| p.strip_prefix(&prefix).map(str::to_owned))
                .collect(),
            unsure: self.unsure.clone(),
            created: Some(false),
        }
    }

    fn unsure(why: impl Into<String>) -> Held {
        Held {
            unsure: Some(why.into()),
            ..Held::default()
        }
    }

    fn load(&mut self, path: &str) {
        let mut at = String::new();
        for part in path.split('.') {
            if !at.is_empty() {
                at.push('.');
            }
            at.push_str(part);
            self.loads.insert(at.clone());
        }
    }
}

/// The relation names of `with(..)` / `load(..)` arguments; `None` for constraints or computed names.
fn names(args: &[php::Arg]) -> Option<Vec<String>> {
    let mut out = Vec::new();
    let mut add = |e: &Expr| match e {
        Expr::Str(s) if !s.contains([':', ' ']) => {
            out.push(s.clone());
            true
        }
        _ => false,
    };
    for a in args {
        let known = !a.spread
            && a.name.is_none()
            && match &a.value {
                Expr::Array(items) => items
                    .iter()
                    .all(|i| i.key.is_none() && !i.spread && add(&i.value)),
                e => add(e),
            };
        if !known {
            return None;
        }
    }
    Some(out)
}

/// `new X(..)`, `X::make(..)` or `X::collection(..)`: the class, whether it is a collection, the
/// arguments.
fn built(e: &Expr) -> Option<(&str, bool, &[php::Arg])> {
    match e {
        Expr::New { class, args } => Some((class, false, args)),
        Expr::StaticCall {
            class,
            method,
            args,
        } if method == "make" || method == "collection" => {
            Some((class, method == "collection", args))
        }
        _ => None,
    }
}

/// The resource a returned expression builds, under `->additional()`, `->response()` and
/// `->setStatusCode()`.
fn returned(e: &Expr) -> &Expr {
    match e {
        Expr::MethodCall { object, method, .. }
            if matches!(method.as_str(), "additional" | "response" | "setStatusCode") =>
        {
            returned(object)
        }
        e => e,
    }
}

fn returned_mut(e: &mut Expr) -> &mut Expr {
    if matches!(e, Expr::MethodCall { method, .. }
        if matches!(method.as_str(), "additional" | "response" | "setStatusCode"))
    {
        let Expr::MethodCall { object, .. } = e else {
            unreachable!()
        };
        return returned_mut(object);
    }
    e
}

/// Whether a class is one of the app's resources by its declaration.
pub(super) fn is_resource(ctx: &super::Ctx<'_>, class: &str) -> bool {
    let Some(app) = ctx.app else {
        return false;
    };
    let Some((_, parsed)) = app.facts.class(class) else {
        return false;
    };
    let base = parsed.class(class).and_then(|c| c.extends.clone());
    base.is_some_and(|b| b.trim_start_matches('\\') == BASE)
}

/// A handler that loads relations of a model (`$post->load('user');`) and then answers with the
/// model itself, whose JSON has them: the loaded model in a variable of its own.
pub(super) fn shown_loads(f: &php::FunctionLike) -> Option<php::FunctionLike> {
    let mut out: Option<php::FunctionLike> = None;
    for at in 0..f.body.len() {
        let body = &out.as_ref().unwrap_or(f).body;
        let (Stmt::Expr(line, value), Some(Stmt::Return(_, Some(answer)))) =
            (&body[at], body.last())
        else {
            continue;
        };
        let Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } = value
        else {
            continue;
        };
        let Expr::Var(var) = &**object else {
            continue;
        };
        if !matches!(method.as_str(), "load" | "loadMissing")
            || names(args).is_none()
            || !shows(answer, var)
            || !as_read(body, var)
        {
            continue;
        }
        // After a load with a condition, a `loadMissing()` depends on what that one loaded.
        let narrowed = |s: &Stmt| {
            matches!(s, Stmt::Expr(_, Expr::MethodCall { object, method, args, .. })
                if matches!(&**object, Expr::Var(v) if v == var)
                    && matches!(method.as_str(), "load" | "loadMissing")
                    && names(args).is_none())
        };
        if method == "loadMissing" && body[..at].iter().any(narrowed) {
            continue;
        }
        let used_as_text = |s: &Stmt| {
            let mut found = false;
            php::visit_stmt(s, &mut |e| match e {
                Expr::Closure(c) => found |= c.uses.iter().any(|u| u == var),
                Expr::Call(name, _) => found |= name == "compact",
                Expr::Assign { target, .. } => {
                    found |= matches!(&**target, Expr::Var(v) if v == var)
                }
                _ => {}
            });
            found
        };
        if body[at + 1..].iter().any(used_as_text) {
            continue;
        }
        let loaded = format!("cognate_{}_{at}", crate::names::ident(var));
        let mut assigned = Stmt::Expr(
            *line,
            Expr::Assign {
                op: php::AssignOp::Assign,
                target: Box::new(Expr::Var(loaded.clone())),
                value: Box::new(value.clone()),
            },
        );
        let var = var.clone();
        // The first load of a model finds nothing loaded.
        if let Stmt::Expr(_, Expr::Assign { value, .. }) = &mut assigned
            && let Expr::MethodCall { method, .. } = &mut **value
            && !var.starts_with("cognate_")
        {
            *method = "load".to_owned();
        }
        let mut next = out.clone().unwrap_or_else(|| f.clone());
        next.body[at] = assigned;
        for s in &mut next.body[at + 1..] {
            php::rewrite_stmt(s, &mut |e| {
                if matches!(e, Expr::Var(v) if *v == var) {
                    *e = Expr::Var(loaded.clone());
                }
            });
        }
        out = Some(next);
    }
    out
}

/// Whether `$var` is a row as it was read: bound by the route or queried, and not written since.
/// What the model of a create or a write has in its JSON is followed by the variable's name
/// (`body_created.rs`, `body_mass.rs`), so such a model keeps its variable.
fn as_read(body: &[Stmt], var: &str) -> bool {
    let is = |e: &Expr| matches!(e, Expr::Var(v) if v == var);
    let mut read = true;
    for s in body {
        php::visit_stmt(s, &mut |e| match e {
            Expr::MethodCall { object, method, .. } if is(object) => {
                read &= matches!(method.as_str(), "load" | "loadMissing");
            }
            Expr::Assign { target, value, .. } if is(target) => read &= queried(value),
            Expr::Assign { target, .. } => {
                read &= !matches!(&**target, Expr::Prop { object, .. } if is(object));
            }
            _ => {}
        });
    }
    read
}

/// Whether an expression is a query's row, not a model it makes or may make.
fn queried(e: &Expr) -> bool {
    match e {
        // `Post::find($id)`, `Post::with(..)->..`; not another class's method.
        Expr::StaticCall { method, .. } => {
            method.starts_with("where")
                || method.starts_with("orderBy")
                || method.starts_with("with")
                || matches!(
                    method.as_str(),
                    "find"
                        | "findOrFail"
                        | "first"
                        | "firstOrFail"
                        | "firstWhere"
                        | "latest"
                        | "oldest"
                        | "query"
                        | "select"
                        | "sole"
                )
        }
        Expr::MethodCall { object, method, .. } => match &**object {
            // The rewritten loads of a row, or a row of its own.
            Expr::Var(v) => method == "fresh" || v.starts_with("cognate_"),
            // `$user->posts()->..`
            Expr::MethodCall {
                object: of,
                method: relation,
                args,
                ..
            } if matches!(&**of, Expr::Var(_)) => {
                args.is_empty()
                    && !matches!(relation.as_str(), "save" | "refresh" | "push" | "touch")
                    && ends(relation)
                    && ends(method)
            }
            of => ends(method) && queried(of),
        },
        _ => false,
    }
}

/// A method of a query that doesn't make a model.
fn ends(method: &str) -> bool {
    !matches!(
        method,
        "create"
            | "createQuietly"
            | "forceCreate"
            | "forceCreateQuietly"
            | "firstOrCreate"
            | "createOrFirst"
            | "updateOrCreate"
            | "firstOrNew"
            | "findOrNew"
            | "make"
            | "save"
            | "replicate"
            | "associate"
            | "dissociate"
    )
}

/// Whether an answer has `$var` itself, not only what is read of it, and isn't a view (which loads
/// what it reads).
fn shows(answer: &Expr, var: &str) -> bool {
    let is = |e: &Expr| matches!(e, Expr::Var(v) if v == var);
    let (mut all, mut read, mut view) = (0, 0, false);
    php::visit_expr(answer, &mut |e| match e {
        Expr::Call(name, _) if name == "view" => view = true,
        Expr::Prop { object, .. } | Expr::MethodCall { object, .. } if is(object) => read += 1,
        e if is(e) => all += 1,
        _ => {}
    });
    all > read && !view
}

/// A handler whose returned resource is given an expression (`new XResource($post->load('user'))`),
/// with that expression in a variable of its own.
pub(super) fn hoist(ctx: &super::Ctx<'_>, f: &php::FunctionLike) -> Option<php::FunctionLike> {
    let Some(Stmt::Return(line, Some(e))) = f.body.last() else {
        return None;
    };
    let (class, _, args) = built(returned(e))?;
    let [arg] = args else {
        return None;
    };
    if arg.spread
        || arg.name.is_some()
        || matches!(arg.value, Expr::Var(_))
        || !is_resource(ctx, class)
    {
        return None;
    }
    let mut out = f.clone();
    let assigned = Stmt::Expr(
        *line,
        Expr::Assign {
            op: php::AssignOp::Assign,
            target: Box::new(Expr::Var(HOISTED.to_owned())),
            value: Box::new(arg.value.clone()),
        },
    );
    let Some(Stmt::Return(_, Some(e))) = out.body.last_mut() else {
        return None;
    };
    match returned_mut(e) {
        Expr::New { args, .. } | Expr::StaticCall { args, .. } => {
            args[0].value = Expr::Var(HOISTED.to_owned());
        }
        _ => return None,
    }
    let at = out.body.len() - 1;
    out.body.insert(at, assigned);
    Some(out)
}

impl T<'_, '_> {
    fn resource_gap<X>(&mut self, line: u32, construct: &str, evidence: String) -> Option<X> {
        self.gap(line, GapClass::NotYet, construct, evidence);
        None
    }

    /// A resource inside another value (`response()->json(['post' => new PostResource($post)])`):
    /// its data without the wrapper. `None` when the expression isn't a resource.
    pub(super) fn resource_expr(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let (class, many, args) = built(e)?;
        if !is_resource(self.ctx, class) {
            return None;
        }
        let (class, args) = (class.to_owned(), args.to_vec());
        Some(
            self.resource(line, &class, many, &args)
                .map(|(v, _, _)| (v, Ty::Json)),
        )
    }

    /// A returned resource: `ResourceResponse`. `None` when the expression isn't a resource.
    pub(super) fn resource_response(&mut self, line: u32, e: &Expr) -> Option<Option<E>> {
        let (class, many, args) = built(returned(e))?;
        if !is_resource(self.ctx, class) {
            return None;
        }
        let (class, args) = (class.to_owned(), args.to_vec());
        Some(self.resource_answer(line, e, &class, many, &args))
    }

    fn resource_answer(
        &mut self,
        line: u32,
        e: &Expr,
        class: &str,
        many: bool,
        args: &[php::Arg],
    ) -> Option<E> {
        let (data, created, keys) = self.resource(line, class, many, args)?;
        let mut status = None;
        let mut additional = Vec::new();
        let mut responded = false;
        let mut calls = Vec::new();
        let mut at = e;
        while let Expr::MethodCall {
            object,
            method,
            args,
            ..
        } = at
        {
            calls.push((method.as_str(), args.as_slice()));
            at = object;
        }
        for (method, args) in calls.into_iter().rev() {
            match (method, args) {
                ("response", []) if !responded => responded = true,
                ("setStatusCode", [_]) if responded => {
                    status = Some(self.status(line, Expr::positional(args, 0))?);
                }
                ("additional", [a]) if a.plain() && !responded && additional.is_empty() => {
                    let Expr::Array(items) = &a.value else {
                        return self.resource_gap(
                            line,
                            "a resource's additional() with a computed array",
                            String::new(),
                        );
                    };
                    for i in items {
                        let (Some(Expr::Str(k)), false) = (&i.key, i.spread) else {
                            return self.resource_gap(
                                line,
                                "a resource's additional() with a computed key",
                                String::new(),
                            );
                        };
                        // `array_merge_recursive()` merges a key both have.
                        if k == "data" || k.parse::<i64>().is_ok() {
                            return self.resource_gap(
                                line,
                                "a resource's additional() that merges into its data",
                                format!("`{k}`"),
                            );
                        }
                        let (v, ty) = self.expr(line, &i.value)?;
                        additional.push((k.clone(), self.json(v, &ty)));
                    }
                }
                _ => {
                    return self.resource_gap(
                        line,
                        &format!("->{method}() on a resource"),
                        String::new(),
                    );
                }
            }
        }
        let status = match (status, created) {
            (Some(s), _) => s,
            (None, Some(true)) => 201,
            (None, Some(false)) => 200,
            (None, None) => {
                return self.resource_gap(
                    line,
                    "a resource of a model that may have been created in this request",
                    "Laravel answers 201 when it was, 200 when it wasn't".to_owned(),
                );
            }
        };
        let wrapped = match self.resource_wrap() {
            Ok(w) => w,
            Err(why) => {
                return self.resource_gap(line, "a resource whose wrapper is computed", why);
            }
        };
        if let Some(Expr::Var(var)) = Expr::positional(args, 0)
            && let Some((state, rows, _)) = self.page_parts(var)
        {
            if !additional.is_empty() {
                return self.resource_gap(
                    line,
                    "a resource's additional() beside a paginator's own keys",
                    String::new(),
                );
            }
            return Some(E::JsonResponse {
                value: Box::new(E::App(Box::new(AppE::Php {
                    op: "page_resource",
                    args: vec![state, data, rows],
                }))),
                status,
                content: false,
            });
        }
        let bare = !wrapped || keys.iter().any(|k| k == "data");
        if bare && !additional.is_empty() {
            return self.resource_gap(
                line,
                "a resource's additional() without the `data` wrapper",
                String::new(),
            );
        }
        let value = if bare {
            data
        } else {
            let mut items = vec![("data".to_owned(), data)];
            items.extend(additional);
            E::JsonObject(items)
        };
        Some(E::JsonResponse {
            value: Box::new(value),
            status,
            content: false,
        })
    }

    /// Whether resources are wrapped in `data`: `JsonResource::withoutWrapping()` in a provider's
    /// `boot()` turns it off.
    fn resource_wrap(&self) -> Result<bool, String> {
        let Some(app) = self.ctx.app else {
            return Err("no app to read the providers of".to_owned());
        };
        let mut wrapped = true;
        for file in app.facts.app_php_files() {
            let Some(parsed) = app.facts.parse(&file) else {
                continue;
            };
            let (mut calls, mut boot) = (0, 0);
            let count = |s: &Stmt, into: &mut i32| {
                php::visit_stmt(s, &mut |e| match e {
                    Expr::StaticCall { method, .. }
                        if matches!(method.as_str(), "withoutWrapping" | "wrap")
                            && resource_name(e) =>
                    {
                        *into += 1;
                    }
                    Expr::StaticProp { name, .. } if name == "wrap" || name == "forceWrapping" => {
                        *into += 1;
                    }
                    _ => {}
                });
            };
            for s in &parsed.statements {
                count(s, &mut calls);
            }
            for c in &parsed.classes {
                for m in &c.methods {
                    for s in &m.body {
                        count(s, &mut calls);
                        if m.name == "boot"
                            && c.extends
                                .as_deref()
                                .is_some_and(|b| b.ends_with("ServiceProvider"))
                            && matches!(s, Stmt::Expr(_, Expr::StaticCall { class, method, args })
                                if class == BASE && method == "withoutWrapping" && args.is_empty())
                        {
                            boot += 1;
                        }
                    }
                }
            }
            match (calls, boot) {
                (0, _) => {}
                (a, b) if a == b => wrapped = false,
                _ => return Err(format!("`{file}` sets it")),
            }
        }
        Ok(wrapped)
    }

    /// A resource's data, whether its model was just created, and the keys of its object.
    fn resource(
        &mut self,
        line: u32,
        class: &str,
        many: bool,
        args: &[php::Arg],
    ) -> Option<(E, Option<bool>, Vec<String>)> {
        let Some(Expr::Var(var)) = Expr::positional(args, 0).filter(|_| args.len() == 1) else {
            return self.resource_gap(
                line,
                "a resource of a value that isn't a variable",
                format!("`{class}`"),
            );
        };
        let var = var.clone();
        let held = self.held(&var);
        let saved = self.loaded.insert(var.clone(), held.loads.clone());
        let out = match (self.vars.get(&var).cloned(), many) {
            (Some(Ty::Model(m)), false) => self
                .resource_data(line, class, &var, &m, &held, 0)
                .map(|(v, keys)| (v, held.created, keys)),
            (Some(ty @ Ty::Models(_)), true) => {
                let list = E::Var(crate::names::ident(&var), ty.clone());
                let Ty::Models(m) = ty else { unreachable!() };
                self.resource_list(line, class, list, &m, &held, 0)
                    .map(|v| (v, Some(false), Vec::new()))
            }
            (Some(Ty::Page(m)), true) => {
                let list = E::Var(crate::names::ident(&var), Ty::Models(m.clone()));
                self.resource_list(line, class, list, &m, &held, 0)
                    .map(|v| (v, Some(false), Vec::new()))
            }
            (None, _) => None,
            (Some(ty), _) => self.resource_gap(
                line,
                "a resource of a value that isn't a model or a list of models",
                format!("`{class}` of {ty:?}"),
            ),
        };
        match saved {
            Some(s) => self.loaded.insert(var, s),
            None => self.loaded.remove(&var),
        };
        out
    }

    /// `XResource::collection($models)`: a list, as `filter()` renumbers its keys.
    fn resource_list(
        &mut self,
        line: u32,
        class: &str,
        list: E,
        model: &str,
        held: &Held,
        depth: u8,
    ) -> Option<E> {
        let (body, _) = self.with_model(ITEM, model, held, |t| {
            t.resource_data(line, class, ITEM, model, held, depth + 1)
        })?;
        Some(E::App(Box::new(AppE::MapModels {
            list: Box::new(list),
            var: ITEM.to_owned(),
            body: Box::new(body),
        })))
    }

    /// Runs `f` with `var` bound to a model that holds `held`.
    fn with_model<X>(
        &mut self,
        var: &str,
        model: &str,
        held: &Held,
        f: impl FnOnce(&mut Self) -> Option<X>,
    ) -> Option<X> {
        let vars = self
            .vars
            .insert(var.to_owned(), Ty::Model(model.to_owned()));
        let loaded = self.loaded.insert(var.to_owned(), held.loads.clone());
        let out = f(self);
        match vars {
            Some(t) => self.vars.insert(var.to_owned(), t),
            None => self.vars.remove(var),
        };
        match loaded {
            Some(l) => self.loaded.insert(var.to_owned(), l),
            None => self.loaded.remove(var),
        };
        out
    }

    /// The object `$var`'s resource gives, and its keys.
    fn resource_data(
        &mut self,
        line: u32,
        class: &str,
        var: &str,
        model: &str,
        held: &Held,
        depth: u8,
    ) -> Option<(E, Vec<String>)> {
        if depth > 6 {
            return self.resource_gap(line, "resources inside each other", format!("`{class}`"));
        }
        let app = self.ctx.app?;
        let Some((_, parsed)) = app.facts.class(class) else {
            return self.resource_gap(line, "a resource outside the app", format!("`{class}`"));
        };
        let c = parsed.class(class)?;
        let other = c
            .methods
            .iter()
            .map(|m| format!("{}()", m.name))
            .find(|m| m != "toArray()")
            .or_else(|| c.properties.first().map(|p| format!("${}", p.name)))
            .or_else(|| c.traits.first().cloned())
            .or_else(|| c.hooked.first().cloned())
            .or_else(|| c.attributes.first().map(|a| format!("{a:?}")));
        if !c
            .extends
            .as_deref()
            .is_some_and(|b| b.trim_start_matches('\\') == BASE)
            || other.is_some()
        {
            return self.resource_gap(
                line,
                "a resource with more than toArray()",
                format!("`{class}`: {}", other.unwrap_or_default()),
            );
        }
        let method = c.method("toArray").cloned();
        let request = method
            .as_ref()
            .and_then(|m| m.params.first())
            .map(|p| p.name.clone());
        let body = method.as_ref().map(|m| m.body.as_slice());
        match body {
            // `JsonResource::toArray()`: the model's own array.
            None => self.resource_model(line, var, model, held),
            Some([Stmt::Return(_, Some(Expr::StaticCall { class, method, .. }))])
                if class == "parent" && method == "toArray" =>
            {
                self.resource_model(line, var, model, held)
            }
            Some([Stmt::Return(_, Some(Expr::Array(items)))]) => {
                let place = Place {
                    var,
                    model,
                    held,
                    request: request.as_deref(),
                    reads: reads_of(items),
                    depth,
                };
                let items = self.resource_items(line, items, &place)?;
                let keys = items.iter().map(|(k, _)| k.clone()).collect();
                Some((E::JsonObject(items), keys))
            }
            Some(_) => self.resource_gap(
                line,
                "a resource whose toArray() isn't one array",
                format!("`{class}`"),
            ),
        }
    }

    /// The model's `toArray()`, with the relations it holds.
    fn resource_model(
        &mut self,
        line: u32,
        var: &str,
        model: &str,
        held: &Held,
    ) -> Option<(E, Vec<String>)> {
        if let Some(why) = &held.unsure {
            return self.resource_gap(
                line,
                "a model shown with its loaded relations, which aren't known here",
                why.clone(),
            );
        }
        let fields = self.ctx.fields.get(model).cloned().unwrap_or_default();
        // `filter()` renumbers an array whose keys are all numeric.
        if let Some((f, _, _)) = fields
            .iter()
            .find(|(_, ty, _)| *ty == crate::ir::FieldType::Json)
        {
            return self.resource_gap(
                line,
                "a resource value that is an array",
                format!("`{model}->{f}`"),
            );
        }
        let ty = Ty::Model(model.to_owned());
        let v = self.json(E::Var(var.to_owned(), ty.clone()), &ty);
        let keys = fields.into_iter().map(|(f, _, _)| f).collect();
        Some((v, keys))
    }

    /// The entries of an array of `toArray()`, without the ones it leaves out.
    fn resource_items(
        &mut self,
        line: u32,
        items: &[php::ArrayItem],
        place: &Place<'_>,
    ) -> Option<Vec<(String, E)>> {
        let mut out: Vec<(String, E)> = Vec::new();
        for i in items {
            let key = match (&i.key, i.spread) {
                (Some(Expr::Str(k)), false) if k.parse::<f64>().is_err() => k.clone(),
                _ => {
                    return self.resource_gap(
                        line,
                        "a resource array with computed or numeric keys",
                        String::new(),
                    );
                }
            };
            if out.iter().any(|(k, _)| *k == key) {
                return self.resource_gap(
                    line,
                    "a resource array with a key twice",
                    format!("`{key}`"),
                );
            }
            if let Some(v) = self.resource_value(line, &i.value, place)? {
                out.push((key, v));
            }
        }
        Some(out)
    }

    /// One value of `toArray()`: `Some(None)` when Laravel leaves the key out.
    fn resource_value(&mut self, line: u32, e: &Expr, place: &Place<'_>) -> Option<Option<E>> {
        if let Expr::Array(items) = e
            && !items.is_empty()
        {
            // A list, or an object whose left out entries go too.
            if items.iter().all(|i| i.key.is_none() && !i.spread) {
                let mut list = Vec::new();
                for i in items {
                    list.extend(self.resource_value(line, &i.value, place)?);
                }
                return Some(Some(E::JsonArray(list)));
            }
            let entries = self.resource_items(line, items, place)?;
            return Some(Some(if entries.is_empty() {
                E::JsonArray(Vec::new())
            } else {
                E::JsonObject(entries)
            }));
        }
        if let Some((class, many, args)) = built(e)
            && is_resource(self.ctx, class)
        {
            let ([_], Some(arg)) = (args, Expr::positional(args, 0)) else {
                return self.resource_gap(
                    line,
                    "a resource with other arguments",
                    format!("`{class}`"),
                );
            };
            // `new XResource($this->whenLoaded('x'))` or `new XResource($this->x)`.
            let (relation, held) = match (when_loaded(arg), this_prop(arg)) {
                (Some([name]), _) if name.plain() => {
                    match self.relation_held(line, &name.value, place)? {
                        Some((relation, true)) => (relation.clone(), place.held.of(&relation)),
                        _ => return Some(None),
                    }
                }
                (None, Some(name)) if self.has_relation(place.model, name) => {
                    (name.to_owned(), place.held.of(name))
                }
                _ => {
                    return self.resource_gap(
                        line,
                        "a resource of something other than the model's relation",
                        format!("`{class}`"),
                    );
                }
            };
            return self
                .resource_relation(line, class, many, &relation, &held, place)
                .map(Some);
        }
        if let Some(args) = when_loaded(e) {
            let ([name], true) = (args, args.iter().all(php::Arg::plain)) else {
                return self.resource_gap(line, "whenLoaded() with a value", String::new());
            };
            let Some((relation, true)) = self.relation_held(line, &name.value, place)? else {
                return Some(None);
            };
            if let Some(why) = place.held.unsure.clone() {
                return self.resource_gap(
                    line,
                    "a model shown with its loaded relations, which aren't known here",
                    why,
                );
            }
            let read = Expr::Prop {
                object: Box::new(Expr::Var(place.var.to_owned())),
                name: relation,
                nullsafe: false,
            };
            let (v, ty) = self.expr(line, &read)?;
            return Some(Some(self.json(v, &ty)));
        }
        // A column the create that made the model wasn't given is null, whatever the table's default.
        // `$this->status` of an enum cast: the resource is JSON, which writes a case's value.
        if let Some(column) = this_prop(e) {
            let model = E::Var(place.var.to_owned(), Ty::Model(place.model.to_owned()));
            if self.held_null(&model, column) {
                return Some(Some(self.json(E::Null, &Ty::Null)));
            }
            self.held_field(&model, column);
            if let Some((v, ty)) = self.enum_as_json(model, place.model, column) {
                return Some(Some(self.json(v, &ty)));
            }
        }
        // An expression on the model, the request and literals.
        let mut value = e.clone();
        let mut refused = None;
        php::rewrite_expr(&mut value, &mut |x| {
            match x {
                Expr::MethodCall { object, method, .. }
                    if php::is_this(object) && CONDITIONAL.contains(&method.as_str()) =>
                {
                    refused.get_or_insert(format!("`$this->{method}()`"));
                }
                Expr::Prop { object, name, .. } if name == "resource" && php::is_this(object) => {
                    *x = Expr::Var(place.var.to_owned());
                }
                Expr::Closure(_) => {
                    refused.get_or_insert("a closure".to_owned());
                }
                Expr::StaticCall { class: c, .. } if c == "static" || c == "self" => {
                    refused.get_or_insert(format!("`{c}::`"));
                }
                _ => {}
            }
            if let Expr::Var(v) = x {
                if v == "this" {
                    *v = place.var.to_owned();
                } else if Some(v.as_str()) == place.request {
                    *x = Expr::Call("request".to_owned(), Vec::new());
                } else if v != place.var {
                    refused.get_or_insert(format!("`${v}`"));
                }
            }
        });
        if let Some(why) = refused {
            return self.resource_gap(line, "a resource value of this kind", why);
        }
        let (v, ty) = self.expr(line, &value)?;
        // `filter()` renumbers an array whose keys are all numeric; the value may be one.
        let inner = match &ty {
            Ty::Opt(t) => &**t,
            t => t,
        };
        if *inner == Ty::Json {
            return self.resource_gap(line, "a resource value that is an array", self.describe(e));
        }
        Some(Some(self.json(v, &ty)))
    }

    /// `new XResource($this->x)` / `XResource::collection($this->x)` of a relation it reads.
    fn resource_relation(
        &mut self,
        line: u32,
        class: &str,
        many: bool,
        relation: &str,
        held: &Held,
        place: &Place<'_>,
    ) -> Option<E> {
        let read = Expr::Prop {
            object: Box::new(Expr::Var(place.var.to_owned())),
            name: relation.to_owned(),
            nullsafe: false,
        };
        let (of, ty) = self.expr(line, &read)?;
        match (ty, many) {
            (Ty::Models(m), true) => self.resource_list(line, class, of, &m, held, place.depth + 1),
            (Ty::OptModel(m), false) => {
                let (body, _) = self.with_model(OF, &m, held, |t| {
                    t.resource_data(line, class, OF, &m, held, place.depth + 1)
                })?;
                let v = E::App(Box::new(AppE::OptChain {
                    of: Box::new(of),
                    body: Box::new(body),
                }));
                Some(self.json(v, &Ty::Opt(Box::new(Ty::Json))))
            }
            (ty, _) => self.resource_gap(
                line,
                "a resource of a relation of this kind",
                format!("`{}->{relation}` for `{class}`: {ty:?}", place.model),
            ),
        }
    }

    fn has_relation(&self, model: &str, name: &str) -> bool {
        self.ctx
            .app
            .and_then(|a| a.model(model))
            .is_some_and(|m| m.relations.iter().any(|r| r.php_name == name))
    }

    /// `whenLoaded($name)`: the relation, and whether the model holds it.
    fn relation_held(
        &mut self,
        line: u32,
        name: &Expr,
        place: &Place<'_>,
    ) -> Option<Option<(String, bool)>> {
        let Expr::Str(name) = name else {
            return self.resource_gap(line, "whenLoaded() of a computed name", String::new());
        };
        if place.held.loads.contains(name) {
            return Some(Some((name.clone(), true)));
        }
        if let Some(why) = place.held.unsure.clone() {
            return self.resource_gap(
                line,
                "whenLoaded() of a relation that may be loaded",
                format!("`{}->{name}`: {why}", place.model),
            );
        }
        if place.reads.contains(name) {
            return self.resource_gap(
                line,
                "whenLoaded() of a relation that may be loaded",
                format!("`{}->{name}`: the resource reads it too", place.model),
            );
        }
        Some(Some((name.clone(), false)))
    }

    /// What `$var` holds where the handler returns it.
    fn held(&self, var: &str) -> Held {
        let (Some(body), Some(ty)) = (&self.php_body, self.vars.get(var)) else {
            return Held::unsure("the value comes from another function");
        };
        let (Ty::Model(model) | Ty::Models(model) | Ty::Page(model)) = ty else {
            return Held::unsure("not a model");
        };
        let mut held = self.held_in(body, var, 0);
        if held.unsure.is_none()
            && let Some(why) = self.lazy_reads(model)
        {
            held.unsure = Some(why);
        }
        held
    }

    fn held_in(&self, body: &[Stmt], var: &str, depth: u8) -> Held {
        if depth > 4 {
            return Held::unsure("the variable is copied many times");
        }
        let mut all = 0;
        let mut assigned = 0;
        for s in body {
            php::visit_stmt(s, &mut |e| match e {
                Expr::Var(v) if v == var => all += 1,
                Expr::Assign { target, .. } if matches!(&**target, Expr::Var(v) if v == var) => {
                    assigned += 1;
                }
                Expr::Closure(f) if f.uses.iter().any(|u| u == var) => all += 1000,
                _ => {}
            });
        }
        let known = |v: usize| {
            if v == all {
                None
            } else {
                Some(format!("`${var}` is used in a way this doesn't follow"))
            }
        };
        // A parameter: the row the route binds.
        let mut held = Held {
            created: Some(false),
            ..Held::default()
        };
        let mut seen = 0;
        let mut new = false;
        for s in body {
            let Stmt::Expr(_, Expr::Assign { op, target, value }) = s else {
                continue;
            };
            if !matches!(&**target, Expr::Var(v) if v == var) || *op != php::AssignOp::Assign {
                continue;
            }
            held = self.held_value(body, value, depth);
            new = matches!(&**value, Expr::New { .. });
            assigned -= 1;
        }
        if assigned != 0 {
            return Held::unsure(format!("`${var}` is assigned in a branch"));
        }
        // Every use of the variable must be one that loads nothing, or loads what it names.
        for s in body {
            if let Stmt::Expr(_, Expr::Assign { target, .. }) = s
                && matches!(&**target, Expr::Var(v) if v == var)
            {
                seen += 1;
            }
            // `$var->load(..);` as a statement of its own isn't counted: where `shown_loads` left
            // one, the generated model doesn't hold what it loads.
            if let Stmt::Expr(_, Expr::MethodCall { object, method, .. }) = s
                && matches!(&**object, Expr::Var(v) if v == var)
                && method == "save"
                && new
            {
                held.created = Some(true);
            }
            php::visit_stmt(s, &mut |e| match e {
                Expr::Prop { object, name, .. } if matches!(&**object, Expr::Var(v) if v == var) => {
                    if !self
                        .vars
                        .get(var)
                        .is_some_and(|t| matches!(t, Ty::Model(m) if self.has_relation(m, name)))
                    {
                        seen += 1;
                    }
                }
                Expr::MethodCall { object, method, .. }
                    if matches!(&**object, Expr::Var(v) if v == var)
                        && (matches!(
                            method.as_str(),
                            "save"
                                | "update"
                                | "fill"
                                | "delete"
                                | "increment"
                                | "decrement"
                                | "touch"
                                | "getKey"
                        ) || self.vars.get(var).is_some_and(
                            |t| matches!(t, Ty::Model(m) if self.has_relation(m, method)),
                        )) =>
                {
                    seen += 1;
                }
                // Checked with `lazy_reads()`: a policy.
                Expr::MethodCall { method, args, .. } | Expr::StaticCall { method, args, .. }
                    if matches!(
                        method.as_str(),
                        "authorize" | "can" | "cannot" | "allows" | "denies"
                    ) =>
                {
                    seen += args
                        .iter()
                        .filter(|a| matches!(&a.value, Expr::Var(v) if v == var))
                        .count();
                }
                e => {
                    if let Some((class, _, args)) = built(e)
                        && is_resource(self.ctx, class)
                    {
                        seen += args
                            .iter()
                            .filter(|a| matches!(&a.value, Expr::Var(v) if v == var))
                            .count();
                    }
                }
            });
        }
        if held.unsure.is_none() {
            held.unsure = known(seen);
        }
        held
    }

    /// What a model expression holds.
    fn held_value(&self, body: &[Stmt], e: &Expr, depth: u8) -> Held {
        match e {
            Expr::Var(v) => self.held_in(body, v, depth + 1),
            Expr::New { .. } => Held {
                created: Some(false),
                ..Held::default()
            },
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if method == "load" || method == "loadMissing" => {
                let mut held = match &**object {
                    // The rest of `$var`'s uses are followed as its own; this one is known.
                    Expr::Var(v) => {
                        let mut h = self.held_in(&without(body, e), v, depth + 1);
                        if h.unsure.is_some() && !self.vars.contains_key(v) {
                            h = Held::unsure("an unknown variable");
                        }
                        h
                    }
                    other => self.held_value(body, other, depth + 1),
                };
                match names(args) {
                    Some(paths) => paths.iter().for_each(|p| held.load(p)),
                    None => held.unsure = Some("load() with constraints".to_owned()),
                }
                held
            }
            Expr::StaticCall { method, .. } | Expr::MethodCall { method, .. }
                if matches!(method.as_str(), "create" | "forceCreate") =>
            {
                Held {
                    created: Some(true),
                    ..Held::default()
                }
            }
            Expr::StaticCall { .. } | Expr::MethodCall { .. } => self.held_query(e),
            _ => Held::unsure("the model comes from another expression"),
        }
    }

    /// A query's models: what its `with()` calls load.
    fn held_query(&self, e: &Expr) -> Held {
        let mut held = Held {
            created: Some(false),
            ..Held::default()
        };
        let mut at = e;
        let mut last = true;
        loop {
            let (method, args, next) = match at {
                Expr::MethodCall {
                    object,
                    method,
                    args,
                    ..
                } => (method.as_str(), args, Some(&**object)),
                Expr::StaticCall { method, args, .. } => (method.as_str(), args, None),
                // `$user->posts()->..`, `$this->..`: where the query starts.
                _ => break,
            };
            // A paginator's own methods.
            if last && matches!(method, "withQueryString" | "appends" | "onEachSide") {
                match next {
                    Some(n) => at = n,
                    None => break,
                }
                continue;
            }
            if last
                && !matches!(
                    method,
                    "get"
                        | "paginate"
                        | "simplePaginate"
                        | "all"
                        | "first"
                        | "firstOrFail"
                        | "find"
                        | "findOrFail"
                        | "sole"
                )
            {
                return Held::unsure(format!("the model comes from `{method}()`"));
            }
            if last {
                last = false;
                match next {
                    Some(n) => at = n,
                    None => break,
                }
                continue;
            }
            match (method, names(args)) {
                ("with", Some(paths)) => paths.iter().for_each(|p| held.load(p)),
                ("with", None) => return Held::unsure("with() with constraints"),
                (m, _) if QUERY.contains(&m) => {}
                // A relation the query starts from.
                (_, _) if args.is_empty() && matches!(next, Some(Expr::Var(_))) => {}
                (m, _) => return Held::unsure(format!("`{m}()` in the query")),
            }
            match next {
                Some(n) => at = n,
                None => break,
            }
        }
        held
    }

    /// Code run on the way (the model's own class, observers, policies, form requests) that reads
    /// one of the model's relations, which loads it.
    fn lazy_reads(&self, model: &str) -> Option<String> {
        let app = self.ctx.app?;
        let m = app.model(model)?;
        let mut files: Vec<String> = app
            .facts
            .app_php_files()
            .into_iter()
            .filter(|f| {
                ["/Policies/", "/Observers/", "/Requests/", "/Listeners/"]
                    .iter()
                    .any(|d| f.contains(d))
            })
            .collect();
        files.extend(app.facts.class_file(&m.class));
        for file in files {
            let parsed = app.facts.parse(&file)?;
            for c in &parsed.classes {
                if let Some(p) = c
                    .properties
                    .iter()
                    .find(|p| p.name == "with" || p.name == "withCount")
                {
                    return Some(format!("`{}::${}`", c.fqn, p.name));
                }
                for method in &c.methods {
                    let mut hit = None;
                    for s in &method.body {
                        php::visit_stmt(s, &mut |e| {
                            if let Expr::Prop { name, .. } = e
                                && m.relations.iter().any(|r| r.php_name == *name)
                            {
                                hit = Some(name.clone());
                            }
                        });
                    }
                    if let Some(name) = hit {
                        return Some(format!("`{}::{}()` reads `->{name}`", c.fqn, method.name));
                    }
                }
            }
        }
        None
    }
}

/// Query methods that load no relation.
const QUERY: &[&str] = &[
    "all",
    "doesntHave",
    "find",
    "findOrFail",
    "first",
    "firstOrFail",
    "get",
    "has",
    "inRandomOrder",
    "latest",
    "limit",
    "oldest",
    "orWhere",
    "orWhereNull",
    "orderBy",
    "orderByDesc",
    "query",
    "skip",
    "sole",
    "take",
    "when",
    "where",
    "whereBetween",
    "whereDate",
    "whereHas",
    "whereIn",
    "whereNot",
    "whereNotIn",
    "whereNotNull",
    "whereNull",
];

/// Where a value of `toArray()` is translated.
struct Place<'a> {
    var: &'a str,
    model: &'a str,
    held: &'a Held,
    /// `toArray()`'s parameter.
    request: Option<&'a str>,
    /// The properties `toArray()` reads: reading a relation loads it.
    reads: BTreeSet<String>,
    depth: u8,
}

fn resource_name(e: &Expr) -> bool {
    matches!(e, Expr::StaticCall { class, .. } if class.contains("Resource"))
}

/// `$this->whenLoaded(..)`'s arguments.
fn when_loaded(e: &Expr) -> Option<&[php::Arg]> {
    match e {
        Expr::MethodCall {
            object,
            method,
            args,
            ..
        } if method == "whenLoaded" && php::is_this(object) => Some(args),
        _ => None,
    }
}

/// `$this->name` or `$this->resource->name`.
fn this_prop(e: &Expr) -> Option<&str> {
    let Expr::Prop { object, name, .. } = e else {
        return None;
    };
    let own = php::is_this(object)
        || matches!(&**object, Expr::Prop { object, name, .. } if name == "resource" && php::is_this(object));
    own.then_some(name.as_str())
}

/// The properties an array of `toArray()` reads.
fn reads_of(items: &[php::ArrayItem]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for i in items {
        php::visit_expr(&i.value, &mut |e| {
            if let Some(name) = this_prop(e) {
                out.insert(name.to_owned());
            }
        });
    }
    out
}

/// The statements without the one that assigns `value`.
fn without(body: &[Stmt], value: &Expr) -> Vec<Stmt> {
    body.iter()
        .filter(|s| !matches!(s, Stmt::Expr(_, Expr::Assign { value: v, .. }) if **v == *value))
        .cloned()
        .collect()
}
