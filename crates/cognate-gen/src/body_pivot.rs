//! Many-to-many relations: `attach()`, `detach()`, `sync()`, `syncWithoutDetaching()` and
//! `toggle()`, and the `pivot` PHP shows with each related model in JSON.
//!
//! Laravel 12 and 13 write the join table the same way (`Concerns/InteractsWithPivotTable.php`).
//! Both targets' frameworks sync in a transaction of their own and read the ids first; PHP opens
//! none, so the generated code runs PHP's statements in PHP's order (`JoinTable` in `src/php.rs`).

use super::app::AppE;
use super::{E, T, Ty};
use crate::ir::{Pivot, RelationKind};
use crate::names;
use crate::php::{Arg, Expr};
use crate::report::GapClass;

/// The methods, as [`AppE::Php`]'s operations.
const WRITES: &[(&str, &str)] = &[
    ("attach", "pivot_attach"),
    ("detach", "pivot_detach"),
    ("sync", "pivot_sync"),
    ("syncWithoutDetaching", "pivot_keep"),
    ("toggle", "pivot_toggle"),
];

/// `$owner->relation()->write($ids)`: its parts.
fn write_call(e: &Expr) -> Option<(&Expr, &str, &'static str, &[Arg])> {
    let Expr::MethodCall {
        object,
        method,
        args,
        nullsafe: false,
    } = e
    else {
        return None;
    };
    let (_, op) = WRITES.iter().find(|(name, _)| name == method)?;
    match &**object {
        Expr::MethodCall {
            object: owner,
            method: relation,
            args: none,
            nullsafe: false,
        } if none.is_empty() => Some((owner, relation, op, args)),
        _ => None,
    }
}

impl T<'_, '_> {
    /// Whether `e` writes the join table of a many-to-many relation of a model variable.
    pub(super) fn pivot_shape(&self, e: &Expr) -> bool {
        let Some((Expr::Var(var), relation, ..)) = write_call(e) else {
            return false;
        };
        let Some(Ty::Model(model)) = self.vars.get(var) else {
            return false;
        };
        self.ctx.app.and_then(|a| a.model(model)).is_some_and(|m| {
            m.relations
                .iter()
                .any(|r| r.php_name == relation && r.pivot.is_some())
        })
    }

    pub(super) fn pivot_write(&mut self, line: u32, e: &Expr) -> Option<Option<(E, Ty)>> {
        if !self.pivot_shape(e) {
            return None;
        }
        let (owner, relation, op, args) = write_call(e)?;
        Some(self.pivot_call(line, owner, relation, op, args))
    }

    fn pivot_call(
        &mut self,
        line: u32,
        owner: &Expr,
        relation: &str,
        op: &'static str,
        args: &[Arg],
    ) -> Option<(E, Ty)> {
        let Expr::Var(var) = owner else {
            return None;
        };
        let Some(Ty::Model(model)) = self.vars.get(var).cloned() else {
            return None;
        };
        let app = self.ctx.app?;
        let m = app.model(&model)?.clone();
        let r = m.relations.iter().find(|r| r.php_name == relation)?.clone();
        let p = r.pivot.clone()?;
        let related = app.model(&r.target).cloned();
        let at = format!("`{model}::{relation}()`");
        let gap = |t: &mut Self, construct: &str, evidence: String| {
            t.gap(line, GapClass::NotYet, construct, evidence);
        };
        if self.drafts.contains_key(var) {
            gap(
                self,
                "write of a many-to-many relation of a model that may not be saved",
                at,
            );
            return None;
        }
        if let Some(why) = p.unread {
            gap(
                self,
                "write of a many-to-many relation whose join table isn't known",
                format!("{at}: {why}"),
            );
            return None;
        }
        let Some(related) = related else {
            gap(
                self,
                "write of a many-to-many relation to a model that wasn't generated",
                at,
            );
            return None;
        };
        // `touchIfTouching()`: the model when the related one touches it, and the other way round.
        if let Some(why) = m.writes.touches().or_else(|| related.writes.touches()) {
            gap(
                self,
                "write of a model that touches its parents ($touches)",
                format!("{at}: {why}"),
            );
            return None;
        }
        if p.created.is_some() || p.updated.is_some() {
            // The names of the columns are the model's (`getCreatedAtColumn()`).
            if let Some(why) = m.writes.stamps_unknown(true) {
                gap(
                    self,
                    "write of a model whose timestamps aren't known",
                    format!("{at}: {why}"),
                );
                return None;
            }
        }
        let ids = match (op, args) {
            ("pivot_detach", []) => None,
            (
                _,
                [
                    Arg {
                        name: None,
                        value,
                        spread: false,
                    },
                ],
            ) => Some(value),
            _ => {
                gap(
                    self,
                    "write of a many-to-many relation with pivot attributes",
                    at,
                );
                return None;
            }
        };
        if let Some(Expr::Array(items)) = ids
            && items
                .iter()
                .any(|i| i.spread || i.key.is_some() || matches!(i.value, Expr::Array(_)))
        {
            gap(
                self,
                "write of a many-to-many relation with pivot attributes",
                at,
            );
            return None;
        }
        let ids = match ids {
            None => self.to_json(E::Null, &Ty::Null),
            Some(value) => {
                let (v, ty) = self.expr(line, value)?;
                // A field of the request as it was sent: a list too.
                let (v, ty) = match v.input_raw(false) {
                    Some(raw) => (raw, Ty::Json),
                    None => (v, ty),
                };
                match (&ty, value) {
                    (Ty::Int | Ty::Str | Ty::Json | Ty::Null, _) => self.to_json(v, &ty),
                    (Ty::Opt(inner), _) if matches!(**inner, Ty::Int | Ty::Str | Ty::Json) => {
                        self.to_json(v, &ty)
                    }
                    // `parseIds()`: the model's key.
                    (Ty::Model(of), Expr::Var(_)) if *of == related.name => {
                        let key = Expr::Prop {
                            object: Box::new(value.clone()),
                            name: p.related_key.clone(),
                            nullsafe: false,
                        };
                        let (v, ty) = self.expr(line, &key)?;
                        self.to_json(v, &ty)
                    }
                    _ => {
                        gap(
                            self,
                            "write of a many-to-many relation with ids of another shape",
                            format!("{at}: {ty:?}"),
                        );
                        return None;
                    }
                }
            }
        };
        let key = Expr::Prop {
            object: Box::new(owner.clone()),
            name: p.own_key.clone(),
            nullsafe: false,
        };
        let (key, Ty::Int) = self.expr(line, &key)? else {
            gap(
                self,
                "write of a many-to-many relation whose keys aren't whole numbers",
                at,
            );
            return None;
        };
        self.ctx.app?.pivot_writes.set(true);
        let text = |s: Option<String>| E::Str(s.unwrap_or_default());
        let args = vec![
            E::Str(p.table),
            E::Str(p.own),
            E::Str(p.related),
            text(p.created),
            text(p.updated),
            key,
            ids,
        ];
        let ty = match op {
            "pivot_detach" => Ty::Int,
            "pivot_attach" => Ty::Null,
            _ => Ty::Json,
        };
        Some((E::App(Box::new(AppE::Php { op, args })), ty))
    }

    /// The `pivot`s of `v`, a model or a list of them made JSON: `None` when it shows none, or one
    /// that isn't known, which stays a gap.
    pub(super) fn pivots_shown(&self, v: &E, ty: &Ty) -> Option<Vec<E>> {
        let (Ty::Model(name) | Ty::OptModel(name) | Ty::Models(name)) = ty else {
            return None;
        };
        let app = self.app()?;
        let mut paths: Vec<String> = self.eager_shown(v)?.into_iter().collect();
        paths.sort();
        // Each step of a path once: `tags` and `tags.posts` both show the tags.
        let mut steps: Vec<Vec<String>> = Vec::new();
        for path in &paths {
            let segments: Vec<String> = path.split('.').map(str::to_owned).collect();
            for n in 1..=segments.len() {
                if !steps.contains(&segments[..n].to_vec()) {
                    steps.push(segments[..n].to_vec());
                }
            }
        }
        let mut out = Vec::new();
        for path in steps {
            let mut m = app.model(name)?;
            let mut last = None;
            for (i, segment) in path.iter().enumerate() {
                let r = m.relations.iter().find(|r| r.php_name == *segment)?;
                let target = app.model(&r.target);
                if i + 1 == path.len() && r.kind == RelationKind::BelongsToMany {
                    last = Some((m, r, target?));
                }
                match target {
                    Some(target) => m = target,
                    // A morph relation: no path goes on from it here.
                    None if i + 1 == path.len() => {}
                    None => return None,
                }
            }
            let Some((m, r, target)) = last else { continue };
            let p = r.pivot.as_ref()?;
            if !plain(p)
                || !shows(m, &p.own_key)
                || !shows(target, &p.related_key)
                || app.hides_relation(&r.target, &p.accessor)
            {
                return None;
            }
            let keys: Vec<String> = path.iter().map(|s| names::snake(s)).collect();
            let relations: Vec<String> = target
                .relations
                .iter()
                .map(|r| names::snake(&r.php_name))
                .collect();
            for text in [
                keys.join(","),
                p.own_key.clone(),
                p.own.clone(),
                p.related_key.clone(),
                p.related.clone(),
                p.accessor.clone(),
                relations.join(","),
            ] {
                out.push(E::Str(text));
            }
        }
        (!out.is_empty()).then_some(out)
    }
}

/// Whether PHP's `pivot` holds the two keys and nothing else.
pub fn plain(p: &Pivot) -> bool {
    p.unread.is_none() && p.columns.is_empty()
}

/// Whether the model's JSON has the column.
fn shows(m: &crate::ir::Model, column: &str) -> bool {
    m.fields
        .iter()
        .any(|f| !f.hidden && f.column.as_ref().unwrap_or(&f.name) == column)
}
