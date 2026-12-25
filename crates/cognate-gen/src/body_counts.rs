//! `withCount('posts')`: the number of a model's related rows, which PHP's model holds as
//! `posts_count` after its columns.
//!
//! Both targets count with their framework's own `with_count`, and leave out the related rows PHP
//! soft-deleted. The JSON of a model shows its counts before its relations in PHP and beside each
//! relation in Laravel Rust: a query whose order would differ is a gap.

use super::T;
use super::app::AppQuery;
use crate::ir::{self, RelationKind};
use crate::php::{Arg, Expr};
use crate::report::GapClass;

/// The relations `withCount()` names; `None`: one has a condition or another name (`posts as n`).
pub(crate) fn counted_names(args: &[Arg]) -> Option<Vec<String>> {
    fn plain(e: &Expr) -> Option<String> {
        e.as_str()
            .filter(|n| n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
            .map(str::to_owned)
    }
    let mut out = Vec::new();
    for a in args {
        if a.name.is_some() || a.spread {
            return None;
        }
        match &a.value {
            Expr::Array(items) => {
                for i in items {
                    if i.key.is_some() || i.spread {
                        return None;
                    }
                    out.push(plain(&i.value)?);
                }
            }
            e => out.push(plain(e)?),
        }
    }
    Some(out)
}

impl T<'_, '_> {
    /// `withCount('posts')` on a query of `m`: each relation's field, and its model where PHP
    /// soft-deletes it.
    pub(super) fn counted(
        &mut self,
        line: u32,
        m: &ir::Model,
        args: &[Arg],
    ) -> Option<Vec<(String, Option<String>)>> {
        let Some(relations) = counted_names(args) else {
            self.count_gap(line, "a condition or an alias".to_owned());
            return None;
        };
        if self.source_prop(&m.class, "visible").is_some() {
            self.count_gap(line, format!("`{}` has `$visible`", m.name));
            return None;
        }
        let mut out = Vec::new();
        for name in relations {
            let key = format!("{name}_count");
            let relation = m.relations.iter().find(|r| {
                r.php_name == name
                    && r.field == name
                    && crate::names::snake(&name) == name
                    && matches!(r.kind, RelationKind::HasMany | RelationKind::BelongsToMany)
            });
            let Some(relation) = relation else {
                self.count_gap(line, format!("`{}::{name}()`", m.name));
                return None;
            };
            if m.fields.iter().any(|f| f.name == key) {
                self.count_gap(line, format!("`{}` has a column `{key}`", m.name));
                return None;
            }
            let related = self.ctx.app?.model(&relation.target)?;
            // Laravel counts with SQL equality. Both targets group by the exact
            // key in memory, which need not agree with a MySQL text collation.
            if self.ctx.app?.driver == Some(ir::Driver::MySql)
                && !crate::mysql::integer_count_keys(m, related, relation)
            {
                self.count_gap(
                    line,
                    format!("MySQL relation `{name}` without integer keys"),
                );
                return None;
            }
            out.push((name, related.soft.then(|| related.name.clone())));
        }
        Some(out)
    }

    /// Whether the targets show a query's counts and loaded relations in PHP's order: the counts
    /// as they were asked for, then the relations.
    pub(super) fn counts_in_order(&mut self, line: u32, m: &ir::Model, q: &AppQuery) -> bool {
        if q.counts.is_empty() {
            return true;
        }
        let at = |name: &str| {
            m.relations
                .iter()
                .position(|r| r.field == name || r.php_name == name)
        };
        let counts: Vec<_> = q.counts.iter().map(|(name, _)| at(name)).collect();
        let last = counts.last().copied().flatten();
        let ok = counts.windows(2).all(|w| w[0] < w[1])
            && q.with
                .iter()
                .all(|w| at(w.split('.').next().unwrap_or(w)) > last);
        if !ok {
            self.gap(
                line,
                GapClass::NotYet,
                "withCount() whose JSON has another order than PHP's",
                format!("`{}`", m.name),
            );
        }
        ok
    }

    fn count_gap(&mut self, line: u32, evidence: String) {
        self.gap(
            line,
            GapClass::NotYet,
            "withCount() of another shape",
            evidence,
        );
    }
}
