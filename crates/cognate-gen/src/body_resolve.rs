//! `app($x)` and `resolve($x)` with a class computed at run time (generators v0.8): proved from
//! the code, decided by a human, or a `dynamic` (c) gap with a review entry (`resolve.rs`).

use super::{E, T, Ty};
use crate::decisions::{Binds, ClassHash, FileHash, file_sha256};
use crate::php::{self, Expr};
use crate::report::{Decided, Decision, GapClass, Review};
use crate::resolve::Outcome;

impl T<'_, '_> {
    /// Whether a gap was written at `line` already (the dispatch said why it can't be built).
    fn has_gap_at(&self, line: u32) -> bool {
        let at = format!(":{line}");
        self.gaps
            .iter()
            .any(|g| g.location.as_deref().is_some_and(|l| l.ends_with(&at)))
    }

    /// `app($x)` where `$x` is one of `classes` (proved): a dispatch over them, as Laravel's
    /// container builds each one (generators v0.10). The object's type is the one app
    /// interface every class that implements an interface has in common; a class the container
    /// can't build answers PHP's exception, as the container throws it.
    fn class_dispatch(
        &mut self,
        line: u32,
        arg: &Expr,
        classes: &[String],
        shown: &str,
    ) -> Option<(E, Ty)> {
        let world = self.ctx.services?.world.clone()?;
        let mut common: Option<Vec<String>> = None;
        for c in classes {
            let ifaces = world.interfaces_of(c);
            if ifaces.is_empty() {
                continue;
            }
            common = Some(match common {
                None => ifaces,
                Some(prev) => prev.into_iter().filter(|i| ifaces.contains(i)).collect(),
            });
        }
        let common = common.unwrap_or_default();
        let [iface] = common.as_slice() else {
            self.gap(
                line,
                GapClass::NotYet,
                "container resolution of one of several classes",
                format!(
                    "`{shown}`: the classes don't have one app interface in common ({})",
                    if common.is_empty() {
                        "none".to_owned()
                    } else {
                        common.join(", ")
                    }
                ),
            );
            return None;
        };
        let mut arms = Vec::new();
        for c in classes {
            let implements = world.interfaces_of(c).contains(iface);
            let built = match world.container_build(c) {
                Ok(Ok(_)) if !world.fully_translated(c, "__construct") => {
                    Err("its constructor isn't translated in full".to_owned())
                }
                built => built,
            };
            let built = match built {
                Ok(b) => b,
                Err(why) => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "container resolution of one of several classes",
                        format!("`{shown}` may be `{c}`: {why}"),
                    );
                    return None;
                }
            };
            let arm = match (built, implements) {
                (Ok(built), true) => crate::body::app::DispatchArm::Build(built),
                (Err((class, message)), _) => crate::body::app::DispatchArm::Fail(class, message),
                (Ok(_), false) => {
                    self.gap(
                        line,
                        GapClass::NotYet,
                        "container resolution of one of several classes",
                        format!(
                            "`{shown}` may be `{c}`, which the container builds but which doesn't implement `{iface}`: the call on it fails later in PHP"
                        ),
                    );
                    return None;
                }
            };
            arms.push((c.to_ascii_lowercase(), arm));
        }
        let (class, ty) = self.expr(line, arg)?;
        if ty != Ty::Str {
            self.gap(
                line,
                GapClass::NotYet,
                "container resolution of one of several classes",
                format!("`{shown}`: the class name isn't text ({ty:?})"),
            );
            return None;
        }
        let iface_ref = world.body_ref(iface)?;
        Some((
            E::App(Box::new(crate::body::app::AppE::ClassDispatch {
                class: Box::new(class),
                iface: iface_ref.clone(),
                arms,
            })),
            Ty::Obj(iface.clone(), crate::body::ObjTy::Service(iface_ref)),
        ))
    }

    /// `app($arg)` where `$arg` isn't a class constant.
    pub(super) fn computed_resolution(&mut self, line: u32, arg: &Expr) -> Option<(E, Ty)> {
        let app = self.ctx.app?;
        let file = self.ctx.file.clone();
        let unit = format!("resolve:{file}:{line}");
        let shown = format!("app({})", crate::resolve::show(arg));
        let mut outcome = crate::resolve::classes_of(app.facts, &file, line, arg);
        // A human's answer, bound to the files it was given for.
        let mut stale = None;
        if let Outcome::NotProved { .. } = &outcome {
            let answer = app
                .resolve_answers
                .borrow()
                .iter()
                .find(|d| d.unit == unit)
                .cloned();
            if let Some(d) = answer {
                match crate::decisions::stale(&app.facts.app_dir, &d, &file) {
                    None => {
                        let mut decided = app.resolve_decided.borrow_mut();
                        if !decided.iter().any(|x| x.unit == unit) {
                            decided.push(Decided {
                                unit: unit.clone(),
                                decision: d.id.clone(),
                                answer: d.answer.clone(),
                                middleware: Vec::new(),
                                by: d.by.clone(),
                                at: d.at.clone(),
                            });
                        }
                        outcome = Outcome::Proved {
                            classes: d.classes.clone(),
                            evidence: vec![format!("decision `{}` by {} ({})", d.id, d.by, d.at)],
                        };
                    }
                    Some(why) => stale = Some(why),
                }
            }
        }
        match outcome {
            Outcome::Proved { classes, .. } if classes.len() == 1 => {
                let e = Expr::Call(
                    "app".to_owned(),
                    vec![php::Arg {
                        name: None,
                        value: Expr::ClassName(classes[0].clone()),
                        spread: false,
                    }],
                );
                self.expr(line, &e)
            }
            Outcome::Proved { classes, evidence } => {
                if let Some(d) = self.class_dispatch(line, arg, &classes, &shown) {
                    return Some(d);
                }
                if self.has_gap_at(line) {
                    return None;
                }
                self.gap(
                    line,
                    GapClass::NotYet,
                    "container resolution of one of several classes",
                    format!(
                        "`{shown}` is one of {} (proved: {}); a call on it needs a dispatch over these classes, which isn't translated yet",
                        classes
                            .iter()
                            .map(|c| format!("`{c}`"))
                            .collect::<Vec<_>>()
                            .join(", "),
                        evidence.join("; ")
                    ),
                );
                None
            }
            Outcome::NotProved {
                why,
                found,
                candidates,
                files,
            } => {
                self.gap(
                    line,
                    GapClass::Dynamic,
                    "container resolution of a class computed at run time",
                    format!("`{shown}`: {why}"),
                );
                let sha = |f: &str| file_sha256(&app.facts.app_dir, f).unwrap_or_default();
                let binds = Binds {
                    input: FileHash {
                        file: file.clone(),
                        sha256: sha(&file),
                    },
                    middleware: Vec::new(),
                    classes: files
                        .iter()
                        .map(|(c, f)| ClassHash {
                            class: c.clone(),
                            file: f.clone(),
                            sha256: sha(f),
                        })
                        .collect(),
                };
                let note = if candidates.is_empty() {
                    "the generator found no class it may name: list them, or name the class in the PHP"
                } else {
                    "the classes the generator found; approve when no other class can reach this call"
                };
                let mut reviews = app.reviews.borrow_mut();
                if reviews.iter().any(|r| r.unit == unit) {
                    return None;
                }
                reviews.push(Review {
                    unit: unit.clone(),
                    kind: "resolution".to_owned(),
                    question: format!(
                        "Which classes can `{shown}` at {file}:{line} resolve?"
                    ),
                    found,
                    why: stale.clone().unwrap_or_else(|| why.clone()),
                    proposed: serde_json::json!({
                        "id": "",
                        "unit": unit,
                        "answer": "classes",
                        "classes": candidates,
                        "by": crate::review::BY,
                        "at": "",
                        "binds": binds,
                        "note": note,
                    }),
                    options: Vec::new(),
                    owner_fix: vec![
                        format!("Name the class at {file}:{line}: `app(X::class)`."),
                        "Or let the value come from a method whose every implementation answers one `return X::class;`, called on a value whose type the code declares (a typed property, parameter or return type).".to_owned(),
                    ],
                });
                app.questions.borrow_mut().push(Decision {
                    unit: unit.clone(),
                    question: format!("Which classes can `{shown}` at {file}:{line} resolve?"),
                    options: vec!["classes".to_owned()],
                    emitted:
                        "a `dynamic` gap: the body isn't translated from this statement on (501)"
                            .to_owned(),
                    hint: Some(why),
                    binds: Some(binds),
                    stale,
                });
                None
            }
        }
    }
}
