//! Transactions and queued jobs (generators v0.7).
//!
//! - `DB::transaction(function () use (..) { .. })`: the closure's statements are translated by the
//!   same rules, inside `laravel::db::transaction`, whose callback's queries on the default
//!   connection belong to the transaction (laravel-rust-database 0.1.5 `src/db/transaction.rs`:
//!   `run_once` runs the callback in `callbacks::scope(transaction.frame(), ..)`). A `throw` in it
//!   rolls back and goes on up, as PHP's `ManagesTransactions::transaction` rethrows after
//!   `rollBack()`.
//! - A job a body dispatches (`X::dispatch(..)`, `dispatch(new X(..))`) runs by PHP's production
//!   rules (Laravel 13 `Queue::shouldDispatchAfterCommit`, `Queue::enqueueUsing`,
//!   `SyncQueue::push`), decided at run time from the app's `config/queue.php`
//!   (`src/queueing.rs`): held until the transaction commits when the job or its connection says
//!   so, run in place on the `sync` driver, pushed at once otherwise (on the `database` driver in
//!   the open transaction, when the jobs are on its connection). A connection the generated
//!   app can't use (`refusal`) is a gap when the app's PHP says the job goes there, and a run-time
//!   501 when the environment does.

use super::writes::Write;
use super::{AppE, AppS, E, Mode, S, T, Ty};
use crate::hooks;
use crate::ir::{ConfigBool, ConfigText, QueueConfig};
use crate::names;
use crate::php::{self, Expr, Stmt};
use crate::report::{Gap, GapClass};

pub(crate) enum InsertCatch {
    AbortedCommit,
    QueryException,
}

/// A direct insert and a catch that immediately returns from the transaction. Stay at
/// the same level. A nested transaction rolls back to its savepoint before the catch,
/// and a second query in the catch can itself fail before commit.
pub(crate) fn insert_catch(stmts: &[S]) -> Option<InsertCatch> {
    fn caught(stmt: &S) -> Option<InsertCatch> {
        let S::App(app) = stmt else { return None };
        let AppS::Try(t) = &**app else { return None };
        let [S::App(write)] = t.body.as_slice() else {
            return None;
        };
        let AppS::Effect(E::App(expr)) = &**write else {
            return None;
        };
        let [catch] = t.catches.as_slice() else {
            return None;
        };
        let [class] = catch.classes.as_slice() else {
            return None;
        };
        let [S::App(exit)] = catch.body.as_slice() else {
            return None;
        };
        if !matches!(&**expr, AppE::Create { .. })
            || !matches!(
                &**exit,
                AppS::Return(E::Str(_) | E::Int(_) | E::Bool(_) | E::Float(_) | E::Null)
                    | AppS::ReturnVoid
            )
        {
            return None;
        }
        if catch.foreign_fails_closed
            && class.eq_ignore_ascii_case(r"Illuminate\Database\QueryException")
        {
            Some(InsertCatch::QueryException)
        } else if !catch.foreign_fails_closed && class.eq_ignore_ascii_case("Throwable") {
            Some(InsertCatch::AbortedCommit)
        } else {
            None
        }
    }

    stmts.iter().find_map(|stmt| {
        let S::App(app) = stmt else { return None };
        let AppS::Transaction {
            body, tenant: None, ..
        } = &**app
        else {
            return None;
        };
        body.iter().find_map(caught)
    })
}

/// What a `return` inside a transaction's closure gives.
#[derive(Debug, Clone, Default)]
pub struct TxScope {
    /// The closure's declared return type (`: Order`), when it has one.
    pub declared: Option<Ty>,
    /// The types its `return`s gave.
    pub returns: Vec<Ty>,
    /// The model each `return` gave when the body created it (`body_created.rs`), and whether the
    /// request did.
    pub held: Vec<Option<super::created::Held>>,
    pub recent: Vec<super::created::Recent>,
    /// The closure runs inside a transaction: a `DB::transaction()` callback, or a tenant's
    /// `run()` callback inside one.
    pub in_tx: bool,
    /// The closure is a tenant's `run()` callback: stancl gives the tenant before it back when it
    /// ends, so a tenant initialized inside doesn't outlive it.
    pub run: bool,
}

/// What runs a closure the body rules translate in place: a transaction, or a tenant's `run()`.
enum Runner {
    Transaction,
    /// `$tenant->run(fn)` (stancl/tenancy's `TenantRun`): the tenant model, its variable name
    /// and model.
    Tenant(E),
    /// `tenancy()->central(fn)` (stancl/tenancy's `Tenancy::central`, v0.11): the block runs
    /// outside the tenant.
    Central,
}

impl Runner {
    fn label(&self) -> &'static str {
        match self {
            Runner::Transaction => "DB::transaction() callback",
            Runner::Tenant(_) => "$tenant->run() callback",
            Runner::Central => "tenancy()->central() callback",
        }
    }
}

/// Where a transaction's value goes.
enum Bind {
    Var(String),
    Return,
    Discard,
}

/// `DB::transaction($callback[, $attempts])`: the callback and the attempts argument.
pub fn db_transaction(e: &Expr) -> Option<(&php::FunctionLike, Option<&Expr>)> {
    let Expr::StaticCall {
        class,
        method,
        args,
    } = e
    else {
        return None;
    };
    if method != "transaction" || names::basename(class) != "DB" {
        return None;
    }
    let Some(Expr::Closure(f)) = Expr::positional(args, 0) else {
        return None;
    };
    Some((f, Expr::positional(args, 1)))
}

/// The expressions inside the closures of `DB::transaction()` calls in `s`: they are counted
/// where the closure's statements are translated, not again with the statement that holds them.
pub fn closure_exprs(s: &Stmt) -> usize {
    let mut n = 0;
    php::for_each_expr_in_stmt(s, &mut |e| n += in_closures(e));
    n
}

fn in_closures(e: &Expr) -> usize {
    if let Expr::MethodCall {
        object,
        method,
        args,
        ..
    } = e
        && method == "map"
        && let [a] = args.as_slice()
        && let Expr::Closure(f) = &a.value
        && !f.arrow
        && !matches!(f.body.as_slice(), [Stmt::Return(_, Some(_))])
    {
        let mut k = 0;
        for st in &f.body {
            php::visit_stmt(st, &mut |_| k += 1);
        }
        return k + in_closures(object);
    }
    if let Some((f, _)) = db_transaction(e) {
        let mut k = 0;
        for st in &f.body {
            php::visit_stmt(st, &mut |_| k += 1);
        }
        return k;
    }
    if matches!(e, Expr::Closure(_)) {
        return 0;
    }
    let mut k = 0;
    php::for_each_child(e, &mut |c| k += in_closures(c));
    k
}

/// Visits `e` and its sub-expressions, but not the statements of the closures in it.
pub fn visit_outside_closures(e: &Expr, f: &mut dyn FnMut(&Expr)) {
    f(e);
    if matches!(e, Expr::Closure(_)) {
        return;
    }
    php::for_each_child(e, &mut |c| visit_outside_closures(c, f));
}

/// The variables a block assigns (`x = ..`), its nested blocks included.
pub(super) fn assigned(stmts: &[S], out: &mut Vec<String>) {
    for s in stmts {
        match s {
            S::Assign { name, .. } => out.push(name.clone()),
            S::If {
                branches,
                otherwise,
            } => {
                for (_, b) in branches {
                    assigned(b, out);
                }
                if let Some(o) = otherwise {
                    assigned(o, out);
                }
            }
            S::ForEach { body, .. } | S::InTenant { body, .. } => assigned(body, out),
            S::LetSome { otherwise, .. } => assigned(otherwise, out),
            S::App(a) => match &**a {
                AppS::InTenant { body, .. } => assigned(body, out),
                AppS::Transaction {
                    body, bind, assign, ..
                } => {
                    if *assign && let Some(b) = bind {
                        out.push(b.clone());
                    }
                    assigned(body, out);
                }
                AppS::Try(t) => {
                    assigned(&t.body, out);
                    for c in &t.catches {
                        assigned(&c.body, out);
                    }
                }
                AppS::ForEachJson(l) => assigned(&l.body, out),
                AppS::While { body, .. } | AppS::MustSome { body, .. } => assigned(body, out),
                _ => {}
            },
            _ => {}
        }
    }
}

impl T<'_, '_> {
    /// Whether the statements being translated run inside a transaction.
    pub(super) fn in_transaction(&self) -> bool {
        self.tx.as_ref().is_some_and(|t| t.in_tx)
    }

    /// `return DB::transaction(..)`, `$x = DB::transaction(..)` and `DB::transaction(..);`.
    pub(super) fn tx_stmt(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        self.ctx.app?;
        let (line, bind, call) = match s {
            Stmt::Return(line, Some(e)) => (*line, Bind::Return, e),
            Stmt::Expr(
                line,
                Expr::Assign {
                    op: php::AssignOp::Assign,
                    target,
                    value,
                },
            ) => match &**target {
                Expr::Var(v) => (*line, Bind::Var(v.clone()), &**value),
                _ => return None,
            },
            Stmt::Expr(line, e) => (*line, Bind::Discard, e),
            _ => return None,
        };
        let (f, attempts) = db_transaction(call)?;
        Some(self.transaction(line, f, attempts, bind))
    }

    /// `return $tenant->run(fn)`, `$x = $tenant->run(fn)` and `$tenant->run(fn);` on a stancl/tenancy
    /// tenant model: the callback's statements run in the tenant (`crate::bridge::run_in`), as
    /// `TenantRun::run` initializes the tenant, calls the callback with it and goes back to the
    /// tenant before (or to none).
    pub(super) fn tenant_run_stmt(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        self.ctx.app?;
        let (line, bind, call) = match s {
            Stmt::Return(line, Some(e)) => (*line, Bind::Return, e),
            Stmt::Expr(
                line,
                Expr::Assign {
                    op: php::AssignOp::Assign,
                    target,
                    value,
                },
            ) => match &**target {
                Expr::Var(v) => (*line, Bind::Var(v.clone()), &**value),
                _ => return None,
            },
            Stmt::Expr(line, e) => (*line, Bind::Discard, e),
            _ => return None,
        };
        let Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } = call
        else {
            return None;
        };
        if method != "run" {
            return None;
        }
        let Expr::Var(tv) = &**object else {
            return None;
        };
        let Some(Ty::Model(model)) = self.vars.get(tv).cloned() else {
            return None;
        };
        if !self.is_tenant_model(&model) {
            return None;
        }
        let Some(Expr::Closure(f)) = Expr::positional(args, 0) else {
            self.gap(
                line,
                GapClass::NotYet,
                "$tenant->run() with something other than a closure",
                String::new(),
            );
            return Some(None);
        };
        if args.len() != 1 {
            self.gap(
                line,
                GapClass::NotYet,
                "$tenant->run() with more than one argument",
                String::new(),
            );
            return Some(None);
        }
        let has_id = self
            .ctx
            .fields
            .get(&model)
            .is_some_and(|f| f.iter().any(|(n, _, _)| n == "id"));
        if !has_id {
            self.gap(
                line,
                GapClass::NotYet,
                "tenant model without an `id` key",
                format!("`{model}`"),
            );
            return Some(None);
        }
        let tenant = E::Var(tv.clone(), Ty::Model(model.clone()));
        let out = self.closure_block(line, f, None, bind, Runner::Tenant(tenant));
        if out.is_some() {
            self.uses.tenant = true;
            if let Some(app) = self.ctx.app {
                app.tenant_used.set(true);
            }
        }
        Some(out)
    }

    /// `tenancy()->central(fn)` returned, assigned or run for its effect (v0.11): the callback's
    /// statements by the body rules, run outside the tenant (`crate::bridge::central`), their
    /// value back where PHP returns it.
    pub(super) fn tenancy_central_stmt(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        self.ctx.app?;
        let (line, bind, call) = match s {
            Stmt::Return(line, Some(e)) => (*line, Bind::Return, e),
            Stmt::Expr(
                line,
                Expr::Assign {
                    op: php::AssignOp::Assign,
                    target,
                    value,
                },
            ) => match &**target {
                Expr::Var(v) => (*line, Bind::Var(v.clone()), &**value),
                _ => return None,
            },
            Stmt::Expr(line, e) => (*line, Bind::Discard, e),
            _ => return None,
        };
        let Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } = call
        else {
            return None;
        };
        if method != "central"
            || !matches!(&**object, Expr::Call(n, a) if n == "tenancy" && a.is_empty())
        {
            return None;
        }
        let (Some(Expr::Closure(f)), 1) = (Expr::positional(args, 0), args.len()) else {
            self.gap(
                line,
                GapClass::NotYet,
                "tenancy()->central() with something other than one closure",
                String::new(),
            );
            return Some(None);
        };
        let out = self.closure_block(line, f, None, bind, Runner::Central);
        if out.is_some() {
            self.uses.tenant = true;
            if let Some(app) = self.ctx.app {
                app.tenant_used.set(true);
            }
        }
        Some(out)
    }

    /// Whether the generated model `model` is a stancl/tenancy tenant (its PHP class extends
    /// stancl's `Tenant`) that doesn't define its own `run()`.
    fn is_tenant_model(&self, model: &str) -> bool {
        self.tenant_model_without(model, &["run"])
    }

    /// Whether one of the app's models is a stancl/tenancy tenant (v0.11).
    pub(super) fn app_has_tenancy(&self) -> bool {
        let Some(app) = self.ctx.app else {
            return false;
        };
        app.models.keys().any(|m| self.tenant_model_without(m, &[]))
    }

    /// Whether `$tenant->getTenantKey()` on the generated model `model` reads its `id`: a
    /// stancl/tenancy tenant whose app classes override neither `getTenantKey()` nor
    /// `getTenantKeyName()` (stancl's are `getAttribute('id')`).
    pub(super) fn tenant_key_is_id(&self, model: &str) -> bool {
        self.tenant_model_without(model, &["getTenantKey", "getTenantKeyName"])
    }

    /// Whether the generated model `model` is a stancl/tenancy tenant (its PHP class extends
    /// stancl's `Tenant`) whose app classes define none of `methods`.
    fn tenant_model_without(&self, model: &str, methods: &[&str]) -> bool {
        let Some(app) = self.ctx.app else {
            return false;
        };
        let Some((class, _)) = app.structs.iter().find(|(_, s)| s.as_str() == model) else {
            return false;
        };
        let mut owner = class.clone();
        for _ in 0..8 {
            let Some((_, parsed)) = app.facts.class(&owner) else {
                return false;
            };
            let Some(c) = parsed.class(&owner) else {
                return false;
            };
            if methods
                .iter()
                .any(|m| c.method(m).is_some() || hooks::in_traits(app.facts, c, m, hooks::MODEL))
            {
                return false;
            }
            match c.extends.as_deref().map(|p| p.trim_start_matches('\\')) {
                Some(p) if p.starts_with("Stancl\\Tenancy\\") => {
                    return p == "Stancl\\Tenancy\\Database\\Models\\Tenant";
                }
                Some(p) if p.starts_with("App\\") => owner = p.to_owned(),
                _ => return false,
            }
        }
        false
    }

    /// A `return` inside a transaction's closure: the closure's value.
    pub(super) fn tx_return(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        let Stmt::Return(line, value) = s else {
            return None;
        };
        self.tx.as_ref()?;
        let line = *line;
        let out = match value {
            None => {
                self.tx.as_mut()?.returns.push(Ty::Null);
                AppS::ReturnVoid
            }
            Some(v) => {
                let Some((x, ty)) = self.expr(line, v) else {
                    return Some(None);
                };
                self.tx_held(&x);
                let Some((x, ty)) = self.tx_value(line, x, ty) else {
                    return Some(None);
                };
                self.tx.as_mut()?.returns.push(ty);
                AppS::Return(x)
            }
        };
        Some(Some(vec![S::App(Box::new(out))]))
    }

    /// The model a transaction's closure returns, when the body created it.
    fn tx_held(&mut self, x: &E) {
        let (held, recent) = (self.held_by(x), self.recent_of(x));
        if let Some(t) = self.tx.as_mut() {
            t.held.push(held);
            t.recent.push(recent);
        }
    }

    /// A value a transaction's closure returns, as its declared type.
    fn tx_value(&mut self, line: u32, x: E, ty: Ty) -> Option<(E, Ty)> {
        match self.tx.as_ref().and_then(|t| t.declared.clone()) {
            Some(d) if d != ty => {
                let c = self.coerce(line, x, &ty, &d)?;
                Some((c, d))
            }
            Some(d) => Some((x, d)),
            None => Some((x, ty)),
        }
    }

    fn transaction(
        &mut self,
        line: u32,
        f: &php::FunctionLike,
        attempts: Option<&Expr>,
        bind: Bind,
    ) -> Option<Vec<S>> {
        if let Some(a) = attempts
            && !matches!(a, Expr::Int(1))
        {
            self.gap(
                line,
                GapClass::NotYet,
                "DB::transaction() with retries",
                "An `$attempts` value above 1 requires retrying the transaction callback with the caller's variables. The generator does not support these retries.".to_owned(),
            );
            return None;
        }
        if !f.params.is_empty() {
            self.gap(
                line,
                GapClass::NotYet,
                "DB::transaction() callback that takes the connection",
                format!("`${}`", f.params[0].name),
            );
            return None;
        }
        self.closure_block(line, f, attempts, bind, Runner::Transaction)
    }

    /// The closure of a transaction or of a tenant's `run()`, translated in place: its
    /// statements see what it `use`s (an arrow function, every variable), its `return`s give
    /// its value.
    fn closure_block(
        &mut self,
        line: u32,
        f: &php::FunctionLike,
        _attempts: Option<&Expr>,
        bind: Bind,
        runner: Runner,
    ) -> Option<Vec<S>> {
        let label = runner.label();
        // `TenantRun::run` passes the tenant to the callback: a callback that takes it would read
        // the caller's model by value in the block; not translated yet.
        if matches!(runner, Runner::Central) && !f.params.is_empty() {
            self.gap(
                line,
                GapClass::NotYet,
                "tenancy()->central() callback that takes the tenant",
                format!("`${}`", f.params[0].name),
            );
            return None;
        }
        if let Runner::Tenant(_) = &runner
            && !f.params.is_empty()
        {
            self.gap(
                line,
                GapClass::NotYet,
                "$tenant->run() callback that takes the tenant",
                format!("`${}`", f.params[0].name),
            );
            return None;
        }
        let declared = match f.returns.as_deref().map(|r| r.trim_start_matches('\\')) {
            None => None,
            Some("void") => Some(Ty::Null),
            Some(r) => match self.hint_ty(r, false) {
                Some(t) => Some(t),
                None => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        &format!("{label} whose return type isn't translated"),
                        format!("`{r}`"),
                    );
                    return None;
                }
            },
        };
        // The closure sees what it `use`s; an arrow function sees every variable, by value.
        let saved = self.vars.clone();
        if !f.arrow {
            self.vars.retain(|k, _| f.uses.iter().any(|u| u == k));
        }
        let in_tx =
            matches!(runner, Runner::Transaction) || self.tx.as_ref().is_some_and(|t| t.in_tx);
        let outer = self.tx.replace(TxScope {
            declared: declared.clone(),
            returns: Vec::new(),
            held: Vec::new(),
            recent: Vec::new(),
            in_tx,
            run: matches!(runner, Runner::Tenant(_)),
        });
        // A transaction's closure is left out of its statement's count (`closure_exprs`); any
        // other closure is in it already (`credit_stmt`), so its block isn't counted again.
        let counted = self.counts.translated;
        let body = self.block(&f.body);
        if !matches!(runner, Runner::Transaction) {
            self.counts.translated = counted;
        }
        let scope = std::mem::replace(&mut self.tx, outer).unwrap_or_default();
        self.vars = saved;
        let body = body?;
        // PHP's `use ($x)` copies `$x`: an assignment to it inside the closure doesn't reach the
        // caller, where the Rust block would change the caller's variable.
        let mut names_ = Vec::new();
        assigned(&body, &mut names_);
        if let Some(n) = names_.iter().find(|n| f.uses.contains(n)) {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("{label} that assigns a variable it `use`s"),
                format!("`${n}`: PHP changes the closure's copy, not the caller's"),
            );
            return None;
        }
        let ret = match declared {
            Some(t) => t,
            None => {
                let mut kinds = scope.returns.clone();
                kinds.dedup();
                match kinds.as_slice() {
                    [] => Ty::Null,
                    [one] => one.clone(),
                    _ => {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            &format!("{label} whose returns have different types"),
                            format!("{kinds:?}"),
                        );
                        return None;
                    }
                }
            }
        };
        let mut held = super::created::one_held(&scope.held, "closure");
        if let Some(h) = &mut held {
            self.held_outside(h);
        }
        let recent = scope
            .recent
            .iter()
            .copied()
            .reduce(super::created::Recent::or)
            .unwrap_or_default();
        let falls_through = !super::leaves(&body);
        if ret != Ty::Null && falls_through {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("{label} that can end without returning its value"),
                String::new(),
            );
            return None;
        }
        let tenant = match &runner {
            Runner::Tenant(t) => Some(t.clone()),
            Runner::Central => Some(E::Console(Box::new(super::console::ConsoleE::Central))),
            Runner::Transaction => None,
        };
        let tx = |bind: Option<String>, assign: bool| {
            S::App(Box::new(AppS::Transaction {
                bind,
                assign,
                mutable: false,
                ret: ret.clone(),
                body: body.clone(),
                falls_through,
                tenant: tenant.clone(),
            }))
        };
        match bind {
            Bind::Discard => Some(vec![tx(None, false)]),
            Bind::Var(name) => {
                let assign = match self.vars.get(&name) {
                    None => false,
                    Some(t) if *t == ret => true,
                    Some(t) => {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            "variable that changes type",
                            format!("`${name}`: {t:?} then {ret:?}"),
                        );
                        return None;
                    }
                };
                self.vars.insert(name.clone(), ret.clone());
                self.hold_as(&name, held, recent);
                Some(vec![tx(Some(name), assign)])
            }
            Bind::Return => {
                if ret == Ty::Null {
                    let end = self.return_void(line)?;
                    return Some(vec![tx(None, false), end]);
                }
                let var = "cognate_tx".to_owned();
                let value = E::Var(var.clone(), ret.clone());
                self.set_in.remove(&var);
                self.hold_as(&var, held, recent);
                let end = self.return_value(line, value, ret.clone())?;
                Some(vec![tx(Some(var), false), end])
            }
        }
    }

    /// `return;` where the statement stands: a transaction's closure or a function.
    fn return_void(&mut self, line: u32) -> Option<S> {
        if let Some(scope) = self.tx.as_mut() {
            scope.returns.push(Ty::Null);
            return Some(S::App(Box::new(AppS::ReturnVoid)));
        }
        match (self.ctx.mode, self.ctx.returns.clone()) {
            (Mode::Function, Some(Ty::Null) | None) => Some(S::App(Box::new(AppS::ReturnVoid))),
            _ => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "`return DB::transaction(..)` outside one of the app's functions",
                    String::new(),
                );
                None
            }
        }
    }

    /// `return $value;` where the statement stands: a transaction's closure or a function.
    fn return_value(&mut self, line: u32, value: E, ty: Ty) -> Option<S> {
        if self.tx.is_some() {
            self.tx_held(&value);
            let (x, ty) = self.tx_value(line, value, ty)?;
            self.tx.as_mut()?.returns.push(ty);
            return Some(S::App(Box::new(AppS::Return(x))));
        }
        if self.ctx.mode != Mode::Function {
            self.gap(
                line,
                GapClass::NotYet,
                "`return DB::transaction(..)` outside one of the app's functions",
                String::new(),
            );
            return None;
        }
        let want = self.ctx.returns.clone().unwrap_or(Ty::Null);
        self.held_return(&value);
        let x = self.coerce(line, value, &ty, &want)?;
        Some(S::App(Box::new(AppS::Return(x))))
    }

    /// A job dispatched as a statement: `X::dispatch(..)`, `X::dispatchSync(..)`,
    /// `dispatch(new X(..))`, `dispatch_sync(new X(..))`, with `->afterCommit()`,
    /// `->beforeCommit()`, `->onConnection('..')` and `->onQueue('..')`.
    pub(super) fn dispatch_stmt(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        let Stmt::Expr(line, e) = s else {
            return None;
        };
        let line = *line;
        let app = self.ctx.app?;
        let mut mods: Vec<(&str, &[php::Arg])> = Vec::new();
        let mut cur = e;
        while let Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } = cur
        {
            mods.push((method.as_str(), args.as_slice()));
            cur = object;
        }
        let (class, args, sync) = match cur {
            Expr::StaticCall {
                class,
                method,
                args,
            } if method == "dispatch" || method == "dispatchSync" => {
                (class.clone(), args.clone(), method == "dispatchSync")
            }
            Expr::Call(name, a)
                if (name == "dispatch" || name == "dispatch_sync") && a.len() == 1 =>
            {
                match &a[0].value {
                    Expr::New { class, args } => {
                        (class.clone(), args.clone(), name == "dispatch_sync")
                    }
                    _ => return None,
                }
            }
            _ => return None,
        };
        let (file, parsed) = app.facts.class(&class)?;
        let c = parsed.class(&class)?.clone();
        let base = names::basename(&class).to_owned();
        let queued = c.implements.iter().any(|i| {
            let i = names::basename(i);
            i == "ShouldQueue" || i == "ShouldQueueAfterCommit"
        });
        if !queued {
            if c.traits.iter().any(|t| t.ends_with("Events\\Dispatchable")) {
                self.gap(
                    line,
                    GapClass::NotYet,
                    &format!("event `{base}` dispatched"),
                    "its listeners aren't translated yet: which ones PHP runs is the app's run-time registration (event discovery in app/Listeners plus `Event::listen()` in its providers; a listener found both ways runs twice), which php-facts doesn't record yet".to_owned(),
                );
            } else {
                self.gap(
                    line,
                    GapClass::NotYet,
                    &format!("`{base}::dispatch()` of a class that isn't a queued job"),
                    format!("`{class}` doesn't implement `ShouldQueue`: Laravel runs it now (`dispatchNow`), and only `ShouldQueue` classes under app/Jobs are generated as jobs"),
                );
            }
            return Some(None);
        }
        if !file.starts_with("app/Jobs/") {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("dispatch of `{base}`"),
                format!("the job generator covers app/Jobs; `{class}` is in {file}"),
            );
            return Some(None);
        }
        // The job's own settings (Laravel 13 `Queueable`): `$afterCommit`, `$connection`,
        // `$queue`, then what the chain sets.
        let prop_bool = |name: &str| match c.property(name).and_then(|p| p.default.as_ref()) {
            Some(Expr::Bool(b)) => Some(*b),
            _ => None,
        };
        let prop_str = |name: &str| match c.property(name).and_then(|p| p.default.as_ref()) {
            Some(Expr::Str(v)) => Some(v.clone()),
            _ => None,
        };
        let mut after_commit = prop_bool("afterCommit");
        let mut connection = prop_str("connection");
        let mut queue = prop_str("queue");
        for (method, margs) in mods.iter().rev() {
            match (*method, *margs) {
                ("afterCommit", []) => after_commit = Some(true),
                ("beforeCommit", []) => after_commit = Some(false),
                ("onConnection", [a]) if a.plain() && matches!(&a.value, Expr::Str(_)) => {
                    let Expr::Str(v) = &a.value else {
                        unreachable!()
                    };
                    connection = Some(v.clone());
                }
                ("onQueue", [a]) if a.plain() && matches!(&a.value, Expr::Str(_)) => {
                    let Expr::Str(v) = &a.value else {
                        unreachable!()
                    };
                    queue = Some(v.clone());
                }
                (m, _) => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        &format!("dispatch with `->{m}()`"),
                        String::new(),
                    );
                    return Some(None);
                }
            }
        }
        // `Queue::shouldDispatchAfterCommit`: a `ShouldQueueAfterCommit` job waits unless it says
        // `afterCommit = false`; any other job's own `afterCommit` wins over the connection's.
        if c.implements
            .iter()
            .any(|i| names::basename(i) == "ShouldQueueAfterCommit")
        {
            after_commit = Some(after_commit != Some(false));
        }
        if let Some(why) = unread_options(app.facts, &class) {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("dispatch of `{base}`, whose queue options aren't read"),
                why,
            );
            return Some(None);
        }
        // A job that isn't generated only fails when it runs, which may be after this body's
        // writes: refused here, before any of them.
        app.sent_jobs.borrow_mut().insert(c.fqn.clone());
        if let Some(first) = app.failing_jobs.get(&c.fqn) {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("dispatch of `{base}`, whose job isn't generated"),
                if first.evidence.is_empty() {
                    first.construct.clone()
                } else {
                    format!("{}: {}", first.construct, first.evidence)
                },
            );
            return Some(None);
        }
        if sync {
            // `Dispatcher::dispatchSync`: the job on the `sync` connection (`onConnection('sync')`).
            connection = Some("sync".to_owned());
        }
        // The constructor's arguments, as the generated job's fields.
        let params = c
            .method("__construct")
            .map(|m| m.params.clone())
            .unwrap_or_default();
        if args.iter().any(|a| a.name.is_some() || a.spread) || args.len() > params.len() {
            self.gap(
                line,
                GapClass::NotYet,
                &format!("dispatch of `{base}` with named, spread or extra arguments"),
                String::new(),
            );
            return Some(None);
        }
        let mut fields = Vec::new();
        for (i, p) in params.iter().enumerate() {
            let Some(want) =
                crate::classes::field_type(p.hint.as_deref(), p.nullable, self.ctx.structs)
            else {
                self.gap(
                    line,
                    GapClass::NotYet,
                    &format!("dispatch of `{base}`, whose job isn't generated"),
                    format!(
                        "`{} ${}`: a job field of an unsupported type",
                        p.hint.as_deref().unwrap_or("untyped"),
                        p.name
                    ),
                );
                return Some(None);
            };
            let value = match args.get(i) {
                Some(a) => {
                    let Some((v, ty)) = self.expr(line, &a.value) else {
                        return Some(None);
                    };
                    let Some(v) = self.coerce(line, v, &ty, &want) else {
                        return Some(None);
                    };
                    v
                }
                None => match &p.default {
                    Some(Expr::Int(n)) if want == Ty::Int => E::Int(*n),
                    Some(Expr::Str(v)) if want == Ty::Str => E::Str(v.clone()),
                    Some(Expr::Bool(b)) if want == Ty::Bool => E::Bool(*b),
                    Some(Expr::Null) if matches!(want, Ty::Opt(_) | Ty::OptModel(_)) => {
                        E::App(Box::new(AppE::Php {
                            op: "none",
                            args: vec![],
                        }))
                    }
                    _ => {
                        self.gap(
                            line,
                            GapClass::NotYet,
                            &format!("dispatch of `{base}` without an argument"),
                            format!("`${}`", p.name),
                        );
                        return Some(None);
                    }
                },
            };
            fields.push((names::ident(&p.name), value));
        }
        // The connections PHP may send it to.
        if app.queue.borrow().is_none() {
            match queue_config(app.facts) {
                Ok(q) => *app.queue.borrow_mut() = Some(q),
                Err(why) => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        &format!("dispatch of `{base}`"),
                        format!("the app's queue configuration: {why}"),
                    );
                    return Some(None);
                }
            }
        }
        let site = format!("{}:{line}", self.ctx.file);
        if let Some((gap, by_default)) = app
            .queue
            .borrow()
            .as_ref()
            .and_then(|q| unsent_gap(q, connection.as_deref(), &base, &site))
        {
            if !by_default {
                self.gaps.push(gap);
                return Some(None);
            }
            if !self.runtime_gaps.contains(&gap) {
                self.runtime_gaps.push(gap);
            }
        }
        // A job PHP writes to its table inside a transaction goes with a rollback when the table is on
        // the transaction's connection, which a computed setting doesn't tell: that path fails
        // closed. A handler's own statements run outside a transaction; a function's may run
        // inside its caller's.
        let unknown = app.queue.borrow().as_ref().is_some_and(|q| {
            q.database.is_none()
                && !matches!(sent_to(q, connection.as_deref()), Some((_, "redis", None)))
        });
        if unknown
            && after_commit != Some(true)
            && connection.as_deref() != Some("sync")
            && (self.in_transaction() || matches!(self.ctx.mode, Mode::Function | Mode::Job))
        {
            let g = pushed_inside_gap(&base, &site);
            let into = if self.in_transaction() {
                &mut self.runtime_gaps
            } else {
                &mut self.tx_runtime_gaps
            };
            if !into.contains(&g) {
                into.push(g);
            }
        }
        Some(Some(vec![S::App(Box::new(AppS::Dispatch {
            path: format!("crate::jobs::{}", names::type_name(&base)),
            fields,
            after_commit,
            connection,
            queue,
            site,
            tenant: app.queue_tenancy.is_some(),
        }))]))
    }
}

/// Where `config/tenancy.php` registers stancl/tenancy's `QueueTenancyBootstrapper` in its
/// `bootstrappers`: then PHP puts the tenant's key into every job it queues inside a tenant
/// (`Queue::createPayloadUsing`, a top-level `tenant_id`) and runs the job in that tenant
/// (stancl/tenancy 3 `QueueTenancyBootstrapper`, sync jobs included); a job queued outside one
/// runs centrally. `None` when the bootstrapper isn't registered: jobs stay as they are.
pub fn queue_tenancy(facts: &crate::facts::Facts) -> Option<String> {
    const BOOTSTRAPPER: &str = "Stancl\\Tenancy\\Bootstrappers\\QueueTenancyBootstrapper";
    let rel = "config/tenancy.php";
    let parsed = facts.parse(rel)?;
    let root = parsed.statements.iter().find_map(|s| match s {
        Stmt::Return(_, Some(Expr::Array(items))) => Some(items),
        _ => None,
    })?;
    let list = root
        .iter()
        .find(|i| matches!(&i.key, Some(Expr::Str(k)) if k == "bootstrappers"))?;
    let Expr::Array(items) = &list.value else {
        return None;
    };
    items
        .iter()
        .any(|i| {
            i.key.is_none()
                && matches!(&i.value, Expr::ClassName(c) if c.trim_start_matches('\\') == BOOTSTRAPPER)
        })
        .then(|| format!("`{rel}`"))
}

/// Why it isn't known whether a job carries its tenant (`queue_tenancy`): the two answers run a
/// tenant's job in different databases, so neither is assumed.
fn queue_tenancy_unread(facts: &crate::facts::Facts) -> Option<String> {
    const BOOTSTRAPPER: &str = "Stancl\\Tenancy\\Bootstrappers\\QueueTenancyBootstrapper";
    let rel = "config/tenancy.php";
    let at = crate::cache_store::tenancy(facts)?;
    let Some(parsed) = facts.parse(rel) else {
        return Some(format!(
            "the app uses {at}, and has no {rel} whose `bootstrappers` say whether a job carries its tenant"
        ));
    };
    let list = parsed.statements.iter().find_map(|s| match s {
        Stmt::Return(_, Some(Expr::Array(root))) => root
            .iter()
            .find(|i| matches!(&i.key, Some(Expr::Str(k)) if k == "bootstrappers"))
            .map(|i| i.value.clone()),
        _ => None,
    });
    let Some(Expr::Array(items)) = list else {
        return Some(format!(
            "{rel}: `bootstrappers` isn't a list written there, so whether a job carries its tenant isn't known"
        ));
    };
    items.iter().find_map(|i| match &i.value {
        Expr::ClassName(c) if !i.spread && i.key.is_none() => {
            let c = c.trim_start_matches('\\');
            facts
                .ancestors(c)
                .iter()
                .any(|a| a == BOOTSTRAPPER)
                .then(|| format!("{rel}: `{c}` extends stancl's `QueueTenancyBootstrapper`, and isn't read"))
        }
        _ => Some(format!(
            "{rel}: `bootstrappers` has an item that isn't a class name, so whether a job carries its tenant isn't known"
        )),
    })
}

/// Whether the queue is made before the tenant's connection is the default one. stancl's
/// `QueueTenancyBootstrapper` calls `QueueManager::createPayloadUsing()` in its constructor, which
/// runs before any bootstrapper does; before Laravel 13.30 that goes through `__call()` and makes
/// the default queue connection, which keeps its database connection. `None`: the version isn't known.
fn queue_made_centrally(facts: &crate::facts::Facts) -> Option<bool> {
    let version = facts.laravel_version.as_deref()?;
    let mut parts = version.trim_start_matches(['v', 'V']).split('.');
    let mut next = || parts.next()?.parse::<u64>().ok();
    Some((next()?, next()?) < (13, 30))
}

/// The queue drivers the generated app has no counterpart of, each with what PHP does with a job
/// there (Laravel 13 `DeferredQueue::push`, `BackgroundQueue::push` through `ProcessDriver::defer`,
/// `FailoverQueue::attemptOnAllConnections`, whose list may lead to the other two: Laravel's own
/// `failover` connection falls back to `deferred`).
pub fn unsent_driver(driver: &str) -> Option<&'static str> {
    Some(match driver {
        "deferred" => {
            "PHP runs the job in its own process after the answer, and only when the answer's status is below 400 (`InvokeDeferredCallbacks`)"
        }
        "background" => {
            "PHP runs the job in a process it starts after the answer, and only when the answer's status is below 400 (`InvokeDeferredCallbacks`)"
        }
        "failover" => {
            "PHP tries the connections of its list in turn until one takes the job, `deferred` and `background` ones included"
        }
        _ => return None,
    })
}

/// The connections of those drivers Laravel's own config/queue.php has, by name and driver alike:
/// since Laravel 11 `LoadConfiguration` merges Laravel's `connections` under the app's, so
/// `QUEUE_CONNECTION=deferred` works in an app whose file never names it. Laravel 11 has none of
/// the three, and Laravel 12 no `background` one: PHP throws there, the generated app answers 501.
const MERGED: [&str; 3] = ["deferred", "background", "failover"];

/// Why the generated app can't send a job to a queue connection, as far as the app's files say.
struct Refusal {
    construct: String,
    why: String,
    /// The environment variables that may choose another connection.
    unless: Vec<String>,
}

/// The connection a job goes to (`connection`: the one it names) and its driver, with the variable
/// that may choose another. `None`: PHP throws there, since no such connection is configured.
pub fn sent_to<'q>(
    q: &'q QueueConfig,
    connection: Option<&'q str>,
) -> Option<(&'q str, &'q str, Option<&'q str>)> {
    let (name, var) = match (connection, &q.default) {
        (Some(c), _) => (c, None),
        (None, ConfigText::Literal(v)) => (v.as_str(), None),
        (None, ConfigText::Env(var, d)) => (d.as_deref().unwrap_or("null"), Some(var.as_str())),
    };
    let found = q.connections.iter().find(|(n, ..)| n == name);
    match found {
        // `QueueManager::getConfig`: that name, or none, is the driver that drops every job.
        _ if name == "null" => Some((name, "null", var)),
        Some((_, driver, _)) => Some((name, driver, var)),
        None => None,
    }
}

/// What the generated app answers 501 for at run time (`crate::queueing::ready`, `php.QueueReady`)
/// whatever its database holds.
fn refusal(q: &QueueConfig, connection: Option<&str>) -> Option<Refusal> {
    let (name, driver, var) = sent_to(q, connection)?;
    let mut unless: Vec<String> = var.map(str::to_owned).into_iter().collect();
    let on = |driver: &str| format!("job on the queue driver `{driver}`");
    let (construct, why) = match driver {
        "sync" => return None,
        "database" if name == "database" => return None,
        "database" => (
            "job on a queue connection of another name than `database`".to_owned(),
            "the generated app has one connection of the driver `database`, under that name"
                .to_owned(),
        ),
        "redis" => {
            let (why, var) = q.redis.as_ref()?.refused(name)?;
            unless.extend(var);
            ("job on a Redis connection that isn't read".to_owned(), why)
        }
        _ => match (unsent_driver(driver), driver.strip_suffix(CENTRAL)) {
            (Some(what), _) => (on(driver), what.to_owned()),
            (None, Some(_)) => (
                "job on a `central` queue connection".to_owned(),
                "stancl/tenancy leaves the tenant out of a job sent there, which isn't translated"
                    .to_owned(),
            ),
            (None, None) => (
                on(driver),
                "the generated app sends jobs on the `sync`, `database` and `redis` drivers"
                    .to_owned(),
            ),
        },
    };
    Some(Refusal {
        construct,
        why,
        unless,
    })
}

/// The gap of a job PHP sends to a connection the generated app can't use, and whether only a
/// default `env()` has in the app's files sends it there: then another environment may not, and the
/// generated code decides at run time.
pub fn unsent_gap(
    q: &QueueConfig,
    connection: Option<&str>,
    job: &str,
    site: &str,
) -> Option<(Gap, bool)> {
    let (name, ..) = sent_to(q, connection)?;
    let refusal = refusal(q, connection)?;
    let by_default = !refusal.unless.is_empty();
    let when = if by_default {
        format!(
            "The generated code answers 501 there unless `{}` names a connection of another driver",
            refusal.unless.join("` or `")
        )
    } else {
        "The generated app can't, so nothing of this code is translated".to_owned()
    };
    let gap = Gap {
        class: GapClass::NoEquivalent,
        construct: refusal.construct,
        location: Some(site.to_owned()),
        evidence: format!(
            "`{job}` goes to the connection `{name}` of {}: {}. {when}",
            q.source, refusal.why
        ),
        bridge: None,
    };
    Some((gap, by_default))
}

/// The gap of a job PHP writes to its table before the commit, on a connection that isn't read.
pub fn pushed_inside_gap(job: &str, site: &str) -> Gap {
    Gap {
        class: GapClass::NoEquivalent,
        construct: crate::queue_sites::PUSHED_INSIDE.to_owned(),
        location: Some(site.to_owned()),
        evidence: format!(
            "PHP writes `{job}` to the `database` queue's table before `DB::transaction()` commits when `afterCommit` is off (Laravel 13 `Queue::enqueueUsing`). A rollback takes the job back only when the table is on the transaction's connection, and the `connection` of the queue connection `database` in `config/queue.php` is computed (or it has none, in an app with tenants whose Laravel version php-facts doesn't have). Only this path answers 501. A literal or `env()` there is read, and dispatch outside a transaction, on another driver or after commit follows PHP's timing."
        ),
        bridge: None,
    }
}

/// What `queue_config` adds to the driver of a stancl/tenancy `central` connection.
const CENTRAL: &str = ", central";

/// The properties of Laravel's `Queueable` that decide where, when and how a job runs.
const OPTIONS: [&str; 5] = ["connection", "queue", "delay", "afterCommit", "middleware"];

/// Where a job's class, an app parent or an app trait of it sets one of the `OPTIONS` in a way
/// `dispatch_stmt` doesn't read: anything but a literal `$connection`, `$queue` or `$afterCommit`
/// of the class itself. In a constructor that is any call on `$this`, since the method may set one.
/// Or where it implements one of Laravel's queue interfaces other than `ShouldQueue` and, on the
/// class itself, `ShouldQueueAfterCommit`: the generated app takes no unique lock
/// (`ShouldBeUnique`) and encrypts no payload (`ShouldBeEncrypted`). Or a parent, a trait or an
/// interface of it that isn't in the app's source, which may do any of these.
fn unread_options(facts: &crate::facts::Facts, class: &str) -> Option<String> {
    const INTERFACES: &str = "Illuminate\\Contracts\\Queue\\";
    const ATTRIBUTES: &str = "Illuminate\\Queue\\Attributes\\";
    let class = class.trim_start_matches('\\');
    let mut names = vec![class.to_owned()];
    names.extend(facts.ancestors(class));
    let mut i = 0;
    while i < names.len() {
        let name = names[i].clone();
        i += 1;
        let read = facts.class(&name);
        let Some((file, c)) = read
            .as_ref()
            .and_then(|(file, parsed)| Some((file, parsed.class(&name)?)))
        else {
            // PHP's own interfaces have no namespace.
            if name.contains('\\') && !hooks::JOB.has(&name) {
                return Some(format!(
                    "`{name}` isn't in the app's source and may set one of them"
                ));
            }
            continue;
        };
        // An interface's own parents are in `parents`.
        for t in c.traits.iter().chain(&c.implements).chain(&c.parents) {
            let t = t.trim_start_matches('\\');
            match t.strip_prefix(INTERFACES) {
                Some("ShouldQueue") => {}
                Some("ShouldQueueAfterCommit") if name == class => {}
                Some(short) => return Some(format!("`{short}` at {file}:{}", c.line)),
                None if names.iter().any(|n| n == t) => {}
                None => names.push(t.to_owned()),
            }
        }
        for a in &c.attributes {
            let short = a.name.trim_start_matches('\\').strip_prefix(ATTRIBUTES);
            if let Some(short @ ("Connection" | "Queue" | "Delay")) = short {
                return Some(format!("`#[{short}]` at {file}:{}", a.line));
            }
        }
        for option in OPTIONS {
            let Some(p) = c.property(option) else {
                continue;
            };
            let read = match (&p.default, option) {
                (None | Some(Expr::Null), _) => true,
                (Some(Expr::Array(items)), "middleware") => items.is_empty(),
                (Some(Expr::Str(_)), "connection" | "queue")
                | (Some(Expr::Bool(_)), "afterCommit") => name == class,
                _ => false,
            };
            if !read {
                return Some(format!("`${option}` at {file}:{}", p.line));
            }
        }
        let Some(ctor) = c.method("__construct") else {
            continue;
        };
        let mut set = ctor
            .params
            .iter()
            .any(|p| p.promoted.is_some() && OPTIONS.contains(&p.name.as_str()));
        for s in &ctor.body {
            php::visit_stmt(s, &mut |e| {
                set |= match e {
                    Expr::MethodCall { object, .. } => chain_of_this(object),
                    Expr::Prop { object, name, .. } => {
                        chain_of_this(object) && OPTIONS.contains(&name.as_str())
                    }
                    _ => false,
                };
            });
        }
        if set {
            return Some(format!("the constructor at {file}:{}", ctor.line));
        }
    }
    None
}

/// Where the app's code calls `Queue::route()` or `Queue::forward()` (Laravel 13 `QueueRoutes`):
/// they give jobs another connection or queue than the job and the config say.
fn queue_routes(facts: &crate::facts::Facts) -> Option<String> {
    for file in facts.app_php_files() {
        let Some(parsed) = facts.parse(&file) else {
            continue;
        };
        let methods = parsed
            .classes
            .iter()
            .flat_map(|c| c.methods.iter())
            .flat_map(|m| m.body.iter());
        for s in parsed.statements.iter().chain(methods) {
            let mut found = None;
            php::visit_stmt(s, &mut |e| {
                if let Expr::StaticCall { class, method, .. } = e
                    && matches!(
                        class.trim_start_matches('\\'),
                        "Queue" | "Illuminate\\Support\\Facades\\Queue"
                    )
                    && (method.eq_ignore_ascii_case("route")
                        || method.eq_ignore_ascii_case("forward"))
                {
                    found = Some(format!("`Queue::{method}()` at {file}:{}", s.line()));
                }
            });
            if found.is_some() {
                return found;
            }
        }
    }
    None
}

/// `$this`, or a chain of calls on it (`$this->onQueue('mail')->onConnection('redis')`).
fn chain_of_this(e: &Expr) -> bool {
    match e {
        Expr::Var(v) => v == "this",
        Expr::MethodCall { object, .. } => chain_of_this(object),
        _ => false,
    }
}

/// The drivers whose jobs wait for a worker of the generated app.
pub const WORKER_DRIVERS: &[&str] = &["database", "redis"];

/// What the report and the command tell the user of an app whose jobs may wait for a worker: they
/// pile up without an error while only PHP's worker runs.
pub fn worker_warning(q: &QueueConfig) -> Option<String> {
    let names: Vec<String> = q
        .connections
        .iter()
        .filter(|(_, driver, _)| WORKER_DRIVERS.contains(&driver.as_str()))
        .map(|(name, driver, _)| format!("`{name}` (driver `{driver}`)"))
        .collect();
    if names.is_empty() {
        return None;
    }
    Some(format!(
        "queued jobs need the generated app's own worker: run its `queue:work <connection>` beside it. What it sends to {} waits in its own storage until then, without an error; PHP's `queue:work` and Horizon never read it",
        names.join(", ")
    ))
}

/// `config/queue.php` (or Laravel's own copy in `vendor/`): the default connection and each
/// connection's driver and `after_commit`, with the connections Laravel adds (`MERGED`).
pub fn queue_config(facts: &crate::facts::Facts) -> Result<QueueConfig, String> {
    if let Some(at) = queue_routes(facts) {
        return Err(format!("{at} sends jobs elsewhere, which isn't read"));
    }
    if let Some(why) = queue_tenancy_unread(facts) {
        return Err(why);
    }
    let tenants = queue_tenancy(facts).is_some();
    for rel in [
        "config/queue.php",
        "vendor/laravel/framework/config/queue.php",
    ] {
        let Some(parsed) = facts.parse(rel) else {
            continue;
        };
        let Some(Expr::Array(root)) = parsed.statements.iter().find_map(|s| match s {
            Stmt::Return(_, Some(e)) => Some(e.clone()),
            _ => None,
        }) else {
            return Err(format!("{rel} doesn't return an array"));
        };
        let item = |key: &str| {
            root.iter()
                .find(|i| matches!(&i.key, Some(Expr::Str(k)) if k == key))
                .map(|i| i.value.clone())
        };
        let default = match item("default") {
            Some(Expr::Str(v)) => ConfigText::Literal(v),
            Some(Expr::Call(name, args)) if name == "env" => match (
                args.first().map(|a| &a.value),
                args.get(1).map(|a| &a.value),
            ) {
                (Some(Expr::Str(var)), None | Some(Expr::Null)) => {
                    ConfigText::Env(var.clone(), None)
                }
                (Some(Expr::Str(var)), Some(Expr::Str(d))) => {
                    ConfigText::Env(var.clone(), Some(d.clone()))
                }
                _ => return Err(format!("{rel}: `default` is computed")),
            },
            _ => return Err(format!("{rel}: `default` isn't a literal or `env()`")),
        };
        let Some(Expr::Array(conns)) = item("connections") else {
            return Err(format!("{rel}: no `connections` array"));
        };
        let mut connections = Vec::new();
        let mut redis = Vec::new();
        let mut database = Some(ConfigText::Literal(String::new()));
        for c in &conns {
            let (Some(Expr::Str(name)), Expr::Array(settings)) = (&c.key, &c.value) else {
                return Err(format!(
                    "{rel}: a connection with a computed name or settings"
                ));
            };
            let setting = |key: &str| {
                settings
                    .iter()
                    .find(|i| matches!(&i.key, Some(Expr::Str(k)) if k == key))
                    .map(|i| i.value.clone())
            };
            let central = tenants
                && !matches!(
                    setting("central"),
                    None | Some(Expr::Null | Expr::Bool(false))
                );
            let driver = match setting("driver") {
                // stancl's `QueueTenancyBootstrapper` leaves the tenant out of a job sent there, and
                // ends the tenancy of a request whose `sync` job runs. No driver of that name is sent.
                Some(Expr::Str(d)) if central => format!("{d}{CENTRAL}"),
                Some(Expr::Str(d)) => d,
                _ => return Err(format!("{rel}: connection `{name}` has a computed driver")),
            };
            let after_commit = match setting("after_commit") {
                None | Some(Expr::Null) => ConfigBool::Literal(false),
                Some(Expr::Bool(b)) => ConfigBool::Literal(b),
                Some(Expr::Call(n, args)) if n == "env" => match (
                    args.first().map(|a| &a.value),
                    args.get(1).map(|a| &a.value),
                ) {
                    (Some(Expr::Str(var)), None | Some(Expr::Null)) => {
                        ConfigBool::Env(var.clone(), false)
                    }
                    (Some(Expr::Str(var)), Some(Expr::Bool(b))) => ConfigBool::Env(var.clone(), *b),
                    _ => {
                        return Err(format!(
                            "{rel}: connection `{name}`'s `after_commit` is computed"
                        ));
                    }
                },
                _ => {
                    return Err(format!(
                        "{rel}: connection `{name}`'s `after_commit` is computed"
                    ));
                }
            };
            if driver == "database" && name == "database" {
                database = crate::queue_redis::text(setting("connection").as_ref(), "");
            }
            if driver == "redis" {
                redis.push(crate::queue_redis::queue(name, settings));
            }
            connections.push((name.clone(), driver, after_commit));
        }
        if crate::csrf::laravel_major(facts).is_none_or(|major| major > 11) {
            for name in MERGED {
                if !connections.iter().any(|(n, ..)| n == name) {
                    let driver = name.to_owned();
                    connections.push((name.to_owned(), driver, ConfigBool::Literal(false)));
                }
            }
        }
        let central = if tenants {
            queue_made_centrally(facts)
        } else {
            Some(false)
        };
        let named = matches!(&database, Some(ConfigText::Literal(name)) if !name.is_empty());
        if central.is_none() && !named {
            database = None;
        }
        return Ok(QueueConfig {
            source: rel.to_owned(),
            default,
            connections,
            database,
            central: central.unwrap_or_default(),
            redis: (!redis.is_empty()).then(|| crate::queue_redis::read(facts, redis)),
        });
    }
    Err("neither config/queue.php nor Laravel's copy in vendor/ is there".to_owned())
}

/// The variables whose `wasRecentlyCreated` a PHP body reads, and those of an upsert whose JSON
/// depends on it (`body_created.rs`).
pub fn created_reads(body: &[Stmt]) -> std::collections::BTreeSet<String> {
    let mut out = std::collections::BTreeSet::new();
    for s in body {
        php::visit_stmt(s, &mut |e| {
            if let Expr::Prop { object, name, .. } = e
                && name == "wasRecentlyCreated"
                && let Expr::Var(v) = &**object
            {
                out.insert(v.clone());
            }
        });
    }
    out.extend(super::created::upserts_shown(body));
    out
}

/// The model parameters a translated function writes (`update`, `increment`, `save`,
/// `refresh`, an attribute set, a `&mut` call): they become `&mut` parameters, as PHP passes the
/// object. `Err((construct, evidence))` when one is also rebound (`$m = ..`).
pub fn written_models(
    stmts: &[S],
    borrowed: &std::collections::BTreeSet<String>,
    params: &mut [super::FnParam],
) -> Result<(), (String, String)> {
    fn walk(stmts: &[S], written: &mut Vec<String>, rebound: &mut Vec<String>) {
        for s in stmts {
            match s {
                S::Assign { name, .. } => rebound.push(name.clone()),
                S::Update { var, .. } => written.push(var.clone()),
                S::If {
                    branches,
                    otherwise,
                } => {
                    for (_, b) in branches {
                        walk(b, written, rebound);
                    }
                    if let Some(o) = otherwise {
                        walk(o, written, rebound);
                    }
                }
                S::ForEach { body, .. } | S::InTenant { body, .. } => walk(body, written, rebound),
                S::LetSome { otherwise, .. } => walk(otherwise, written, rebound),
                S::App(a) => match &**a {
                    AppS::Write { var, .. }
                    | AppS::SetField { var, .. }
                    | AppS::Save { var, .. }
                    | AppS::Fill { var, .. }
                    | AppS::Refresh { var, .. } => written.push(var.clone()),
                    AppS::InTenant { body, .. } => walk(body, written, rebound),
                    AppS::Transaction {
                        body, bind, assign, ..
                    } => {
                        if *assign && let Some(b) = bind {
                            rebound.push(b.clone());
                        }
                        walk(body, written, rebound);
                    }
                    AppS::Try(t) => {
                        walk(&t.body, written, rebound);
                        for c in &t.catches {
                            walk(&c.body, written, rebound);
                        }
                    }
                    AppS::ForEachJson(l) => walk(&l.body, written, rebound),
                    AppS::While { body, .. } => walk(body, written, rebound),
                    AppS::MustSome { var, body, .. } => {
                        written.push(var.clone());
                        walk(body, written, rebound)
                    }
                    _ => {}
                },
                _ => {}
            }
        }
    }
    let (mut written, mut rebound) = (Vec::new(), Vec::new());
    walk(stmts, &mut written, &mut rebound);
    written.extend(borrowed.iter().cloned());
    for p in params.iter_mut() {
        if p.request || !matches!(p.ty, Ty::Model(_)) || !written.contains(&p.name) {
            continue;
        }
        if rebound.contains(&p.name) {
            return Err((
                "function that writes a model it was passed, then rebinds the variable".to_owned(),
                format!("`${}`", p.name),
            ));
        }
        p.by_ref = true;
    }
    Ok(())
}

impl T<'_, '_> {
    /// The current block's number (0: the body's own statements).
    fn scope(&self) -> u32 {
        self.scopes.last().copied().unwrap_or(0)
    }

    /// `$m->wasRecentlyCreated` on a model the body bound with it.
    pub(super) fn tx_expr(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        let Expr::Prop {
            object,
            name,
            nullsafe: false,
        } = e
        else {
            return None;
        };
        if name != "wasRecentlyCreated" {
            return None;
        }
        let Expr::Var(v) = &**object else {
            return None;
        };
        match self.created_vars.get(v) {
            Some(Some(flag)) => Some(Some((E::Var(flag.clone(), Ty::Bool), Ty::Bool))),
            Some(None) => Some(Some((E::Bool(false), Ty::Bool))),
            None => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "wasRecentlyCreated of a model this body didn't create or read",
                    format!("`${v}`"),
                );
                Some(None)
            }
        }
    }

    /// Model writes by attribute: `$m->x = ..`, `$m->x += ..`, `$m->save()`, `$m->refresh()`,
    /// and `$x = Model::create(..)` / `firstOrCreate(..)` when the body reads
    /// `$x->wasRecentlyCreated`.
    pub(super) fn model_attr_stmt(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        let Stmt::Expr(line, e) = s else {
            return None;
        };
        let line = *line;
        match e {
            Expr::Assign { op, target, value } => {
                if let Expr::Var(name) = &**target
                    && *op == php::AssignOp::Assign
                    && self.created_reads.contains(name)
                {
                    return Some(self.let_created(line, name, value));
                }
                let Expr::Prop {
                    object,
                    name: column,
                    nullsafe: false,
                } = &**target
                else {
                    return None;
                };
                let Expr::Var(var) = &**object else {
                    return None;
                };
                let Some(Ty::Model(model)) = self.vars.get(var).cloned() else {
                    return None;
                };
                if self.drafts.contains_key(var) {
                    return Some(self.draft_set(line, var, column, *op, value));
                }
                Some(self.set_attribute(line, var, &model, column, *op, value))
            }
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if args.is_empty() && (method == "save" || method == "refresh") => {
                let Expr::Var(var) = &**object else {
                    return None;
                };
                let Some(Ty::Model(model)) = self.vars.get(var).cloned() else {
                    return None;
                };
                if method == "save" && self.drafts.contains_key(var) {
                    return Some(self.draft_save(line, var));
                }
                Some(if method == "save" {
                    self.save(line, var, &model)
                } else {
                    let class = self.ctx.app?.model(&model)?.class.clone();
                    self.pending.remove(var);
                    self.changes.kinds.remove(var);
                    Some(vec![S::App(Box::new(AppS::Refresh {
                        var: var.clone(),
                        model,
                        class,
                    }))])
                })
            }
            _ => None,
        }
    }

    fn set_attribute(
        &mut self,
        line: u32,
        var: &str,
        model: &str,
        column: &str,
        op: php::AssignOp,
        value: &Expr,
    ) -> Option<Vec<S>> {
        let m = self.ctx.app?.models.get(model)?.clone();
        let Some(f) = m
            .fields
            .iter()
            .find(|f| f.name == names::ident(column))
            .cloned()
        else {
            self.gap(
                line,
                GapClass::NotYet,
                "write of a column the model doesn't map",
                super::app::unmapped_column(&m, column),
            );
            return None;
        };
        if let Some((kind, label)) = self.secure_cast_of(&m, column)
            && kind == crate::models::SecureCast::NotModelled
        {
            self.secure_gap(line, "attribute set", &m, column, &label);
            return None;
        }
        if let Err(why) = self.compare_of(&m, &f) {
            self.gap(
                line,
                GapClass::NotYet,
                "attribute of a type `save()`'s change check doesn't compare yet",
                why,
            );
            return None;
        }
        let given = value;
        let (field, value, sym) = match op {
            php::AssignOp::Assign => {
                let (field, v) = self.column_value(line, &m, column, value)?;
                if let E::App(a) = &v
                    && let AppE::Column { col, .. } = &**a
                    && col.encrypted
                {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "attribute set on an `encrypted` column",
                        format!("`{model}::{column}`"),
                    );
                    return None;
                }
                if !Self::float_as_given(&v)
                    && self.compare_of(&m, &f) == Ok(super::upsert::Cmp::FloatText)
                {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "a request's number set on a float attribute without a cast",
                        format!("`{model}::{column}`: PHP compares its text as it was sent"),
                    );
                    return None;
                }
                (field, v, "=")
            }
            php::AssignOp::Add | php::AssignOp::Sub
                if matches!(
                    f.ty,
                    crate::ir::FieldType::I16
                        | crate::ir::FieldType::I32
                        | crate::ir::FieldType::I64
                ) && !f.nullable
                    && !f.sqlite_tiny =>
            {
                let (v, ty) = self.expr(line, value)?;
                if ty != Ty::Int {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "`+=` of a value that isn't an integer",
                        format!("`{model}::{column}`"),
                    );
                    return None;
                }
                let v = E::App(Box::new(super::AppE::Column {
                    value: Box::new(v),
                    col: super::ColTy {
                        ty: f.ty.clone(),
                        nullable: false,
                        from_opt: false,
                        encrypted: false,
                    },
                }));
                (
                    f.name.clone(),
                    v,
                    if op == php::AssignOp::Add { "+=" } else { "-=" },
                )
            }
            _ => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "compound assignment to an attribute",
                    format!("`{model}::{column}`"),
                );
                return None;
            }
        };
        let scope = self.scope();
        let mut out = Vec::new();
        let entry = self
            .pending
            .entry(var.to_owned())
            .or_insert_with(|| (Vec::new(), scope));
        if entry.1 != scope {
            self.gap(
                line,
                GapClass::NotYet,
                "attribute set in another block than the model's other unsaved changes",
                format!("`${var}`"),
            );
            return None;
        }
        if !entry.0.contains(&field) {
            entry.0.push(field.clone());
            out.push(S::App(Box::new(AppS::Snapshot {
                var: var.to_owned(),
                field: field.clone(),
            })));
        }
        // How PHP holds the value (`getChanges()` after `save()`, v0.12): what `setAttribute()`
        // stored, or the integer `+=` / `-=` left.
        if self.model_updated_reads_changes(&m.class) {
            let kind = match op {
                php::AssignOp::Assign => self
                    .raw_kind(line, &m, column, given)
                    .map(|(_, _, kind)| kind),
                _ => Ok("int"),
            };
            let entry = self
                .changes
                .kinds
                .entry(var.to_owned())
                .or_insert_with(|| Ok(Vec::new()));
            match kind {
                Ok(kind) => {
                    if let Ok(list) = entry {
                        list.retain(|(f, _)| *f != field);
                        list.push((field.clone(), kind));
                    }
                }
                Err(why) => *entry = Err(why),
            }
        }
        out.push(S::App(Box::new(AppS::SetField {
            var: var.to_owned(),
            field,
            op: sym,
            value,
        })));
        Some(out)
    }

    fn save(&mut self, line: u32, var: &str, model: &str) -> Option<Vec<S>> {
        let m = self.ctx.app?.models.get(model)?.clone();
        if self.write_rules_gap(line, &m, Write::Save) {
            return None;
        }
        // Eloquent's `save()`: `saving`; when an attribute changed, `updating`, the update,
        // `updated`; then `saved`.
        let calls = self.write_observers(line, &m.class, WriteKind::Fill)?;
        let (updated, saved): (Vec<_>, Vec<_>) =
            calls.into_iter().partition(|(_, e)| e == "updated");
        let kinds = self.changes.kinds.remove(var);
        let Some((fields, scope)) = self.pending.remove(var) else {
            // Nothing changed: Eloquent's `save()` writes nothing, and still fires `saved`.
            return self.observer_effects(line, var, &saved);
        };
        if scope != self.scope() {
            self.gap(
                line,
                GapClass::NotYet,
                "save() in another block than the attributes it writes",
                format!("`${var}`"),
            );
            return None;
        }
        let touch = m
            .stamps("updated_at")
            .then(|| self.now_for(&m, "updated_at"));
        let mut compared = Vec::new();
        for f in fields {
            let field = m.fields.iter().find(|x| x.name == f)?.clone();
            let cmp = self.compare_of(&m, &field).ok()?;
            compared.push((f, cmp));
        }
        // `getChanges()` in an `updated` observer (v0.12, `body_changes.rs`).
        let changes = if self.updated_reads_changes(&updated) {
            let sets = match kinds {
                Some(Ok(list)) => compared
                    .iter()
                    .map(|(f, _)| {
                        list.iter()
                            .find(|(x, _)| x == f)
                            .map(|(x, k)| (x.clone(), *k))
                            .ok_or_else(|| format!("how PHP holds `{f}` isn't known"))
                    })
                    .collect::<Result<Vec<_>, String>>(),
                Some(Err(why)) => Err(why),
                None => Err("the values set aren't known".to_owned()),
            };
            match sets.and_then(|sets| self.read_row_changes(&m, var, &sets, touch.is_some())) {
                Ok(e) => Some(e),
                Err(why) => {
                    self.changes_why = Some(why);
                    None
                }
            }
        } else {
            None
        };
        let outer = self.bind_changes(changes.is_some());
        let mut on_updated = Vec::new();
        for (o, event) in &updated {
            let arg = php::Arg {
                name: None,
                value: Expr::Var(var.to_owned()),
                spread: false,
            };
            let Some((e, _)) = self.call_app(line, o, event, std::slice::from_ref(&arg), None)
            else {
                self.restore_changes(outer);
                return None;
            };
            on_updated.push(e);
        }
        self.restore_changes(outer);
        let mut out = vec![S::App(Box::new(AppS::Save {
            var: var.to_owned(),
            model: model.to_owned(),
            fields: compared,
            touch,
            on_updated,
            changes,
        }))];
        out.extend(self.observer_effects(line, var, &saved)?);
        Some(out)
    }

    /// `$x = Model::create(..)` / `firstOrCreate(..)` / a query, with `$x->wasRecentlyCreated`.
    fn let_created(&mut self, line: u32, name: &str, value: &Expr) -> Option<Vec<S>> {
        let (v, ty) = self.expr(line, value)?;
        // An upsert gives whether it created the model too.
        let v = match v {
            E::App(a) => match *a {
                super::AppE::Upsert(mut u) => {
                    u.with_created = true;
                    E::App(Box::new(super::AppE::Upsert(u)))
                }
                other => E::App(Box::new(other)),
            },
            other => other,
        };
        let created = match (&v, &ty) {
            (E::App(a), Ty::Model(_)) => match &**a {
                super::AppE::Create { .. } | super::AppE::Upsert(..) => {
                    Some(format!("cognate_created_{}", names::ident(name)))
                }
                super::AppE::Query(_) => None,
                _ => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "wasRecentlyCreated of a model a call returned",
                        format!("`${name}`"),
                    );
                    return None;
                }
            },
            (
                E::Query { .. } | E::Find { .. } | E::FindOrFail { .. },
                Ty::Model(_) | Ty::OptModel(_),
            ) => None,
            _ => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "wasRecentlyCreated of a value that isn't a model the body creates or reads",
                    format!("`${name}`"),
                );
                return None;
            }
        };
        if self.vars.contains_key(name) {
            self.gap(
                line,
                GapClass::NotYet,
                "wasRecentlyCreated of a variable bound twice",
                format!("`${name}`"),
            );
            return None;
        }
        self.carry(name, &v);
        self.hold(name, &v);
        self.vars.insert(name.to_owned(), ty);
        self.created_vars.insert(name.to_owned(), created);
        Some(vec![S::App(Box::new(AppS::LetCreated {
            name: name.to_owned(),
            value: v,
            mutable: false,
        }))])
    }
}

/// The observer methods (class, event) a write runs before its query, and after it.
pub type ObserverCalls = (Vec<(String, String)>, Vec<(String, String)>);

/// A model write, by the events Eloquent fires around its query (Laravel 13 `Model::save`,
/// `performInsert`, `performUpdate`, `incrementOrDecrement`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteKind {
    /// `create()`: `saving`, `creating`, the insert, `created`, `saved`.
    Create,
    /// `update([...])`: `saving`, `updating`, the update when a value changed, `updated` then, `saved`.
    Update,
    /// `increment()` / `decrement()`: `updating`, the update, `updated`.
    Increment,
    /// `save()` of a read model: as `update()`.
    Save,
    /// `save()` / `fill()->save()` whose change check is generated: as `Save`, and the `updated`
    /// observers run when a value changed.
    Fill,
    /// `delete()`: `deleting`, the delete, `deleted`.
    Delete,
    /// `delete()` of a model PHP soft-deletes: `deleting`, the update, `trashed`, `deleted`.
    SoftDelete,
    /// `forceDelete()` of one: `delete()` between `forceDeleting` and `forceDeleted`.
    ForceDelete,
    /// `restore()`: `restoring` and `restored` around a `save()`, which has its own.
    Restore,
}

impl WriteKind {
    /// (the events before the query, the events after it).
    pub(crate) fn events(self) -> (&'static [&'static str], &'static [&'static str]) {
        match self {
            WriteKind::Create => (&["saving", "creating"], &["created", "saved"]),
            WriteKind::Update | WriteKind::Save | WriteKind::Fill => {
                (&["saving", "updating"], &["updated", "saved"])
            }
            WriteKind::Increment => (&["updating"], &["updated"]),
            WriteKind::Delete => (&["deleting"], &["deleted"]),
            WriteKind::SoftDelete => (&["deleting"], &["trashed", "deleted"]),
            WriteKind::ForceDelete => {
                (&["forceDeleting", "deleting"], &["deleted", "forceDeleted"])
            }
            WriteKind::Restore => (&["restoring"], &["restored"]),
        }
    }
}

/// The observers the app registers on a model, in registration order: the model's own
/// `#[ObservedBy(X::class)]` / `#[ObservedBy([X::class, ..])]` attribute (v0.11: Laravel 13
/// `HasEvents::bootHasEvents` observes them when the model boots, which comes before any
/// provider's `observe()` call reaches it), then `Model::observe(X::class)` and
/// `Model::observe([X::class, ..])` in a service provider's `boot()`. `Err(why)` when PHP may run
/// model events the generator doesn't read: `$dispatchesEvents`, `booted()` or an attribute it
/// can't read. Whether these are all the listeners PHP runs is `model_events::unproven`'s to say.
pub fn observers(facts: &crate::facts::Facts, class: &str) -> Result<Vec<String>, String> {
    let base = names::basename(class);
    let mut out = Vec::new();
    if let Some((file, parsed)) = facts.class(class) {
        let text = std::fs::read_to_string(facts.app_dir.join(&file)).unwrap_or_default();
        if text.contains("$dispatchesEvents") {
            return Err(format!(
                "`{base}` declares model events ({file}), which aren't read yet"
            ));
        }
        if text.contains("#[ObservedBy") {
            match observed_by_attribute(&text) {
                Some(found) => out.extend(found),
                None => {
                    return Err(format!(
                        "`{base}`'s `#[ObservedBy]` ({file}) names its observers in a form the generator doesn't read"
                    ));
                }
            }
        }
        if let Some(c) = parsed.class(class)
            && (c.method("booted").is_some() || c.method("boot").is_some())
        {
            return Err(format!(
                "`{base}::booted()` may register model events ({file})"
            ));
        }
    }
    let mut files = facts.php_files_in("app/Providers");
    files.sort();
    for file in files {
        if let Some(parsed) = facts.parse(&file) {
            for c in &parsed.classes {
                let Some(boot) = c.method("boot") else {
                    continue;
                };
                for s in &boot.body {
                    for (model, args) in observe_calls(s) {
                        if model.trim_start_matches('\\') != class {
                            continue;
                        }
                        out.extend(observed_by(args));
                    }
                }
            }
        }
    }
    Ok(out)
}

/// Code Laravel runs when a model boots or is constructed, found in the model's app ancestors
/// and app traits, which the generator doesn't translate.
#[derive(Debug, Clone, PartialEq)]
pub struct BootHook {
    /// Where it is and what it does, for the gap.
    pub why: String,
    /// The model events it registers when every statement of it is a `static::<event>(..)` call;
    /// `None` when it does anything else (it may touch any write).
    pub events: Option<Vec<String>>,
}

impl BootHook {
    /// Whether a write of this kind runs what the hook registered.
    pub fn applies(&self, kind: WriteKind) -> bool {
        let (before, after) = kind.events();
        match &self.events {
            None => true,
            Some(events) => events
                .iter()
                .any(|e| before.contains(&e.as_str()) || after.contains(&e.as_str())),
        }
    }
}

/// The boot hooks of a model: Laravel 13 `Model::bootTraits()`
/// (Illuminate/Database/Eloquent/Model.php:387-418) calls every static `boot<Trait>()` method
/// (or one marked `#[Boot]`) for the traits `class_uses_recursive()` finds (the model's, its
/// ancestors' and the traits' own traits), and runs every `initialize<Trait>()` (or
/// `#[Initialize]`) method on each new instance; an ancestor's `boot()` / `booted()` and
/// `$dispatchesEvents` apply to the model too. Any of them can register model events
/// (`static::creating(..)`) or set attributes, so a translated write without them would differ
/// from PHP. The model's own `boot()` / `booted()` and `$dispatchesEvents` are checked by
/// `observers`. Vendor classes and traits aren't read here.
pub fn boot_hooks(facts: &crate::facts::Facts, class: &str) -> Vec<BootHook> {
    let base = names::basename(class);
    // The model, its app ancestors and every app trait they use, transitively.
    let mut found: Vec<(String, String, std::rc::Rc<php::File>)> = Vec::new();
    let mut queue = vec![class.to_owned()];
    while let Some(name) = queue.pop() {
        if found.iter().any(|(n, ..)| *n == name) {
            continue;
        }
        let Some((file, parsed)) = facts.class(&name) else {
            continue;
        };
        let Some(c) = parsed.class(&name) else {
            continue;
        };
        queue.extend(c.traits.iter().cloned());
        queue.extend(c.extends.iter().cloned());
        found.push((name, file, parsed.clone()));
    }
    let traits: Vec<&str> = found
        .iter()
        .filter(|(n, _, p)| p.class(n).is_some_and(|c| c.kind == php::ClassKind::Trait))
        .map(|(n, ..)| names::basename(n))
        .collect();
    let mut out = Vec::new();
    for (name, file, parsed) in &found {
        let Some(c) = parsed.class(name) else {
            continue;
        };
        let owner = names::basename(name);
        for t in &traits {
            let boot = format!("boot{t}");
            if let Some(m) = c.method(&boot) {
                let events: Option<Vec<String>> = m
                    .body
                    .iter()
                    .map(|s| match s {
                        Stmt::Expr(
                            _,
                            Expr::StaticCall {
                                class: on, method, ..
                            },
                        ) if on == name
                            && crate::model_events::MODEL_EVENTS.contains(&method.as_str()) =>
                        {
                            Some(method.clone())
                        }
                        _ => None,
                    })
                    .collect();
                let what = match &events {
                    Some(e) => format!("registers `{}` on `{base}`", e.join("`, `")),
                    None => format!("runs when `{base}` boots and may register model events"),
                };
                out.push(BootHook {
                    why: format!(
                        "`{owner}::{boot}()` ({file}) {what}, whose closures aren't translated yet"
                    ),
                    events,
                });
            }
            let init = format!("initialize{t}");
            if c.method(&init).is_some() {
                out.push(BootHook {
                    why: format!(
                        "`{owner}::{init}()` ({file}) runs on every new `{base}` and may set attributes; not translated yet"
                    ),
                    events: None,
                });
            }
        }
        let text = std::fs::read_to_string(facts.app_dir.join(file)).unwrap_or_default();
        if text.contains("#[Boot") || text.contains("#[Initialize") {
            out.push(BootHook {
                why: format!(
                    "`{owner}` ({file}) has a `#[Boot]` or `#[Initialize]` method, which runs when `{base}` boots or is created; not read yet"
                ),
                events: None,
            });
        }
        let alias = |n: &str| c.trait_aliases.iter().any(|a| a.eq_ignore_ascii_case(n));
        if alias("booted") || alias("boot") {
            out.push(BootHook {
                why: format!(
                    "`{owner}` ({file}) gives a trait's method the name `boot()` or `booted()`, which may register model events on `{base}`"
                ),
                events: None,
            });
        }
        if name == class {
            continue;
        }
        let what = if c.kind == php::ClassKind::Trait {
            "a trait"
        } else {
            "an ancestor"
        };
        if c.method("booted").is_some() || c.method("boot").is_some() {
            out.push(BootHook {
                why: format!(
                    "`{owner}::booted()` ({file}), {what} of `{base}`, may register model events"
                ),
                events: None,
            });
        }
        if text.contains("$dispatchesEvents") {
            out.push(BootHook {
                why: format!(
                    "`{owner}` ({file}), {what} of `{base}`, declares model events, which aren't read yet"
                ),
                events: None,
            });
        }
    }
    out
}

/// The observers of a model file's `#[ObservedBy(..)]` attributes, in order: `X::class` or a
/// list of them, each resolved as the file imports it (`use ..\X;`, `use .. as X;`), or in the
/// file's namespace. `None` for any other form.
fn observed_by_attribute(text: &str) -> Option<Vec<String>> {
    let namespace = text
        .lines()
        .find_map(|l| l.trim().strip_prefix("namespace "))
        .map(|n| n.trim_end_matches(';').trim().to_owned());
    let resolve = |name: &str| -> String {
        if let Some(fqn) = name.strip_prefix('\\') {
            return fqn.to_owned();
        }
        for l in text.lines() {
            let Some(u) = l.trim().strip_prefix("use ") else {
                continue;
            };
            let u = u.trim_end_matches(';').trim();
            if let Some((fqn, alias)) = u.split_once(" as ") {
                if alias.trim() == name {
                    return fqn.trim().trim_start_matches('\\').to_owned();
                }
            } else if u.rsplit('\\').next() == Some(name) {
                return u.trim_start_matches('\\').to_owned();
            }
        }
        match &namespace {
            Some(ns) => format!("{ns}\\{name}"),
            None => name.to_owned(),
        }
    };
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("#[ObservedBy(") {
        rest = &rest[at + "#[ObservedBy(".len()..];
        let end = rest.find(")]")?;
        let inner = rest[..end].trim();
        let inner = inner
            .strip_prefix('[')
            .and_then(|x| x.strip_suffix(']'))
            .unwrap_or(inner);
        for part in inner.split(',').map(str::trim).filter(|x| !x.is_empty()) {
            let name = part.strip_suffix("::class")?.trim();
            if name.is_empty()
                || !name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '\\')
            {
                return None;
            }
            out.push(resolve(name));
        }
        rest = &rest[end..];
    }
    Some(out)
}

/// The `Model::observe(..)` calls a statement of a provider's `boot()` makes: (model class,
/// arguments). A `foreach` over a literal list of class constants whose body is nothing but
/// `$model::observe(..)` statements on its value is unrolled in the list's order, as PHP runs it
/// (`foreach ([A::class, B::class] as $m) { $m::observe(X::class); }`).
fn observe_calls(s: &Stmt) -> Vec<(String, &[php::Arg])> {
    match s {
        Stmt::Expr(
            _,
            Expr::StaticCall {
                class,
                method,
                args,
            },
        ) if method == "observe" => vec![(class.clone(), args.as_slice())],
        Stmt::Foreach {
            subject: Expr::Array(items),
            key: None,
            value: Expr::Var(var),
            body,
            ..
        } => {
            let classes: Option<Vec<String>> = items
                .iter()
                .map(|i| match (&i.key, &i.value, i.spread) {
                    (None, Expr::ClassName(c), false) => Some(c.clone()),
                    _ => None,
                })
                .collect();
            let calls: Option<Vec<&[php::Arg]>> = body
                .iter()
                .map(|b| match b {
                    Stmt::Expr(
                        _,
                        Expr::VarStaticCall {
                            var: v,
                            method,
                            args,
                        },
                    ) if v == var && method == "observe" => Some(args.as_slice()),
                    _ => None,
                })
                .collect();
            match (classes, calls) {
                (Some(classes), Some(calls)) if !calls.is_empty() => classes
                    .into_iter()
                    .flat_map(|c| calls.iter().map(move |a| (c.clone(), *a)))
                    .collect(),
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    }
}

/// The observer classes one `observe(..)` call registers: `X::class` or `[X::class, ..]`.
fn observed_by(args: &[php::Arg]) -> Vec<String> {
    let found: Vec<String> = match Expr::positional(args, 0) {
        Some(Expr::ClassName(o)) => vec![o.clone()],
        Some(Expr::Array(items)) => items
            .iter()
            .filter_map(|i| match &i.value {
                Expr::ClassName(o) => Some(o.clone()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    found
        .into_iter()
        .map(|o| o.trim_start_matches('\\').to_owned())
        .collect()
}

impl T<'_, '_> {
    /// The observer methods a write runs after its query, in PHP's order. `Err(why)`: PHP runs
    /// app code around the write that the generated write can't follow.
    pub(super) fn observer_calls(
        &self,
        class: &str,
        kind: WriteKind,
    ) -> Result<Vec<(String, String)>, String> {
        let (before, after) = self.observer_calls_split(class, kind)?;
        if let Some((o, event)) = before.first() {
            return Err(format!(
                "`{}::{event}()` runs before the write, which can change or stop it; not translated yet",
                names::basename(o)
            ));
        }
        Ok(after)
    }

    /// The observer methods a write runs before its query and after it, each in PHP's order
    /// (event by event, each event's observers in registration order). v0.12: a write that can
    /// run the ones before takes them from here (`body_hooks.rs`); `observer_calls` keeps them a
    /// gap for the others.
    pub(super) fn observer_calls_split(
        &self,
        class: &str,
        kind: WriteKind,
    ) -> Result<ObserverCalls, String> {
        let Some(app) = self.ctx.app else {
            return Ok((Vec::new(), Vec::new()));
        };
        let regs = observers(app.facts, class)?;
        // Default-deny (`attributes::unread_in_chain`): the container builds each observer, and an
        // attribute the generator doesn't read may change what it does.
        for o in &regs {
            let unread =
                crate::attributes::unread_in_chain(app.facts, o, crate::attributes::ALLOWED);
            if !unread.is_empty() {
                return Err(format!(
                    "observer `{}`: {}",
                    names::basename(o),
                    crate::attributes::evidence(&unread.join(", "))
                ));
            }
        }
        if let Some(hook) = boot_hooks(app.facts, class)
            .into_iter()
            .find(|h| h.applies(kind))
        {
            return Err(hook.why);
        }
        let (before, after) = kind.events();
        if let Some(why) =
            crate::model_events::unproven(app.facts, class, &[before, after].concat(), &regs)
        {
            return Err(why);
        }
        let has = |o: &str, event: &str| {
            app.facts
                .class(o)
                .and_then(|(_, p)| p.class(o).map(|c| c.method(event).is_some()))
                .unwrap_or(false)
        };
        let mut first = Vec::new();
        for event in before {
            for o in &regs {
                if has(o, event) {
                    first.push((o.clone(), (*event).to_owned()));
                }
            }
        }
        let mut out = Vec::new();
        for event in after {
            for o in &regs {
                if !has(o, event) {
                    continue;
                }
                if *event == "updated" && matches!(kind, WriteKind::Update | WriteKind::Save) {
                    return Err(format!(
                        "`{}::updated()` runs only when a value changed; the change check isn't generated for this write yet",
                        names::basename(o)
                    ));
                }
                out.push((o.clone(), (*event).to_owned()));
            }
        }
        Ok((first, out))
    }

    /// The observer calls after a write, on the model in `var`.
    pub(super) fn observer_effects(
        &mut self,
        line: u32,
        var: &str,
        calls: &[(String, String)],
    ) -> Option<Vec<S>> {
        let mut out = Vec::new();
        for (o, event) in calls {
            let arg = php::Arg {
                name: None,
                value: Expr::Var(var.to_owned()),
                spread: false,
            };
            let (e, _) = self.call_app(line, o, event, std::slice::from_ref(&arg), None)?;
            out.push(S::App(Box::new(AppS::Effect(e))));
        }
        Some(out)
    }

    /// A create of a model inside an expression: allowed when no observer runs after it, or when
    /// the statement around it calls them (`observe_into`).
    pub(super) fn observed_create(&mut self, line: u32, class: &str, first_or: bool) -> Option<()> {
        match self.write_observers(line, class, WriteKind::Create) {
            None => None,
            Some(calls) if calls.is_empty() => Some(()),
            Some(_) if first_or => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "firstOrCreate() of an observed model",
                    format!(
                        "`{}`'s observers run only when it creates",
                        names::basename(class)
                    ),
                );
                None
            }
            Some(calls) => match self.observe_into.as_mut() {
                Some(into) => {
                    into.extend(calls);
                    Some(())
                }
                None => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "observed model created inside an expression",
                        format!(
                            "`{}`'s observers run after the insert; only `$x = ..::create(..)` and `..::create(..);` statements call them",
                            names::basename(class)
                        ),
                    );
                    None
                }
            },
        }
    }

    /// `$x = <create>` / `<create>;` on a model whose observers run after the insert: the model,
    /// then the observer calls.
    pub(super) fn observed_create_stmt(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        let Stmt::Expr(line, e) = s else {
            return None;
        };
        let line = *line;
        let (bind, value) = match e {
            Expr::Assign {
                op: php::AssignOp::Assign,
                target,
                value,
            } => match &**target {
                Expr::Var(v) => (Some(v.clone()), &**value),
                _ => return None,
            },
            other => (None, other),
        };
        let is_create = matches!(value, Expr::MethodCall { method, .. } | Expr::StaticCall { method, .. } if method == "create");
        if !is_create {
            return None;
        }
        if bind
            .as_ref()
            .is_some_and(|b| self.created_reads.contains(b))
        {
            return None;
        }
        let outer = self.observe_into.replace(Vec::new());
        self.created_raw = None;
        let translated = self.expr(line, value);
        let calls = std::mem::replace(&mut self.observe_into, outer).unwrap_or_default();
        let raw = self.created_raw.take();
        let given = std::mem::take(&mut self.given_lets);
        let Some((v, ty)) = translated else {
            return Some(None);
        };
        if calls.is_empty() {
            // No observer: the ordinary statement rules take it (translated again there).
            return None;
        }
        let name = bind.unwrap_or_else(|| "cognate_created".to_owned());
        if self.vars.contains_key(&name) {
            self.gap(
                line,
                GapClass::NotYet,
                "observed model created into a variable that exists",
                format!("`${name}`"),
            );
            return Some(None);
        }
        self.carry(&name, &v);
        self.hold(&name, &v);
        self.vars.insert(name.clone(), ty);
        let mut out: Vec<S> = given
            .into_iter()
            .map(|(name, value)| S::Let {
                name,
                value,
                mutable: false,
            })
            .collect();
        out.push(S::Let {
            name: name.clone(),
            value: v,
            mutable: false,
        });
        // An observer that reads `getAttributes()`: the raw attributes this create left.
        let bound = match raw {
            Some(Ok(attrs)) => {
                out.push(S::Let {
                    name: super::app::RAW_ATTRIBUTES.to_owned(),
                    value: E::App(Box::new(super::AppE::RawAttributes {
                        var: name.clone(),
                        attrs,
                        when: Vec::new(),
                    })),
                    mutable: false,
                });
                self.vars
                    .insert(super::app::RAW_ATTRIBUTES.to_owned(), Ty::Json);
                true
            }
            Some(Err(why)) => {
                self.created_raw = Some(Err(why));
                false
            }
            None => false,
        };
        let effects = self.observer_effects(line, &name, &calls);
        if bound {
            self.vars.remove(super::app::RAW_ATTRIBUTES);
        }
        match effects {
            Some(effects) => out.extend(effects),
            None => return Some(None),
        }
        Some(Some(out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &std::path::Path, rel: &str, text: &str) {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// Model events registered where the model doesn't show them (a trait's `boot<Trait>()`, a
    /// trait's trait's `initialize<Trait>()`, an ancestor's `booted()`) keep the writes that run
    /// them untranslated: a write without them would differ from PHP. A `boot<Trait>()` that only
    /// registers `creating` leaves updates alone.
    #[test]
    fn boot_hooks_in_traits_and_ancestors_keep_writes_closed() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path();
        write(
            app,
            "composer.json",
            r#"{"autoload": {"psr-4": {"App\\": "app/"}}}"#,
        );
        write(
            app,
            "php-facts.json",
            r#"{"schema": "cognate.php-facts/1", "laravel": {"routes": [], "models": []}}"#,
        );
        let model = |name: &str, body: &str| {
            format!(
                "<?php\n\nnamespace App\\Models;\n\nuse App\\Models\\Concerns\\Stamped;\nuse App\\Models\\Concerns\\Shelved;\nuse App\\Models\\Concerns\\Tagged;\nuse Illuminate\\Database\\Eloquent\\Factories\\HasFactory;\nuse Illuminate\\Database\\Eloquent\\Model;\n\nclass {name}\n{{\n{body}\n}}\n"
            )
        };
        write(
            app,
            "app/Models/Concerns/Stamped.php",
            "<?php\n\nnamespace App\\Models\\Concerns;\n\ntrait Stamped\n{\n    public static function bootStamped(): void\n    {\n        static::creating(function ($m) {\n            $m->stamp = 'set';\n        });\n    }\n}\n",
        );
        write(
            app,
            "app/Models/Concerns/Tagged.php",
            "<?php\n\nnamespace App\\Models\\Concerns;\n\ntrait Tagged\n{\n    public static function bootTagged(): void\n    {\n        static::addGlobalScope('tagged', fn ($q) => $q);\n        static::saving(fn ($m) => $m);\n    }\n}\n",
        );
        write(
            app,
            "app/Models/Concerns/Shelved.php",
            "<?php\n\nnamespace App\\Models\\Concerns;\n\ntrait Shelved\n{\n    use Labelled;\n}\n",
        );
        write(
            app,
            "app/Models/Concerns/Labelled.php",
            "<?php\n\nnamespace App\\Models\\Concerns;\n\ntrait Labelled\n{\n    public function initializeLabelled(): void\n    {\n        $this->label = 'none';\n    }\n}\n",
        );
        write(
            app,
            "app/Models/Ticket.php",
            &model("Ticket extends Model", "    use HasFactory, Stamped;"),
        );
        write(
            app,
            "app/Models/Badge.php",
            &model("Badge extends Model", "    use Tagged;"),
        );
        write(
            app,
            "app/Models/Crate.php",
            &model("Crate extends Model", "    use Shelved;"),
        );
        write(
            app,
            "app/Models/Base.php",
            &model(
                "Base extends Model",
                "    protected static function booted(): void\n    {\n    }",
            ),
        );
        write(
            app,
            "app/Models/Parcel.php",
            &model("Parcel extends Base", ""),
        );
        write(
            app,
            "app/Models/Plain.php",
            &model("Plain extends Model", "    use HasFactory;"),
        );
        let facts =
            crate::facts::Facts::load(app, &app.join("php-facts.json"), None).expect("facts");
        let hooks = |class: &str| boot_hooks(&facts, class);

        let ticket = hooks("App\\Models\\Ticket");
        assert_eq!(ticket.len(), 1, "{ticket:?}");
        assert_eq!(ticket[0].events, Some(vec!["creating".to_owned()]));
        assert!(ticket[0].why.contains("`Stamped::bootStamped()`"));
        assert!(ticket[0].applies(WriteKind::Create));
        assert!(!ticket[0].applies(WriteKind::Update));
        assert!(!ticket[0].applies(WriteKind::Fill));
        assert!(!ticket[0].applies(WriteKind::Increment));

        let badge = hooks("App\\Models\\Badge");
        assert_eq!(badge.len(), 1, "{badge:?}");
        assert_eq!(badge[0].events, None);
        assert!(badge[0].applies(WriteKind::Increment));

        let crate_ = hooks("App\\Models\\Crate");
        assert_eq!(crate_.len(), 1, "{crate_:?}");
        assert!(crate_[0].why.contains("`Labelled::initializeLabelled()`"));
        assert!(crate_[0].applies(WriteKind::Update));

        let parcel = hooks("App\\Models\\Parcel");
        assert_eq!(parcel.len(), 1, "{parcel:?}");
        assert!(parcel[0].why.contains("`Base::booted()`"));
        assert!(parcel[0].applies(WriteKind::Save));

        assert_eq!(hooks("App\\Models\\Plain"), Vec::new());
        assert_eq!(observers(&facts, "App\\Models\\Plain"), Ok(Vec::new()));
    }
}
