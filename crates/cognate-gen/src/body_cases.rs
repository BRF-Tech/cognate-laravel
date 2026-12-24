//! A query's condition on a column with an enum cast, and a write of one.

use super::app::{AppE, ColTy, column_of};
use super::{E, T, Ty};
use crate::ir::{self, FieldType};
use crate::php::{ClassKind, Expr};

impl T<'_, '_> {
    /// The case of the enum column `f` a filter's value is, as (enum, case, the value PHP
    /// binds): `Status::Open`, `Status::Open->value` or the text of a case. PHP binds an enum's
    /// backing value and doesn't look at the column's cast.
    pub(super) fn enum_case(
        &self,
        m: &ir::Model,
        f: &ir::Field,
        value: &Expr,
    ) -> Option<[String; 3]> {
        let FieldType::Enum(name) = &f.ty else {
            return None;
        };
        let facts = self.app()?.facts;
        let cases = |class: &str| -> Option<Vec<(String, String)>> {
            let class = class.trim_start_matches('\\');
            let (_, file) = facts.class(class)?;
            let class = file.class(class)?;
            (class.kind == ClassKind::Enum).then(|| {
                class
                    .cases
                    .iter()
                    .filter_map(|(n, v)| Some((n.clone(), v.as_ref()?.as_str()?.to_owned())))
                    .collect()
            })
        };
        let of_case = |class: &str, case: &str| {
            let found = cases(class)?.into_iter().find(|(n, _)| n == case)?;
            Some(found.1)
        };
        let text = match value {
            Expr::Str(s) => s.clone(),
            Expr::ClassConst(class, case) => of_case(class, case)?,
            Expr::Prop {
                object,
                name,
                nullsafe: false,
            } if name == "value" => match &**object {
                Expr::ClassConst(class, case) => of_case(class, case)?,
                _ => return None,
            },
            _ => return None,
        };
        let column = super::app::column_of(f);
        let php = facts.models.iter().find(|p| p.class == m.class)?;
        let cast = php.attributes.iter().find(|a| a.name == column)?;
        let (case, _) = cases(cast.cast.as_deref()?)?
            .into_iter()
            .find(|(_, v)| *v == text)?;
        Some([name.clone(), crate::names::type_name(&case), text])
    }

    /// A value written to the enum column `f`: a case, or text. PHP's cast takes text through
    /// `from()` (Laravel 13 `HasAttributes::setEnumCastableAttribute()`); text that is no case's
    /// value answers 501 at run time (`crate::php::enum_from_text`).
    pub(super) fn enum_write(
        &mut self,
        line: u32,
        m: &ir::Model,
        f: &ir::Field,
        value: &Expr,
    ) -> Option<E> {
        let FieldType::Enum(name) = &f.ty else {
            return None;
        };
        let (value, from_opt) = if let Some(parts) = self.enum_case(m, f, value) {
            let args = parts.into_iter().map(E::Str).collect();
            (php("enum_case", args), false)
        } else {
            let (v, ty) = self.expr(line, value)?;
            let v = v.for_column();
            let of = E::Str(name.clone());
            match &ty {
                Ty::Str => (php("enum_from_text", vec![v, of]), false),
                Ty::Opt(inner) if **inner == Ty::Str && f.nullable => {
                    (php("opt_enum_from_text", vec![v, of]), true)
                }
                Ty::Null if f.nullable => (php("none", Vec::new()), true),
                other => {
                    self.app_gap(
                        line,
                        "write of a value of another type than its column",
                        format!("`{}::{}`: {other:?} into {name}", m.name, column_of(f)),
                    );
                    return None;
                }
            }
        };
        Some(E::App(Box::new(AppE::Column {
            value: Box::new(value),
            col: ColTy {
                ty: f.ty.clone(),
                nullable: f.nullable,
                from_opt,
                encrypted: false,
            },
        })))
    }
}

fn php(op: &'static str, args: Vec<E>) -> E {
    E::App(Box::new(AppE::Php { op, args }))
}
