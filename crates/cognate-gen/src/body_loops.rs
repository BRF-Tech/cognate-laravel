//! `foreach` over an array value (generators v0.8): `foreach ($array as $key => $value)` where the
//! array is a JSON value of the body (a helper's result, a decoded column) and the loop's body
//! needs the body rules (it reads models, calls the app's functions, dispatches jobs). A loop
//! over plain PHP values is an island (`body_island.rs`); this one runs the body rules on each
//! entry, with the key and the value as PHP's foreach gives them (`crate::php::foreach_entries`:
//! a list's keys are its positions, an integer-like string key is an integer, anything that
//! isn't an array is PHP's warning).
//!
//! A list of models (a query's `get()`) as a collection: `isEmpty()`, `isNotEmpty()`, `count()`,
//! and `->filter(fn ($m): bool => ..)->each(fn ($m) => ..)` / `->each(..)` as a statement, a loop
//! over the models with the filter's condition around the callback's statement.

use super::{AppE, AppS, E, S, T, Ty};
use crate::names;
use crate::php::{self, Expr, Stmt};
use crate::report::GapClass;

/// A collection method on a list of models.
#[derive(Debug, Clone, PartialEq)]
pub enum CollE {
    IsEmpty(E),
    IsNotEmpty(E),
    Count(E),
}

/// A `foreach` over an array value.
#[derive(Debug, Clone, PartialEq)]
pub struct ForEachJson {
    pub key: Option<String>,
    pub value: String,
    pub iter: E,
    pub body: Vec<S>,
}

impl T<'_, '_> {
    /// `foreach ($array as [$key =>] $value) { .. }` over a JSON value, or `None` to leave the
    /// statement to the other rules (a list of models, an island).
    pub(super) fn json_foreach(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        let Stmt::Foreach {
            subject,
            key,
            value,
            body,
            ..
        } = s
        else {
            return None;
        };
        let Expr::Var(value) = value else {
            return None;
        };
        let key = match key {
            None => None,
            Some(Expr::Var(k)) => Some(k.clone()),
            Some(_) => return None,
        };
        let line = s.line();
        let mark = self.gaps.len();
        let Some((iter, ty)) = self.expr(line, subject) else {
            self.gaps.truncate(mark);
            return None;
        };
        if ty != Ty::Json {
            self.gaps.truncate(mark);
            return None;
        }
        // A loop over plain PHP values is the services rules' (exact PHP semantics).
        if let Some(out) = self.island_stmt(s) {
            return Some(Some(out));
        }
        self.gaps.truncate(mark);
        let saved = self.vars.clone();
        if let Some(k) = &key {
            self.vars.insert(k.clone(), Ty::Json);
        }
        self.vars.insert(value.clone(), Ty::Json);
        // A Rust `for`: its body's `break` / `continue` are this loop's (v0.12).
        self.jump_ok = true;
        let b = self.block(body);
        self.vars = saved;
        let Some(b) = b else {
            return Some(None);
        };
        Some(Some(vec![S::App(Box::new(AppS::ForEachJson(Box::new(
            ForEachJson {
                key: key.as_ref().map(|k| names::ident(k)),
                value: names::ident(value),
                iter,
                body: b,
            },
        ))))]))
    }
}

impl T<'_, '_> {
    /// `$models->isEmpty()`, `isNotEmpty()`, `count()` on a list of models, and Carbon's
    /// `toIso8601String()` / `toAtomString()` / `toDateTimeString()` / `toDateString()` on a point
    /// in time (its `rawFormat` of `DATE_ATOM`, `Y-m-d H:i:s`, `Y-m-d`); `None` otherwise.
    pub(super) fn coll_expr(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        if let Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } = e
            && args.is_empty()
            && let Some(fmt) = match method.as_str() {
                "toIso8601String" | "toAtomString" => Some("Y-m-d\\TH:i:sP"),
                "toDateTimeString" => Some("Y-m-d H:i:s"),
                "toDateString" => Some("Y-m-d"),
                _ => None,
            }
        {
            let mark = self.gaps.len();
            let Some((o, ot)) = self.expr(line, object) else {
                self.gaps.truncate(mark);
                return None;
            };
            let o = match ot {
                Ty::Time => o,
                // Called on a value that may be null: PHP's `Error` when it is.
                Ty::Opt(ref t) if **t == Ty::Time => E::App(Box::new(AppE::Php {
                    op: "must_some",
                    args: vec![o, E::Str(method.clone())],
                })),
                _ => {
                    self.gaps.truncate(mark);
                    return None;
                }
            };
            return Some(Some((
                E::App(Box::new(AppE::Clock {
                    op: "format",
                    args: vec![o, E::Str(fmt.to_owned())],
                })),
                Ty::Str,
            )));
        }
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
        let Some(ty @ Ty::Models(_)) = self.vars.get(v).cloned() else {
            return None;
        };
        if !args.is_empty() {
            return None;
        }
        let list = E::Var(names::ident(v), ty);
        let (c, t) = match method.as_str() {
            "isEmpty" => (CollE::IsEmpty(list), Ty::Bool),
            "isNotEmpty" => (CollE::IsNotEmpty(list), Ty::Bool),
            "count" => (CollE::Count(list), Ty::Int),
            _ => return None,
        };
        Some(Some((E::App(Box::new(AppE::Coll(Box::new(c)))), t)))
    }

    /// `$models->filter(fn ($m): bool => ..)->each(fn ($m) => ..)` and `$models->each(..)` as a
    /// statement: a loop over the models. `None` when `s` isn't one.
    pub(super) fn coll_stmt(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        let Stmt::Expr(line, e) = s else {
            return None;
        };
        let line = *line;
        let Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } = e
        else {
            return None;
        };
        if method != "each" || args.len() != 1 {
            return None;
        }
        let (list, filter) = match &**object {
            Expr::MethodCall {
                object: l,
                method: m,
                args: a,
                nullsafe: false,
            } if m == "filter" && a.len() == 1 => (&**l, Some(&a[0].value)),
            other => (other, None),
        };
        let (iter, model) = match list {
            Expr::Var(v) => {
                let Some(Ty::Models(model)) = self.vars.get(v).cloned() else {
                    return None;
                };
                (E::Var(names::ident(v), Ty::Models(model.clone())), model)
            }
            // A query's models (`Model::query()->..->get()`), fetched once before the loop.
            Expr::MethodCall { method, .. } if method == "get" => {
                let mark = self.gaps.len();
                match self.expr(line, list) {
                    Some((e, Ty::Models(model))) => (e, model),
                    _ => {
                        self.gaps.truncate(mark);
                        return None;
                    }
                }
            }
            _ => return None,
        };
        let one_param = |f: &php::FunctionLike| -> Option<String> {
            match f.params.as_slice() {
                [p] if !p.by_ref && !p.variadic => Some(p.name.clone()),
                _ => None,
            }
        };
        let Expr::Closure(each) = &args[0].value else {
            self.gap(
                line,
                GapClass::NotYet,
                "each() with something other than a closure",
                String::new(),
            );
            return Some(None);
        };
        let Some(var) = one_param(each) else {
            self.gap(
                line,
                GapClass::NotYet,
                "each() with a closure of another shape",
                String::new(),
            );
            return Some(None);
        };
        // The callback's statement. A `false` it returns stops the loop in PHP: only an arrow
        // function that dispatches a job (its value is the pending dispatch), or a closure that
        // never returns, is translated.
        let body: Vec<Stmt> = if each.arrow {
            let Some(Stmt::Return(_, Some(x))) = each.body.first() else {
                return Some(None);
            };
            if !is_dispatch(x) {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "each() whose callback may return false",
                    "a `false` from the callback stops the loop; only a dispatch is translated as an arrow function's value".to_owned(),
                );
                return Some(None);
            }
            vec![Stmt::Expr(line, x.clone())]
        } else {
            let mut returns = false;
            for st in &each.body {
                if matches!(st, Stmt::Return(..)) {
                    returns = true;
                }
            }
            if returns || !each.uses.is_empty() {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "each() with a closure that returns or uses variables",
                    String::new(),
                );
                return Some(None);
            }
            each.body.clone()
        };
        let saved = self.vars.clone();
        // The filter's condition, on the same model.
        let mut cond = None;
        if let Some(f) = filter {
            let Expr::Closure(fc) = f else {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "filter() with something other than a closure",
                    String::new(),
                );
                return Some(None);
            };
            let (Some(fv), true, Some(Stmt::Return(_, Some(c)))) =
                (one_param(fc), fc.arrow, fc.body.first())
            else {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "filter() with a closure of another shape",
                    String::new(),
                );
                return Some(None);
            };
            self.vars.insert(fv.clone(), Ty::Model(model.clone()));
            // One loop variable: the filter's parameter is read under the callback's name.
            let mut c = c.clone();
            php::rewrite_expr(&mut c, &mut |x| {
                if matches!(x, Expr::Var(n) if *n == fv) {
                    *x = Expr::Var(var.clone());
                }
            });
            self.vars.remove(&fv);
            self.vars.insert(var.clone(), Ty::Model(model.clone()));
            let Some((cv, ct)) = self.expr(line, &c) else {
                self.vars = saved;
                return Some(None);
            };
            let Some(cv) = self.truthy(line, cv, &ct) else {
                self.vars = saved;
                return Some(None);
            };
            cond = Some(cv);
        }
        self.vars.insert(var.clone(), Ty::Model(model.clone()));
        // `credit_stmt` visits closures when it counts the enclosing statement.
        // Counting the callback body here would count its statements twice.
        let counted = self.counts.translated;
        let b = self.block(&body);
        self.counts.translated = counted;
        self.vars = saved;
        let Some(b) = b else {
            return Some(None);
        };
        let inner = match cond {
            Some(c) => vec![S::If {
                branches: vec![(c, b)],
                otherwise: None,
            }],
            None => b,
        };
        Some(Some(vec![S::ForEach {
            var: var.clone(),
            iter,
            body: inner,
        }]))
    }
}

/// `X::dispatch(..)` / `dispatch(new X(..))`, with any calls chained after it.
fn is_dispatch(e: &Expr) -> bool {
    let mut cur = e;
    while let Expr::MethodCall { object, .. } = cur {
        cur = object;
    }
    matches!(cur, Expr::StaticCall { method, .. } if method == "dispatch")
        || matches!(cur, Expr::Call(name, _) if name == "dispatch")
}
