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

use std::collections::{BTreeMap, BTreeSet};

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

/// The variables a list or a loop gives a value, an element of one included.
fn fills(target: &Expr, out: &mut BTreeSet<String>) {
    match target {
        Expr::Var(n) => {
            out.insert(n.clone());
        }
        Expr::Index(base, _) | Expr::Unary(php::UnOp::Reference, base) => fills(base, out),
        Expr::Array(items) => items.iter().for_each(|i| fills(&i.value, out)),
        _ => {}
    }
}

/// Whether the target is variables only, which it then gives a whole new value.
fn whole(target: &Expr) -> bool {
    match target {
        Expr::Var(_) => true,
        Expr::Array(items) => items.iter().all(|i| i.key.is_none() && whole(&i.value)),
        _ => false,
    }
}

/// The variables an expression names, those of `compact()` and of closures included.
fn names_of(e: &Expr, out: &mut BTreeSet<String>) {
    php::visit_expr(e, &mut |e| match e {
        Expr::Var(n) | Expr::VarCall(n, _) | Expr::VarStaticCall { var: n, .. } => {
            out.insert(n.clone());
        }
        Expr::Call(f, args) if f == "compact" => {
            for a in args {
                php::visit_expr(&a.value, &mut |e| {
                    if let Expr::Str(n) = e {
                        out.insert(n.clone());
                    }
                });
            }
        }
        _ => {}
    });
}

/// For each variable a loop or a list of `body` fills, by line: whether a statement that runs
/// after it reads the variable before giving it another value.
pub(super) fn filled(body: &[Stmt]) -> BTreeMap<(u32, String), bool> {
    let mut out = BTreeMap::new();
    let none = BTreeSet::new();
    read_from(body, &none, &none, &mut out);
    out
}

type Filled = BTreeMap<(u32, String), bool>;

/// A statement's own expressions, not those of the statements in it.
fn own(s: &Stmt) -> Vec<&Expr> {
    match s {
        Stmt::If { branches, .. } => branches.iter().map(|(c, _)| c).collect(),
        Stmt::Foreach { subject, .. } => vec![subject],
        Stmt::While { cond, .. } => vec![cond],
        Stmt::Try { .. } => Vec::new(),
        _ => {
            let mut es = Vec::new();
            php::for_each_expr_in_stmt(s, &mut |e| es.push(e));
            es
        }
    }
}

/// The variables read from the start of `stmts` on, when `after` are those read after them and
/// `jump` those read after a `break` or `continue` of the loop around them.
fn read_from(
    stmts: &[Stmt],
    after: &BTreeSet<String>,
    jump: &BTreeSet<String>,
    out: &mut Filled,
) -> BTreeSet<String> {
    let mut live = after.clone();
    for s in stmts.iter().rev() {
        live = read_at(s, live, jump, out);
    }
    live
}

fn read_at(
    s: &Stmt,
    mut after: BTreeSet<String>,
    jump: &BTreeSet<String>,
    out: &mut Filled,
) -> BTreeSet<String> {
    let line = s.line();
    let record = |target: &Expr, read: Option<&BTreeSet<String>>, out: &mut Filled| {
        let mut names = BTreeSet::new();
        fills(target, &mut names);
        for n in names {
            let read = read.is_none_or(|r| r.contains(&n));
            *out.entry((line, n)).or_default() |= read;
        }
    };
    // The lists in its own expressions, and the bodies of its closures.
    let own = own(s);
    let plain = matches!(s, Stmt::Expr(..));
    for e in &own {
        php::visit_expr(e, &mut |e| match e {
            Expr::Assign { target, .. } if matches!(**target, Expr::Array(_)) => {
                record(target, plain.then_some(&after), out);
            }
            Expr::Closure(c) => {
                let none = BTreeSet::new();
                read_from(&c.body, &none, &none, out);
            }
            _ => {}
        });
    }
    let read = |es: &[&Expr], live: &mut BTreeSet<String>| {
        for e in es {
            names_of(e, live);
        }
    };
    // One pass over a loop's body for what its next round reads, one with that known.
    let round =
        |body: &[Stmt], after: &BTreeSet<String>, head: &BTreeSet<String>, out: &mut Filled| {
            let mut next: BTreeSet<String> = after.union(head).cloned().collect();
            let first = read_from(body, &next, &next, &mut Filled::new());
            next.extend(first);
            read_from(body, &next, &next, out)
        };
    match s {
        Stmt::Expr(
            _,
            Expr::Assign {
                op: php::AssignOp::Assign,
                target,
                value,
            },
        ) if whole(target) => {
            let mut names = BTreeSet::new();
            fills(target, &mut names);
            after.retain(|n| !names.contains(n));
            names_of(value, &mut after);
            after
        }
        Stmt::Return(..) => {
            let mut live = BTreeSet::new();
            read(&own, &mut live);
            live
        }
        Stmt::Break(_) | Stmt::Continue(_) => jump.clone(),
        Stmt::If {
            branches,
            otherwise,
            ..
        } => {
            let mut live = match otherwise {
                Some(b) => read_from(b, &after, jump, out),
                None => after.clone(),
            };
            for (_, b) in branches {
                live.extend(read_from(b, &after, jump, out));
            }
            read(&own, &mut live);
            live
        }
        Stmt::Foreach {
            key, value, body, ..
        } => {
            let mut names = BTreeSet::new();
            let mut head = BTreeSet::new();
            for target in key.iter().chain(std::iter::once(value)) {
                record(target, Some(&after), out);
                fills(target, &mut names);
                if !whole(target) {
                    names_of(target, &mut head);
                }
            }
            let mut live = round(body, &after, &head, out);
            live.retain(|n| !names.contains(n));
            live.extend(after);
            live.extend(head);
            read(&own, &mut live);
            live
        }
        Stmt::While { body, .. } => {
            let mut head = BTreeSet::new();
            read(&own, &mut head);
            let mut live = round(body, &after, &head, out);
            live.extend(after);
            live.extend(head);
            live
        }
        Stmt::Try {
            body,
            catches,
            finally,
            ..
        } => {
            // Any statement in it may be the last that runs.
            php::for_each_expr_in_stmt(s, &mut |e| names_of(e, &mut after));
            after.extend(jump.iter().cloned());
            let blocks = std::iter::once(body)
                .chain(catches.iter().map(|c| &c.body))
                .chain(finally);
            for b in blocks {
                read_from(b, &after, jump, out);
            }
            after
        }
        _ => {
            read(&own, &mut after);
            after
        }
    }
}

impl T<'_, '_> {
    /// Whether the body has `name` already and PHP reads what the loop or the list at `line`
    /// leaves in it. One that `filled` didn't see counts as read.
    fn kept_fill(&self, line: u32, name: &str) -> bool {
        (self.vars.contains_key(name)
            || self.injected_vars.contains_key(name)
            || self.request_var.as_deref() == Some(name))
            && self
                .filled
                .get(&(line, name.to_owned()))
                .copied()
                .unwrap_or(true)
    }

    /// Whether a loop or a list in `s` fills a variable of the body that is read after it.
    pub(super) fn fills_read_later(&self, s: &Stmt) -> bool {
        let mut hit = false;
        super::island::walk_stmts(std::slice::from_ref(s), &mut |s| {
            let mut names = BTreeSet::new();
            if let Stmt::Foreach { key, value, .. } = s {
                for target in key.iter().chain(std::iter::once(value)) {
                    fills(target, &mut names);
                }
            }
            for e in own(s) {
                php::visit_expr(e, &mut |e| {
                    if let Expr::Assign { target, .. } = e
                        && matches!(**target, Expr::Array(_))
                    {
                        fills(target, &mut names);
                    }
                });
            }
            hit |= names.iter().any(|n| self.kept_fill(s.line(), n));
        });
        hit
    }

    /// A gap for `foreach (.. as $x)` where the body has `$x` and reads it after the loop: the
    /// loops of the targets have a variable of their own, and PHP's is the body's.
    pub(super) fn loop_fills(&mut self, s: &Stmt) -> bool {
        let Stmt::Foreach { key, value, .. } = s else {
            return false;
        };
        let mut names = BTreeSet::new();
        for target in key.iter().chain(std::iter::once(value)) {
            fills(target, &mut names);
        }
        let Some(name) = names.into_iter().find(|n| self.kept_fill(s.line(), n)) else {
            return false;
        };
        self.gap(
            s.line(),
            GapClass::NotYet,
            "a loop over a variable that is read after it",
            format!("`${name}`: PHP keeps the last value the loop gave it"),
        );
        true
    }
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
        if method != "each" || args.len() != 1 || !args[0].plain() {
            return None;
        }
        let (list, filter) = match &**object {
            Expr::MethodCall {
                object: l,
                method: m,
                args: a,
                nullsafe: false,
            } if m == "filter" && a.len() == 1 && a[0].plain() => (&**l, Some(&a[0].value)),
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

#[cfg(test)]
mod filled_tests {
    use super::*;

    /// Whether `$x`, filled by the only loop or list of `php`, is read after it.
    fn read(php: &str) -> bool {
        let file = php::parse(format!("<?php {php}").as_bytes());
        assert_eq!(file.parse_errors, 0, "{php}");
        *filled(&file.statements)
            .get(&(1, "x".to_owned()))
            .unwrap_or_else(|| panic!("{php}"))
    }

    #[test]
    fn what_a_loop_or_a_list_leaves_in_a_variable_is_read_or_not() {
        for php in [
            "$x = 1; foreach ($a as $x) { f($x); } return $x;",
            "$x = 1; [$x] = [5]; return $x;",
            "$x = 1; foreach ($a as $x) { f($x); } return compact('x');",
            "$x = 1; foreach ($a as $x) { f($x); } if ($b) { $x = 2; } return $x;",
            "$x = 1; while ($b) { f($x); foreach ($a as $x) { g(); } }",
            "$x = 1; while ($b) { foreach ($a as $x) { g(); } if ($c) { break; } $x = 2; } return $x;",
            "$x = 1; try { foreach ($a as $x) { g(); } } finally { f($x); }",
            "$x = 1; [$x] = [5]; return array_map(fn ($y) => $y + $x, $a);",
        ] {
            assert!(read(php), "{php}");
        }
        for php in [
            "$x = 1; f($x); foreach ($a as $x) { f($x); } return $a;",
            "$x = 1; foreach ($a as $x) { f($x); } $x = 2; return $x;",
            "$x = 1; foreach ($a as $k => $x) { f($x); } [$y, $x] = [1, 2]; return $y;",
            "$x = 1; while ($b) { $x = 3; f($x); foreach ($a as $x) { f($x); } }",
            "$x = 1; [$x] = [5];",
        ] {
            assert!(!read(php), "{php}");
        }
    }
}
