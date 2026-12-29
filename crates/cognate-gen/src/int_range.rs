//! The integers an expression may be, where that says whether PHP's `+`, `-` or `*` of it stays
//! one: past 64 bits PHP goes on with a float (`late.rs`).

use crate::body::app::AppE;
use crate::body::worker::WorkerE;
use crate::body::{E, Ty};
use crate::php::BinOp;

/// The least and the greatest value.
type Range = (i128, i128);

const INT: Range = (i64::MIN as i128, i64::MAX as i128);
const INT4: Range = (i32::MIN as i128, i32::MAX as i128);

/// Whether the integer operation `e` always gives an integer.
pub(crate) fn stays(e: &E) -> bool {
    sum(e).is_some_and(|(least, most)| least >= INT.0 && most <= INT.1)
}

/// Whether the integer `e` is never further from zero than `far`.
pub(crate) fn within(e: &E, far: i128) -> bool {
    let (least, most) = of(e);
    least >= -far && most <= far
}

/// What the operation `e` gives in whole numbers of any size.
fn sum(e: &E) -> Option<Range> {
    let E::Binary(op, l, r, Ty::Int) = e else {
        return None;
    };
    let (l, r) = (of(l), of(r));
    match op {
        BinOp::Add => Some((l.0 + r.0, l.1 + r.1)),
        BinOp::Sub => Some((l.0 - r.1, l.1 - r.0)),
        BinOp::Mul => {
            let all = [l.0 * r.0, l.0 * r.1, l.1 * r.0, l.1 * r.1];
            Some((*all.iter().min()?, *all.iter().max()?))
        }
        _ => None,
    }
}

/// The integers `e` may be: any, unless what it is says less.
fn of(e: &E) -> Range {
    let either = |a: Range, b: Range| (a.0.min(b.0), a.1.max(b.1));
    match e {
        E::Int(n) => (i128::from(*n), i128::from(*n)),
        // One past 64 bits stops there, or is PHP's.
        E::Binary(..) => {
            sum(e).map_or(INT, |(a, b)| (a.clamp(INT.0, INT.1), b.clamp(INT.0, INT.1)))
        }
        E::UnwrapOr(a, b) | E::IfElse(_, a, b) => either(of(a), of(b)),
        E::Func(name, args) => match (name.as_str(), args.as_slice()) {
            ("max", [a, b]) => (of(a).0.max(of(b).0), of(a).1.max(of(b).1)),
            ("min", [a, b]) => (of(a).0.min(of(b).0), of(a).1.min(of(b).1)),
            _ => INT,
        },
        E::Worker(w) if matches!(**w, WorkerE::Attempts) => (0, INT4.1),
        E::App(a) => match &**a {
            // A column of 32 bits at most.
            AppE::Widen(..) => INT4,
            AppE::Php { op, args } if *op == "checked" => args.first().map_or(INT, of),
            _ => INT,
        },
        _ => INT,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(op: BinOp, l: E, r: E) -> E {
        E::Binary(op, Box::new(l), Box::new(r), Ty::Int)
    }

    fn column() -> E {
        let field = E::Var("stock".to_owned(), Ty::Int);
        E::App(Box::new(AppE::Widen(Box::new(field), false)))
    }

    fn any() -> E {
        E::Var("n".to_owned(), Ty::Int)
    }

    fn at_most_ten() -> E {
        E::Func("min".to_owned(), vec![any(), E::Int(10)])
    }

    #[test]
    fn a_sum_stays_an_integer_where_its_parts_say_so() {
        let cube = op(BinOp::Mul, op(BinOp::Mul, column(), column()), column());
        let attempts = E::Worker(Box::new(WorkerE::Attempts));
        for (kept, e) in [
            (true, op(BinOp::Sub, column(), column())),
            (true, op(BinOp::Mul, column(), column())),
            (false, cube),
            (true, op(BinOp::Add, E::Int(i64::MAX - 1), E::Int(1))),
            (false, op(BinOp::Add, E::Int(i64::MAX), E::Int(1))),
            (true, op(BinOp::Sub, E::Int(-1), E::Int(i64::MAX))),
            (false, op(BinOp::Sub, E::Int(-2), E::Int(i64::MAX))),
            (false, op(BinOp::Mul, E::Int(i64::MIN), E::Int(-1))),
            (false, op(BinOp::Add, any(), E::Int(1))),
            (true, op(BinOp::Add, any(), E::Int(0))),
            (false, op(BinOp::Sub, column(), any())),
            (true, op(BinOp::Sub, attempts, E::Int(1))),
            (true, op(BinOp::Add, at_most_ten(), E::Int(1))),
            (false, op(BinOp::Sub, at_most_ten(), E::Int(1))),
        ] {
            assert_eq!(stays(&e), kept, "{e:?}");
        }
    }
}
