//! The app's enums as a view reads them: a case's name and value, and the methods whose answer
//! depends on the case alone (`label()` with a `match ($this)`).

use std::collections::{BTreeMap, BTreeSet};

use crate::facts::Facts;
use crate::php::{ArrayItem, ClassKind, Expr, Stmt};

/// The key a case passed to a view has its class under.
pub const CASE: &str = "cognate::enum";

/// A backed enum: each case's value with what a view can read of it (`name`, `value`, `label()`).
#[derive(Debug, Clone, PartialEq)]
pub struct ViewEnum {
    pub class: String,
    pub cases: Vec<(Expr, BTreeMap<String, Expr>)>,
}

impl ViewEnum {
    /// The enum's cases as `X::cases()` gives them to a view.
    pub fn list(&self) -> Expr {
        let item = |key: &str, value: Expr| ArrayItem {
            key: Some(Expr::Str(key.to_owned())),
            value,
            spread: false,
        };
        let cases = self.cases.iter().map(|(_, reads)| ArrayItem {
            key: None,
            value: Expr::Array(
                std::iter::once(item(CASE, Expr::Str(self.class.clone())))
                    .chain(reads.iter().map(|(k, v)| item(k, v.clone())))
                    .collect(),
            ),
            spread: false,
        });
        Expr::Array(cases.collect())
    }

    /// Whether a view can read `what` of every case.
    pub fn reads(&self, what: &str) -> bool {
        self.cases.iter().all(|(_, reads)| reads.contains_key(what))
    }
}

/// Whether `class` is an enum of the app.
fn is_enum(facts: &Facts, class: &str) -> bool {
    let class = class.trim_start_matches('\\');
    facts.class(class).is_some_and(|(_, file)| {
        file.class(class)
            .is_some_and(|c| c.kind == ClassKind::Enum)
    })
}

/// The enum `class` of the app, when it is backed and its cases are literals.
pub fn read(facts: &Facts, class: &str) -> Option<ViewEnum> {
    let class = class.trim_start_matches('\\');
    let (_, file) = facts.class(class)?;
    let class = file.class(class)?;
    if class.kind != ClassKind::Enum || class.cases.is_empty() {
        return None;
    }
    let mut cases = Vec::new();
    for (name, value) in &class.cases {
        let value = match value {
            Some(v @ (Expr::Str(_) | Expr::Int(_))) => v.clone(),
            _ => return None,
        };
        let mut reads = BTreeMap::from([
            ("name".to_owned(), Expr::Str(name.clone())),
            ("value".to_owned(), value.clone()),
        ]);
        for m in &class.methods {
            if !m.is_static
                && m.params.is_empty()
                && let [Stmt::Return(_, Some(e))] = m.body.as_slice()
                && let Some(answer) = answer(e, &class.fqn, name, &value)
            {
                reads.insert(format!("{}()", m.name), answer);
            }
        }
        cases.push((value, reads));
    }
    Some(ViewEnum {
        class: class.fqn.clone(),
        cases,
    })
}

/// What `e` gives for the case `name` as `$this`.
fn answer(e: &Expr, class: &str, name: &str, value: &Expr) -> Option<Expr> {
    let is_this = |e: &Expr| matches!(e, Expr::Var(v) if v == "this");
    match e {
        Expr::Str(_) | Expr::Int(_) | Expr::Bool(_) | Expr::Null => Some(e.clone()),
        Expr::Prop {
            object, name: read, ..
        } if is_this(object) => match read.as_str() {
            "name" => Some(Expr::Str(name.to_owned())),
            "value" => Some(value.clone()),
            _ => None,
        },
        Expr::Match { subject, arms } if is_this(subject) => {
            let mut default = None;
            for arm in arms {
                let Some(conditions) = &arm.conditions else {
                    default = Some(&arm.value);
                    continue;
                };
                for c in conditions {
                    match c {
                        Expr::ClassConst(of, case) if of == class => {
                            if case == name {
                                return answer(&arm.value, class, name, value);
                            }
                        }
                        _ => return None,
                    }
                }
            }
            answer(default?, class, name, value)
        }
        _ => None,
    }
}

/// The columns the app's models cast to an enum, by name; `None` where models differ.
pub fn columns(facts: &Facts) -> BTreeMap<String, Option<ViewEnum>> {
    let mut casts: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for a in facts.models.iter().flat_map(|m| &m.attributes) {
        let cast = a.cast.as_deref().unwrap_or_default();
        casts.entry(&a.name).or_default().insert(cast);
    }
    casts
        .into_iter()
        .filter(|(_, casts)| casts.iter().any(|c| c.contains('\\') && is_enum(facts, c)))
        .map(|(name, casts)| {
            let one = casts.first().filter(|_| casts.len() == 1);
            (name.to_owned(), one.and_then(|c| read(facts, c)))
        })
        .collect()
}
