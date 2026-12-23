//! What a write of a model depends on beyond the values it is given (`model_writes.rs`): a write
//! PHP stamps, touches from or fills in a way that isn't known answers 501, and a key mass
//! assignment drops is left out of the generated write.

use super::{T, Ty};
use crate::ir;
use crate::model_writes::Fill;
use crate::php::{ArrayItem, Expr};
use crate::report::GapClass;

/// A write, by what Eloquent does around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Write {
    /// A model's `save()` that may insert: both timestamps, the parents it touches.
    Insert,
    /// A model's `save()` of a row that exists: `updated_at`, the parents it touches.
    Save,
    /// `increment()` or a query's `update()`: `updated_at`; no parent is touched.
    Query,
}

impl T<'_, '_> {
    /// Whether a write of `m` isn't translated for what PHP adds to it (then the gap is made): a
    /// timestamp it stamps that isn't known, that the model leaves out or that the table hasn't
    /// got, or a parent it touches.
    pub(super) fn write_rules_gap(&mut self, line: u32, m: &ir::Model, write: Write) -> bool {
        let insert = write == Write::Insert;
        let found = if let Some(why) = m.writes.stamps_unknown(insert) {
            Some((
                "write of a model whose timestamps aren't known",
                format!("`{}`: {why}", m.class),
            ))
        } else if let Some((column, why)) = m.stamp_left_out(insert) {
            Some((
                "write of a model whose timestamp column it leaves out",
                format!(
                    "`{}.{column}` is left out ({why}); PHP stamps it on this write",
                    m.table
                ),
            ))
        } else if let Some(column) = m.stamp_missing(insert) {
            Some((
                "write of a model whose table hasn't got its timestamp column",
                format!(
                    "`{}` has no column `{column}`, which PHP stamps on this write: its query fails",
                    m.table
                ),
            ))
        } else if write != Write::Query
            && let Some(why) = m.writes.touches()
        {
            Some((
                "write of a model that touches its parents ($touches)",
                format!("`{}`: {why}", m.class),
            ))
        } else {
            None
        };
        let Some((construct, evidence)) = found else {
            return false;
        };
        self.gap(line, GapClass::NotYet, construct, evidence);
        true
    }

    /// Whether `fill()` keeps `key` on a model `m` (`$fillable`, `$guarded`); `value`: the
    /// expression a dropped key leaves out, which PHP still computes. `None`: the gap is made.
    pub(super) fn fill_key(
        &mut self,
        line: u32,
        m: &ir::Model,
        call: &str,
        key: &str,
        value: Option<&Expr>,
    ) -> Option<bool> {
        let (construct, why) = match m.writes.fill(key) {
            Fill::Kept => return Some(true),
            Fill::Dropped if value.is_none_or(|v| self.computes_nothing(v)) => {
                return Some(false);
            }
            Fill::Dropped => (
                "with a key that isn't fillable, whose value has to be computed",
                "PHP computes the value and leaves the key out".to_owned(),
            ),
            Fill::Unknown(why) => ("with a key whose mass assignment isn't known", why),
        };
        self.gap(
            line,
            GapClass::NotYet,
            &format!("{call} {construct}"),
            format!("`{}::{key}`: {why}", m.name),
        );
        None
    }

    /// The items of a literal array `fill()` keeps on a model `m`. An item without a literal key
    /// stays: the write it is for has its own gap for it.
    pub(super) fn fill_items(
        &mut self,
        line: u32,
        m: &ir::Model,
        call: &str,
        items: &[ArrayItem],
    ) -> Option<Vec<ArrayItem>> {
        let mut kept = Vec::new();
        for item in items {
            let keep = match &item.key {
                Some(Expr::Str(k)) if !item.spread => {
                    self.fill_key(line, m, call, k, Some(&item.value))?
                }
                _ => true,
            };
            if keep {
                kept.push(item.clone());
            }
        }
        Some(kept)
    }

    /// An expression whose value can be left uncomputed: a literal, a variable the code has set,
    /// `now()`, or an array of those.
    pub(super) fn computes_nothing(&self, e: &Expr) -> bool {
        match e {
            Expr::Str(_)
            | Expr::Int(_)
            | Expr::Float(_)
            | Expr::Bool(_)
            | Expr::Null
            | Expr::ClassName(_) => true,
            Expr::Var(v) => self.vars.contains_key(v),
            // A key of a validated array.
            Expr::Index(a, Some(k)) => {
                matches!((&**a, &**k), (Expr::Var(v), Expr::Str(_)) if matches!(self.vars.get(v), Some(Ty::Input(_))))
            }
            Expr::Call(f, args) if super::mass::INTERNAL.contains(&f.as_str()) => {
                args.iter().all(|a| self.computes_nothing(&a.value))
            }
            Expr::Call(f, args) => f == "now" && args.is_empty(),
            Expr::Array(items) => items.iter().all(|i| {
                !i.spread
                    && i.key.as_ref().is_none_or(|k| self.computes_nothing(k))
                    && self.computes_nothing(&i.value)
            }),
            _ => false,
        }
    }
}
