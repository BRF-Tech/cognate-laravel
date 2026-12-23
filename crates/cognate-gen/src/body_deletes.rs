//! Deleting a model: `$model->delete()`, `Model::findOrFail($id)->delete()`, `Model::destroy($id)`.
//!
//! Eloquent's `Model::delete()` (Laravel 13) runs the `deleting` listeners, touches the parents of
//! `$touches`, deletes the row by its key and runs the `deleted` ones; no row to delete is no error.
//! Without `SoftDeletes`, `forceDelete()` is the same method, and `destroy()` reads the row and
//! deletes it so. The generated code deletes by the key as well.

use super::tx::WriteKind;
use super::{S, T, Ty};
use crate::php::{Arg, AssignOp, Expr, Stmt};
use crate::report::GapClass;

fn arg(value: Expr) -> Arg {
    Arg {
        name: None,
        value,
        spread: false,
    }
}

fn call(object: Expr, method: &str, args: Vec<Arg>) -> Expr {
    Expr::MethodCall {
        object: Box::new(object),
        method: method.to_owned(),
        args,
        nullsafe: false,
    }
}

/// `Model::query()->whereKey($key)->delete()`.
fn by_key(class: &str, key: Expr) -> Expr {
    let query = Expr::StaticCall {
        class: class.to_owned(),
        method: "query".to_owned(),
        args: Vec::new(),
    };
    call(
        call(query, "whereKey", vec![arg(key)]),
        "delete",
        Vec::new(),
    )
}

/// The calls that give a model or fail, whose value a body may delete at once.
const GIVES_ONE: [&str; 3] = ["findOrFail", "firstOrFail", "user"];

impl T<'_, '_> {
    /// A statement that deletes one model.
    pub(super) fn delete_stmt(&mut self, s: &Stmt) -> Option<Option<Vec<S>>> {
        let Stmt::Expr(line, e) = s else {
            return None;
        };
        let line = *line;
        match e {
            Expr::StaticCall {
                class,
                method,
                args,
            } if method == "destroy" => {
                self.ctx.structs.get(class)?;
                let [
                    Arg {
                        name: None,
                        value,
                        spread: false,
                    },
                ] = args.as_slice()
                else {
                    return None;
                };
                let (_, ty) = self.expr(line, value)?;
                if !matches!(ty, Ty::Int | Ty::Str) {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "destroy() of anything but one key",
                        format!("{ty:?}"),
                    );
                    return Some(None);
                }
                Some(self.delete_by_key(line, class, value.clone(), None))
            }
            Expr::MethodCall {
                object,
                method,
                args,
                nullsafe: false,
            } if args.is_empty()
                && matches!(method.as_str(), "delete" | "forceDelete" | "restore") =>
            {
                let mut out = Vec::new();
                let var = match &**object {
                    Expr::Var(v) if matches!(self.vars.get(v), Some(Ty::Model(_))) => v.clone(),
                    Expr::MethodCall { method, .. } | Expr::StaticCall { method, .. }
                        if GIVES_ONE.contains(&method.as_str()) =>
                    {
                        let var = format!("cognateDeleted{line}");
                        let bind = Stmt::Expr(
                            line,
                            Expr::Assign {
                                op: AssignOp::Assign,
                                target: Box::new(Expr::Var(var.clone())),
                                value: object.clone(),
                            },
                        );
                        match self.stmt(&bind) {
                            Some(s) => out.extend(s),
                            None => return Some(None),
                        }
                        var
                    }
                    _ => return None,
                };
                let Some(Ty::Model(model)) = self.vars.get(&var).cloned() else {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "delete() of a value that may not be a model",
                        String::new(),
                    );
                    return Some(None);
                };
                if self.drafts.contains_key(&var) {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "delete() of a model that may not be saved",
                        format!("`${var}`"),
                    );
                    return Some(None);
                }
                let m = self.ctx.app?.models.get(&model)?;
                let key = m.fields.iter().find(|f| f.name == "id" || f.key)?;
                let key = Expr::Prop {
                    object: Box::new(Expr::Var(var.clone())),
                    name: key.column.clone().unwrap_or_else(|| key.name.clone()),
                    nullsafe: false,
                };
                let m = m.clone();
                let done = match (method.as_str(), m.soft) {
                    ("restore", false) => return None,
                    ("restore", true) => self.soft_restore(line, &m, &var),
                    ("delete", true) => self.soft_delete(line, &m, &var, key),
                    _ => self.delete_by_key(line, &m.class, key, Some(&var)),
                };
                Some(done.map(|s| {
                    out.extend(s);
                    out
                }))
            }
            _ => None,
        }
    }

    fn delete_by_key(
        &mut self,
        line: u32,
        class: &str,
        key: Expr,
        var: Option<&str>,
    ) -> Option<Vec<S>> {
        let model = self.ctx.structs.get(class)?.clone();
        let m = self.ctx.app?.models.get(&model)?.clone();
        if let Some(why) = m.writes.touches() {
            self.gap(
                line,
                GapClass::NotYet,
                "write of a model that touches its parents ($touches)",
                format!("`{}`: {why}", m.class),
            );
            return None;
        }
        if m.soft && var.is_none() {
            self.gap(
                line,
                GapClass::NotYet,
                "destroy() of a model PHP soft-deletes",
                format!("`{}`", m.name),
            );
            return None;
        }
        let (kind, query) = if m.soft {
            let row = super::soft::own_row(class, key);
            (WriteKind::ForceDelete, call(row, "forceDelete", Vec::new()))
        } else {
            (WriteKind::Delete, by_key(class, key))
        };
        let calls = self.write_observers(line, &m.class, kind)?;
        let mut out = self.stmt(&Stmt::Expr(line, query))?;
        if calls.is_empty() {
            return Some(out);
        }
        let Some(var) = var else {
            self.gap(
                line,
                GapClass::NotYet,
                "write to a model with observers or model events",
                format!("`{}::destroy()` with a `deleted` observer", m.name),
            );
            return None;
        };
        out.extend(self.observer_effects(line, var, &calls)?);
        Some(out)
    }
}
