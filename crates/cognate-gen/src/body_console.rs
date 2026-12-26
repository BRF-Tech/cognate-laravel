//! What console commands (and the app's model methods they call) do besides the rules before
//! v0.11: a query's `delete()` and `update([...])`, a write to a `hashed` column, a `foreach` over
//! rows written in the code (`foreach (self::ROWS as $key => [$a, $b])`), `each()` over a query's
//! models or one column of it, a collection's `random()`, and a value `Cache::remember*()` keeps.
//!
//! Each rule is Laravel 13's behaviour, read from its sources (`Eloquent\Builder`,
//! `HasAttributes`, `Collection`, `Cache\Repository`), never a guess: what the rules can't prove
//! stays a gap with file and line.

use super::writes::Write;
use super::{AppE, E, QEnd, S, T, Ty, field_ty};
use crate::decisions::{Binds, FileHash, file_sha256};
use crate::ir::{self, FieldType};
use crate::php::{self, Expr, Stmt, UnOp};
use crate::report::{Decided, Decision, GapClass, Review};

/// The column a field maps (its PHP attribute).
fn column_of(f: &ir::Field) -> &str {
    f.column.as_deref().unwrap_or(&f.name)
}

impl T<'_, '_> {
    /// Whether a query's `delete()` / `update()` is one statement the generated query runs too.
    pub(super) fn mass_write_ok(
        &mut self,
        line: u32,
        q: &super::AppQuery,
        what: &str,
    ) -> Option<()> {
        if !q.with.is_empty() || q.lock.is_some() {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("{what}() on a query with an eager load or a row lock"),
                String::new(),
            );
            return None;
        }
        Some(())
    }

    /// The values of a query's `update([...])`: each column as PHP's query builder writes it, raw
    /// (no cast runs: Laravel 13 `Eloquent\Builder::update` hands the array to the query builder
    /// after `addUpdatedAtColumn()`), then `updated_at`, `freshTimestampString()`, when the model
    /// has one and the array doesn't set it.
    pub(super) fn mass_update_values(
        &mut self,
        line: u32,
        m: &ir::Model,
        values: &Expr,
    ) -> Option<Vec<(String, E)>> {
        if self.write_rules_gap(line, m, Write::Query) {
            return None;
        }
        let Expr::Array(items) = values else {
            self.gap(
                line,
                GapClass::NotYet,
                "update() on a query with a computed array",
                String::new(),
            );
            return None;
        };
        let mut sets = Vec::new();
        for item in items {
            let Some(Expr::Str(col)) = &item.key else {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "update() on a query with a computed column",
                    String::new(),
                );
                return None;
            };
            let Some(f) = m
                .fields
                .iter()
                .find(|f| column_of(f) == col.as_str())
                .cloned()
            else {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "update() of a column the model doesn't map",
                    format!("`{}::{col}`", m.name),
                );
                return None;
            };
            // The query builder binds the value as it is: an array, a hashed or an encrypted
            // column would need the cast the model's own write runs. The cast is the field's
            // (`field_cast`): one the model takes from a trait or a parent class too.
            let cast = match self.field_cast(m, col) {
                Ok(cast) => cast.unwrap_or_default().to_ascii_lowercase(),
                Err(why) => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "update() on a query of a column whose cast can't be told",
                        why,
                    );
                    return None;
                }
            };
            if matches!(f.ty, FieldType::Json | FieldType::PasswordHash)
                || cast.starts_with("encrypted")
                || cast == "hashed"
            {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "update() on a query of a column whose model write casts the value",
                    format!(
                        "`{}::{col}`{}: `Builder::update()` binds the raw value, no cast runs",
                        m.name,
                        self.secure_cast_of(m, col)
                            .map(|(_, label)| format!(" ({label})"))
                            .unwrap_or_default()
                    ),
                );
                return None;
            }
            // An Eloquent builder update binds literal strings unchanged. Let
            // MySQL resolve the session zone, DST gaps and fractional seconds.
            if self
                .ctx
                .app
                .is_some_and(|a| a.driver == Some(ir::Driver::MySql))
                && f.ty == FieldType::Timestamp
                && col == "updated_at"
                && let Expr::Str(raw) = &item.value
            {
                sets.push((f.name.clone(), E::Str(raw.clone())));
                continue;
            }
            let (field, v) = self.column_value(line, m, col, &item.value)?;
            if !Self::plain_write(&v) {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "update() on a query with a value of another type than the column's",
                    format!(
                        "`{}::{col}`: the query builder binds it as it is, the model's write would convert it",
                        m.name
                    ),
                );
                return None;
            }
            sets.push((field, v));
        }
        if m.stamps("updated_at") && !sets.iter().any(|(f, _)| f == "updated_at") {
            sets.push(("updated_at".to_owned(), self.now_for(m, "updated_at")));
        }
        Some(sets)
    }
}

/// PHP functions that change an array argument in place (by reference).
const BY_REF: &[&str] = &[
    "sort",
    "rsort",
    "usort",
    "uasort",
    "uksort",
    "ksort",
    "krsort",
    "asort",
    "arsort",
    "natsort",
    "natcasesort",
    "shuffle",
    "array_push",
    "array_pop",
    "array_shift",
    "array_unshift",
    "array_splice",
    "array_walk",
    "array_walk_recursive",
    "array_multisort",
    "settype",
    "extract",
];

/// A value known when the code is read: a literal scalar, or an array of them.
fn constant(e: &Expr) -> bool {
    match e {
        Expr::Str(_) | Expr::Int(_) | Expr::Float(_) | Expr::Bool(_) | Expr::Null => true,
        Expr::Array(items) => items.iter().all(|i| {
            !i.spread
                && i.key
                    .as_ref()
                    .is_none_or(|k| matches!(k, Expr::Str(_) | Expr::Int(_)))
                && constant(&i.value)
        }),
        Expr::Unary(UnOp::Neg, x) => matches!(&**x, Expr::Int(_) | Expr::Float(_)),
        _ => false,
    }
}

/// The variable at the root of an assignment target (`$a`, `$a['k']`, `$a[]`).
fn root_var(e: &Expr) -> Option<&str> {
    match e {
        Expr::Var(v) => Some(v),
        Expr::Index(b, _) => root_var(b),
        _ => None,
    }
}

/// Whether PHP code assigns `$name` (whole or an element), takes it by reference, or hands it
/// to a function that changes it in place.
pub(super) fn php_changes(stmts: &[Stmt], name: &str) -> bool {
    let mut found = false;
    for s in stmts {
        if let Stmt::Foreach { value, key, .. } = s {
            let by_ref = matches!(value, Expr::Unary(UnOp::Reference, _));
            let names_it = key.iter().chain(std::iter::once(value)).any(|e| {
                let mut hit = false;
                php::visit_expr(e, &mut |x| {
                    if matches!(x, Expr::Var(v) if v == name) {
                        hit = true;
                    }
                });
                hit
            });
            if by_ref || names_it {
                found = true;
            }
        }
        php::visit_stmt(s, &mut |e| match e {
            Expr::Assign { target, .. } if root_var(target) == Some(name) => found = true,
            Expr::Unary(UnOp::PreInc | UnOp::PostInc | UnOp::PreDec | UnOp::PostDec, x)
                if root_var(x) == Some(name) =>
            {
                found = true;
            }
            Expr::Unary(UnOp::Reference, x) if root_var(x) == Some(name) => found = true,
            Expr::Call(f, args)
                if BY_REF.contains(&f.as_str())
                    && args.iter().any(|a| root_var(&a.value) == Some(name)) =>
            {
                found = true;
            }
            _ => {}
        });
    }
    found
}

impl T<'_, '_> {
    /// `static::` / `self::` in one of a model's own methods: the model, when no other of the
    /// app's models extends it (PHP's late static binding would name the subclass).
    pub(super) fn own_model_class(&self, class: &str) -> Option<String> {
        if class != "static" && class != "self" {
            return None;
        }
        let own = self.self_class.clone().or_else(|| self.ctx.class.clone())?;
        if !self.ctx.structs.contains_key(&own) {
            return None;
        }
        let app = self.ctx.app?;
        let extended = app.facts.models.iter().any(|m| {
            m.class != own
                && app
                    .facts
                    .class(&m.class)
                    .and_then(|(_, p)| p.class(&m.class).and_then(|c| c.extends.clone()))
                    .is_some_and(|e| e.trim_start_matches('\\') == own)
        });
        (!extended).then_some(own)
    }

    /// Statements of the v0.11 console rules, or `None` to leave `s` to the others.
    pub(super) fn console_stmt(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        self.forget_changed_rows(s);
        if let Some(out) = self.cache_stmt(s) {
            return Some(out);
        }
        if let Some(out) = self.php_objects_foreach(s) {
            return Some(out);
        }
        if let Some(out) = self.literal_rows_foreach(s) {
            return Some(out);
        }
        if let Some(out) = self.query_each(s) {
            return Some(out);
        }
        self.remember_rows(s);
        self.remember_php_source(s);
        None
    }

    /// A statement that changes a variable holding rows written in the code: they are no
    /// longer known.
    fn forget_changed_rows(&mut self, s: &Stmt) {
        if self.rows.is_empty() {
            return;
        }
        let names: Vec<String> = self.rows.keys().cloned().collect();
        for n in names {
            if php_changes(std::slice::from_ref(s), &n) {
                self.rows.remove(&n);
            }
        }
    }

    /// `$rows = [..];` with only literals in it: the rows a later `foreach` in the same block
    /// can unroll (while nothing changes the variable).
    fn remember_rows(&mut self, s: &Stmt) {
        if let Stmt::Expr(
            _,
            Expr::Assign {
                op: php::AssignOp::Assign,
                target,
                value,
            },
        ) = s
            && let Expr::Var(v) = &**target
            && matches!(&**value, Expr::Array(_))
            && constant(value)
            && let Some(scope) = self.scopes.last().copied()
        {
            self.rows.insert(v.clone(), ((**value).clone(), scope));
        }
    }

    /// The rows of a `foreach` subject written in the code: an array literal, a constant of the
    /// class (`self::ROWS`), or a variable `remember_rows` kept.
    fn literal_rows(&self, subject: &Expr) -> Option<Vec<php::ArrayItem>> {
        let rows = match subject {
            Expr::Array(_) if constant(subject) => subject.clone(),
            Expr::ClassConst(class, name)
                if matches!(class.as_str(), "self" | "static")
                    || Some(class.trim_start_matches('\\')) == self.ctx.class.as_deref() =>
            {
                let own = self.ctx.class.clone()?;
                let app = self.ctx.app?;
                let (_, parsed) = app.facts.class(&own)?;
                let c = parsed.class(&own)?;
                // `static::` names a subclass's constant when one overrides it: only a final
                // class (or `self::`) is read here.
                if class == "static" && !c.modifiers.iter().any(|m| m == "final") {
                    return None;
                }
                let (_, v) = c.constants.iter().find(|(n, _)| n == name)?;
                if !constant(v) {
                    return None;
                }
                v.clone()
            }
            Expr::Var(v) => {
                let (rows, scope) = self.rows.get(v)?;
                if !self.scopes.contains(scope) {
                    return None;
                }
                rows.clone()
            }
            _ => return None,
        };
        match rows {
            Expr::Array(items) => Some(items),
            _ => None,
        }
    }

    /// `foreach (<rows written in the code> as $key => $value)` (also `[$a, $b]` and
    /// `['k' => $a]` destructuring): the body once per row, with the key and the values put in
    /// as the literals they are, each pass in its own scope (as each iteration's variables are its
    /// own; a read of one after the loop is a gap). `None` when the subject isn't such rows.
    fn literal_rows_foreach(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        let Stmt::Foreach {
            line,
            subject,
            key,
            value,
            body,
        } = s
        else {
            return None;
        };
        let line = *line;
        // The rule this one generalizes (`getAttribute()` by name) keeps its own shape.
        if key.is_none() && matches!(value, Expr::Var(_)) && matches!(subject, Expr::Array(_)) {
            let mut names_it = false;
            for st in body {
                php::visit_stmt(st, &mut |e| {
                    if matches!(e, Expr::MethodCall { method, .. } if method == "getAttribute") {
                        names_it = true;
                    }
                });
            }
            if names_it {
                return None;
            }
        }
        let items = self.literal_rows(subject)?;
        let gap = |t: &mut Self, why: &str| {
            t.gap(
                line,
                GapClass::NotYet,
                "foreach over rows written in the code",
                why.to_owned(),
            );
        };
        if items.is_empty() {
            return Some(Some(Vec::new()));
        }
        let key_var = match key {
            None => None,
            Some(Expr::Var(k)) => Some(k.clone()),
            Some(_) => {
                gap(self, "a key that isn't a variable");
                return Some(None);
            }
        };
        // The pattern: a variable, or a list of them (by position or by key).
        enum Pat {
            Var(String),
            List(Vec<(Option<Expr>, String)>),
        }
        let pat = match value {
            Expr::Var(v) => Pat::Var(v.clone()),
            Expr::Array(parts) => {
                let mut out = Vec::new();
                for p in parts {
                    let Expr::Var(v) = &p.value else {
                        gap(self, "a nested or by-reference destructuring");
                        return Some(None);
                    };
                    out.push((p.key.clone(), v.clone()));
                }
                Pat::List(out)
            }
            _ => {
                gap(self, "a by-reference or other value pattern");
                return Some(None);
            }
        };
        let mut bound: Vec<String> = key_var.iter().cloned().collect();
        match &pat {
            Pat::Var(v) => bound.push(v.clone()),
            Pat::List(l) => bound.extend(l.iter().map(|(_, v)| v.clone())),
        }
        // The body must not change the loop's variables, stop the loop early, or shadow them in
        // a closure: each is replaced by its literal.
        for b in &bound {
            if php_changes(body, b) {
                gap(self, "a body that changes the loop's variables");
                return Some(None);
            }
        }
        let mut stops = false;
        let mut shadows = false;
        for st in body {
            if matches!(st, Stmt::Break(_) | Stmt::Continue(_) | Stmt::Return(..)) {
                stops = true;
            }
            php::visit_stmt(st, &mut |e| {
                if let Expr::Closure(f) = e
                    && f.params.iter().any(|p| bound.contains(&p.name))
                {
                    shadows = true;
                }
            });
        }
        let mut nested_stop = false;
        for st in body {
            nested_stop |= stmt_stops(st);
        }
        if stops || nested_stop || shadows {
            gap(
                self,
                "a body with `break`, `continue` or `return`, or a closure that takes one of the loop's names",
            );
            return Some(None);
        }
        // Each row's key (PHP's next integer key for an item without one) and values.
        let mut next = 0_i64;
        let mut passes: Vec<Vec<(String, Expr)>> = Vec::new();
        for item in &items {
            let k = match &item.key {
                Some(Expr::Int(i)) => {
                    next = next.max(i.saturating_add(1));
                    Expr::Int(*i)
                }
                Some(Expr::Str(s)) => match s.parse::<i64>() {
                    // PHP normalizes a canonical decimal string key to an integer.
                    Ok(i) if i.to_string() == *s => {
                        next = next.max(i.saturating_add(1));
                        Expr::Int(i)
                    }
                    _ => Expr::Str(s.clone()),
                },
                None => {
                    let k = Expr::Int(next);
                    next = next.saturating_add(1);
                    k
                }
                Some(_) => return None,
            };
            let mut subst = Vec::new();
            if let Some(kv) = &key_var {
                subst.push((kv.clone(), k));
            }
            match &pat {
                Pat::Var(v) => subst.push((v.clone(), item.value.clone())),
                Pat::List(parts) => {
                    let Expr::Array(row) = &item.value else {
                        gap(self, "a row that isn't an array, destructured");
                        return Some(None);
                    };
                    let mut pos = 0_i64;
                    let keyed: Vec<(Expr, Expr)> = row
                        .iter()
                        .map(|r| {
                            let k = match &r.key {
                                Some(k) => k.clone(),
                                None => {
                                    let k = Expr::Int(pos);
                                    pos += 1;
                                    k
                                }
                            };
                            (k, r.value.clone())
                        })
                        .collect();
                    for (i, (pk, v)) in parts.iter().enumerate() {
                        let want = pk.clone().unwrap_or(Expr::Int(i as i64));
                        let Some((_, val)) = keyed.iter().find(|(k, _)| *k == want) else {
                            gap(
                                self,
                                "a row without the key the destructuring reads (PHP's warning)",
                            );
                            return Some(None);
                        };
                        subst.push((v.clone(), val.clone()));
                    }
                }
            }
            passes.push(subst);
        }
        let mut out = Vec::new();
        // Each pass translates the same PHP, so count the original expressions only once.
        let before = self.counts.translated;
        let n = passes.len();
        for subst in passes {
            let mut copy = body.clone();
            for st in copy.iter_mut() {
                php::rewrite_stmt(st, &mut |e| {
                    if let Expr::Var(v) = e
                        && let Some((_, lit)) = subst.iter().find(|(n, _)| n == v)
                    {
                        *e = lit.clone();
                    }
                });
            }
            let saved: std::collections::BTreeSet<String> = self.vars.keys().cloned().collect();
            let b = self.block(&copy);
            self.vars.retain(|k, _| saved.contains(k));
            let Some(b) = b else {
                return Some(None);
            };
            out.push(S::If {
                branches: vec![(E::Bool(true), b)],
                otherwise: None,
            });
        }
        let added = self.counts.translated - before;
        // A pass's literals can hold more expressions than the names they replace: never credit
        // more than the PHP body has.
        let mut in_php = 0usize;
        for st in body.iter() {
            let mut k = 0usize;
            php::visit_stmt(st, &mut |_| k += 1);
            in_php += k.saturating_sub(super::tx::closure_exprs(st));
        }
        self.counts.translated = before + (added / n.max(1)).min(in_php);
        Some(Some(out))
    }

    /// `X->each(callback)` as a statement, where `X` is a query that ends in `pluck('col')` (the
    /// column's values) or `cursor()` / `lazy()` (its models): a loop over them, the callback's
    /// statements as its body. PHP's `each()` stops when the callback returns `false`, so a
    /// callback is a closure that never returns (its `use` variables only read), or an arrow
    /// function whose value can't be `false`.
    fn query_each(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        let Stmt::Expr(
            line,
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            },
        ) = s
        else {
            return None;
        };
        let line = *line;
        if method != "each" || args.len() != 1 || !args[0].plain() {
            return None;
        }
        let Expr::MethodCall { method: last, .. } = &**object else {
            return None;
        };
        if !matches!(last.as_str(), "pluck" | "cursor" | "lazy") || !self.app_query_shape(object) {
            return None;
        }
        let gap = |t: &mut Self, construct: &str, why: String| {
            t.gap(line, GapClass::NotYet, construct, why);
        };
        let Expr::Closure(cb) = &args[0].value else {
            gap(
                self,
                "each() with something other than a closure",
                String::new(),
            );
            return Some(None);
        };
        let [param] = cb.params.as_slice() else {
            gap(
                self,
                "each() with a closure of another shape",
                "not one parameter".to_owned(),
            );
            return Some(None);
        };
        if param.by_ref || param.variadic {
            gap(
                self,
                "each() with a closure of another shape",
                "a by-reference or variadic parameter".to_owned(),
            );
            return Some(None);
        }
        let mark = self.gaps.len();
        let Some((iter, ty)) = self.expr(line, object) else {
            return Some(None);
        };
        let (iter, item) = match (iter, ty) {
            // `pluck('col')`: the column's values, typed.
            (E::App(a), Ty::Json) => match *a {
                AppE::Query(mut q) => {
                    let QEnd::Pluck(f) = q.end.clone() else {
                        self.gaps.truncate(mark);
                        return None;
                    };
                    let app = self.ctx.app?;
                    let m = app.model(&q.model)?;
                    let field = m.fields.iter().find(|x| x.name == f)?.clone();
                    let Some(t) = field_ty(&field.ty) else {
                        gap(
                            self,
                            "each() over the values of a column of an unsupported type",
                            format!("`{}::{f}`", m.name),
                        );
                        return Some(None);
                    };
                    let t = if field.nullable {
                        Ty::Opt(Box::new(t))
                    } else {
                        t
                    };
                    q.end = QEnd::PluckList(f);
                    (E::App(Box::new(AppE::Query(q))), t)
                }
                _ => {
                    self.gaps.truncate(mark);
                    return None;
                }
            },
            (e, Ty::Models(m)) => (e, Ty::Model(m)),
            _ => {
                self.gaps.truncate(mark);
                return None;
            }
        };
        // The parameter's hint must take each item as it is (PHP coerces or throws otherwise).
        let fits = match (param.hint.as_deref(), &item) {
            (None | Some("mixed"), _) => true,
            (Some("string"), Ty::Str) | (Some("int"), Ty::Int) | (Some("bool"), Ty::Bool) => true,
            (Some("float"), Ty::Float) => true,
            (Some("string"), Ty::Opt(t)) if param.nullable && **t == Ty::Str => true,
            (Some("int"), Ty::Opt(t)) if param.nullable && **t == Ty::Int => true,
            (Some(h), Ty::Model(m)) => self
                .ctx
                .structs
                .get(h.trim_start_matches('\\'))
                .is_some_and(|x| x == m),
            _ => false,
        };
        if !fits {
            gap(
                self,
                "each() whose callback's parameter type doesn't take the items as they are",
                format!("`{}`: {item:?}", param.hint.clone().unwrap_or_default()),
            );
            return Some(None);
        }
        let body: Vec<Stmt> = if cb.arrow {
            let Some(Stmt::Return(_, Some(x))) = cb.body.first() else {
                return Some(None);
            };
            if !self.never_false(line, x) {
                gap(
                    self,
                    "each() whose callback may return false",
                    "a `false` from the callback stops the loop (Laravel 13 `Enumerable::each`)"
                        .to_owned(),
                );
                return Some(None);
            }
            vec![Stmt::Expr(line, x.clone())]
        } else {
            let mut returns = false;
            for st in &cb.body {
                returns |= stmt_stops(st);
            }
            if returns || cb.uses.iter().any(|u| php_changes(&cb.body, u)) {
                gap(
                    self,
                    "each() with a closure that returns or changes a variable it uses",
                    "a `return` ends the callback, not the loop; a `use` variable is the closure's own copy".to_owned(),
                );
                return Some(None);
            }
            cb.body.clone()
        };
        let saved = self.vars.clone();
        // The closure sees only what it `use`s (an arrow function sees everything).
        if !cb.arrow {
            self.vars
                .retain(|k, _| cb.uses.contains(k) || k == "this" || k == "cognate_this");
        }
        self.vars.insert(param.name.clone(), item);
        // The statement's own count covers the callback's expressions (`credit_stmt`).
        let counted = self.counts.translated;
        let b = self.block(&body);
        self.counts.translated = counted;
        self.vars = saved;
        let Some(b) = b else {
            return Some(None);
        };
        Some(Some(vec![S::ForEach {
            var: param.name.clone(),
            iter,
            body: b,
        }]))
    }

    /// Whether an arrow function's value can't be `false`: a call of one of the app's methods
    /// declared `void` (or returning a model or a number), or a dispatch.
    fn never_false(&self, _line: u32, x: &Expr) -> bool {
        let (class, method) = match x {
            Expr::StaticCall { class, method, .. } => {
                let class = self
                    .own_model_class(class)
                    .unwrap_or_else(|| class.trim_start_matches('\\').to_owned());
                (class, method.clone())
            }
            _ => return false,
        };
        let Some(app) = self.ctx.app else {
            return false;
        };
        let Some((_, parsed)) = app.facts.class(&class) else {
            return false;
        };
        let Some(f) = parsed.class(&class).and_then(|c| c.method(&method)) else {
            return false;
        };
        matches!(
            f.returns.as_deref(),
            Some("void" | "int" | "string" | "float" | "never" | "static" | "self")
        )
    }
}

/// Whether a statement (or one nested in it, outside closures) leaves the loop body: `break`,
/// `continue` or `return`.
fn stmt_stops(s: &Stmt) -> bool {
    match s {
        Stmt::Break(_) | Stmt::Continue(_) | Stmt::Return(..) => true,
        Stmt::If {
            branches,
            otherwise,
            ..
        } => {
            branches.iter().any(|(_, b)| b.iter().any(stmt_stops))
                || otherwise.as_ref().is_some_and(|b| b.iter().any(stmt_stops))
        }
        // A loop of its own takes its own `break` and `continue`; a `return` still leaves.
        Stmt::Foreach { body, .. } | Stmt::While { body, .. } => body.iter().any(|x| {
            matches!(x, Stmt::Return(..)) || (matches!(x, Stmt::If { .. }) && returns_in(x))
        }),
        Stmt::Try {
            body,
            catches,
            finally,
            ..
        } => {
            body.iter().any(stmt_stops)
                || catches.iter().any(|c| c.body.iter().any(stmt_stops))
                || finally.as_ref().is_some_and(|b| b.iter().any(stmt_stops))
        }
        _ => false,
    }
}

/// Whether a `return` is in a statement (outside closures).
fn returns_in(s: &Stmt) -> bool {
    match s {
        Stmt::Return(..) => true,
        Stmt::If {
            branches,
            otherwise,
            ..
        } => {
            branches.iter().any(|(_, b)| b.iter().any(returns_in))
                || otherwise.as_ref().is_some_and(|b| b.iter().any(returns_in))
        }
        Stmt::Foreach { body, .. } | Stmt::While { body, .. } => body.iter().any(returns_in),
        _ => false,
    }
}

/// An expression of the v0.11 console rules.
#[derive(Debug, Clone, PartialEq)]
pub enum ConsoleE {
    /// A PHP value (`Ty::Php`) as `json_encode` writes it.
    PhpJson(E),
    /// The entries of an array of the app's objects, in order: `(key, object)` pairs, each value
    /// turned into an object of interface `iface` (the services' own conversion).
    ObjEntries {
        value: E,
        iface: crate::php_ir::ClassRef,
        key: EntryKey,
    },
    /// Part `i` of a loop's `(key, object)` pair.
    EntryPart(String, u8),
    /// `random()` on a list of models (or keyed ones).
    Random { list: E, keyed: bool },
    /// `groupBy('col')` on a list of models: `kind` is `int` or `text`.
    GroupBy {
        list: E,
        field: String,
        kind: &'static str,
    },
    /// `$groups[$key] ?? collect()`.
    GroupGet { groups: E, key: E },
    /// `sortBy('col')` on an integer column: keyed models, sorted, keys kept.
    SortBy { list: E, keyed: bool, field: String },
    /// `tenancy()->central(fn)`'s marker in a block's runner (`AppS::Transaction.tenant`):
    /// the block runs outside the tenant (`crate::bridge::central`). Never an expression.
    Central,
    /// `Cache::remember*()`'s marker in a block's runner (`AppS::Transaction.tenant`, generators
    /// v0.12): the block computes the value the PHP app's cache store keeps under `key`, run only
    /// on a miss (`crate::php_cache::remember`). `ttl`: `None` for `forever()`; `function` and
    /// `returns`: the function that returns the value and the type it declares; `strict`: its file
    /// declares `strict_types=1`. Never an expression.
    CacheRemember {
        key: E,
        ttl: Option<E>,
        function: String,
        returns: String,
        strict: bool,
    },
    /// `Cache::forget($key)` on the PHP app's cache store (`crate::php_cache::forget`).
    CacheForget(E),
    /// `$model->field->value` of a string-backed enum cast (`body_cache.rs`): the case's value.
    /// On a `nullable` column, its value or null.
    EnumValue {
        model: E,
        field: String,
        nullable: bool,
    },
    /// A package model's write through the bridge (`adapter_call`): the adapter returns the
    /// row's key, then the model is read back from the database.
    PackageWrite {
        service: String,
        method: String,
        args: E,
        model: String,
        key_field: String,
        int_key: bool,
    },
}

/// How a loop over an array of objects gives its keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKey {
    /// `array<string, X>`: text (an integer key, which PHP makes of a decimal string, as its
    /// decimal text).
    Text,
    /// `list<X>`, `array<int, X>`, `X[]`.
    Int,
    /// The loop doesn't read the key.
    None,
}

/// The element and key types of a docblock array type: `array<string, X>`, `array<int, X>`,
/// `list<X>`, `array<X>`, `X[]` (and `?`/`null|` around them). The key is `None` when the
/// docblock doesn't say.
fn doc_array(doc: &str) -> Option<(Option<&'static str>, String)> {
    let t = doc.trim().trim_start_matches('?');
    let t = t
        .strip_prefix("null|")
        .or_else(|| t.strip_suffix("|null"))
        .unwrap_or(t)
        .trim();
    if let Some(inner) = t.strip_suffix("[]") {
        return Some((Some("int"), inner.trim().to_owned()));
    }
    let (head, rest) = t.split_once('<')?;
    let inner = rest.strip_suffix('>')?;
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    match (head.trim(), parts.as_slice()) {
        ("list" | "non-empty-list", [v]) => Some((Some("int"), (*v).to_owned())),
        ("array" | "non-empty-array" | "iterable", [v]) => Some((None, (*v).to_owned())),
        ("array" | "non-empty-array" | "iterable", [k, v]) => {
            let key = match *k {
                "string" | "non-empty-string" => Some("string"),
                "int" | "positive-int" | "non-negative-int" => Some("int"),
                _ => None,
            };
            Some((key, (*v).to_owned()))
        }
        _ => None,
    }
}

/// The text of a docblock tag (`@return array<string, X>`), up to the first space outside `<..>`.
fn doc_tag<'a>(doc: &'a str, tag: &str) -> Option<&'a str> {
    let at = doc.find(tag)? + tag.len();
    let rest = doc[at..].trim_start();
    let mut depth = 0_i32;
    for (j, c) in rest.char_indices() {
        match c {
            '<' | '{' | '(' => depth += 1,
            '>' | '}' | ')' => depth -= 1,
            c if c.is_whitespace() && depth <= 0 => return Some(&rest[..j]),
            _ => {}
        }
    }
    Some(rest)
}

impl T<'_, '_> {
    /// The app class a service method's `array` result holds, by its docblock
    /// (`@return array<string, X>`, `X` one of the app's interfaces or value classes, by its name
    /// as the file imports it, unique among the app's classes).
    pub(super) fn php_array_elem(&self, class: &str, method: &str) -> Option<String> {
        let world = self.ctx.services?.world.clone()?;
        let app = self.ctx.app?;
        let (_, parsed) = app.facts.class(class)?;
        let f = parsed.class(class)?.method(method)?;
        let doc = doc_tag(f.doc.as_deref()?, "@return")?;
        let (_, elem) = doc_array(doc)?;
        let elem = elem.trim_start_matches('\\');
        let fqn = if elem.contains('\\') {
            world.has_class(elem).then(|| elem.to_owned())?
        } else {
            world.class_by_basename(elem)?
        };
        (world.interface(&fqn) || world.value_class(&fqn)).then_some(fqn)
    }

    /// The key type a service method's docblock gives its array result.
    fn php_array_key(&self, class: &str, method: &str) -> Option<&'static str> {
        let app = self.ctx.app?;
        let (_, parsed) = app.facts.class(class)?;
        let f = parsed.class(class)?.method(method)?;
        let doc = doc_tag(f.doc.as_deref()?, "@return")?;
        doc_array(doc)?.0
    }

    /// `foreach ($objects as $key => $object)` over an array of the app's objects a service
    /// returned (`Ty::Php`): the body rules run on each entry, the object a trait object of its
    /// interface (an island reads it as it is), the key as the docblock types it.
    pub(super) fn php_objects_foreach(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        let Stmt::Foreach {
            line,
            subject,
            key,
            value: Expr::Var(value),
            body,
        } = s
        else {
            return None;
        };
        let line = *line;
        let key = match key {
            None => None,
            Some(Expr::Var(k)) => Some(k.clone()),
            Some(_) => return None,
        };
        let mark = self.gaps.len();
        let Some((iter, Ty::Php(Some(elem)))) = self.expr(line, subject) else {
            self.gaps.truncate(mark);
            return None;
        };
        let gap = |t: &mut Self, why: String| {
            t.gap(
                line,
                GapClass::NotYet,
                "foreach over an array of the app's objects",
                why,
            );
        };
        let world = self.ctx.services?.world.clone()?;
        let (Some(iface), Some(obj)) = (world.iface_ref(&elem), world.body_ref(&elem)) else {
            gap(
                self,
                format!(
                    "`{elem}` isn't one of the app's interfaces (only those are taken object by object)"
                ),
            );
            return Some(None);
        };
        // The key's type: where the array comes from says it (a service method's docblock).
        let key_kind = match &key {
            None => EntryKey::None,
            Some(_) => {
                let from = match subject {
                    Expr::Var(v) => self.php_sources.get(v).cloned(),
                    Expr::MethodCall { object, method, .. } => match &**object {
                        Expr::Var(o) => self
                            .injected_vars
                            .get(o)
                            .map(|c| (c.clone(), method.clone())),
                        _ => None,
                    },
                    _ => None,
                };
                match from.and_then(|(c, m)| self.php_array_key(&c, &m)) {
                    Some("string") => EntryKey::Text,
                    Some("int") => EntryKey::Int,
                    _ => {
                        gap(
                            self,
                            "a key whose type the docblock doesn't give".to_owned(),
                        );
                        return Some(None);
                    }
                }
            }
        };
        for v in key.iter().chain(std::iter::once(value)) {
            if php_changes(body, v) {
                gap(self, format!("the body changes `${v}`"));
                return Some(None);
            }
        }
        self.island_n += 1;
        let entry = format!("cognate_entry{}", self.island_n);
        let saved = self.vars.clone();
        let mut pre = Vec::new();
        if let Some(k) = &key {
            let ty = if key_kind == EntryKey::Int {
                Ty::Int
            } else {
                Ty::Str
            };
            self.vars.insert(k.clone(), ty);
            pre.push(S::Let {
                name: k.clone(),
                value: E::Console(Box::new(ConsoleE::EntryPart(entry.clone(), 0))),
                mutable: false,
            });
        }
        self.vars.insert(
            value.clone(),
            Ty::Obj(elem.clone(), super::ObjTy::Service(obj)),
        );
        pre.push(S::Let {
            name: value.clone(),
            value: E::Console(Box::new(ConsoleE::EntryPart(entry.clone(), 1))),
            mutable: false,
        });
        self.worker.loops += 1;
        let b = self.block(body);
        self.worker.loops -= 1;
        self.vars = saved;
        let Some(b) = b else {
            return Some(None);
        };
        pre.extend(b);
        Some(Some(vec![S::ForEach {
            var: entry,
            iter: E::Console(Box::new(ConsoleE::ObjEntries {
                value: iter,
                iface,
                key: key_kind,
            })),
            body: pre,
        }]))
    }

    /// `$objects = $service->method();` whose result is an array of the app's objects: where
    /// `$objects` came from (for its keys' type).
    fn remember_php_source(&mut self, s: &Stmt) {
        if let Stmt::Expr(
            _,
            Expr::Assign {
                op: php::AssignOp::Assign,
                target,
                value,
            },
        ) = s
            && let Expr::Var(v) = &**target
        {
            self.php_sources.remove(v);
            if let Expr::MethodCall { object, method, .. } = &**value
                && let Expr::Var(o) = &**object
                && let Some(c) = self.injected_vars.get(o).cloned()
            {
                self.php_sources.insert(v.clone(), (c, method.clone()));
            }
        }
    }
}

/// The facade class of Laravel's cache.
const CACHE: &str = "Illuminate\\Support\\Facades\\Cache";

impl T<'_, '_> {
    /// Expressions of the v0.11 console rules, or `None` to leave `e` to the others.
    pub(super) fn console_expr(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        if let Some(out) = self.enum_value_expr(line, e) {
            return Some(out);
        }
        if let Some(out) = self.package_model_write(line, e) {
            return Some(out);
        }
        match e {
            // `$items->random()`: one model, picked uniformly.
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if method == "random" && args.is_empty() => {
                let mark = self.gaps.len();
                let Some((list, ty)) = self.expr(line, object) else {
                    self.gaps.truncate(mark);
                    return None;
                };
                let (keyed, m) = match ty {
                    Ty::Models(m) => (false, m),
                    Ty::KeyedModels(m) => (true, m),
                    _ => {
                        self.gaps.truncate(mark);
                        return None;
                    }
                };
                Some(Some((
                    E::Console(Box::new(ConsoleE::Random { list, keyed })),
                    Ty::Model(m),
                )))
            }
            // `$models->groupBy('column')`: the models by the column's value.
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if method == "groupBy" && args.len() == 1 => {
                let Some(Expr::Str(col)) = Expr::positional(args, 0) else {
                    return None;
                };
                let mark = self.gaps.len();
                let got = self.expr(line, object);
                let Some((list, Ty::Models(m))) = got else {
                    self.gaps.truncate(mark);
                    return None;
                };
                let field = self.int_or_text_field(line, &m, col, "groupBy()")?;
                Some(Some((
                    E::Console(Box::new(ConsoleE::GroupBy {
                        list,
                        field: field.0,
                        kind: field.1,
                    })),
                    Ty::Groups(m),
                )))
            }
            // `$groups[$key] ?? collect()`: the group's models, or none.
            Expr::Binary(php::BinOp::Coalesce, l, r) if matches!(&**r, Expr::Call(n, a) if n == "collect" && a.is_empty()) =>
            {
                let Expr::Index(base, Some(key)) = &**l else {
                    return None;
                };
                let Expr::Var(v) = &**base else {
                    return None;
                };
                let Some(Ty::Groups(m)) = self.vars.get(v).cloned() else {
                    return None;
                };
                let (k, kt) = self.expr(line, key)?;
                let k = self.to_json(k, &kt);
                Some(Some((
                    E::Console(Box::new(ConsoleE::GroupGet {
                        groups: E::Var(v.clone(), Ty::Groups(m.clone())),
                        key: k,
                    })),
                    Ty::Models(m),
                )))
            }
            // `$models->sortBy('column')` on an integer column: sorted, keys kept.
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if method == "sortBy" && args.len() == 1 => {
                let Some(Expr::Str(col)) = Expr::positional(args, 0) else {
                    return None;
                };
                let mark = self.gaps.len();
                let Some((list, ty)) = self.expr(line, object) else {
                    self.gaps.truncate(mark);
                    return None;
                };
                let (keyed, m) = match ty {
                    Ty::Models(m) => (false, m),
                    Ty::KeyedModels(m) => (true, m),
                    _ => {
                        self.gaps.truncate(mark);
                        return None;
                    }
                };
                let (field, kind) = self.int_or_text_field(line, &m, col, "sortBy()")?;
                if kind != "int" {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "sortBy() on a column that isn't an integer",
                        "PHP's `SORT_REGULAR` compares numeric text as numbers".to_owned(),
                    );
                    return Some(None);
                }
                Some(Some((
                    E::Console(Box::new(ConsoleE::SortBy { list, keyed, field })),
                    Ty::KeyedModels(m),
                )))
            }
            _ => None,
        }
    }

    /// A model's non-null integer or text field by its column: (field, `int` | `text`).
    fn int_or_text_field(
        &mut self,
        line: u32,
        model: &str,
        col: &str,
        what: &str,
    ) -> Option<(String, &'static str)> {
        let app = self.ctx.app?;
        let m = app.model(model)?;
        let f = m.fields.iter().find(|f| column_of(f) == col).cloned();
        match f {
            Some(f) if !f.nullable => match f.ty {
                FieldType::I64 | FieldType::I32 | FieldType::I16 => Some((f.name, "int")),
                FieldType::Text => Some((f.name, "text")),
                _ => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        &format!("{what} on a column of another type"),
                        format!("`{model}::{col}`"),
                    );
                    None
                }
            },
            _ => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    &format!("{what} on a column that may be null or isn't mapped"),
                    format!("`{model}::{col}`"),
                );
                None
            }
        }
    }

    /// `return Cache::rememberForever($key, fn)` (also `remember($key, $ttl, fn)`, `sear()`) in one
    /// of the app's functions: the closure's value, computed where PHP's cache would return it.
    /// The generated app doesn't share PHP's cache store: laravel-rust's cache can't read what
    /// Laravel `serialize()`d into it, and a copy of its own would keep serving a value after the
    /// PHP app calls `Cache::forget()` (an edit through a page PHP serves).
    ///
    /// Recomputing is proved equal to PHP's cached value only when the closure reads the code and
    /// its constants alone ([`reads_only_code`]): its value is then the same on every call,
    /// whatever PHP's store holds. A closure that reads anything else (the database, `$this`, a
    /// call, a `use`d variable) equals PHP's cached value only while the app forgets the key on
    /// every change to what it reads: that is a human's answer (`cache:<file>:<line>`, answer
    /// `recompute`, in `--decisions`); without one it is a gap with a review entry
    /// ([`T::cache_recompute_answer`]). Either way `Cache::forget()` has nothing to forget.
    pub(super) fn cache_stmt(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        // The PHP app's own store, when the generator proves it (v0.12, `body_cache.rs`).
        if let Some(out) = self.cache_shared(s) {
            return Some(out);
        }
        match s {
            Stmt::Expr(
                line,
                Expr::StaticCall {
                    class,
                    method,
                    args,
                },
            ) if class.trim_start_matches('\\') == CACHE
                && method == "forget"
                && args.len() == 1 =>
            {
                let key = Expr::positional(args, 0)?;
                if matches!(key, Expr::Str(_) | Expr::Var(_) | Expr::Interp(_)) {
                    return Some(Some(Vec::new()));
                }
                let (k, _) = self.expr(*line, key)?;
                Some(Some(vec![S::Let {
                    name: "cognate_cache_key".to_owned(),
                    value: k,
                    mutable: false,
                }]))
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
                && self.ctx.mode == super::Mode::Function =>
            {
                let line = *line;
                let want = if method == "remember" { 3 } else { 2 };
                if args.len() != want || args.iter().any(|a| a.name.is_some() || a.spread) {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        &format!("Cache::{method}() with other arguments"),
                        String::new(),
                    );
                    return Some(None);
                }
                let Some(Expr::Closure(f)) = Expr::positional(args, want - 1) else {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        &format!("Cache::{method}() with a callback that isn't a closure"),
                        String::new(),
                    );
                    return Some(None);
                };
                if f.arrow || !f.params.is_empty() || f.uses.iter().any(|u| php_changes(&f.body, u))
                {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        &format!("Cache::{method}() with a closure of another shape"),
                        String::new(),
                    );
                    return Some(None);
                }
                let decided = if f.uses.is_empty() && reads_only_code(&f.body) {
                    None
                } else {
                    match self.cache_recompute_answer(line, method) {
                        Some(d) => Some(d),
                        None => return Some(None),
                    }
                };
                // The key (and the time to live) are evaluated first, as PHP evaluates the
                // arguments; their values aren't needed.
                let mut out = Vec::new();
                for (i, a) in args[..want - 1].iter().enumerate() {
                    if matches!(
                        a.value,
                        Expr::Str(_) | Expr::Int(_) | Expr::Var(_) | Expr::Interp(_)
                    ) {
                        continue;
                    }
                    let (v, _) = self.expr(line, &a.value)?;
                    out.push(S::Let {
                        name: format!("cognate_cache_arg{i}"),
                        value: v,
                        mutable: false,
                    });
                }
                // The closure sees `$this` and what it `use`s; its `return`s are the function's.
                let saved = self.vars.clone();
                self.vars
                    .retain(|k, _| f.uses.contains(k) || k == "this" || k == "cognate_this");
                // The `return`'s own count covers the closure's expressions (`credit_stmt`).
                let counted = self.counts.translated;
                let b = self.block(&f.body);
                self.counts.translated = counted;
                self.vars = saved;
                let Some(b) = b else {
                    return Some(None);
                };
                out.extend(b);
                if let (Some(d), Some(app)) = (decided, self.ctx.app) {
                    let mut applied = app.resolve_decided.borrow_mut();
                    if !applied.iter().any(|x| x.unit == d.unit) {
                        applied.push(d);
                    }
                }
                Some(Some(out))
            }
            _ => None,
        }
    }

    /// A human's `recompute` answer for the `Cache::remember*()` at `line` (`cache:<file>:<line>`,
    /// bound to the file's SHA-256), to apply once the closure is translated; without one (or with
    /// a stale one) a `not_yet` gap and a review entry that proposes it, and `None`.
    fn cache_recompute_answer(&mut self, line: u32, method: &str) -> Option<Decided> {
        let Some(app) = self.ctx.app else {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("Cache::{method}() over values read at run time"),
                String::new(),
            );
            return None;
        };
        let file = self.ctx.file.clone();
        let unit = format!("cache:{file}:{line}");
        let answer = app
            .resolve_answers
            .borrow()
            .iter()
            .find(|d| d.unit == unit)
            .cloned();
        let mut stale = None;
        if let Some(d) = answer {
            match crate::decisions::stale(&app.facts.app_dir, &d, &file) {
                None => {
                    return Some(Decided {
                        unit,
                        decision: d.id.clone(),
                        answer: d.answer.clone(),
                        middleware: Vec::new(),
                        by: d.by.clone(),
                        at: d.at.clone(),
                    });
                }
                Some(why) => stale = Some(why),
            }
        }
        self.gap(
            line,
            GapClass::NotYet,
            &format!("Cache::{method}() over values read at run time"),
            format!(
                "PHP serves the value it cached until the key is forgotten; the closure reads more than the code and its constants, so recomputing it is equal only while the app forgets the key on every change (review `{unit}`)"
            ),
        );
        let binds = Binds {
            input: FileHash {
                file: file.clone(),
                sha256: file_sha256(&app.facts.app_dir, &file).unwrap_or_default(),
            },
            middleware: Vec::new(),
            classes: Vec::new(),
        };
        let question = format!(
            "May the value `Cache::{method}()` keeps at {file}:{line} be recomputed on every call?"
        );
        let mut reviews = app.reviews.borrow_mut();
        if reviews.iter().any(|r| r.unit == unit) {
            return None;
        }
        reviews.push(Review {
            unit: unit.clone(),
            kind: "cache".to_owned(),
            question: question.clone(),
            found: vec![format!(
                "{file}:{line}: `Cache::{method}()` keeps its closure's value; the closure reads values that can change at run time (the database, `$this`, a call or a `use`d variable)"
            )],
            why: stale.clone().unwrap_or_else(|| {
                format!(
                    "The generator cannot confirm a shared database cache ({}). Until you approve recomputation, translation stops at this call. With approval, the generated app reruns the closure on each translated call. If the data changes while PHP still holds the old value, the two results can differ. Approve only if the app invalidates the key whenever the data changes.",
                    app.cache.not_database.as_deref().unwrap_or("not proved")
                )
            }),
            proposed: serde_json::json!({
                "id": "",
                "unit": unit,
                "answer": "recompute",
                "by": crate::review::BY,
                "at": "",
                "binds": binds,
                "note": "recompute; approve when the app forgets this key on every change to what the closure reads",
            }),
            options: Vec::new(),
            owner_fix: vec![
                "Compute the value without `Cache::remember*()`, or let the closure read only the code and its constants: either translates as it is.".to_owned(),
            ],
        });
        drop(reviews);
        app.questions.borrow_mut().push(Decision {
            unit,
            question,
            options: vec!["recompute".to_owned()],
            emitted: "a gap: the function isn't translated from this statement on".to_owned(),
            hint: Some(
                "proposed: recompute, when the app forgets the key on every change (cognate/review.json)"
                    .to_owned(),
            ),
            binds: Some(binds),
            stale,
        });
        None
    }
}

/// Whether a `Cache::remember*()` closure reads the code and its constants alone: literals,
/// constants (`X::C`, `X::class`, global constants), its own local variables and operators,
/// array reads and writes, `isset()`, `empty()` and `match` over them. No call of any kind, no
/// property or static property, no `new`, no `$this`: nothing PHP could read from the database,
/// the clock, the configuration or a file; and no `echo` (PHP prints once, when it caches) or
/// statement the parser didn't read. Its value is then the same on every call.
fn reads_only_code(body: &[Stmt]) -> bool {
    fn plain(body: &[Stmt]) -> bool {
        body.iter().all(|s| match s {
            Stmt::Echo(..) | Stmt::Unsupported(..) => false,
            Stmt::If {
                branches,
                otherwise,
                ..
            } => branches.iter().all(|(_, b)| plain(b)) && otherwise.iter().all(|b| plain(b)),
            Stmt::Foreach { body, .. } | Stmt::While { body, .. } => plain(body),
            Stmt::Try {
                body,
                catches,
                finally,
                ..
            } => {
                plain(body)
                    && catches.iter().all(|c| plain(&c.body))
                    && finally.iter().all(|b| plain(b))
            }
            _ => true,
        })
    }
    if !plain(body) {
        return false;
    }
    let mut only_code = true;
    for s in body {
        php::visit_stmt(s, &mut |e| {
            let allowed = match e {
                Expr::Var(v) => v != "this",
                Expr::Str(_)
                | Expr::Int(_)
                | Expr::Float(_)
                | Expr::Bool(_)
                | Expr::Null
                | Expr::Interp(_)
                | Expr::Array(_)
                | Expr::ClassName(_)
                | Expr::ClassConst(..)
                | Expr::Const(_)
                | Expr::Index(..)
                | Expr::Binary(..)
                | Expr::Unary(..)
                | Expr::Assign { .. }
                | Expr::Ternary { .. }
                | Expr::Isset(_)
                | Expr::Empty(_)
                | Expr::Match { .. } => true,
                _ => false,
            };
            only_code &= allowed;
        });
    }
    only_code
}

impl T<'_, '_> {
    /// The package class a model's class extends (through the app's own classes), when it isn't
    /// Laravel's.
    fn package_parent(&self, class: &str) -> Option<String> {
        let app = self.ctx.app?;
        let mut owner = class.to_owned();
        for _ in 0..8 {
            let (_, parsed) = app.facts.class(&owner)?;
            let parent = parsed.class(&owner)?.extends.clone()?;
            let parent = parent.trim_start_matches('\\').to_owned();
            if parent.starts_with("App\\") || parent.starts_with("Modules\\") {
                owner = parent;
                continue;
            }
            return (!parent.starts_with("Illuminate\\")).then_some(parent);
        }
        None
    }

    /// `Model::firstOrCreate([..], [..])` (also `create([..])`, `updateOrCreate([..], [..])`, and
    /// the same after `Model::query()`) on a model whose class extends a package's model: the
    /// package fires its own model events around the write (stancl/tenancy's `Tenant` creates
    /// and migrates the tenant's database on `TenantCreated`), which only PHP runs. The write goes
    /// to the PHP app through the bridge (`adapter_call`, a static call of a generated adapter
    /// that returns the row's key), and the model is read back by that key. Wired in a command
    /// (no user) and in a handler with no session; elsewhere it stays a (b) gap.
    fn package_model_write(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let (class, method, args) = match e {
            Expr::StaticCall {
                class,
                method,
                args,
            } => (class, method, args),
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } => match &**object {
                Expr::StaticCall {
                    class,
                    method: q,
                    args: qa,
                } if q == "query" && qa.is_empty() => (class, method, args),
                _ => return None,
            },
            _ => return None,
        };
        let want = match method.as_str() {
            "firstOrCreate" | "updateOrCreate" => 2,
            "create" => 1,
            _ => return None,
        };
        let class = class.trim_start_matches('\\').to_owned();
        let model = self.ctx.structs.get(&class)?.clone();
        let evidence = self.package_model(&class)?;
        let parent = self.package_parent(&class)?;
        let app = self.ctx.app?;
        let construct = format!("{}::{method}()", crate::names::basename(&class));
        let unwired = |t: &mut Self, why: String| {
            t.gap(line, GapClass::ThirdParty, &construct, why);
            t.gaps.last_mut().expect("the gap just added").bridge =
                Some(crate::report::Bridge::AdapterCall);
            Some(None)
        };
        let Some((unit, sessionless)) = app.adapters.scope.borrow().clone() else {
            return unwired(
                self,
                format!(
                    "{evidence}; the bridge carries such a write from a command or a handler, not from here yet"
                ),
            );
        };
        if !sessionless {
            return unwired(
                self,
                format!(
                    "{evidence}; a route of this handler has a session, and the write isn't run as a guest"
                ),
            );
        }
        if args.len() > want || args.iter().any(|a| a.name.is_some() || a.spread) {
            return unwired(self, format!("{evidence}; arguments of another shape"));
        }
        let names = ["attributes", "values"];
        let mut params = Vec::new();
        let mut values = Vec::new();
        let mut chain_args = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let Expr::Array(items) = &a.value else {
                return unwired(self, format!("{evidence}; an array the code computes"));
            };
            let mut obj = Vec::new();
            let mut kind: Option<&str> = None;
            for it in items {
                let Some(Expr::Str(k)) = &it.key else {
                    return unwired(self, format!("{evidence}; a key the code computes"));
                };
                let (v, t) = self.expr(line, &it.value)?;
                let tn = match t {
                    Ty::Str => "string",
                    Ty::Int => "int",
                    Ty::Float => "float",
                    Ty::Bool => "bool",
                    other => {
                        return unwired(
                            self,
                            format!(
                                "{evidence}; a value of type {other:?} (the bridge carries text, numbers and booleans)"
                            ),
                        );
                    }
                };
                if kind.is_some_and(|x| x != tn) {
                    return unwired(
                        self,
                        format!(
                            "{evidence}; values of more than one type (the manifest's `array<string, T>` holds one)"
                        ),
                    );
                }
                kind = Some(tn);
                obj.push((k.clone(), v));
            }
            let name = names[i].to_owned();
            params.push((
                name.clone(),
                format!("array<string, {}>", kind.unwrap_or("string")),
            ));
            values.push((name.clone(), E::JsonObject(obj)));
            chain_args.push(name);
        }
        let m = app.model(&model)?.clone();
        let key = m
            .fields
            .iter()
            .find(|f| f.key)
            .or_else(|| m.fields.iter().find(|f| f.name == "id"))?
            .clone();
        let (key_type, int_key) = match key.ty {
            FieldType::Text => ("string", false),
            FieldType::I64 => ("int", true),
            _ => {
                return unwired(self, format!("{evidence}; a key of type {:?}", key.ty));
            }
        };
        let package = super::adapters::package_of_namespace(app.facts, &parent);
        let service = super::adapters::service_name(&package);
        let adapter_class = format!("{}Adapter", crate::names::type_name(&service));
        let base = crate::names::basename(&class);
        let name = format!(
            "{}{}{}{}",
            base[..1].to_ascii_lowercase(),
            &base[1..],
            method[..1].to_ascii_uppercase(),
            &method[1..]
        );
        let shape = super::adapters::AdapterMethod {
            name: name.clone(),
            receiver: (String::new(), String::new()),
            chain: vec![
                (method.clone(), chain_args),
                ("getKey".to_owned(), Vec::new()),
            ],
            params,
            on_class: Some(class.clone()),
            returns: Some(key_type.to_owned()),
        };
        let location = format!("{}:{line}", self.ctx.file);
        {
            let mut uses = app.adapters.uses.borrow_mut();
            let clash = uses
                .iter()
                .any(|u| u.service == service && u.method.name == name && u.method != shape);
            if clash {
                drop(uses);
                return unwired(
                    self,
                    format!("{evidence}; another call of `{name}` has another shape"),
                );
            }
            if !uses
                .iter()
                .any(|u| u.unit == unit && u.location == location)
            {
                uses.push(super::adapters::AdapterUse {
                    unit,
                    location,
                    package,
                    source_trait: parent,
                    service: service.clone(),
                    class: adapter_class,
                    method: shape,
                    evidence: Some(evidence),
                });
            }
        }
        self.package_calls += 1;
        Some(Some((
            E::Console(Box::new(ConsoleE::PackageWrite {
                service,
                method: name,
                args: E::JsonObject(values),
                model: model.clone(),
                key_field: key.name.clone(),
                int_key,
            })),
            Ty::Model(model),
        )))
    }
}

#[cfg(test)]
mod tests {
    use crate::php::{self, Expr, Stmt};

    /// [`super::reads_only_code`] on the closure of the first method's
    /// `return Cache::rememberForever('k', function () { .. });`.
    fn only_code(closure_body: &str) -> bool {
        let src = format!(
            "<?php class Edition {{ const DAYS = 21; public function rules(): array {{ return Cache::rememberForever('k', function (): array {{ {closure_body} }}); }} }}"
        );
        let file = php::parse(src.as_bytes());
        let Some(Stmt::Return(_, Some(Expr::StaticCall { args, .. }))) =
            file.classes[0].methods[0].body.first()
        else {
            panic!("no return of a static call in: {src}");
        };
        let Some(Expr::Closure(f)) = args.last().map(|a| &a.value) else {
            panic!("no closure in: {src}");
        };
        super::reads_only_code(&f.body)
    }

    #[test]
    fn a_cache_closure_over_code_and_constants_alone_is_proved() {
        assert!(only_code(
            "$rules = ['days' => self::DAYS, 'kind' => Edition::class]; $rules['renewals'] = 2 * 3; return $rules;"
        ));
        assert!(only_code(
            "$out = []; foreach ([1, 2] as $n) { if ($n > 1) { $out[] = $n; } } return $out;"
        ));
        for reads in [
            "return $this->parts()->get()->all();",
            "return ['id' => $this->id];",
            "return [now()->year];",
            "return [config('app.name')];",
            "return [Part::count()];",
            "return [new Part()];",
            "echo 'cached'; return [];",
        ] {
            assert!(!only_code(reads), "{reads}");
        }
    }
}
