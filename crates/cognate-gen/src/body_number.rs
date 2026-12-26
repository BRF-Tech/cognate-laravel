//! A value a column takes in another form than PHP's model holds it: a number written to a MySQL
//! DECIMAL, FLOAT or DOUBLE column, text to a DATE one, `true` to a column of whole numbers. The
//! database converts what PHP binds, and Eloquent's change check looks at the value it was given.

use super::app::AppE;
use super::upsert::Cmp;
use super::{E, T, Ty};
use crate::ir::{self, FieldType};
use crate::php::{Arg, Expr};

/// The operation a written value is converted by, with its arguments.
fn conversion(v: &E) -> Option<(&'static str, &[E])> {
    let E::App(a) = v else {
        return None;
    };
    match &**a {
        AppE::Column { value, .. } => conversion(value),
        AppE::Php {
            op: "sqlite_tiny" | "opt_sqlite_tiny",
            args,
        } => conversion(args.first()?),
        AppE::Php { op, args } => Some((*op, args.as_slice())),
        _ => None,
    }
}

/// Whether an expression only reads what the request sent, so that it can be read again.
fn sent(e: &E) -> bool {
    match e {
        E::InputField(..) | E::Input(_) => true,
        E::UnwrapOr(v, d) => sent(v) && matches!(**d, E::Int(_) | E::Str(_) | E::Bool(_)),
        E::App(a) => match &**a {
            AppE::InputValue(_) => true,
            AppE::Php {
                op: "sent_value" | "sent_or" | "json_or",
                args,
            } => {
                args.first().is_some_and(sent)
                    && args[1..].iter().all(|x| {
                        sent(x)
                            || matches!(x, E::Int(_) | E::Str(_) | E::Bool(_))
                            || matches!(x, E::ToJson(v) if matches!(**v, E::Int(_) | E::Str(_) | E::Bool(_)))
                    })
            }
            _ => false,
        },
        _ => false,
    }
}

/// Whether a value is `true` or `false` as the request sent it (`1` and `"0"` too).
fn sent_bool(e: &E) -> bool {
    match e {
        E::InputField(_, _, ty, ..) => {
            *ty == Ty::Bool || matches!(ty, Ty::Opt(x) if **x == Ty::Bool)
        }
        E::App(a) => {
            matches!(&**a, AppE::Php { op: "json_or", args } if args.first().is_some_and(sent_bool))
        }
        _ => false,
    }
}

/// What [`Cmp::Sent`] compares: the value as the request sent it, and whether it is a day.
pub fn sent_value(v: &E) -> Option<(&E, bool)> {
    let (op, args) = conversion(v)?;
    let value = args.first().filter(|x| sent(x))?;
    match op {
        "decimal_sent" | "opt_decimal_sent" | "float_sent" | "opt_float_sent" => {
            Some((value, false))
        }
        "bind_int" | "bind_opt_int" if sent_bool(value) => Some((value, false)),
        "date_cast_from_text" | "opt_date_cast_from_text" => Some((value, true)),
        _ => None,
    }
}

impl T<'_, '_> {
    /// `(float) $value` of what a request sent, of an array's value or of a number.
    pub(super) fn float_cast(&mut self, line: u32, x: &Expr) -> Option<Option<(E, Ty)>> {
        let Some((v, ty)) = self.expr(line, x) else {
            return Some(None);
        };
        let raw = match v.input_raw(false) {
            Some(raw) => raw,
            None => match ty {
                Ty::Float => return Some(Some((v, Ty::Float))),
                Ty::Json => v,
                Ty::Int => self.to_json(v, &ty),
                _ => return None,
            },
        };
        Some(Some((
            E::App(Box::new(AppE::Php {
                op: "json_float",
                args: vec![raw],
            })),
            Ty::Float,
        )))
    }

    /// `$request->float('key')` (Laravel 13 `InteractsWithData::float`): `floatval()` of the
    /// input, 0 without the key.
    pub(super) fn request_float(&mut self, line: u32, args: &[Arg]) -> Option<(E, Ty)> {
        let key = match Expr::positional(args, 0) {
            Some(Expr::Str(k)) if args.len() == 1 && !k.contains('.') && !k.contains('*') => {
                k.clone()
            }
            _ => {
                self.app_gap(
                    line,
                    "$request->float() with a default, or with a computed or dotted key",
                    String::new(),
                );
                return None;
            }
        };
        self.needs_request = true;
        self.uses.input = true;
        Some((
            E::App(Box::new(AppE::Php {
                op: "input_float",
                args: vec![E::App(Box::new(AppE::InputValue(key)))],
            })),
            Ty::Float,
        ))
    }

    pub(super) fn on_mysql(&self) -> bool {
        self.app()
            .is_some_and(|app| app.driver == Some(ir::Driver::MySql))
    }

    /// Whether the column's value is converted as this module says.
    pub(super) fn converts(&self, m: &ir::Model, f: &ir::Field, ty: &Ty) -> bool {
        let is = |base: &Ty| ty == base || matches!(ty, Ty::Opt(x) if **x == *base);
        match f.ty {
            FieldType::Decimal | FieldType::F64 => f.number.is_some(),
            FieldType::Date => {
                self.on_mysql()
                    && f.uncast_time.is_none()
                    && is(&Ty::Str)
                    && self.source_prop(&m.class, "connection").is_none()
            }
            FieldType::I16 | FieldType::I32 | FieldType::I64 => is(&Ty::Bool),
            _ => false,
        }
    }

    /// A number written to a MySQL column that holds one with a fraction: PHP binds its text, and
    /// the database makes the column's number of it. `exact` takes only a value the row gives back
    /// as PHP's model holds it.
    pub(super) fn number_value(
        &mut self,
        line: u32,
        m: &ir::Model,
        f: &ir::Field,
        (v, ty): (E, Ty),
        exact: bool,
    ) -> Option<(E, bool)> {
        let kind = f.number?;
        let (base, from_opt) = match &ty {
            Ty::Null if f.nullable => {
                let none = E::App(Box::new(AppE::Php {
                    op: "none",
                    args: vec![],
                }));
                return Some((none, true));
            }
            Ty::Json => (&ty, f.nullable),
            Ty::Opt(x) => (&**x, true),
            _ => (&ty, false),
        };
        if !matches!(base, Ty::Json | Ty::Int | Ty::Float | Ty::Str) {
            self.app_gap(
                line,
                "write of a value of another type than its column",
                format!("`{}::{}`: {ty:?} into {:?}", m.name, f.name, f.ty),
            );
            return None;
        }
        if from_opt && !f.nullable {
            self.app_gap(
                line,
                "write of a value that may be null into a NOT NULL column",
                format!("`{}`", f.name),
            );
            return None;
        }
        let op = match (&f.ty, from_opt) {
            (FieldType::Decimal, true) => "opt_decimal_sent",
            (FieldType::Decimal, false) => "decimal_sent",
            (_, true) => "opt_float_sent",
            (_, false) => "float_sent",
        };
        let given = v.input_raw(false).unwrap_or_else(|| self.to_json(v, &ty));
        let value = E::App(Box::new(AppE::Php {
            op,
            args: vec![
                given,
                E::Int(i64::from(kind)),
                E::Bool(exact),
            ],
        }));
        if !f.mysql_float {
            return Some((value, from_opt));
        }
        let held = E::App(Box::new(AppE::Php {
            op: if from_opt {
                "opt_sqlite_tiny"
            } else {
                "sqlite_tiny"
            },
            args: vec![value],
        }));
        Some((held, from_opt))
    }

    /// How a filled value is compared with the attribute it replaces; `None` for a value written
    /// in another type than its column's.
    pub(super) fn fill_compare(
        &self,
        m: &ir::Model,
        field: &ir::Field,
        v: &E,
    ) -> Result<Option<Cmp>, String> {
        let op = conversion(v).map(|(op, _)| op);
        if op == Some("none") && field.nullable && field.number.is_some() {
            return Ok(Some(Cmp::Eq));
        }
        let sqlite = self
            .app()
            .is_some_and(|app| app.driver == Some(ir::Driver::Sqlite));
        // Text for a day is never written to SQLite, which would keep it as it is.
        if let Some((_, day)) = sent_value(v).filter(|(_, day)| !(*day && sqlite)) {
            let cast = self.field_cast(m, super::app::column_of(field))?;
            if day || cast.is_none() {
                // A column whose storage is checked first isn't read here.
                return if field.sqlite_tiny {
                    Err(format!("`{}::{}`", m.name, field.name))
                } else {
                    Ok(Some(Cmp::Sent))
                };
            }
        }
        let cmp = self.compare_of(m, field)?;
        Ok(Self::compared_write(v, cmp).then_some(cmp))
    }

    /// Whether the value given to an attribute has PHP's float in the generated model too:
    /// `save()` compares its text with the column's.
    pub(super) fn float_as_given(v: &E) -> bool {
        match conversion(v) {
            Some(("float_sent" | "opt_float_sent", args)) => {
                matches!(args.first(), Some(E::ToJson(x)) if !sent(x))
                    || matches!(args.first(), Some(E::App(a)) if matches!(&**a, AppE::Php { op: "opt_json", args } if !args.iter().any(sent)))
            }
            _ => true,
        }
    }
}
