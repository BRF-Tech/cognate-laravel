//! Models PHP soft-deletes (Laravel 13 `Eloquent\SoftDeletes`, `SoftDeletingScope`).
//!
//! Neither target's framework has a query scope for them, so the generated queries carry the
//! condition themselves (`AppQuery::filters`, `E::Bind::soft`, `AppE::Related::soft`,
//! `AppQuery::soft_with`). A read that hasn't got it would show a deleted row, so each
//! translated statement is walked: one that reads such a model without it is a gap.

use super::walk::{Visit, each_call_in_stmts};
use super::app::AppS;
use super::tx::WriteKind;
use super::{S, T, Ty};
use crate::ir;
use crate::php::{Arg, ArrayItem, AssignOp, BinOp, Expr, Stmt};
use crate::report::GapClass;

/// The column, and its field.
pub(super) const DELETED_AT: &str = "deleted_at";

/// `['deleted_at' => $value]`.
pub(super) fn deleted(value: Expr) -> Expr {
    Expr::Array(vec![ArrayItem {
        key: Some(Expr::Str(DELETED_AT.to_owned())),
        value,
        spread: false,
    }])
}

fn call(object: Expr, method: &str, args: Vec<Expr>) -> Expr {
    Expr::MethodCall {
        object: Box::new(object),
        method: method.to_owned(),
        args: args
            .into_iter()
            .map(|value| Arg {
                name: None,
                value,
                spread: false,
            })
            .collect(),
        nullsafe: false,
    }
}

fn prop(var: &str, name: &str) -> Expr {
    Expr::Prop {
        object: Box::new(Expr::Var(var.to_owned())),
        name: name.to_owned(),
        nullsafe: false,
    }
}

fn set(line: u32, target: Expr, value: Expr) -> Stmt {
    Stmt::Expr(
        line,
        Expr::Assign {
            op: AssignOp::Assign,
            target: Box::new(target),
            value: Box::new(value),
        },
    )
}

/// `Model::withTrashed()->whereKey($key)`: a model's own write has no scope.
pub(super) fn own_row(class: &str, key: Expr) -> Expr {
    let all = Expr::StaticCall {
        class: class.to_owned(),
        method: "withTrashed".to_owned(),
        args: Vec::new(),
    };
    call(all, "whereKey", vec![key])
}

/// `Model::query()->get()`: the rows `Model::all()` gives.
pub(super) fn every_row(class: &str) -> Expr {
    let query = Expr::StaticCall {
        class: class.to_owned(),
        method: "query".to_owned(),
        args: Vec::new(),
    };
    call(query, "get", Vec::new())
}

impl T<'_, '_> {
    /// `$var->delete()` of a model PHP soft-deletes (`runSoftDelete()`): `deleted_at` and
    /// `updated_at` set in the row and on the model, then the `trashed` and `deleted` observers.
    pub(super) fn soft_delete(
        &mut self,
        line: u32,
        m: &ir::Model,
        var: &str,
        key: Expr,
    ) -> Option<Vec<S>> {
        if self.pending.contains_key(var) {
            self.gap(
                line,
                GapClass::NotYet,
                "delete() of a model with attributes that aren't saved",
                format!("`${var}`"),
            );
            return None;
        }
        let calls = self.write_observers(line, &m.class, WriteKind::SoftDelete)?;
        let time = format!("cognateDeletedAt{line}");
        let now = Expr::Call("now".to_owned(), Vec::new());
        let mut out = self.stmt(&set(line, Expr::Var(time.clone()), now))?;
        let update = call(
            own_row(&m.class, key),
            "update",
            vec![deleted(Expr::Var(time.clone()))],
        );
        out.extend(self.stmt(&Stmt::Expr(line, update))?);
        for column in [DELETED_AT, "updated_at"] {
            if column == DELETED_AT || m.stamps(column) {
                let (field, value) =
                    self.column_value(line, m, column, &Expr::Var(time.clone()))?;
                out.push(S::App(Box::new(AppS::SetField {
                    var: var.to_owned(),
                    field,
                    op: "=",
                    value,
                })));
            }
        }
        out.extend(self.observer_effects(line, var, &calls)?);
        Some(out)
    }

    /// `$var->trashed()` as the test it is: `$var->deleted_at !== null`.
    pub(super) fn trashed_test(&self, e: &Expr) -> Option<Expr> {
        let Expr::MethodCall {
            object,
            nullsafe: false,
            ..
        } = e
        else {
            return None;
        };
        let Expr::Var(var) = &**object else {
            return None;
        };
        let Some(Ty::Model(model)) = self.vars.get(var) else {
            return None;
        };
        self.ctx.app?.model(model)?.soft.then(|| {
            Expr::Binary(
                BinOp::NotIdentical,
                Box::new(prop(var, DELETED_AT)),
                Box::new(Expr::Null),
            )
        })
    }

    /// `$var->restore()`: `deleted_at` null and `save()`, between the `restoring` and `restored`
    /// observers.
    pub(super) fn soft_restore(
        &mut self,
        line: u32,
        m: &ir::Model,
        var: &str,
    ) -> Option<Vec<S>> {
        let calls = self.write_observers(line, &m.class, WriteKind::Restore)?;
        let mut out = self.stmt(&set(line, prop(var, DELETED_AT), Expr::Null))?;
        let save = call(Expr::Var(var.to_owned()), "save", Vec::new());
        out.extend(self.stmt(&Stmt::Expr(line, save))?);
        out.extend(self.observer_effects(line, var, &calls)?);
        Some(out)
    }

    /// The related model of each segment of `path` (`a.b`), with the path of the relations'
    /// fields to it. `None`: a segment isn't a relation of the model before it.
    fn path_targets(&self, model: &str, path: &str) -> Option<Vec<(String, String, ir::Relation)>> {
        let app = self.ctx.app?;
        let mut cur = model.to_owned();
        let mut fields: Vec<String> = Vec::new();
        let mut out = Vec::new();
        for seg in path.split('.') {
            let rel = app
                .model(&cur)?
                .relations
                .iter()
                .find(|r| r.php_name == seg || r.field == seg)?;
            fields.push(rel.field.clone());
            cur = rel.target.clone();
            out.push((fields.join("."), cur.clone(), rel.clone()));
        }
        Some(out)
    }

    /// The eager loads of a query the targets add the condition to. `None`: one can't take it.
    pub(super) fn soft_loads(
        &self,
        model: &str,
        with: &[String],
    ) -> Option<Vec<(String, String)>> {
        let app = self.ctx.app?;
        let mut out: Vec<(String, String)> = Vec::new();
        for path in with {
            for (at, target, rel) in self.path_targets(model, path)? {
                if !app.model(&target)?.soft {
                    continue;
                }
                // A related row that is deleted is null in PHP: the field has to be optional.
                match rel.kind {
                    ir::RelationKind::HasMany => {}
                    ir::RelationKind::HasOne | ir::RelationKind::BelongsTo if rel.optional => {}
                    _ => return None,
                }
                if !out.iter().any(|(p, _)| *p == at) {
                    out.push((at, target));
                }
            }
        }
        Some(out)
    }

    /// Whether a translated statement reads a model PHP soft-deletes without its condition: a
    /// gap then.
    pub(super) fn reads_deleted(&mut self, line: u32, stmts: &[S]) -> bool {
        let Some(app) = self.ctx.app else {
            return false;
        };
        if !app.models.values().any(|m| m.soft) {
            return false;
        }
        let soft = |name: &str| app.model(name).is_some_and(|m| m.soft);
        let mut found = std::collections::BTreeSet::new();
        each_call_in_stmts(stmts, &mut |v| match v {
            Visit::Reads(model) if soft(model) => {
                found.insert(format!("`{model}`"));
            }
            Visit::Loads { model, path } => match self.path_targets(model, path) {
                Some(targets) => {
                    for (_, target, _) in targets {
                        if soft(&target) {
                            found.insert(format!("`{target}` (`{model}`'s `{path}`)"));
                        }
                    }
                }
                None => {
                    found.insert(format!("`{model}`'s `{path}`"));
                }
            },
            _ => {}
        });
        if found.is_empty() {
            return false;
        }
        self.gap(
            line,
            GapClass::NotYet,
            "read of a model PHP soft-deletes that may show deleted rows",
            found.into_iter().collect::<Vec<_>>().join(", "),
        );
        true
    }
}
