//! `try`/`catch` and PHP's exceptions as values (generators v0.8).
//!
//! A `try` block is translated where it stands: its statements run in an `async` block whose
//! error is the PHP exception the block threw; each `catch` tests that exception's classes
//! (`Exception::caught`: what PHP's `catch` sees, before Laravel's `prepareException`) in PHP's
//! order, and an exception no `catch` takes goes on up unchanged. The variables the block
//! declares come out of it as PHP leaves them for the code after the statement.
//!
//! A `catch` names PHP's own exception classes, the app's, or the framework classes both targets'
//! runtimes raise and tell apart (`exceptions::FRAMEWORK_CATCHABLE`: a model that wasn't found,
//! `abort()`'s, the database errors the runtimes model, a failed validation, a missing login).
//! An error the generated code didn't raise as PHP's (a database error the runtime doesn't
//! model, which PHP raises as a `QueryException`) answers `501` at the first `catch` that names
//! `QueryException`, `PDOException` or `RuntimeException` (`exceptions::FOREIGN_SENSITIVE`),
//! where PHP would or might catch it; `catch (Exception)` and `catch (Throwable)` take it, as
//! PHP's do.
//!
//! Only the shapes whose control flow is PHP's in Rust as well are translated: no `finally`, no
//! `return`, `break` or `continue` inside the `try` block, and every `catch` ends by throwing or
//! returning (then the variables the block declares are set wherever the code goes on).
//!
//! An exception is a value too (`Ty::Exc`): `new X(..)` of PHP's or the app's exception classes
//! with any arguments the body rules translate, a function that returns one, `$e->getMessage()`,
//! the app class's getters and `instanceof`. `throw $e` of the caught exception rethrows the
//! error as it came, so Laravel renders it as PHP does.

use std::collections::BTreeSet;

use super::{AppE, AppS, E, S, T, Ty};
use crate::names;
use crate::php::{self, Expr, Stmt};
use crate::report::GapClass;

/// A `try` statement.
#[derive(Debug, Clone, PartialEq)]
pub struct TryS {
    /// Variables the block declares that the code after it reads, with their types: the block
    /// gives them back.
    pub declared: Vec<(String, Ty)>,
    pub body: Vec<S>,
    pub catches: Vec<CatchS>,
    /// The Rust variable that holds the error inside the catches (a rethrow returns it).
    pub error: String,
    /// The app's models (Rust struct, PHP class), for PHP's message of a model that wasn't
    /// found (`ModelNotFoundException::setModel`).
    pub models: Vec<(String, String)>,
}

/// One `catch (A | B $e)`.
#[derive(Debug, Clone, PartialEq)]
pub struct CatchS {
    pub classes: Vec<String>,
    pub var: Option<String>,
    pub body: Vec<S>,
    /// The catch names one of [`crate::exceptions::FOREIGN_SENSITIVE`]: an error the generated
    /// code didn't raise as PHP's answers `501` here, before the classes are tested (the catches
    /// run in PHP's order, so it never falls through to a later one).
    pub foreign_fails_closed: bool,
}

/// An exception as a value.
#[derive(Debug, Clone, PartialEq)]
pub enum ExcE {
    /// `new X(..)`: the class chain, the message, the app class's promoted properties (as JSON
    /// values); `raise`: thrown where it is built (a `laravel::Error`), else the PHP view.
    New {
        classes: Vec<String>,
        message: E,
        props: Vec<(String, E)>,
        raise: bool,
    },
    /// `throw $x` of an exception value.
    Raise(E),
    /// `$e->getMessage()`.
    Message(E),
    /// An app exception class's getter: the property, as text or as an integer.
    Prop { of: E, name: String, int: bool },
    /// `$e instanceof X`.
    Is { of: E, class: String },
}

/// The class chain of PHP's own exception `class` or the app's, nearest first.
pub fn exception_chain(facts: &crate::facts::Facts, class: &str) -> Option<Vec<String>> {
    crate::exceptions::app_exception(facts, class)
        .ok()
        .map(|e| e.classes)
}

/// The class chain of an exception class a `catch` may name: PHP's own, the app's, or one of the
/// framework's ([`crate::exceptions::FRAMEWORK_CATCHABLE`], which `new` can't build).
pub fn catchable_chain(facts: &crate::facts::Facts, class: &str) -> Option<Vec<String>> {
    exception_chain(facts, class).or_else(|| {
        crate::exceptions::framework_catchable(class)
            .map(|chain| chain.iter().map(|c| (*c).to_owned()).collect())
    })
}

/// Whether a statement list leaves the enclosing block early (outside closures).
fn leaves_early(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::Return(..) | Stmt::Break(_) | Stmt::Continue(_) => true,
        Stmt::If {
            branches,
            otherwise,
            ..
        } => {
            branches.iter().any(|(_, b)| leaves_early(b))
                || otherwise.as_deref().is_some_and(leaves_early)
        }
        Stmt::Try {
            body,
            catches,
            finally,
            ..
        } => {
            leaves_early(body)
                || catches.iter().any(|c| leaves_early(&c.body))
                || finally.as_deref().is_some_and(leaves_early)
        }
        // A loop's own `break`/`continue` stay inside it; a `return` doesn't.
        Stmt::Foreach { body, .. } | Stmt::While { body, .. } => returns(body),
        _ => false,
    })
}

fn returns(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::Return(..) => true,
        Stmt::If {
            branches,
            otherwise,
            ..
        } => branches.iter().any(|(_, b)| returns(b)) || otherwise.as_deref().is_some_and(returns),
        Stmt::Foreach { body, .. } | Stmt::While { body, .. } => returns(body),
        Stmt::Try {
            body,
            catches,
            finally,
            ..
        } => {
            returns(body)
                || catches.iter().any(|c| returns(&c.body))
                || finally.as_deref().is_some_and(returns)
        }
        _ => false,
    })
}

impl T<'_, '_> {
    /// `try { .. } catch (..) { .. }`, or `None` when `s` isn't one.
    pub(super) fn try_stmt(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        let Stmt::Try {
            body,
            catches,
            finally,
            ..
        } = s
        else {
            return None;
        };
        let line = s.line();
        let facts = self.ctx.app?.facts;
        if finally.is_some() {
            self.gap(line, GapClass::NotYet, "try/finally", String::new());
            return Some(None);
        }
        if leaves_early(body) {
            self.gap(
                line,
                GapClass::NotYet,
                "`return`, `break` or `continue` inside a try block",
                String::new(),
            );
            return Some(None);
        }
        for c in catches {
            if !super::php_leaves(&c.body) {
                self.gap(
                    c.body.first().map_or(line, Stmt::line),
                    GapClass::NotYet,
                    "catch block that goes on after the try statement",
                    "only a catch that ends by throwing or returning is translated".to_owned(),
                );
                return Some(None);
            }
        }
        let mut classes_of = Vec::new();
        for c in catches {
            let mut list = Vec::new();
            for class in &c.classes {
                let class = class.trim_start_matches('\\').to_owned();
                if !matches!(class.as_str(), "Throwable" | "Exception" | "Error")
                    && catchable_chain(facts, &class).is_none()
                {
                    let why = if class.starts_with("Illuminate\\") || class.starts_with("Symfony\\")
                    {
                        ": not one of the framework classes the runtimes tell apart"
                    } else {
                        ""
                    };
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "catch of a class that isn't one of PHP's or the app's exceptions",
                        format!("`{class}`{why}"),
                    );
                    return Some(None);
                }
                list.push(class);
            }
            classes_of.push(list);
        }
        let before = self.vars.clone();
        let known: BTreeSet<String> = before.keys().cloned().collect();
        let cut_before = self.inherited_cut.is_some();
        let Some(b) = self.block(body) else {
            return Some(None);
        };
        // A function translated only up to a guard prefix answers 501 where it stops: inside a
        // `try`, a `catch` would take that 501 for the app's exception.
        if !cut_before && let Some(cut) = self.inherited_cut.take() {
            self.gap(
                line,
                GapClass::NotYet,
                "try around a call of a partly translated function",
                format!("a call in the try block stops at {}", cut.location),
            );
            return Some(None);
        }
        let after = self.vars.clone();
        let declared: Vec<(String, Ty)> = after
            .iter()
            .filter(|(k, _)| !known.contains(*k))
            .map(|(k, t)| (k.clone(), t.clone()))
            .collect();
        let error = format!("cognate_error_{line}");
        let mut out = Vec::new();
        for (c, classes) in catches.iter().zip(classes_of) {
            self.vars = before.clone();
            if let Some(v) = &c.var {
                let class = if classes.len() == 1 {
                    classes[0].clone()
                } else {
                    "Throwable".to_owned()
                };
                self.vars.insert(v.clone(), Ty::Exc(class));
                self.catches.push((v.clone(), error.clone()));
            }
            let cb = self.block(&c.body);
            if c.var.is_some() {
                self.catches.pop();
            }
            let Some(cb) = cb else {
                self.vars = after;
                return Some(None);
            };
            let foreign_fails_closed = classes.iter().any(|class| {
                crate::exceptions::FOREIGN_SENSITIVE
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case(class))
            });
            out.push(CatchS {
                classes,
                var: c.var.as_ref().map(|v| names::ident(v)),
                body: cb,
                foreign_fails_closed,
            });
        }
        self.vars = after;
        let models = self
            .ctx
            .structs
            .iter()
            .map(|(php, rust)| (rust.clone(), php.clone()))
            .collect();
        Some(Some(vec![S::App(Box::new(AppS::Try(Box::new(TryS {
            declared: declared
                .into_iter()
                .map(|(n, t)| (names::ident(&n), t))
                .collect(),
            body: b,
            catches: out,
            error,
            models,
        }))))]))
    }

    /// `throw <x>` of something other than a literal `new X(..)`: the caught exception again (as
    /// it came), an exception value, or `new X(..)` with computed arguments. `None` when `x`
    /// isn't one of these.
    pub(super) fn throw_value(&mut self, line: u32, x: &Expr) -> Option<Option<E>> {
        if let Expr::Var(v) = x
            && let Some((_, error)) = self.catches.iter().rev().find(|(n, _)| n == v)
            && matches!(self.vars.get(v), Some(Ty::Exc(_)))
        {
            return Some(Some(E::App(Box::new(AppE::Rethrow(error.clone())))));
        }
        if let Expr::New { class, args } = x {
            return Some(
                self.exc_new(line, class, args, true)
                    .map(|e| E::App(Box::new(AppE::Exc(Box::new(e))))),
            );
        }
        if matches!(x, Expr::StaticCall { .. }) {
            return None;
        }
        let Some((v, ty)) = self.expr(line, x) else {
            return Some(None);
        };
        if !matches!(ty, Ty::Exc(_)) {
            self.gap(
                line,
                GapClass::NotYet,
                "throw of a value that isn't an exception",
                format!("{ty:?}"),
            );
            return Some(None);
        }
        Some(Some(E::App(Box::new(AppE::Exc(Box::new(ExcE::Raise(v)))))))
    }

    /// `new X(..)` of PHP's or the app's exception class, with the arguments the body rules
    /// translate.
    pub(super) fn exc_new(
        &mut self,
        line: u32,
        class: &str,
        args: &[php::Arg],
        raise: bool,
    ) -> Option<ExcE> {
        let facts = self.ctx.app?.facts;
        let class = class.trim_start_matches('\\');
        let e = match crate::exceptions::app_exception(facts, class) {
            Ok(e) => e,
            Err(why) => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "exception class that isn't translated",
                    format!("`{class}`: {why}"),
                );
                return None;
            }
        };
        let mut values: Vec<Option<&Expr>> = vec![None; e.params.len()];
        for (i, a) in args.iter().enumerate() {
            if a.spread {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "exception built with a spread argument",
                    String::new(),
                );
                return None;
            }
            let at = match &a.name {
                Some(n) => e.params.iter().position(|p| &p.name == n),
                None => (i < e.params.len()).then_some(i),
            };
            let Some(at) = at else {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "exception built with an argument its constructor doesn't take",
                    format!("`{class}`"),
                );
                return None;
            };
            values[at] = Some(&a.value);
        }
        let mut message = E::Str(String::new());
        let mut props = Vec::new();
        if let Some(m) = &e.fixed_message {
            let (x, ty) = self.expr(line, m)?;
            message = self.coerce(line, x, &ty, &Ty::Str)?;
        }
        for (prop, value, hint) in &e.fixed_props {
            let want = match hint.trim_start_matches('\\') {
                "string" => Ty::Str,
                "int" => Ty::Int,
                other => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "exception constructor parameter of an unsupported type",
                        format!("`{other} ${prop}`"),
                    );
                    return None;
                }
            };
            let (x, ty) = self.expr(line, value)?;
            let x = self.coerce(line, x, &ty, &want)?;
            props.push((prop.clone(), self.to_json(x, &want)));
        }
        for (p, v) in e.params.iter().zip(values) {
            let Some(v) = v.or(p.default.as_ref()) else {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "exception built without a required argument",
                    format!("`{class}` `${}`", p.name),
                );
                return None;
            };
            let want = match p.hint.trim_start_matches('\\') {
                "string" => Some(Ty::Str),
                "int" => Some(Ty::Int),
                "" => None,
                other => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "exception constructor parameter of an unsupported type",
                        format!("`{other} ${}`", p.name),
                    );
                    return None;
                }
            };
            let (x, ty) = self.expr(line, v)?;
            let (x, ty) = match want {
                Some(w) => (self.coerce(line, x, &ty, &w)?, w),
                None if matches!(ty, Ty::Str | Ty::Int) => (x, ty),
                None => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "untyped exception constructor argument that isn't text or an integer",
                        format!("`${}`", p.name),
                    );
                    return None;
                }
            };
            if e.message_param.as_deref() == Some(p.name.as_str()) {
                if ty != Ty::Str {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "exception message that isn't text",
                        format!("`${}`", p.name),
                    );
                    return None;
                }
                message = x.clone();
            }
            if let Some(prop) = &p.prop {
                props.push((prop.clone(), self.to_json(x, &ty)));
            }
        }
        Some(ExcE::New {
            classes: e.classes,
            message,
            props,
            raise,
        })
    }

    /// Expressions on exceptions: `new X(..)` of an exception class, `$e->getMessage()`, the
    /// app class's getters, `$e instanceof X`. `None` when `e` is none of these.
    pub(super) fn exc_expr(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let facts = self.ctx.app?.facts;
        match e {
            Expr::New { class, args } => {
                let class = class.trim_start_matches('\\');
                exception_chain(facts, class)?;
                let x = self.exc_new(line, class, args, false);
                Some(x.map(|x| {
                    (
                        E::App(Box::new(AppE::Exc(Box::new(x)))),
                        Ty::Exc(class.to_owned()),
                    )
                }))
            }
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } => {
                let Expr::Var(v) = &**object else {
                    return None;
                };
                let Some(Ty::Exc(class)) = self.vars.get(v).cloned() else {
                    return None;
                };
                let of = E::Var(names::ident(v), Ty::Exc(class.clone()));
                if !args.is_empty() {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "exception method with arguments",
                        format!("`->{method}()`"),
                    );
                    return Some(None);
                }
                if method.eq_ignore_ascii_case("getMessage") {
                    return Some(Some((
                        E::App(Box::new(AppE::Exc(Box::new(ExcE::Message(of))))),
                        Ty::Str,
                    )));
                }
                let getter = crate::exceptions::app_exception(facts, &class)
                    .ok()
                    .and_then(|x| x.getters.get(method).cloned());
                match getter {
                    Some((prop, ty)) => {
                        let int = ty == "int";
                        Some(Some((
                            E::App(Box::new(AppE::Exc(Box::new(ExcE::Prop {
                                of,
                                name: prop,
                                int,
                            })))),
                            if int { Ty::Int } else { Ty::Str },
                        )))
                    }
                    None => {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            "exception method that isn't translated",
                            format!("`{class}::{method}()`"),
                        );
                        Some(None)
                    }
                }
            }
            Expr::Binary(crate::php::BinOp::Instanceof, x, c) => {
                let Expr::Var(v) = &**x else {
                    return None;
                };
                let Expr::ClassName(class) = &**c else {
                    return None;
                };
                let Some(Ty::Exc(_)) = self.vars.get(v).cloned() else {
                    return None;
                };
                let of = E::Var(names::ident(v), self.vars[v].clone());
                Some(Some((
                    E::App(Box::new(AppE::Exc(Box::new(ExcE::Is {
                        of,
                        class: class.trim_start_matches('\\').to_owned(),
                    })))),
                    Ty::Bool,
                )))
            }
            _ => None,
        }
    }

    /// Whether `hint` names PHP's or the app's exception class (a parameter or return type).
    pub(super) fn exception_hint(&self, hint: &str) -> bool {
        let Some(app) = self.ctx.app else {
            return false;
        };
        matches!(hint, "Throwable" | "Exception" | "Error")
            || exception_chain(app.facts, hint).is_some()
    }

    /// `Ty::Exc` of a subclass where its parent is expected.
    pub(super) fn exc_widens(&self, from: &str, to: &str) -> bool {
        if from == to || matches!(to, "Throwable") {
            return true;
        }
        let Some(app) = self.ctx.app else {
            return false;
        };
        catchable_chain(app.facts, from).is_some_and(|c| c.iter().any(|x| x == to))
    }
}
