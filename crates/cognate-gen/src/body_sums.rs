//! An integer sum past 64 bits where PHP's float ends in an error of PHP's: the column doesn't
//! take it, or an `int` parameter doesn't. The generated code raises that error, so the sum isn't
//! a 501 (`late.rs`). Only for an app that leaves its routes to PHP.

use super::app::{AppE, AppS};
use super::{E, S, T, Ty};
use crate::ir::{Driver, FieldType};
use crate::php::BinOp;
use crate::php_ir::{Expr, ExprKind, RtFn};

impl T<'_, '_> {
    /// Marks such sums in `stmts`, at any depth. The statements stay as many.
    pub(super) fn settle_sums(&self, stmts: &mut [S]) {
        if !self.ctx.app.is_some_and(|a| a.facts.php_answers) {
            return;
        }
        for at in 0..stmts.len() {
            let (before, rest) = stmts.split_at_mut(at + 1);
            let s = &mut before[at];
            if self.is_saved(s, rest)
                && let S::App(a) = &mut *s
                && let AppS::SetField { op, .. } = &mut **a
            {
                *op = if *op == "+=" { "+=!" } else { "-=!" };
            }
            if let S::Let { name, value, .. } = s
                && let Some(error) = self.refused_as_argument(name, value, rest)
            {
                refuse(value, error);
            }
            match s {
                S::Expr(e) | S::Let { value: e, .. } | S::Return(e) => self.settle_arguments(e),
                S::App(a) => {
                    if let AppS::Effect(e) | AppS::Return(e) = &mut **a {
                        self.settle_arguments(e);
                    }
                }
                _ => {}
            }
            match s {
                S::If {
                    branches,
                    otherwise,
                } => {
                    let blocks = branches.iter_mut().map(|(_, b)| b);
                    for b in blocks.chain(otherwise) {
                        self.settle_sums(b);
                    }
                }
                S::ForEach { body, .. } | S::InTenant { body, .. } => self.settle_sums(body),
                S::LetSome { otherwise, .. } => self.settle_sums(otherwise),
                S::App(a) => match &mut **a {
                    AppS::InTenant { body, .. }
                    | AppS::Transaction { body, .. }
                    | AppS::While { body, .. }
                    | AppS::MustSome { body, .. } => self.settle_sums(body),
                    AppS::Try(t) => {
                        self.settle_sums(&mut t.body);
                        for c in &mut t.catches {
                            self.settle_sums(&mut c.body);
                        }
                    }
                    AppS::ForEachJson(l) => self.settle_sums(&mut l.body),
                    _ => {}
                },
                _ => {}
            }
        }
    }

    /// Whether `s` adds to an integer column that the model's `save()` writes next, with nothing
    /// before it but the model's other attributes: PostgreSQL refuses what the column doesn't
    /// hold.
    fn is_saved(&self, s: &S, rest: &[S]) -> bool {
        let Some(app) = self.ctx.app.filter(|a| a.driver == Some(Driver::Postgres)) else {
            return false;
        };
        let S::App(a) = s else {
            return false;
        };
        let AppS::SetField {
            var,
            field,
            op: "+=" | "-=",
            ..
        } = &**a
        else {
            return false;
        };
        for next in rest {
            let S::App(next) = next else {
                return false;
            };
            match &**next {
                AppS::Snapshot { var: v, .. } if v == var => {}
                AppS::SetField {
                    var: v,
                    field: f,
                    value,
                    ..
                } if v == var && f != field && plain(value) => {}
                AppS::Save {
                    var: v,
                    model,
                    fields,
                    ..
                } if v == var => {
                    let column = app
                        .model(model)
                        .and_then(|m| m.fields.iter().find(|f| f.name == *field));
                    return fields.iter().any(|(f, _)| f == field)
                        && column.is_some_and(|c| exact(&c.ty, c.cast.as_deref()));
                }
                _ => return false,
            }
        }
        false
    }

    /// PHP's `TypeError` for the integer operation `value` past 64 bits, where the variable `name`
    /// it is given to goes to an `int` parameter first: `if ($n !== 0) { $this->write($n); }`.
    fn refused_as_argument(&self, name: &str, value: &E, rest: &[S]) -> Option<String> {
        let E::Binary(BinOp::Add | BinOp::Sub | BinOp::Mul, _, _, Ty::Int) = value else {
            return None;
        };
        if crate::int_range::stays(value) {
            return None;
        }
        let is_it = |e: &E| matches!(e, E::Var(n, Ty::Int) if n == name);
        let Some(S::If { branches, .. }) = rest.first() else {
            return None;
        };
        let (E::Binary(BinOp::NotIdentical, l, r, _), body) = branches.first()? else {
            return None;
        };
        if !matches!((&**l, &**r), (x, E::Int(_)) | (E::Int(_), x) if is_it(x)) {
            return None;
        }
        let called = match body.first()? {
            S::Expr(e) | S::Let { value: e, .. } | S::Return(e) => e,
            S::App(a) => match &**a {
                AppS::Effect(e) | AppS::Return(e) => e,
                _ => return None,
            },
            _ => return None,
        };
        let E::App(called) = called else {
            return None;
        };
        let AppE::Call { args, .. } = &**called else {
            return None;
        };
        if !args.iter().all(plain) {
            return None;
        }
        self.not_an_int(called, args.iter().position(is_it)?)
    }

    /// The same of an operation that is the argument of a call itself: `$this->write(-$n)`.
    fn settle_arguments(&self, called: &mut E) {
        let E::App(called) = called else {
            return;
        };
        let AppE::Call { args, .. } = &**called else {
            return;
        };
        // PHP looks at the arguments' types once it has them all.
        let mut sums = args.iter().enumerate().filter(|(_, e)| !plain(e));
        let (Some((at, e)), None) = (sums.next(), sums.next()) else {
            return;
        };
        let Some(mut sum) = operation(e).filter(|e| !crate::int_range::stays(e)) else {
            return;
        };
        let error = self.not_an_int(called, at);
        if let (Some(error), AppE::Call { args, .. }) = (error, &mut **called) {
            refuse(&mut sum, error);
            args[at] = sum;
        }
    }

    /// PHP's `TypeError` for a float as the argument `at` of the call `called`, an `int` parameter.
    fn not_an_int(&self, called: &AppE, at: usize) -> Option<String> {
        let AppE::Call {
            function, request, ..
        } = called
        else {
            return None;
        };
        let at = at + usize::from(request.is_some_and(|r| r <= at));
        let fns = self.ctx.app?.functions();
        let f = fns.iter().find(|f| f.rust == *function)?;
        let (class, method) = f.key.split_once("::")?;
        let declared = self.find_method(class, method)?;
        let param = declared.params.get(at)?;
        let int = param.hint.as_deref() == Some("int") && !param.union && !param.nullable;
        if !int || param.variadic || f.params.get(at)?.name != param.name {
            return None;
        }
        Some(format!(
            "{}(): Argument #{} (${}) must be of type int, float given",
            f.key,
            at + 1,
            param.name
        ))
    }
}

/// Whether PostgreSQL's answer to a sum the column doesn't hold is known: a `bigint` is compared
/// as its cast's integer before it is written.
pub(super) fn exact(ty: &FieldType, cast: Option<&str>) -> bool {
    match ty {
        FieldType::I16 | FieldType::I32 => true,
        FieldType::I64 => matches!(cast, Some("int" | "integer")),
        _ => false,
    }
}

/// Whether reading `e` does nothing else and can't fail.
fn plain(e: &E) -> bool {
    match e {
        E::Str(_) | E::Int(_) | E::Float(_) | E::Bool(_) | E::Null | E::Var(..) => true,
        E::Field(of, ..) | E::ToJson(of) | E::Some(of) => plain(of),
        E::App(a) => match &**a {
            AppE::Column { value, col } => {
                !col.encrypted && col.ty != FieldType::PasswordHash && plain(value)
            }
            AppE::Widen(of, _) => plain(of),
            AppE::RecordField { base, .. } => plain(base),
            AppE::RefMut { .. } => true,
            _ => false,
        },
        // `Permit::class`.
        E::Island { binds, value, .. } => binds.is_empty() && written(value),
        _ => false,
    }
}

/// A text the code writes out.
fn written(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Owned(x) | ExprKind::Cloned(x) | ExprKind::ToValue { x, .. } => written(x),
        ExprKind::Str(_) => true,
        _ => false,
    }
}

/// The integer operation `e`, whichever rules translated it: `$a - $b`, `-$n`.
fn operation(e: &E) -> Option<E> {
    let (op, args, binds) = match e {
        E::Binary(BinOp::Add | BinOp::Sub | BinOp::Mul, _, _, Ty::Int) => return Some(e.clone()),
        E::Island { binds, value, .. } => match &value.kind {
            ExprKind::Rt { f, args } => match f {
                RtFn::IntAdd => (BinOp::Add, args, binds),
                RtFn::IntSub => (BinOp::Sub, args, binds),
                RtFn::IntMul => (BinOp::Mul, args, binds),
                _ => return None,
            },
            _ => return None,
        },
        _ => return None,
    };
    let of = |e: &Expr| match &e.kind {
        ExprKind::RawInt(n) => Some(E::Int(*n)),
        ExprKind::Var(v) => binds.iter().find(|b| b.name == *v).map(|b| b.value.clone()),
        _ => None,
    };
    let [Some(l), Some(r)] = &args[..] else {
        return None;
    };
    Some(E::Binary(op, Box::new(of(l)?), Box::new(of(r)?), Ty::Int))
}

/// `value`, an operation, as one that raises PHP's `TypeError` past 64 bits.
fn refuse(value: &mut E, error: String) {
    let E::Binary(op, l, r, _) = value else {
        return;
    };
    let sign = match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        _ => "*",
    };
    let text = |s: &str| E::Str(s.to_owned());
    let args = vec![(**l).clone(), (**r).clone(), text(sign), text(&error)];
    *value = E::App(Box::new(AppE::Php {
        op: "int_passed",
        args,
    }));
}
