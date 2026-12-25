//! `adapter_call`: a package's API called on a model in a handler body
//! (`$order->attachLabel('urgent', 3);`, the model's class using the package's trait). The
//! package has no Rust counterpart, so the call goes to the PHP app through the bridge: the
//! generator writes the call into the adapter manifest (`cognate/bridge-adapters.json`,
//! `cognate.bridge-adapters/1`, docs/bridge.md), from which `cargo cognate bridge adapters` writes
//! the PHP adapter class, and the Rust body calls it with `crate::bridge::call(..)`.
//!
//! What is wired: a statement whose result PHP drops, on a model variable, with arguments that
//! are text, integers, floats, booleans or models with a morph alias, in a handler none of whose
//! routes has a session. A route with a session may have a logged-in user, whom the package may
//! read (`auth()->user()`); running the call as that user needs `acting_as` with the request's
//! `PhpUser`, which isn't wired yet, so there the call stays a gap rather than run as a guest.

use std::cell::RefCell;
use std::collections::BTreeMap;

use super::{E, Mode, S, T, Ty};
use crate::ir::FieldType;
use crate::names;
use crate::php::{self, Expr};
use crate::report::{Bridge, GapClass};

/// Eloquent's own model methods: a call of one of these isn't a package's.
const ELOQUENT: &[&str] = &[
    "save",
    "savequietly",
    "update",
    "updatequietly",
    "delete",
    "deletequietly",
    "forcedelete",
    "restore",
    "push",
    "touch",
    "fill",
    "forcefill",
    "increment",
    "decrement",
    "refresh",
    "fresh",
    "load",
    "loadmissing",
    "loadcount",
    "toarray",
    "tojson",
    "getkey",
    "getattribute",
    "setattribute",
    "replicate",
    "is",
    "isnot",
    "relationloaded",
    "getrelation",
    "setrelation",
    "makehidden",
    "makehiddenif",
    "makevisible",
    "makevisibleif",
    "sethidden",
    "setvisible",
    "mergehidden",
    "mergevisible",
    "append",
    "setappends",
    "mergeappends",
    "only",
    "getmorphclass",
    "gettable",
    "newquery",
];

/// The adapter calls the handlers make, collected for the manifest and the report.
#[derive(Debug, Default)]
pub struct Adapters {
    /// The handler being translated: its report unit, and whether none of its routes has a
    /// session (the `web` group).
    pub scope: RefCell<Option<(String, bool)>>,
    pub uses: RefCell<Vec<AdapterUse>>,
}

/// One package call, wired.
#[derive(Debug, Clone)]
pub struct AdapterUse {
    /// The handler unit (`handler:Class@method`).
    pub unit: String,
    /// `file:line` of the call.
    pub location: String,
    /// The package (`vendor/name`, from the app's `composer.json` when it lists it).
    pub package: String,
    /// The PHP trait the method comes from.
    pub source_trait: String,
    pub service: String,
    pub class: String,
    pub method: AdapterMethod,
    /// Why the call goes to PHP (a package model's write: the events the package fires), for
    /// the report (v0.11).
    pub evidence: Option<String>,
}

/// A method of a generated adapter: `call.on` a model parameter, then the chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterMethod {
    pub name: String,
    /// The receiver: (parameter, model class).
    pub receiver: (String, String),
    /// `(method, parameters it passes)`, in call order.
    pub chain: Vec<(String, Vec<String>)>,
    /// Every parameter after the receiver: (name, manifest type).
    pub params: Vec<(String, String)>,
    /// A static call on this class instead of a model parameter (`call.on.class`, v0.11).
    pub on_class: Option<String>,
    /// The call's value, of this manifest type (`returns.kind: value`); `None`: dropped.
    pub returns: Option<String>,
}

impl T<'_, '_> {
    /// `$model->packageMethod(..)->..;` as a statement: a bridge call to a generated adapter, a
    /// gap that says why it can't be one, or `None` when it isn't a package call.
    pub(super) fn package_call(&mut self, line: u32, e: &Expr) -> Option<Option<Vec<S>>> {
        let app = self.ctx.app?;
        if self.ctx.mode != Mode::Handler {
            return None;
        }
        let mut chain: Vec<(&str, &[php::Arg])> = Vec::new();
        let mut cur = e;
        while let Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } = cur
        {
            chain.push((method.as_str(), args.as_slice()));
            cur = object;
        }
        let Expr::Var(var) = cur else {
            return None;
        };
        chain.reverse();
        let first = chain.first()?.0;
        let Some(Ty::Model(model)) = self.vars.get(var).cloned() else {
            return None;
        };
        let m = app.models.get(&model)?.clone();
        let (_, parsed) = app.facts.class(&m.class)?;
        let class = parsed.class(&m.class)?.clone();
        if class.method(first).is_some() || ELOQUENT.contains(&first.to_ascii_lowercase().as_str())
        {
            return None;
        }
        let (app_traits, package_traits): (Vec<&String>, Vec<&String>) =
            class.traits.iter().partition(|t| {
                t.starts_with("App\\")
                    || t.starts_with("Modules\\")
                    || t.starts_with("Illuminate\\")
            });
        // An app trait that declares the method makes it the app's own code.
        for t in app_traits {
            if let Some((_, f)) = app.facts.class(t)
                && f.class(t).is_some_and(|c| c.method(first).is_some())
            {
                return None;
            }
        }
        let [source_trait] = package_traits.as_slice() else {
            return None;
        };
        let source_trait = (*source_trait).clone();
        let package = package_of_namespace(app.facts, &source_trait);
        let construct = format!("->{first}()");
        let location = format!("{}:{line}", self.ctx.file);
        let unwired = |t: &mut Self, why: String| {
            t.gap(line, GapClass::ThirdParty, &construct, why);
            t.gaps.last_mut().expect("the gap just added").bridge = Some(Bridge::AdapterCall);
            Some(None)
        };
        let Some((unit, sessionless)) = app.adapters.scope.borrow().clone() else {
            return unwired(
                self,
                format!(
                    "{package} (`{source_trait}`): a package call outside a route handler isn't wired yet"
                ),
            );
        };
        if !sessionless {
            return unwired(
                self,
                format!(
                    "{package} (`{source_trait}`): a route of this handler has a session (`web`), so the package may read the logged-in user (`auth()->user()`); running the bridge call as that user (`acting_as` with the request's `PhpUser`) isn't wired yet, and the generator doesn't run it as a guest instead"
                ),
            );
        }
        if m.morph_name.contains('\\') {
            return unwired(
                self,
                format!(
                    "{package} (`{source_trait}`): models cross the bridge as `{{type: alias, id}}`, and `{}` has no morph alias (`Relation::enforceMorphMap`); PHP's schema refuses it (php/src/Bridge/Schema/TypeMapper.php:263)",
                    m.class
                ),
            );
        }
        let Some(receiver_id) = self.model_key(&model, var) else {
            return unwired(
                self,
                format!(
                    "{package}: `{}` has no `id` key the bridge can carry",
                    m.class
                ),
            );
        };

        // The arguments, in order: the adapter's parameters after the receiver.
        let receiver = names::snake(var);
        let mut params: Vec<(String, String)> = Vec::new();
        let mut values: Vec<(String, E)> = vec![(
            receiver.clone(),
            E::JsonObject(vec![
                ("type".to_owned(), E::Str(m.morph_name.clone())),
                ("id".to_owned(), receiver_id),
            ]),
        )];
        let mut steps: Vec<(String, Vec<String>)> = Vec::new();
        for (method, args) in &chain {
            if !is_method_name(method) {
                return unwired(self, format!("`{method}` isn't a name the manifest takes"));
            }
            let mut names_here = Vec::new();
            for a in args.iter() {
                if a.name.is_some() || a.spread {
                    return unwired(
                        self,
                        format!("{package}: a named or spread argument isn't wired yet"),
                    );
                }
                let (value, ty) = self.expr(line, &a.value)?;
                let (ty_name, json) = match &ty {
                    Ty::Str => ("string".to_owned(), value),
                    Ty::Int => ("int".to_owned(), value),
                    Ty::Float => ("float".to_owned(), value),
                    Ty::Bool => ("bool".to_owned(), value),
                    Ty::Model(other) => {
                        let Some(om) = app.models.get(other).cloned() else {
                            return unwired(
                                self,
                                format!("{package}: an argument of model `{other}`"),
                            );
                        };
                        let Expr::Var(ov) = &a.value else {
                            return unwired(
                                self,
                                format!("{package}: a model argument that isn't a variable"),
                            );
                        };
                        if om.morph_name.contains('\\') {
                            return unwired(
                                self,
                                format!(
                                    "{package}: `{}` has no morph alias, so it can't cross the bridge (php/src/Bridge/Schema/TypeMapper.php:263)",
                                    om.class
                                ),
                            );
                        }
                        let Some(id) = self.model_key(other, ov) else {
                            return unwired(
                                self,
                                format!(
                                    "{package}: `{}` has no `id` key the bridge can carry",
                                    om.class
                                ),
                            );
                        };
                        (
                            om.class.clone(),
                            E::JsonObject(vec![
                                ("type".to_owned(), E::Str(om.morph_name.clone())),
                                ("id".to_owned(), id),
                            ]),
                        )
                    }
                    other => {
                        return unwired(
                            self,
                            format!(
                                "{package}: an argument of type {other:?} isn't wired yet (text, numbers, booleans and models are)"
                            ),
                        );
                    }
                };
                let name = format!("arg{}", params.len());
                params.push((name.clone(), ty_name));
                values.push((name.clone(), json));
                names_here.push(name);
            }
            steps.push(((*method).to_owned(), names_here));
        }

        // The adapter: one per package, one method per distinct call shape.
        let service = service_name(&package);
        let adapter_class = format!("{}Adapter", names::type_name(&service));
        let shape = AdapterMethod {
            name: String::new(),
            receiver: (receiver.clone(), m.class.clone()),
            chain: steps,
            params,
            on_class: None,
            returns: None,
        };
        let name = {
            let uses = app.adapters.uses.borrow();
            let same = uses.iter().find(|u| {
                u.service == service
                    && AdapterMethod {
                        name: String::new(),
                        ..u.method.clone()
                    } == shape
            });
            match same {
                Some(u) => u.method.name.clone(),
                None => {
                    let taken: Vec<String> = uses
                        .iter()
                        .filter(|u| u.service == service)
                        .map(|u| u.method.name.to_ascii_lowercase())
                        .collect();
                    let mut n = first.to_owned();
                    let mut i = 2;
                    while taken.contains(&n.to_ascii_lowercase()) {
                        n = format!("{first}{i}");
                        i += 1;
                    }
                    n
                }
            }
        };
        let method = AdapterMethod { name, ..shape };
        let call = S::PackageCall {
            service: service.clone(),
            method: method.name.clone(),
            args: E::JsonObject(values),
        };
        let mut uses = app.adapters.uses.borrow_mut();
        if !uses
            .iter()
            .any(|u| u.unit == unit && u.location == location)
        {
            uses.push(AdapterUse {
                unit,
                location,
                package,
                source_trait,
                service,
                class: adapter_class,
                method,
                evidence: None,
            });
        }
        drop(uses);
        self.package_calls += 1;
        Some(Some(vec![call]))
    }

    /// `Auth::guard('name')->check()` / `guest()` / `id()` (and `auth('name')->...`) on a second
    /// session guard. laravel-rust has one session guard per app (laravel-rust-http 0.1.5
    /// `src/auth/mod.rs:503-534`: `AuthConfig::session` panics on a second one), so a PHP app's
    /// other session guards log users in only in PHP: the bridge asks PHP who that guard's user is
    /// for the browser's cookies, as `PhpUser` does for the default one. `None` when it isn't such a
    /// call.
    pub(super) fn guard_call(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::MethodCall {
            object,
            method,
            args,
            ..
        } = e
        else {
            return None;
        };
        let guard_args = match &**object {
            Expr::StaticCall {
                class,
                method: m,
                args,
            } if names::basename(class) == "Auth" && m == "guard" => args,
            Expr::Call(n, args) if n == "auth" => args,
            _ => return None,
        };
        let ask: &'static str = match method.as_str() {
            "user" if args.is_empty() => "user",
            "check" if args.is_empty() => "check",
            "guest" if args.is_empty() => "guest",
            "id" if args.is_empty() => "id",
            "logout" => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "Auth::guard()->logout()",
                    "logging a PHP session guard out writes the PHP app's session, and the bridge only reads it (docs/bridge.md, `PhpUser`: a copy of the store, nothing written back)".to_owned(),
                );
                return Some(None);
            }
            _ => return None,
        };
        let app = self.ctx.app?;
        let Some(Expr::Str(guard)) = Expr::positional(guard_args, 0) else {
            return None;
        };
        let in_function = self.ctx.mode == Mode::Function && ask == "user";
        if !matches!(self.ctx.mode, Mode::Handler | Mode::Middleware) && !in_function {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("Auth::guard()->{method}()"),
                "outside a request".to_owned(),
            );
            return Some(None);
        }
        let checked = session_guard(app.facts, guard);
        // `user()` reads the PHP app's session user through the bridge on every session guard,
        // the default provider's included (the Rust app recognizes a user logged in to PHP with
        // the bridge's RPC, docs/compat.md).
        let checked = match checked {
            Err(why) if ask == "user" && why.contains("first provider") => Ok(()),
            other => other,
        };
        if ask == "user" {
            let Some(class) = guard_model(app.facts, guard) else {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "Auth::guard()->user()",
                    format!("`{guard}`'s provider model isn't a class constant in config/auth.php"),
                );
                return Some(None);
            };
            if let Err(why) = checked {
                self.gap(line, GapClass::NotYet, "Auth::guard()->user()", why);
                return Some(None);
            }
            if self.ctx.mode == Mode::Handler {
                self.needs_request = true;
            }
            if in_function {
                app.request_context.set(true);
            }
            app.php_guards.borrow_mut().insert(guard.clone());
            app.guard_classes.borrow_mut().insert(class.clone());
            return Some(Some((
                E::App(Box::new(super::AppE::GuardUser {
                    guard: guard.clone(),
                    class,
                    in_request: !in_function,
                })),
                Ty::Opt(Box::new(Ty::PhpUser)),
            )));
        }
        match checked {
            Ok(()) => {}
            Err(why) => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    &format!("Auth::guard()->{method}()"),
                    why,
                );
                return Some(None);
            }
        }
        if self.ctx.mode == Mode::Handler {
            self.needs_request = true;
        }
        app.php_guards.borrow_mut().insert(guard.clone());
        let ty = if ask == "id" { Ty::Json } else { Ty::Bool };
        Some(Some((
            E::App(Box::new(super::AppE::PhpGuard {
                guard: guard.clone(),
                ask,
            })),
            ty,
        )))
    }

    /// The model variable's `id` as a JSON value, when its key is an integer or text.
    fn model_key(&self, model: &str, var: &str) -> Option<E> {
        let (_, ft, nullable) = self
            .ctx
            .fields
            .get(model)?
            .iter()
            .find(|(n, _, _)| n == "id")?;
        if *nullable {
            return None;
        }
        let ty = match ft {
            FieldType::I64 | FieldType::I32 => Ty::Int,
            FieldType::Text | FieldType::Uuid => Ty::Str,
            _ => return None,
        };
        Some(E::Field(
            Box::new(E::Var(var.to_owned(), Ty::Model(model.to_owned()))),
            "id".to_owned(),
            ty,
        ))
    }
}

/// Whether translated statements make a package call (`S::PackageCall`), at any depth.
pub fn calls_package(stmts: &[S]) -> bool {
    stmts.iter().any(|s| match s {
        S::PackageCall { .. } => true,
        S::If {
            branches,
            otherwise,
        } => {
            branches.iter().any(|(_, b)| calls_package(b))
                || otherwise.as_deref().is_some_and(calls_package)
        }
        S::LetSome { otherwise, .. } => calls_package(otherwise),
        S::ForEach { body, .. } | S::InTenant { body, .. } => calls_package(body),
        S::App(a) => match &**a {
            super::AppS::InTenant { body, .. } => calls_package(body),
            _ => false,
        },
        _ => false,
    })
}

/// Serialize the calls a target emitted. Omit the file when there are none.
pub fn manifest_text(uses: &[AdapterUse]) -> Option<String> {
    if uses.is_empty() {
        return None;
    }
    Some(serde_json::to_string_pretty(&manifest(uses)).expect("adapter manifest") + "\n")
}

/// The adapter manifest (`cognate.bridge-adapters/1`, docs/bridge.md) for the wired calls: one
/// adapter per package, one method per distinct call shape.
pub fn manifest(uses: &[AdapterUse]) -> serde_json::Value {
    let mut adapters: BTreeMap<&str, (String, String, Vec<serde_json::Value>)> = BTreeMap::new();
    let mut seen: BTreeMap<(&str, &str), ()> = BTreeMap::new();
    for u in uses {
        let entry = adapters
            .entry(u.service.as_str())
            .or_insert_with(|| (u.class.clone(), u.package.clone(), Vec::new()));
        if seen
            .insert((u.service.as_str(), u.method.name.as_str()), ())
            .is_some()
        {
            continue;
        }
        let mut params = if u.method.on_class.is_some() {
            Vec::new()
        } else {
            vec![serde_json::json!({
                "name": u.method.receiver.0,
                "type": u.method.receiver.1,
            })]
        };
        for (name, ty) in &u.method.params {
            params.push(serde_json::json!({ "name": name, "type": ty }));
        }
        let chain: Vec<serde_json::Value> = u
            .method
            .chain
            .iter()
            .map(|(m, args)| {
                let args: Vec<serde_json::Value> = args
                    .iter()
                    .map(|a| serde_json::json!({ "param": a }))
                    .collect();
                if args.is_empty() {
                    serde_json::json!({ "method": m })
                } else {
                    serde_json::json!({ "method": m, "args": args })
                }
            })
            .collect();
        let chain_text = u
            .method
            .chain
            .iter()
            .map(|(m, _)| format!("->{m}()"))
            .collect::<String>();
        let (description, on) = match &u.method.on_class {
            Some(class) => (
                format!(
                    "`{class}::{}`, a write to a model of `{}` (its events run in PHP), as the app called it; the key of the row back.",
                    chain_text.trim_start_matches("->"),
                    u.package
                ),
                serde_json::json!({ "class": class }),
            ),
            None => (
                format!(
                    "`{}` on a model, as the app's handler called it (`{chain_text}`).",
                    u.source_trait
                ),
                serde_json::json!({ "param": u.method.receiver.0 }),
            ),
        };
        let returns = match &u.method.returns {
            Some(t) => serde_json::json!({ "kind": "value", "type": t }),
            None => serde_json::json!({ "kind": "void" }),
        };
        entry.2.push(serde_json::json!({
            "name": u.method.name,
            "description": description,
            "source": u.location,
            "params": params,
            "call": {
                "on": on,
                "chain": chain,
            },
            "returns": returns,
        }));
    }
    let adapters: Vec<serde_json::Value> = adapters
        .into_iter()
        .map(|(service, (class, package, methods))| {
            serde_json::json!({
                "service": service,
                "class": class,
                "package": package,
                "methods": methods,
            })
        })
        .collect();
    serde_json::json!({
        "format": "cognate.bridge-adapters/1",
        "namespace": "App\\Cognate\\Adapters",
        "adapters": adapters,
    })
}

/// The Composer package a namespace belongs to: the app's `composer.json` `require` entry whose
/// name is the namespace's first two segments in kebab case (`Acme\Attachments` →
/// `acme/attachments`), else those segments as written.
pub(super) fn package_of_namespace(facts: &crate::facts::Facts, fqn: &str) -> String {
    let segments: Vec<&str> = fqn.split('\\').filter(|s| !s.is_empty()).collect();
    let guess = segments
        .iter()
        .take(2)
        .map(|s| names::snake(s).replace('_', "-"))
        .collect::<Vec<_>>()
        .join("/");
    let required = std::fs::read_to_string(facts.app_dir.join("composer.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|c| c.get("require").and_then(|r| r.as_object()).cloned())
        .is_some_and(|r| r.contains_key(&guess));
    if required {
        guess
    } else {
        segments
            .iter()
            .take(2)
            .copied()
            .collect::<Vec<_>>()
            .join("\\")
    }
}

/// An array literal's value under a string key.
pub(super) fn item<'e>(e: &'e Expr, key: &str) -> Option<&'e Expr> {
    let Expr::Array(items) = e else {
        return None;
    };
    items
        .iter()
        .find(|i| matches!(&i.key, Some(Expr::Str(k)) if k == key))
        .map(|i| &i.value)
}

/// Whether `guard` is a session guard of `config/auth.php` other than the one the Rust app's own
/// session guard stands for: those log users in only in the PHP app. The Rust app's guard logs
/// in the model of the first provider (`models.rs`'s `auth_model`, `with_auth`), so a guard on
/// that provider is the Rust app's own, whichever guard is PHP's default.
/// The model class of a guard's user provider in config/auth.php (`'model' => User::class`, or
/// `env('AUTH_MODEL', User::class)`, whose default is what PHP reads without the variable).
fn guard_model(facts: &crate::facts::Facts, guard: &str) -> Option<String> {
    let file = facts.parse("config/auth.php")?;
    let config = file.returned()?;
    let provider = match item(item(item(config, "guards")?, guard)?, "provider")? {
        Expr::Str(s) => s.clone(),
        _ => return None,
    };
    let model = item(item(item(config, "providers")?, &provider)?, "model")?;
    let class = match model {
        Expr::ClassName(c) | Expr::Str(c) => c.clone(),
        Expr::Call(n, a) if n == "env" => match Expr::positional(a, 1)? {
            Expr::ClassName(c) | Expr::Str(c) => c.clone(),
            _ => return None,
        },
        _ => return None,
    };
    Some(class.trim_start_matches('\\').to_owned())
}

fn session_guard(facts: &crate::facts::Facts, guard: &str) -> Result<(), String> {
    let file = facts.parse("config/auth.php").ok_or_else(|| {
        "config/auth.php isn't in the app, so the guard's driver isn't known".to_owned()
    })?;
    let config = file
        .returned()
        .ok_or_else(|| "config/auth.php returns no array".to_owned())?;
    let own_provider = match item(config, "providers") {
        Some(Expr::Array(items)) => items.first().and_then(|i| match &i.key {
            Some(Expr::Str(k)) => Some(k.clone()),
            _ => None,
        }),
        _ => None,
    };
    let entry = item(config, "guards").and_then(|g| item(g, guard));
    let provider = entry
        .and_then(|g| item(g, "provider"))
        .and_then(|p| match p {
            Expr::Str(s) => Some(s.clone()),
            _ => None,
        });
    if provider.is_some() && provider == own_provider {
        return Err(format!(
            "`{guard}` uses the first provider's model. The generator cannot translate this guard operation here."
        ));
    }
    let driver = entry.and_then(|g| item(g, "driver"));
    match driver {
        Some(Expr::Str(d)) if d == "session" => Ok(()),
        Some(Expr::Str(d)) => Err(format!(
            "`{guard}` uses the `{d}` driver; only session guards are asked through the bridge"
        )),
        _ => Err(format!(
            "`{guard}` isn't a guard of config/auth.php with a literal driver"
        )),
    }
}

/// Why PHP's default guard, which `auth`, `guest` and `verified` ask, isn't a session guard: a token
/// guard finds its user in the request, and the generated app knows only the session's. `None` when
/// it is one, as in Laravel's own config/auth.php.
pub(crate) fn no_session_by_default(facts: &crate::facts::Facts) -> Option<String> {
    let file = facts.parse("config/auth.php")?;
    let config = file.returned()?;
    let guard = match item(config, "defaults").and_then(|d| item(d, "guard")) {
        None => "web",
        Some(Expr::Str(guard)) => guard,
        Some(Expr::Call(n, args)) if n == "env" => match Expr::positional(args, 1) {
            Some(Expr::Str(guard)) => guard,
            _ => return Some("config/auth.php takes the default guard from the environment, without a default of its own".to_owned()),
        },
        Some(_) => return Some("config/auth.php computes the default guard".to_owned()),
    };
    match item(config, "guards").and_then(|g| item(g, guard)) {
        // Laravel's own config/auth.php has a `web` guard under the app's.
        None if guard == "web" => None,
        None => Some(format!(
            "the default guard `{guard}` isn't in config/auth.php"
        )),
        Some(entry) => match item(entry, "driver") {
            Some(Expr::Str(driver)) if driver == "session" => None,
            Some(Expr::Str(driver)) => Some(format!(
                "the default guard `{guard}` uses the `{driver}` driver, and the generated app knows only the session's user"
            )),
            _ => Some(format!(
                "the driver of the default guard `{guard}` isn't literal in config/auth.php"
            )),
        },
    }
}

/// The name of PHP's default guard, where [`no_session_by_default`] finds a session guard.
pub(crate) fn default_guard(facts: &crate::facts::Facts) -> String {
    let named = facts.parse("config/auth.php").and_then(|file| {
        let guard = item(item(file.returned()?, "defaults")?, "guard")?;
        match guard {
            Expr::Str(guard) => Some(guard.clone()),
            Expr::Call(n, args) if n == "env" => match Expr::positional(args, 1) {
                Some(Expr::Str(guard)) => Some(guard.clone()),
                _ => None,
            },
            _ => None,
        }
    });
    named.unwrap_or_else(|| "web".to_owned())
}

/// Why the remember cookie isn't the one the generated app writes and reads: the `web` guard's,
/// kept for Laravel's 400 days.
pub(super) fn other_recaller(facts: &crate::facts::Facts) -> Option<String> {
    let file = facts.parse("config/auth.php")?;
    let config = file.returned()?;
    let guard = match item(config, "defaults").and_then(|d| item(d, "guard")) {
        None => "web",
        Some(Expr::Str(guard)) => guard,
        Some(Expr::Call(n, args)) if n == "env" => match Expr::positional(args, 1) {
            Some(Expr::Str(guard)) => guard,
            _ => "",
        },
        Some(_) => "",
    };
    if guard != "web" {
        return Some("the remember cookie of a default guard other than `web`".to_owned());
    }
    item(config, "guards")
        .and_then(|g| item(g, guard))
        .and_then(|g| item(g, "remember"))
        .map(|_| {
            "config/auth.php gives the guard's remember cookie a lifetime (`remember`)".to_owned()
        })
}

/// A bridge service name for a package: `[a-z][a-z0-9_]{0,63}`.
pub(super) fn service_name(package: &str) -> String {
    let mut s: String = package
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    while s.contains("__") {
        s = s.replace("__", "_");
    }
    let s = s.trim_matches('_').to_owned();
    let s = if s.starts_with(|c: char| c.is_ascii_lowercase()) {
        s
    } else {
        format!("p_{s}")
    };
    s.chars().take(64).collect()
}

/// A method name the manifest accepts: letters, digits and `_`, starting with a letter, not `__*`.
fn is_method_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}
