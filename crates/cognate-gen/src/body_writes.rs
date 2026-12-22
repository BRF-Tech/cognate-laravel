//! What a write of a model depends on beyond the values it is given (`model_writes.rs`): a write
//! PHP stamps or touches from in a way that isn't known answers 501.

use super::T;
use crate::ir;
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
}
