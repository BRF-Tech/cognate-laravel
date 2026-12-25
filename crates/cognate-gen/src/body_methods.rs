//! A model's own methods (generators v0.8): `$order->isPaid()`, `$order->remaining($now)`, where
//! the method is one the model class declares (not a relation, a scope or an accessor). The method
//! is translated once into one of the app's functions (`src/app_code.rs`) that takes the model as
//! its first parameter: its `$this` is that parameter, so `$this->status` reads a field,
//! `$this->save()` writes the model (passed `&mut`, as PHP shares the object) and
//! `$this->other()` is the same rule again.
//!
//! Since v0.10 `$model?->method(..)` on a model that may be null runs the method on the model
//! when it is there and gives `null` otherwise (a method that returns a model that may be null
//! gives that model or `null`).

use super::app::AppE;
use super::{E, T, Ty};
use crate::php::{self, Expr};
use crate::report::GapClass;

/// The parameter a model method's `$this` becomes.
const THIS: &str = "cognate_this";

/// The model inside `$x?->method()` (the binding `AppE::OptChain` renders).
const OF: &str = "cognate_of";

/// Whether a translated call passes the model in `var` as `&mut` (the function writes it).
fn writes(e: &E, var: &str) -> bool {
    match e {
        E::App(a) => match &**a {
            AppE::Call { args, .. } => args.iter().any(|x| writes(x, var)),
            AppE::RefMut { var: v, .. } => v == var,
            _ => false,
        },
        _ => false,
    }
}

impl T<'_, '_> {
    /// `$model->method(..);` as a statement, the result dropped: a method the model's class
    /// declares (not static, not a scope, an accessor or a relation), in a variable that holds the
    /// model (generators v0.12: `$ferry->forgetTimetable();`, a `void` method that forgets a cache
    /// key).
    pub(super) fn model_method_shape(&self, e: &Expr) -> bool {
        let Expr::MethodCall {
            object,
            method,
            nullsafe: false,
            ..
        } = e
        else {
            return false;
        };
        let Expr::Var(v) = &**object else {
            return false;
        };
        let Some(Ty::Model(model)) = self.vars.get(v) else {
            return false;
        };
        let Some(app) = self.ctx.app else {
            return false;
        };
        let Some(class) = self
            .ctx
            .structs
            .iter()
            .find(|(_, s)| s.as_str() == model.as_str())
            .map(|(c, _)| c.clone())
        else {
            return false;
        };
        let Some((_, parsed)) = app.facts.class(&class) else {
            return false;
        };
        let lower = method.to_ascii_lowercase();
        parsed
            .class(&class)
            .and_then(|c| c.method(method))
            .is_some_and(|m| {
                !m.is_static
                    && !lower.starts_with("scope")
                    && !((lower.starts_with("get") || lower.starts_with("set"))
                        && lower.ends_with("attribute"))
                    && !returns_relation(m)
            })
    }

    /// `$model->method(..)` of a method the model class declares, or `$model?->method(..)` on a
    /// model that may be null; `None` otherwise.
    pub(super) fn model_method(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::MethodCall {
            object,
            method,
            args,
            nullsafe,
        } = e
        else {
            return None;
        };
        let Expr::Var(v) = &**object else {
            return None;
        };
        // `$m->method()` on a model that may be null (v0.12): PHP throws `Error` ("Call to a
        // member function m() on null") before it evaluates the arguments, else runs the method.
        let plain_on_opt = matches!(
            (self.vars.get(v), *nullsafe),
            (Some(Ty::OptModel(_)), false)
        );
        match (self.vars.get(v).cloned(), *nullsafe || plain_on_opt) {
            (Some(Ty::Model(model)), false) => self.model_method_on(line, v, &model, method, args),
            (Some(Ty::OptModel(model)), true) => {
                self.model_method_on(line, v, &model, method, &[])?;
                // The method is one of the model's: run it on the model when there is one.
                let saved = self.vars.insert(OF.to_owned(), Ty::Model(model.clone()));
                let out = self.model_method_on(line, OF, &model, method, args);
                match saved {
                    Some(t) => {
                        self.vars.insert(OF.to_owned(), t);
                    }
                    None => {
                        self.vars.remove(OF);
                    }
                }
                let Some((body, ty)) = out? else {
                    return Some(None);
                };
                if writes(&body, OF) {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "?-> call of a model method that writes the model",
                        format!("`${v}?->{method}()`"),
                    );
                    return Some(None);
                }
                let of = Box::new(E::Var(v.clone(), Ty::OptModel(model)));
                if plain_on_opt {
                    let chain = E::App(Box::new(AppE::OptChain {
                        of,
                        body: Box::new(body),
                    }));
                    return Some(Some((
                        E::App(Box::new(AppE::Php {
                            op: "must_some",
                            args: vec![chain, E::Str(method.clone())],
                        })),
                        ty,
                    )));
                }
                Some(Some(match ty {
                    // Already optional: `null` when the model is missing, else what it gives.
                    Ty::OptModel(_) | Ty::Opt(_) => (
                        E::App(Box::new(AppE::OptThen {
                            of,
                            body: Box::new(body),
                        })),
                        ty,
                    ),
                    Ty::Model(m) => (
                        E::App(Box::new(AppE::OptChain {
                            of,
                            body: Box::new(body),
                        })),
                        Ty::OptModel(m),
                    ),
                    other => (
                        E::App(Box::new(AppE::OptChain {
                            of,
                            body: Box::new(body),
                        })),
                        Ty::Opt(Box::new(other)),
                    ),
                }))
            }
            _ => None,
        }
    }

    /// `$v->method(..)` on the model `model` in `v`: the method translated once into one of the
    /// app's functions. With `args` empty and `v` a model that may be null, only tells whether
    /// the method is one of the model's (`Some(None)`, nothing translated).
    fn model_method_on(
        &mut self,
        line: u32,
        v: &str,
        model: &str,
        method: &str,
        args: &[php::Arg],
    ) -> Option<Option<(E, Ty)>> {
        let probe = !matches!(self.vars.get(v), Some(Ty::Model(_)));
        let app = self.ctx.app?;
        let class = self
            .ctx
            .structs
            .iter()
            .find(|(_, s)| s.as_str() == model)
            .map(|(c, _)| c.clone())?;
        let (file, parsed) = app.facts.class(&class)?;
        let c = parsed.class(&class)?;
        let m = c.method(method)?;
        // Relations, scopes and accessors have their own rules; a static method isn't called on
        // an object here.
        let lower = method.to_ascii_lowercase();
        if m.is_static
            || lower.starts_with("scope")
            || (lower.starts_with("get") && lower.ends_with("attribute"))
            || (lower.starts_with("set") && lower.ends_with("attribute"))
            || returns_relation(m)
        {
            return None;
        }
        if probe {
            return Some(None);
        }
        let key = format!("{class}::{method}");
        {
            let mut overrides = app.overrides.borrow_mut();
            if let std::collections::btree_map::Entry::Vacant(slot) = overrides.entry(key) {
                let mut rewritten = m.clone();
                for s in &mut rewritten.body {
                    php::rewrite_stmt(s, &mut |x| {
                        if matches!(x, Expr::Var(n) if n == "this") {
                            *x = Expr::Var(THIS.to_owned());
                        } else if let Expr::Closure(f) = x
                            && !f.arrow
                            && f.uses.iter().any(|u| u == "this")
                        {
                            f.uses.retain(|u| u != "this");
                            f.uses.push(THIS.to_owned());
                        }
                    });
                }
                rewritten.params.insert(
                    0,
                    php::Param {
                        name: THIS.to_owned(),
                        hint: Some(class.clone()),
                        union: false,
                        nullable: false,
                        default: None,
                        variadic: false,
                        by_ref: false,
                        promoted: None,
                        readonly: false,
                        doc: None,
                        attributes: Vec::new(),
                    },
                );
                // The class as the function's owner, without its other methods: a model's
                // mutators change its attributes, not state the function keeps.
                let mut owner = c.clone();
                owner.methods.retain(|x| x.name == m.name);
                slot.insert((file, owner, rewritten));
            }
        }
        let mut call_args = vec![php::Arg {
            name: None,
            value: Expr::Var(v.to_owned()),
            spread: false,
        }];
        call_args.extend(args.iter().cloned());
        Some(self.call_app(line, &class, method, &call_args, None))
    }
}

/// Whether a method returns one of Eloquent's relations (`return $this->hasMany(..)`).
fn returns_relation(m: &php::FunctionLike) -> bool {
    if let Some(r) = &m.returns
        && r.trim_start_matches('\\')
            .starts_with("Illuminate\\Database\\Eloquent\\Relations\\")
    {
        return true;
    }
    matches!(m.body.as_slice(), [php::Stmt::Return(_, Some(Expr::MethodCall { object, method, .. }))]
        if php::is_this(object) && matches!(method.as_str(),
            "hasOne" | "hasMany" | "belongsTo" | "belongsToMany" | "morphTo" | "morphMany"
            | "morphOne" | "morphToMany" | "morphedByMany" | "hasManyThrough" | "hasOneThrough"))
}
