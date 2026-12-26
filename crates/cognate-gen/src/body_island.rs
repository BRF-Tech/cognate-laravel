//! Islands (generators v0.7): a body's expressions and statements over PHP values that the body
//! rules don't cover, translated by the services rules instead (`services::island_expr`,
//! `services::island_stmts`), over `php_rt`, PHP's value semantics.
//!
//! The body rules type PHP arrays as JSON values and know models, the request and the app's
//! functions; the services rules know PHP's arrays, strings and numbers exactly (`array_filter`,
//! `isset($a['k'])`, `(int)`, `round()`, element writes, ...) and the app's value objects. An
//! island joins the two: the parts only the body rules translate (a model's field, the request's
//! input, a helper's result) are translated by them first and bound to variables of the island;
//! the body's variables enter as PHP values (JSON as `json_decode(.., true)` reads it, text as
//! bytes, objects by reference); the result goes back as a body value (an array as PHP's
//! `json_encode` writes it). A body tries its own rules first: an island only translates what
//! they leave as a gap.
//!
//! Objects of the app's value classes (no method mutates one) are body values too
//! (`Ty::Obj`): a handler may keep one, pass it to the app's functions and read it in later
//! islands. An object whose methods mutate it isn't, since PHP shares it by handle.

use std::collections::BTreeSet;

use super::{E, IslandBack, IslandBind, IslandConv, S, T, Ty};
use crate::php::{self, Expr, Stmt};
use crate::report::Gap;
use crate::services::{self, T as P};

/// Functions the body rules translate, never the services rules: their value comes from the
/// request, the app or the framework.
const BODY_FUNCTIONS: &[&str] = &[
    "__",
    "trans",
    "trans_choice",
    "url",
    "route",
    "now",
    "today",
    "view",
    "response",
    "redirect",
    "back",
    "abort",
    "abort_if",
    "abort_unless",
    "tenant",
    "tenancy",
    "app",
    "request",
    "auth",
    "session",
    "cache",
    "event",
    "dispatch",
    "to_route",
    "csrf_token",
    "old",
    "asset",
];

/// What an island needs from a body: its operands bound, its variables typed.
#[derive(Default)]
struct Operands {
    binds: Vec<IslandBind>,
    overrides: Vec<(usize, String, P)>,
    vars: Vec<(String, P)>,
    seen: BTreeSet<String>,
    /// PHP may not come to the node read now, or may come to it again: the right side of `??`, a
    /// branch, a loop's or a callback's body. An operand runs once, before the island.
    maybe: bool,
}

impl T<'_, '_> {
    fn island_world(&self) -> Option<std::rc::Rc<services::World>> {
        self.ctx.services?.world.clone()
    }

    fn strict_file(&self) -> bool {
        self.ctx
            .app
            .and_then(|a| a.facts.parse(&self.ctx.file))
            .is_some_and(|f| f.strict_types)
    }

    /// A body type as an island's type, and how the value enters the island.
    fn island_ty(&self, world: &services::World, ty: &Ty) -> Option<(P, IslandConv)> {
        Some(match ty {
            Ty::Int => (P::Int, IslandConv::Copy),
            Ty::Float => (P::Float, IslandConv::Copy),
            Ty::Bool => (P::Bool, IslandConv::Copy),
            Ty::Str => (P::Str, IslandConv::Str),
            Ty::Json => (P::Value, IslandConv::Json),
            Ty::Null => (P::Null, IslandConv::Null),
            Ty::Php(_) => (P::Value, IslandConv::Php),
            // A case of one of the app's enums: a `Copy` value (v0.12).
            Ty::Obj(c, _) if world.is_enum(c) => (P::Obj(c.clone()), IslandConv::Copy),
            Ty::Obj(c, _) if world.value_class(c) || world.booted(c) || world.interface(c) => {
                (P::Obj(c.clone()), IslandConv::Obj)
            }
            Ty::Opt(t) => match &**t {
                Ty::Obj(c, _) if world.is_enum(c) => {
                    (P::Opt(Box::new(P::Obj(c.clone()))), IslandConv::Copy)
                }
                Ty::Str => (P::Opt(Box::new(P::Str)), IslandConv::OptStr),
                Ty::Int => (P::Opt(Box::new(P::Int)), IslandConv::Copy),
                Ty::Float => (P::Opt(Box::new(P::Float)), IslandConv::Copy),
                Ty::Bool => (P::Opt(Box::new(P::Bool)), IslandConv::Copy),
                Ty::Obj(c, _) if world.value_class(c) || world.interface(c) => {
                    (P::Opt(Box::new(P::Obj(c.clone()))), IslandConv::OptObj)
                }
                _ => return None,
            },
            _ => return None,
        })
    }

    /// An island's result as a body value.
    fn island_back(&self, world: &services::World, ty: &P) -> Option<(Ty, IslandBack)> {
        Some(match ty {
            P::Int => (Ty::Int, IslandBack::Copy),
            P::Float => (Ty::Float, IslandBack::Copy),
            P::Bool => (Ty::Bool, IslandBack::Copy),
            P::Str => (Ty::Str, IslandBack::Str),
            P::Value | P::Null => (Ty::Json, IslandBack::Json),
            P::Obj(c) if world.value_class(c) || world.interface(c) || world.is_enum(c) => (
                Ty::Obj(c.clone(), super::ObjTy::Service(world.body_ref(c)?)),
                IslandBack::Copy,
            ),
            P::Opt(t) => match &**t {
                P::Str => (Ty::Opt(Box::new(Ty::Str)), IslandBack::OptStr),
                P::Int => (Ty::Opt(Box::new(Ty::Int)), IslandBack::Copy),
                P::Float => (Ty::Opt(Box::new(Ty::Float)), IslandBack::Copy),
                P::Bool => (Ty::Opt(Box::new(Ty::Bool)), IslandBack::Copy),
                P::Obj(c) if world.value_class(c) || world.interface(c) || world.is_enum(c) => (
                    Ty::Opt(Box::new(Ty::Obj(
                        c.clone(),
                        super::ObjTy::Service(world.body_ref(c)?),
                    ))),
                    IslandBack::Copy,
                ),
                _ => return None,
            },
            _ => return None,
        })
    }

    /// Whether the body rules own this node (its value comes from the request, the app, a
    /// model or the framework): it is translated by them and bound as an operand.
    fn body_node(&self, e: &Expr) -> bool {
        // A query on the app's models (`Order::query()->where(..)->pluck('id')`).
        if self.ctx.app.is_some() && self.app_query_shape(e) {
            return true;
        }
        // `app(Singleton::class)->method(..)` whose method the services rules translate in
        // full: only `app(..)` is the body's (the container's object), the call the island's.
        if let Expr::MethodCall { object, method, .. } = e
            && let Expr::Call(f, a) = &**object
            && f == "app"
            && let [arg] = a.as_slice()
            && let Expr::ClassName(class) = &arg.value
            && let Some(world) = self.island_world()
        {
            let class = class.trim_start_matches('\\');
            if (world.booted(class) || world.value_class(class))
                && world.fully_translated(class, &method.to_ascii_lowercase())
            {
                return false;
            }
        }
        match e {
            Expr::Var(v) => v == "this" || Some(v) == self.request_var.as_ref(),
            Expr::Call(name, _) => BODY_FUNCTIONS.contains(&name.as_str()),
            Expr::MethodCall { object, .. } | Expr::Prop { object, .. } => match &**object {
                Expr::Var(v) => {
                    v == "this"
                        || Some(v) == self.request_var.as_ref()
                        || matches!(
                            self.vars.get(v),
                            Some(
                                Ty::Model(_)
                                    | Ty::OptModel(_)
                                    | Ty::Models(_)
                                    | Ty::Input(_)
                                    | Ty::Record(_)
                                    // A point in time: Carbon's methods are the body's
                                    // (`body_carbon.rs`, v0.12).
                                    | Ty::Time
                            )
                        )
                }
                Expr::Call(name, _) => BODY_FUNCTIONS.contains(&name.as_str()),
                _ => false,
            },
            Expr::StaticCall { class, method, .. } => {
                let class = class.trim_start_matches('\\');
                // Laravel's array helpers the services rules translate (`Arr::except`).
                if class == "Illuminate\\Support\\Arr" && method == "except" {
                    return false;
                }
                // An enum's `from()` / `tryFrom()` / `cases()` (v0.12): the services rules'.
                if matches!(
                    method.to_ascii_lowercase().as_str(),
                    "from" | "tryfrom" | "cases"
                ) && self.island_world().is_some_and(|w| w.is_enum(class))
                {
                    return false;
                }
                // A method the services rules translate only in part answers
                // `Cognate\NotTranslated` when it runs: the body rules translate the call (into one
                // of the app's functions) or leave a gap.
                self.ctx.structs.contains_key(class)
                    || !self
                        .island_world()
                        .is_some_and(|w| w.has_class(class) && w.fully_translated(class, method))
            }
            Expr::New { class, .. } => {
                let class = class.trim_start_matches('\\');
                !self
                    .island_world()
                    .is_some_and(|w| w.has_class(class) && w.fully_translated(class, "__construct"))
            }
            Expr::StaticProp { class, .. } => {
                let class = class.trim_start_matches('\\');
                self.ctx.structs.contains_key(class)
                    || !self.island_world().is_some_and(|w| w.has_class(class))
            }
            // `$data['key']`, `$model->field['x']`: an element of a value only the body rules know.
            Expr::Index(base, _) => {
                let mut root = &**base;
                loop {
                    match root {
                        Expr::Index(b, _) => root = b,
                        Expr::Prop { object, .. } => root = object,
                        _ => break,
                    }
                }
                matches!(root, Expr::Var(v) if matches!(
                    self.vars.get(v),
                    Some(Ty::Model(_) | Ty::OptModel(_) | Ty::Models(_) | Ty::Input(_))
                ))
            }
            Expr::ClassConst(class, _) => {
                let class = class.trim_start_matches('\\');
                !matches!(class.to_ascii_lowercase().as_str(), "self" | "static")
                    && !self.island_world().is_some_and(|w| w.has_class(class))
            }
            _ => false,
        }
    }

    /// Binds the operands of `e`: body variables, and the nodes the body rules translate.
    /// `scope`: variables the island declares itself (closure parameters, loop variables).
    fn island_operands(
        &mut self,
        line: u32,
        e: &Expr,
        scope: &BTreeSet<String>,
        world: &services::World,
        out: &mut Operands,
    ) -> Option<()> {
        if let Expr::Closure(f) = e {
            let mut inner = scope.clone();
            for p in &f.params {
                inner.insert(p.name.clone());
            }
            for u in &f.uses {
                if !scope.contains(u) {
                    self.island_var(u, world, out)?;
                }
            }
            let before = std::mem::replace(&mut out.maybe, true);
            for s in &f.body {
                self.island_stmt_operands(line, s, &mut inner, world, out)?;
            }
            out.maybe = before;
            return Some(());
        }
        if let Expr::Var(v) = e
            && Some(v) == self.request_var.as_ref()
        {
            return None;
        }
        if let Expr::Var(v) = e
            && v != "this"
        {
            if scope.contains(v) {
                return Some(());
            }
            return self.island_var(v, world, out);
        }
        if self.body_node(e) {
            let (value, ty) = self.expr_native(line, e)?;
            return self.bind_operand(e, value, &ty, world, out);
        }
        // A larger node over a value only the body rules know (`$data['k'] ?? null`, a model's
        // field in a comparison): theirs when they translate it.
        if self.mentions_body_value(e, scope) && reads_only(e) {
            let mark = self.gaps.len();
            if let Some((value, ty)) = self.expr_native(line, e)
                && self.island_ty(world, &ty).is_some()
            {
                return self.bind_operand(e, value, &ty, world, out);
            }
            self.gaps.truncate(mark);
        }
        // The first child is always evaluated, the others of these only when PHP comes to them.
        let picks = matches!(
            e,
            Expr::Binary(php::BinOp::Coalesce | php::BinOp::And | php::BinOp::Or, ..)
                | Expr::Ternary { .. }
                | Expr::Match { .. }
                | Expr::Assign {
                    op: php::AssignOp::Coalesce,
                    ..
                }
        );
        let before = out.maybe;
        let mut ok = Some(());
        php::for_each_child(e, &mut |c| {
            if ok.is_some() {
                ok = self.island_operands(line, c, scope, world, out);
                out.maybe |= picks;
            }
        });
        out.maybe = before;
        ok
    }

    fn bind_operand(
        &mut self,
        e: &Expr,
        value: E,
        ty: &Ty,
        world: &services::World,
        out: &mut Operands,
    ) -> Option<()> {
        if out.maybe && !super::lazy::unnoticed(&value) {
            return None;
        }
        let (pty, conv) = self.island_ty(world, ty)?;
        let name = format!("cognate_i{}", self.island_n);
        self.island_n += 1;
        out.overrides
            .push((e as *const Expr as usize, name.clone(), pty.clone()));
        out.vars.push((name.clone(), pty));
        out.binds.push(IslandBind {
            name,
            value,
            conv,
            mutable: false,
        });
        Some(())
    }

    /// Whether `e` reads a value only the body rules know: `$this`, the request, a model, a
    /// validated input.
    fn mentions_body_value(&self, e: &Expr, scope: &BTreeSet<String>) -> bool {
        let mut hit = false;
        php::visit_expr(e, &mut |x| {
            if let Expr::Var(v) = x
                && !scope.contains(v)
                && (v == "this"
                    || Some(v) == self.request_var.as_ref()
                    || matches!(
                        self.vars.get(v),
                        Some(Ty::Model(_) | Ty::OptModel(_) | Ty::Models(_) | Ty::Input(_))
                    ))
            {
                hit = true;
            }
        });
        hit
    }

    fn island_stmt_operands(
        &mut self,
        line: u32,
        s: &Stmt,
        scope: &mut BTreeSet<String>,
        world: &services::World,
        out: &mut Operands,
    ) -> Option<()> {
        // Variables the statement declares: loop variables, and assignment targets the body
        // doesn't have.
        walk_stmts(std::slice::from_ref(s), &mut |st| {
            if let Stmt::Foreach { key, value, .. } = st {
                for v in [key.as_ref(), Some(value)].into_iter().flatten() {
                    if let Expr::Var(n) = v {
                        scope.insert(n.clone());
                    }
                }
            }
        });
        php::visit_stmt(s, &mut |e| {
            if let Expr::Assign { target, .. } = e
                && let Expr::Var(n) = &**target
                && !self.vars.contains_key(n)
            {
                scope.insert(n.clone());
            }
        });
        let mut exprs = Vec::new();
        php::for_each_expr_in_stmt(s, &mut |e| exprs.push(e));
        // The first condition, or the list a loop goes over, is evaluated once whatever happens.
        let once = !matches!(s, Stmt::While { .. });
        let block = matches!(
            s,
            Stmt::If { .. } | Stmt::Foreach { .. } | Stmt::While { .. } | Stmt::Try { .. }
        );
        let before = out.maybe;
        for (i, e) in exprs.into_iter().enumerate() {
            out.maybe = before || block && (i > 0 || !once);
            self.island_operands(line, e, scope, world, out)?;
        }
        out.maybe = before;
        Some(())
    }

    fn island_var(&mut self, v: &str, world: &services::World, out: &mut Operands) -> Option<()> {
        if out.seen.contains(v) {
            return Some(());
        }
        let ty = self.vars.get(v)?.clone();
        let (pty, conv) = self.island_ty(world, &ty)?;
        out.seen.insert(v.to_owned());
        out.vars.push((v.to_owned(), pty));
        out.binds.push(IslandBind {
            name: v.to_owned(),
            value: E::Var(v.to_owned(), ty),
            conv,
            mutable: false,
        });
        Some(())
    }

    /// `e` translated as an island, when the body rules left it as a gap.
    pub(super) fn island_expr(&mut self, line: u32, e: &Expr) -> Option<(E, Ty)> {
        if self.fills_read_later(&Stmt::Expr(line, e.clone())) {
            return None;
        }
        let world = self.island_world()?;
        let mut ops = Operands::default();
        self.island_operands(line, e, &BTreeSet::new(), &world, &mut ops)?;
        let file = self.ctx.file.clone();
        let isl = services::Island {
            vars: ops.vars,
            overrides: ops.overrides,
            file: &file,
            line,
            strict: self.strict_file(),
            params: false,
        };
        let (mut value, pty) = services::island_expr(&world, &isl, e).ok()?;
        let (ty, back) = self.island_back(&world, &pty)?;
        self.comparisons.expr(&mut value);
        self.uses.services = true;
        // An expression's objects are owned copies (its variables aren't parameters).
        let mut binds = ops.binds;
        for b in &mut binds {
            if matches!(b.conv, IslandConv::Obj | IslandConv::OptObj) {
                b.conv = IslandConv::Copy;
            }
        }
        Some((
            E::Island {
                binds,
                value: Box::new(value),
                back,
            },
            ty,
        ))
    }

    /// A statement that writes PHP values (an element of an array, a loop over one) as an
    /// island, when the body rules left it as a gap: the body variables it assigns are written
    /// back after it.
    pub(super) fn island_stmt(&mut self, s: &Stmt) -> Option<Vec<S>> {
        if !matches!(
            s,
            Stmt::Expr(_, Expr::Assign { .. })
                | Stmt::Foreach { .. }
                | Stmt::Unset(..)
                | Stmt::If { .. }
        ) && !matches!(s, Stmt::Expr(_, Expr::Call(f, _)) if f == "mt_srand")
        {
            return None;
        }
        // A `return` leaves the island's closure, and so would a `break` / `continue` of a loop
        // outside it; one of a loop inside the island is the island's own (v0.12).
        if leaves(std::slice::from_ref(s), 0) {
            return None;
        }
        // The island hands back only what it assigns by name.
        if self.fills_read_later(s) {
            return None;
        }
        let world = self.island_world()?;
        let line = s.line();
        // The body variables it assigns.
        let mut written: BTreeSet<String> = BTreeSet::new();
        php::visit_stmt(s, &mut |e| {
            let target = match e {
                Expr::Assign { target, .. } => &**target,
                // `++$i` inside the statement writes `$i` too (v0.12).
                Expr::Unary(
                    php::UnOp::PreInc | php::UnOp::PreDec | php::UnOp::PostInc | php::UnOp::PostDec,
                    x,
                ) => &**x,
                _ => return,
            };
            let mut t = target;
            while let Expr::Index(base, _) = t {
                t = base;
            }
            if let Expr::Var(n) = t
                && self.vars.contains_key(n)
            {
                written.insert(n.clone());
            }
        });
        if let Stmt::Unset(_, es) = s {
            for e in es {
                let mut t = e;
                while let Expr::Index(base, _) = t {
                    t = base;
                }
                if let Expr::Var(n) = t
                    && self.vars.contains_key(n)
                {
                    written.insert(n.clone());
                }
            }
        }
        let mut muts = Vec::new();
        for n in &written {
            let ty = self.vars.get(n)?.clone();
            // Objects are shared by handle in PHP: an island never writes one back.
            if matches!(ty, Ty::Obj(..)) || matches!(&ty, Ty::Opt(t) if matches!(**t, Ty::Obj(..)))
            {
                return None;
            }
            let (pty, _) = self.island_ty(&world, &ty)?;
            let (_, back) = self.island_back(&world, &pty)?;
            muts.push((n.clone(), back));
        }
        let mut ops = Operands::default();
        let mut scope = BTreeSet::new();
        if self
            .island_stmt_operands(line, s, &mut scope, &world, &mut ops)
            .is_none()
        {
            if std::env::var_os("COGNATE_DEBUG_ISLANDS").is_some() {
                eprintln!("COGNATE-ISLAND {}:{line} operands failed", self.ctx.file);
            }
            return None;
        }
        for b in &mut ops.binds {
            if written.contains(&b.name) {
                b.mutable = true;
            }
        }
        // A written variable the statement never reads still enters the island.
        for n in &written {
            if !ops.seen.contains(n) {
                self.island_var(n, &world, &mut ops)?;
                if let Some(b) = ops.binds.iter_mut().find(|b| &b.name == n) {
                    b.mutable = true;
                }
            }
        }
        let file = self.ctx.file.clone();
        let isl = services::Island {
            vars: ops.vars,
            overrides: ops.overrides,
            file: &file,
            line,
            strict: self.strict_file(),
            params: true,
        };
        let mut block = match services::island_stmts(&world, &isl, std::slice::from_ref(s)) {
            Ok(c) => c,
            Err(gaps) => {
                if std::env::var_os("COGNATE_DEBUG_ISLANDS").is_some() {
                    for g in &gaps {
                        eprintln!(
                            "COGNATE-ISLAND {}:{line} {} @{:?} {}",
                            self.ctx.file, g.construct, g.location, g.evidence
                        );
                    }
                }
                return None;
            }
        };
        for stmt in &mut block.stmts {
            self.comparisons.stmt(stmt);
        }
        self.uses.services = true;
        Some(vec![S::Island {
            binds: ops.binds,
            muts,
            block: Box::new(block),
        }])
    }

    /// Restores the gaps of the body rules after an island didn't translate either.
    pub(super) fn restore_gaps(&mut self, mark: usize, native: Vec<Gap>) {
        self.gaps.truncate(mark);
        self.gaps.extend(native);
    }
}

/// PHP functions whose value changes from one call to the next, or that change state: an island
/// operand that calls one would run once, before the island, instead of where PHP runs it.
const STATEFUL_FUNCTIONS: &[&str] = &[
    "random_int",
    "random_bytes",
    "rand",
    "mt_rand",
    "mt_srand",
    "srand",
    "array_rand",
    "shuffle",
    "str_shuffle",
    "uniqid",
    "lcg_value",
    "microtime",
    "hrtime",
    "time",
    "array_push",
    "array_pop",
    "array_shift",
    "array_unshift",
    "array_splice",
    "sort",
    "rsort",
    "usort",
    "uasort",
    "uksort",
    "ksort",
    "krsort",
    "asort",
    "arsort",
    "dispatch",
    "event",
    "session",
    "cache",
];

/// Model and query methods that write.
const WRITING_METHODS: &[&str] = &[
    "save",
    "update",
    "delete",
    "create",
    "insert",
    "increment",
    "decrement",
    "forceDelete",
    "restore",
    "touch",
    "push",
    "attach",
    "detach",
    "sync",
    "syncWithoutDetaching",
    "toggle",
    "associate",
    "dissociate",
    "firstOrCreate",
    "updateOrCreate",
    "createOrFirst",
    "upsert",
    "fill",
    "forceFill",
    "refresh",
];

/// Whether `e` can be evaluated before the island instead of where PHP evaluates it: it reads
/// (a model's field, a collection's `map()`, a query) but draws no random number, writes
/// nothing, assigns or increments nothing. An island binds its operands once, before it runs
/// (v0.12: a pick inside a loop of the island would run once instead of once per pass).
fn reads_only(e: &Expr) -> bool {
    let mut pure = true;
    php::visit_expr(e, &mut |x| match x {
        Expr::Call(f, _) if STATEFUL_FUNCTIONS.contains(&f.as_str()) => pure = false,
        Expr::MethodCall { method, .. } | Expr::StaticCall { method, .. }
            if WRITING_METHODS.contains(&method.as_str()) =>
        {
            pure = false
        }
        Expr::VarCall(..)
        | Expr::VarStaticCall { .. }
        | Expr::Assign { .. }
        | Expr::Throw(_)
        | Expr::Unary(
            php::UnOp::PreInc | php::UnOp::PreDec | php::UnOp::PostInc | php::UnOp::PostDec,
            _,
        ) => pure = false,
        _ => {}
    });
    pure
}

/// Whether a statement leaves the code it sits in: a `return`, or a `break` / `continue` of a
/// loop outside it (`depth`: the loops of the statements around it, inside the island).
fn leaves(stmts: &[Stmt], depth: usize) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::Return(..) => true,
        Stmt::Break(_) | Stmt::Continue(_) => depth == 0,
        Stmt::If {
            branches,
            otherwise,
            ..
        } => {
            branches.iter().any(|(_, b)| leaves(b, depth))
                || otherwise.as_ref().is_some_and(|o| leaves(o, depth))
        }
        Stmt::Foreach { body, .. } | Stmt::While { body, .. } => leaves(body, depth + 1),
        Stmt::Try {
            body,
            catches,
            finally,
            ..
        } => {
            leaves(body, depth)
                || catches.iter().any(|c| leaves(&c.body, depth))
                || finally.as_ref().is_some_and(|f| leaves(f, depth))
        }
        _ => false,
    })
}

pub(super) fn walk_stmts(stmts: &[Stmt], f: &mut dyn FnMut(&Stmt)) {
    for s in stmts {
        f(s);
        match s {
            Stmt::If {
                branches,
                otherwise,
                ..
            } => {
                for (_, b) in branches {
                    walk_stmts(b, f);
                }
                if let Some(o) = otherwise {
                    walk_stmts(o, f);
                }
            }
            Stmt::Foreach { body, .. } | Stmt::While { body, .. } => walk_stmts(body, f),
            Stmt::Try {
                body,
                catches,
                finally,
                ..
            } => {
                walk_stmts(body, f);
                for c in catches {
                    walk_stmts(&c.body, f);
                }
                if let Some(x) = finally {
                    walk_stmts(x, f);
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod service_json_tests {
    use super::*;
    use crate::body::{AppCtx, Ctx, Mode};
    use crate::facts::Facts;
    use std::collections::BTreeMap;
    use std::path::Path;

    fn check(cases: &[(&str, Option<&str>)]) {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/handles-app");
        let facts = Facts::load(&dir.join("app"), &dir.join("php-facts.json"), None).unwrap();
        let catalog = services::analyze(&facts, &Default::default()).catalog;
        let empty = BTreeMap::new();
        let app = AppCtx::new(&facts, &empty, &[], &empty, Some(&catalog));
        let ctx = Ctx {
            structs: &empty,
            fields: BTreeMap::new(),
            relations: BTreeMap::new(),
            route_names: &empty,
            views: None,
            mode: Mode::Handler,
            this_props: BTreeMap::new(),
            file: "routes/api.php".to_owned(),
            lang: None,
            services: Some(&catalog),
            injected: BTreeMap::new(),
            app: Some(&app),
            class: None,
            returns: None,
            global: false,
            tenant_routes: false,
            host_params: Vec::new(),
        };
        let world = catalog.world.as_ref().unwrap();
        for &(expr, reason) in cases {
            let mut t = T::new(&ctx, BTreeMap::new());
            t.vars.insert("data".to_owned(), Ty::Json);
            for (name, ty) in [
                ("point", P::Obj(r"App\Services\Handles\Point".to_owned())),
                ("tone", P::Obj(r"App\Services\Handles\Tone".to_owned())),
                ("text", P::Str),
            ] {
                let (ty, _) = t.island_back(world, &P::Opt(Box::new(ty))).unwrap();
                t.vars.insert(name.to_owned(), ty);
            }
            let php = if expr.starts_with("$list = ") || expr.starts_with(['[', 'f']) {
                format!("<?php {expr};")
            } else {
                format!("<?php return response()->json(['value' => {expr}]);")
            };
            let file = php::parse(php.as_bytes());
            assert_eq!(file.parse_errors, 0);
            t.filled = super::super::loops::filled(&file.statements);
            let result = t.block(&file.statements);
            if let Some(reason) = reason {
                assert!(result.is_none(), "{expr} reached the native JSON writer");
                assert!(
                    t.gaps.iter().any(|g| g.construct == reason),
                    "{expr}: {:?}",
                    t.gaps
                );
            } else {
                assert!(
                    result.is_some() && t.gaps.is_empty(),
                    "{expr}: {:?}",
                    t.gaps
                );
            }
        }
    }

    #[test]
    fn a_list_does_not_fill_a_variable_the_body_has() {
        check(&[
            (
                "[$data] = [5]; return response()->json($data)",
                Some("assignment to a property or array element"),
            ),
            (
                "foreach ([[1], [2]] as $data) { $other = $data; } return response()->json($data)",
                Some("a loop over a variable that is read after it"),
            ),
            ("[$data] = [5]", None),
            // One that the body doesn't have is not bound in the island either.
            (
                "[$other] = [5]",
                Some("assignment to a property or array element"),
            ),
        ]);
    }

    #[test]
    fn optional_service_object_cannot_enter_a_json_default() {
        check(&[(
            "$data['x'] ?? $point",
            Some("a service object converted to JSON"),
        )]);
    }

    #[test]
    fn enum_cases_are_not_native_json_scalars() {
        let reason = Some("an enum case converted to JSON");
        check(&[
            (r"$list = [\App\Services\Handles\Siren::Loud]", reason),
            (r"\App\Services\Handles\Tone::Low", reason),
            ("$data['x'] ?? $tone", reason),
        ]);
    }

    #[test]
    fn enum_comparisons_backing_values_and_text_stay_translated() {
        check(&[
            (
                r"\App\Services\Handles\Tone::Low == \App\Services\Handles\Tone::High",
                None,
            ),
            (
                r"\App\Services\Handles\Tone::Low === \App\Services\Handles\Tone::Low",
                None,
            ),
            (r"\App\Services\Handles\Tone::Low->value", None),
            ("$data['x'] ?? $text", None),
            ("'low'", None),
        ]);
    }
}
