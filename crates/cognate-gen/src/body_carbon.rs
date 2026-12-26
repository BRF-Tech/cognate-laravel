//! Carbon on a point in time (generators v0.12): `Carbon::now()`, `addMonths()` / `subMonths()`,
//! `addDays()` / `subDays()`, `copy()`, `lt()` / `gt()` / `lte()` / `gte()`, `toDateString()`,
//! `toDateTimeString()`, `diffInMonths()` and `diffInDays()` on a `Ty::Time` value, as
//! nesbot/carbon 3.13 computes them (`Carbon\Traits\Units::addUnit`, months overflow;
//! `Carbon\Traits\Difference::diffInMonths` / `diffInDays`, signed floats). The arithmetic is
//! `src/clock.rs`'s, in the app's zone.
//!
//! Carbon (`Illuminate\Support\Carbon`) is mutable: `$date->addDays(1)` changes `$date` and
//! returns it. A point in time is a value here (`laravel::time::Timestamp`), so a method that
//! changes its receiver is translated only on a receiver nothing else holds: `now()`,
//! `Carbon::now()`, `->copy()`, or such a chain; on a variable it is a gap.

use super::{AppE, E, T, Ty};
use crate::php::Expr;
use crate::report::GapClass;

/// The Carbon classes whose `now()` is the app's clock (Laravel's `now()` helper is
/// `Illuminate\Support\Carbon::now()` through the `Date` facade's default handler).
const CARBON_CLASSES: &[&str] = &["Illuminate\\Support\\Carbon", "Carbon\\Carbon"];

/// Methods that change their receiver: (PHP method, clock function, sign).
const SHIFTS: &[(&str, &str)] = &[
    ("addMonths", "add_months"),
    ("subMonths", "sub_months"),
    ("addDays", "add_days"),
    ("subDays", "sub_days"),
];

/// The methods that shift by one unless told otherwise, as the ones that take how many.
fn plural(method: &str) -> &str {
    match method {
        "addMonth" => "addMonths",
        "subMonth" => "subMonths",
        "addDay" => "addDays",
        "subDay" => "subDays",
        other => other,
    }
}

/// Comparisons: (PHP method, clock function).
const COMPARES: &[(&str, &str)] = &[("lt", "lt"), ("gt", "gt"), ("lte", "lte"), ("gte", "gte")];

pub(super) fn is_carbon(class: &str) -> bool {
    CARBON_CLASSES.contains(&class.trim_start_matches('\\'))
}

/// Whether `e` is a point in time nothing else holds: Carbon's mutators may change it.
fn fresh(e: &Expr) -> bool {
    match e {
        Expr::Call(name, args) => name == "now" && args.is_empty(),
        Expr::StaticCall {
            class,
            method,
            args,
        } => is_carbon(class) && method == "now" && args.is_empty(),
        Expr::MethodCall {
            object,
            method,
            args,
            nullsafe: false,
        } => {
            (method == "copy" && args.is_empty())
                || (SHIFTS.iter().any(|(m, _)| *m == plural(method)) && fresh(object))
        }
        _ => false,
    }
}

impl T<'_, '_> {
    /// A Carbon expression, or `None` when `e` isn't one (the other rules try it).
    pub(super) fn carbon_expr(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        match e {
            Expr::StaticCall {
                class,
                method,
                args,
            } if is_carbon(class) && method == "now" && args.is_empty() => {
                Some(Some((E::Now, Ty::Time)))
            }
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } => {
                let m = plural(method);
                let known = m == "copy"
                    || m == "toDateString"
                    || m == "toDateTimeString"
                    || m == "diffInMonths"
                    || m == "diffInDays"
                    || SHIFTS.iter().any(|(x, _)| *x == m)
                    || COMPARES.iter().any(|(x, _)| *x == m);
                if !known {
                    return None;
                }
                // The receiver must be a point in time; anything else is another rule's.
                let mark = self.gaps.len();
                let Some((at, ty)) = self.expr(line, object) else {
                    self.gaps.truncate(mark);
                    return None;
                };
                if ty != Ty::Time {
                    self.gaps.truncate(mark);
                    return None;
                }
                let positional: Option<Vec<&Expr>> = args
                    .iter()
                    .map(|a| (a.name.is_none() && !a.spread).then_some(&a.value))
                    .collect();
                let one = Expr::Int(1);
                let positional = positional.map(|given| {
                    if given.is_empty() && m != method {
                        vec![&one]
                    } else {
                        given
                    }
                });
                let Some(positional) = positional else {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "Carbon method with named or spread arguments",
                        format!("`{m}()`"),
                    );
                    return Some(None);
                };
                Some(self.carbon_call(line, object, at, m, &positional))
            }
            _ => None,
        }
    }

    fn carbon_call(
        &mut self,
        line: u32,
        object: &Expr,
        at: E,
        m: &str,
        args: &[&Expr],
    ) -> Option<(E, Ty)> {
        let clock = |op: &'static str, args: Vec<E>| E::App(Box::new(AppE::Clock { op, args }));
        if m == "copy" && args.is_empty() {
            // A point in time is a value: its copy is itself.
            return Some((at, Ty::Time));
        }
        if (m == "toDateString" || m == "toDateTimeString") && args.is_empty() {
            let format = if m == "toDateString" {
                "Y-m-d"
            } else {
                "Y-m-d H:i:s"
            };
            return Some((
                clock("format", vec![at, E::Str(format.to_owned())]),
                Ty::Str,
            ));
        }
        if let Some((_, op)) = SHIFTS.iter().find(|(x, _)| *x == m) {
            if !fresh(object) {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "Carbon method that changes a date another variable holds",
                    format!(
                        "`{m}()` changes the Carbon object it is called on (Carbon is mutable); the generated code holds a point in time as a value, so it translates it only on `now()`, `Carbon::now()` or `->copy()`"
                    ),
                );
                return None;
            }
            let [n] = args else {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "Carbon method without its count",
                    format!("`{m}()`"),
                );
                return None;
            };
            let (n, nt) = self.expr(line, n)?;
            if nt != Ty::Int {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "Carbon method with a count that isn't an integer",
                    format!("`{m}()`: Carbon adds a fraction of a month or day by its own rules"),
                );
                return None;
            }
            return Some((clock(op, vec![at, n]), Ty::Time));
        }
        // `diffInMonths()` without a date: to now.
        let now_arg = Expr::Call("now".to_owned(), Vec::new());
        let other: &Expr = match args {
            [] if m.starts_with("diffIn") => &now_arg,
            [x] => x,
            _ => {
                self.gap(
                    line,
                    GapClass::NotYet,
                    "Carbon method with these arguments",
                    format!("`{m}()` with {} arguments", args.len()),
                );
                return None;
            }
        };
        let (b, bt) = self.expr(line, other)?;
        if bt != Ty::Time {
            self.gap(
                line,
                GapClass::NotYet,
                "Carbon method on a value that isn't a point in time",
                format!("`{m}()`: Carbon parses text and numbers by its own rules"),
            );
            return None;
        }
        if let Some((_, op)) = COMPARES.iter().find(|(x, _)| *x == m) {
            return Some((clock(op, vec![at, b]), Ty::Bool));
        }
        let op = if m == "diffInMonths" {
            "diff_in_months"
        } else {
            "diff_in_days"
        };
        Some((clock(op, vec![at, b]), Ty::Float))
    }
}
