//! `$model->getChanges()` after an update (generators v0.12): the attributes an update changed,
//! for an `updated` observer that reads them.
//!
//! Laravel 13 (13.15.0 `Eloquent/Model.php`, `Concerns/HasAttributes.php`, `HasTimestamps.php`):
//!
//! - `save()` (Model.php:1355-1397) updates a model that exists only when `isDirty()`;
//!   `performUpdate()` (Model.php:1469-1500) fires `updating`, then `updateTimestamps()`
//!   (HasTimestamps.php:87-104) sets `updated_at` to a fresh timestamp unless the code set it, and
//!   when `getDirtyForUpdate()` isn't empty runs the update, `syncChanges()` and `updated`.
//! - `syncChanges()` (HasAttributes.php:2208-2214) keeps `getDirty()` as the changes, which
//!   `getChanges()` (HasAttributes.php:2329) gives back. `getDirty()` (HasAttributes.php:2301-2312)
//!   walks the model's attributes in their order and keeps each one `originalIsEquivalent()`
//!   (HasAttributes.php:2350-2392) calls changed, with its raw value: what `setAttribute()` stored
//!   (a cast's text for `array`/`json`, the hash for `hashed`, `fromDateTime()`'s text for a date).
//! - `updated_at` is there only when its text differs from the row's (`fromDateTime()` of both,
//!   seconds, the app's zone): two writes in the same second leave it out.
//! - A model a query read (`first()`, `find()`, route binding) holds its attributes in the table's
//!   column order (`select *`); a model the code created holds them in the create's order, so
//!   only a read model's changes are given here.
//!
//! The generated write keeps one flag per value it compares (`cognate_d<i>`, the change check
//! `originalIsEquivalent` runs) and one for `updated_at` (`cognate_du`), runs the update when a
//! flag is set as before, then binds `cognate_changes` (a JSON object, the attributes in column
//! order, each one there when its flag is set) right before the `updated` observers. A `saved`
//! observer that reads `getChanges()` (this write's changes, or an earlier write's when nothing
//! changed) stays a gap.

use std::collections::{BTreeMap, BTreeSet};

use super::app::{AppE, RAW_CHANGES};
use super::{E, T, Ty};
use crate::ir;

/// The flag of `updated_at`: the update changed its text.
pub const TOUCHED: &str = "cognate_du";

/// The flag of the `i`-th value a write compares: it differs from the row's.
pub fn dirty_flag(i: usize) -> String {
    format!("cognate_d{i}")
}

/// How PHP holds each field the code set (`(field, kind)`, in the order set), or why one can't be
/// given.
pub type Kinds = Result<Vec<(String, &'static str)>, String>;

/// What the body translator keeps for the changes of later writes.
#[derive(Debug, Default)]
pub struct State {
    /// Variables holding a model a query read: its attributes are in the table's column order.
    pub read_rows: BTreeSet<String>,
    /// For a model with attributes set and not saved yet (`$m->x = ..`): how PHP holds each field
    /// the code set.
    pub kinds: BTreeMap<String, Kinds>,
}

/// Whether a translated value is a model a query read with all its columns: `find()`,
/// `findOrFail()`, route binding, `first()`, `firstOrFail()`.
pub fn read_row(v: &E) -> bool {
    match v {
        E::Find { .. } | E::FindOrFail { .. } | E::Bind { .. } => true,
        E::Query { terminal, .. } => matches!(
            terminal,
            super::QueryEnd::First | super::QueryEnd::FirstOrFail
        ),
        E::App(a) => match &**a {
            AppE::Query(q) => matches!(
                q.end,
                super::QEnd::First | super::QEnd::FirstOrFail | super::QEnd::Find(..)
            ),
            _ => false,
        },
        _ => false,
    }
}

impl T<'_, '_> {
    /// Makes `cognate_changes` readable by the observer calls translated next when `bound` (the
    /// write binds it before them), and unreadable otherwise (an outer binding, the changes of
    /// the write whose observer this body is, isn't this write's). Returns what was there, for
    /// `restore_changes`.
    pub(super) fn bind_changes(&mut self, bound: bool) -> Option<Ty> {
        let outer = self.vars.remove(RAW_CHANGES);
        if bound {
            self.vars.insert(RAW_CHANGES.to_owned(), Ty::Json);
        }
        outer
    }

    /// Undoes `bind_changes`.
    pub(super) fn restore_changes(&mut self, outer: Option<Ty>) {
        self.vars.remove(RAW_CHANGES);
        if let Some(t) = outer {
            self.vars.insert(RAW_CHANGES.to_owned(), t);
        }
    }

    /// `getChanges()` after an update of the model in `var`: `sets` are the fields the write
    /// compares, in the order of their flags, with how PHP holds each (`raw_kind`); `touch`, the
    /// write sets `updated_at`. The attributes come in the model's column order.
    pub(super) fn changes_map(
        &self,
        m: &ir::Model,
        var: &str,
        sets: &[(String, &'static str)],
        touch: bool,
    ) -> Result<E, String> {
        let mut attrs = Vec::new();
        let mut when = Vec::new();
        for f in &m.fields {
            let column = f.column.clone().unwrap_or_else(|| f.name.clone());
            if let Some(i) = sets.iter().position(|(x, _)| *x == f.name) {
                attrs.push((column.clone(), f.name.clone(), sets[i].1));
                when.push((column, dirty_flag(i)));
            } else if touch && f.name == "updated_at" {
                // PHP holds a stamp without a date cast as the text it wrote.
                if f.uncast_time.is_some() {
                    return Err(format!("`{column}`, a time column without a date cast"));
                }
                let kind = if f.nullable { "opt_time" } else { "time" };
                attrs.push((column.clone(), f.name.clone(), kind));
                when.push((column, TOUCHED.to_owned()));
            }
        }
        Ok(E::App(Box::new(AppE::RawAttributes {
            var: var.to_owned(),
            attrs,
            when,
        })))
    }

    /// The changes of a write to a model variable that isn't a `firstOrNew()` or find-or-create
    /// model: `Err` when PHP's attribute order isn't known (the model wasn't read by a query here).
    pub(super) fn read_row_changes(
        &self,
        m: &ir::Model,
        var: &str,
        sets: &[(String, &'static str)],
        touch: bool,
    ) -> Result<E, String> {
        if !self.changes.read_rows.contains(var) {
            return Err(format!(
                "`${var}` isn't a model a query in this body read, so the order of its attributes (the create's or the table's) isn't known"
            ));
        }
        self.changes_map(m, var, sets, touch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_are_named_by_position() {
        assert_eq!(dirty_flag(0), "cognate_d0");
        assert_eq!(dirty_flag(12), "cognate_d12");
        assert_eq!(TOUCHED, "cognate_du");
    }
}
