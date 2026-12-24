//! `->when($value, fn ($query, $value) => $query->where(..))` on a query (Laravel 12 and 13,
//! `Conditionable::when()`): the clauses the callback adds when PHP's truthiness of the value holds.
//!
//! The callback's `$value` is read again where it stands, so only a value that can be read twice is
//! taken: a variable, or input of the request.

use super::app::{AppQuery, Filters, When};
use super::{E, T, Ty};
use crate::ir;
use crate::php::{self, BinOp, Expr, Stmt};

/// The request's methods that only read (`string()` gives an object, which is always truthy).
const READS: &[&str] = &[
    "input", "query", "get", "integer", "boolean", "filled", "has", "route",
];

/// Whether PHP gives the same value for `e` each time, and does nothing else.
pub(super) fn read_again(e: &Expr) -> bool {
    match e {
        Expr::Var(_) | Expr::Str(_) | Expr::Int(_) | Expr::Bool(_) | Expr::Null => true,
        Expr::Prop { object, .. } => matches!(&**object, Expr::Var(_)),
        Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } => {
            matches!(&**object, Expr::Var(_))
                && READS.contains(&method.as_str())
                && args.iter().all(|a| read_again(&a.value))
        }
        Expr::Call(name, args) => name == "request" && args.iter().all(|a| read_again(&a.value)),
        _ => false,
    }
}

/// A variable a closure in `e` reads that PHP doesn't give it: neither a parameter nor in
/// `use (..)`. An arrow function sees what is around it (`None`: the handler's own variables).
pub(super) fn unknown_variable(e: &Expr, around: Option<&[String]>) -> Option<String> {
    let mut found = None;
    if let Expr::Closure(f) = e {
        let params = f.params.iter().map(|p| p.name.clone());
        let known: Option<Vec<String>> = if f.arrow {
            around.map(|a| a.iter().cloned().chain(params).collect())
        } else {
            Some(f.uses.iter().cloned().chain(params).collect())
        };
        for s in &f.body {
            php::for_each_expr_in_stmt(s, &mut |x| {
                if found.is_none() {
                    found = unknown_variable(x, known.as_deref());
                }
            });
        }
        return found;
    }
    if let (Expr::Var(v), Some(known)) = (e, around)
        && v != "this"
        && !known.contains(v)
    {
        return Some(v.clone());
    }
    php::for_each_child(e, &mut |x| {
        if found.is_none() {
            found = unknown_variable(x, around);
        }
    });
    found
}

impl T<'_, '_> {
    /// `->when($value, $callback)`: its clauses, each under the value's truthiness.
    pub(super) fn when_link(
        &mut self,
        line: u32,
        m: &ir::Model,
        value: &Expr,
        callback: &Expr,
    ) -> Option<Vec<When>> {
        let gap = |t: &mut Self, why: &str| -> Option<Vec<When>> {
            t.app_gap(line, "when() of this shape on a query", why.to_owned());
            None
        };
        let Expr::Closure(f) = callback else {
            return gap(self, "a callback that isn't a closure");
        };
        if !read_again(value) {
            return gap(
                self,
                "a value other than a variable or the request's own input",
            );
        }
        let (query, given) = match f.params.as_slice() {
            [q] => (q.name.clone(), None),
            [q, v] => (q.name.clone(), Some(v.name.clone())),
            _ => return gap(self, "a callback without one or two parameters"),
        };
        if let Some(v) = unknown_variable(callback, None) {
            return gap(self, &format!("`${v}` isn't one the callback has"));
        }
        let body = match f.body.as_slice() {
            [Stmt::Return(_, Some(e))] | [Stmt::Expr(_, e)] => e,
            _ => return gap(self, "a callback with several statements"),
        };
        // `$value` in the callback, and in a group inside it, is the value given.
        let mut body = body.clone();
        if let Some(name) = &given {
            let mut shadowed = false;
            php::visit_expr(&body, &mut |e| {
                if let Expr::Closure(c) = e {
                    shadowed |= c.params.iter().any(|p| p.name == *name);
                }
            });
            if shadowed {
                return gap(self, "a parameter named like the value in a group");
            }
            // The value's own variables stay: the replacement isn't visited again.
            let mark = format!("cognate when {name}");
            php::rewrite_expr(&mut body, &mut |e| {
                if matches!(e, Expr::Var(v) if v == name) {
                    *e = Expr::Var(mark.clone());
                }
            });
            let own_mark = matches!(value, Expr::Var(v) if *v == mark);
            php::rewrite_expr(&mut body, &mut |e| {
                if !own_mark && matches!(e, Expr::Var(v) if *v == mark) {
                    *e = value.clone();
                }
            });
        }
        let mut links = Vec::new();
        let mut cur = &body;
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
                Expr::Var(v) if *v == query => break,
                _ => return gap(self, "a chain that doesn't start at the callback's query"),
            }
        }
        links.reverse();
        let (test, ty) = self.expr(line, value)?;
        let test = match ty {
            Ty::Int => E::Binary(
                BinOp::NotIdentical,
                Box::new(test),
                Box::new(E::Int(0)),
                Ty::Int,
            ),
            ty => self.truthy(line, test, &ty)?,
        };
        let mut out = Vec::new();
        for (method, args) in links {
            if !matches!(method, "where" | "whereNull" | "whereNotNull" | "whereKey") {
                return gap(self, &format!("`->{method}()` in the callback"));
            }
            let mut q = AppQuery::of(&m.name, &m.class);
            let (mut ended, mut create, mut models) = (false, None, Ty::Models(m.name.clone()));
            self.query_link(
                line,
                m,
                &mut q,
                method,
                args,
                false,
                &mut ended,
                &mut create,
                &mut models,
            )?;
            let AppQuery {
                filters,
                groups,
                guards,
                ..
            } = q;
            // No group: one that is always true.
            let clauses: Vec<Filters> =
                filters.into_iter().map(|f| vec![f]).chain(groups).collect();
            for any in clauses {
                out.push(When {
                    test: test.clone(),
                    guards: guards.clone(),
                    any,
                });
            }
        }
        Some(out)
    }
}
