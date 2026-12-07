//! Model events that run before the write (generators v0.12): the `saving` and `creating`
//! observers of a find-or-create's insert.
//!
//! Laravel 13 (13.15.0): `Model::save()` (Eloquent/Model.php:1355-1397) fires `saving`, then
//! `performInsert()` (Model.php:1553-1597) fires `creating`, before `updateTimestamps()` and the
//! insert. `HasEvents::fireModelEvent()` (Eloquent/Concerns/HasEvents.php:205-225) fires them with
//! the dispatcher's `until()` (Events/Dispatcher.php:267-270), whose `invokeListeners()`
//! (Dispatcher.php:320-345) stops at the first listener that returns anything but `null` and
//! returns it; a `false` stops the write. An observer method declared `void` returns `null`, so
//! each one runs, in registration order, event by event (every `saving`, then every `creating`),
//! and an exception goes up with nothing written.
//!
//! The generated find-or-create finds the row; when there is none it builds the new model in
//! memory (`cognate_draft`: the attributes `array_merge($attributes, $values)` and a relation's
//! foreign key give, the others at their defaults), calls the observers on it, then runs the
//! find-or-create as before (laravel-rust 0.1.5 `first_or_create`, src/model/write.rs:557-571:
//! it finds again and inserts, reading the row on a unique violation, as `createOrFirst()` does).
//! Translated: observer methods declared `void` (or with no return type) that only read
//! attributes the arrays give (`$model->email`): PHP's new model has nothing else yet (no
//! timestamps, no key). An observer that returns a value (it can stop the write), changes the
//! model, or reads it any other way (an attribute PHP's model doesn't have yet, `isDirty()`,
//! passing the model on) stays a gap, as do the before-write observers of the other writes.

use super::{E, T, Ty};
use crate::ir;
use crate::names;
use crate::php::{self, Expr, Stmt};
use crate::report::GapClass;

/// The variable the new model is built in, for the observers that run before its insert.
pub const DRAFT: &str = "cognate_draft";

/// Whether an observer method's body uses its model parameter only to read attributes of `given`
/// (PHP column names); `Err(why)` otherwise.
pub fn reads_only(body: &[Stmt], param: &str, given: &[String]) -> Result<(), String> {
    let mut uses = 0usize;
    let mut reads = 0usize;
    let mut other: Option<String> = None;
    let is_param = |e: &Expr| matches!(e, Expr::Var(v) if v == param);
    for s in body {
        php::visit_stmt(s, &mut |e| match e {
            Expr::Var(v) if v == param => uses += 1,
            Expr::Assign { target, .. } if matches!(&**target, Expr::Prop { object, .. } if is_param(object)) =>
            {
                other.get_or_insert_with(|| format!("it sets an attribute of `${param}`"));
            }
            Expr::Prop { object, name, .. } if is_param(object) => {
                if given.contains(name) {
                    reads += 1;
                } else {
                    other.get_or_insert_with(|| {
                        format!(
                            "it reads `${param}->{name}`, which PHP's new model doesn't have yet (only the attributes the arrays give)"
                        )
                    });
                }
            }
            _ => {}
        });
    }
    if let Some(why) = other {
        return Err(why);
    }
    if uses != reads {
        return Err(format!(
            "it uses `${param}` other than to read an attribute (a method call, passing it on)"
        ));
    }
    Ok(())
}

impl T<'_, '_> {
    /// The calls of the observer methods that run before a create (`calls`: (observer class,
    /// event), in PHP's order) on the new model in [`DRAFT`], whose arrays give the attributes
    /// `given` (PHP column names). `None` with a gap when one isn't a translated shape.
    pub(super) fn before_create_calls(
        &mut self,
        line: u32,
        m: &ir::Model,
        calls: &[(String, String)],
        given: &[String],
    ) -> Option<Vec<E>> {
        let mut out = Vec::new();
        for (o, event) in calls {
            let base = names::basename(o).to_owned();
            let gap = |t: &mut Self, why: String| {
                t.gap(
                    line,
                    GapClass::NotYet,
                    "write to a model with observers or model events",
                    format!("`{base}::{event}()` runs before the write: {why}"),
                );
            };
            let Some(f) = self.observer_method(o, event) else {
                gap(self, "its method isn't found".to_owned());
                return None;
            };
            if let Some(r) = f.returns.as_deref()
                && !r.trim_start_matches('\\').eq_ignore_ascii_case("void")
            {
                gap(
                    self,
                    format!(
                        "it returns `{r}`, and `fireModelEvent()` fires `{event}` with `until()`, which stops at the first listener that returns anything but null (a `false` stops the write); not translated yet"
                    ),
                );
                return None;
            }
            let Some(param) = f.params.first().map(|p| p.name.clone()) else {
                gap(self, "it takes no model".to_owned());
                return None;
            };
            if let Err(why) = reads_only(&f.body, &param, given) {
                gap(self, format!("{why}; not translated yet"));
                return None;
            }
            self.vars
                .insert(DRAFT.to_owned(), Ty::Model(m.name.clone()));
            let arg = php::Arg {
                name: None,
                value: Expr::Var(DRAFT.to_owned()),
                spread: false,
            };
            let called = self.call_app(line, o, event, std::slice::from_ref(&arg), None);
            self.vars.remove(DRAFT);
            let (e, _) = called?;
            if super::upsert::writes_var(&e, DRAFT) {
                gap(self, "it changes the model; not translated yet".to_owned());
                return None;
            }
            out.push(e);
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(src: &str) -> Vec<Stmt> {
        let file = php::parse(
            format!("<?php class O {{ public function creating($m): void {{ {src} }} }}")
                .as_bytes(),
        );
        file.classes[0].methods[0].body.clone()
    }

    #[test]
    fn an_observer_may_only_read_the_given_attributes() {
        let given = vec!["email".to_owned(), "name".to_owned()];
        assert!(reads_only(&body("$this->check($m->email, $m->name);"), "m", &given).is_ok());
        let e = reads_only(&body("$this->check($m->created_at);"), "m", &given).unwrap_err();
        assert!(e.contains("doesn't have yet"), "{e}");
        let e = reads_only(&body("$m->name = 'x';"), "m", &given).unwrap_err();
        assert!(e.contains("sets an attribute"), "{e}");
        let e = reads_only(&body("if ($m->isDirty('email')) { }"), "m", &given).unwrap_err();
        assert!(e.contains("other than to read"), "{e}");
        let e = reads_only(&body("log($m);"), "m", &given).unwrap_err();
        assert!(e.contains("other than to read"), "{e}");
    }
}
