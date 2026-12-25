//! The container resolving a class computed at run time: `app($x)`, `resolve($x)` (generators
//! v0.8).
//!
//! PHP decides the class when the request runs, so the generator must know every class the
//! value can name before it writes a typed call. It proves the set from the code, or asks:
//!
//! - **Proved.** The class comes from a method (`app($format->renderer())`) and the receiver's
//!   type is known from the code: a typed property's method's return type, a `new`, a static
//!   call's or a parameter's type. Every class of the app that is that type (its own subclasses
//!   and every implementation of an interface) answers the method with one `return X::class;`.
//!   The set is those classes, each with its `file:line` as evidence.
//! - **Not proved.** Anything else (a value from `config()`, a string built at run time, an
//!   implementation that computes its answer): a `dynamic` (c) gap with `file:line`, and an
//!   entry in the review list (`review.rs`) whose proposal names the classes the generator did
//!   find. A human approves the set in a decisions file (`classes`, bound to the files it was
//!   read from), or the code owner names the class in the PHP.

use std::collections::{BTreeMap, BTreeSet};

use crate::facts::Facts;
use crate::hooks;
use crate::php::{self, Expr, FunctionLike, Stmt};

/// The app's classes (`app/**`, `Modules/**`) by name, with their files: module classes don't
/// always follow the root PSR-4 map.
struct Index<'f> {
    facts: &'f Facts,
    files: BTreeMap<String, String>,
}

impl<'f> Index<'f> {
    fn new(facts: &'f Facts) -> Self {
        Index {
            facts,
            files: crate::services::app_class_files(facts)
                .into_iter()
                .collect(),
        }
    }

    fn class(&self, fqn: &str) -> Option<(String, php::Class)> {
        let fqn = fqn.trim_start_matches('\\');
        let file = match self.files.get(fqn) {
            Some(f) => f.clone(),
            None => self.facts.class(fqn)?.0,
        };
        let parsed = self.facts.parse(&file)?;
        Some((file, parsed.class(fqn)?.clone()))
    }
}

/// What the generator found out about the classes a computed resolution can name.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Every class the value can name, in a stable order, with the evidence.
    Proved {
        classes: Vec<String>,
        evidence: Vec<String>,
    },
    NotProved {
        /// Why it isn't a proof.
        why: String,
        /// What the generator read, with `file:line`.
        found: Vec<String>,
        /// Classes it found the value may name (a proposal, not a proof).
        candidates: Vec<String>,
        /// The classes it read and their files, which a decision about it is bound to.
        files: Vec<(String, String)>,
    },
}

/// The innermost method of `file` whose lines hold `line`, with its class.
pub fn method_at(facts: &Facts, file: &str, line: u32) -> Option<(php::Class, FunctionLike)> {
    let parsed = facts.parse(file)?;
    let mut best: Option<(php::Class, FunctionLike)> = None;
    for c in &parsed.classes {
        for m in &c.methods {
            if m.line <= line && line <= m.end_line {
                let better = best.as_ref().is_none_or(|(_, b)| m.line >= b.line);
                if better {
                    best = Some((c.clone(), m.clone()));
                }
            }
        }
    }
    best
}

/// The classes `arg` (the argument of `app()` at `file:line`) can name.
pub fn classes_of(facts: &Facts, file: &str, line: u32, arg: &Expr) -> Outcome {
    let not = |why: String, found: Vec<String>| Outcome::NotProved {
        why,
        found,
        candidates: Vec::new(),
        files: Vec::new(),
    };
    let Some((class, method)) = method_at(facts, file, line) else {
        return not(
            format!("the method around {file}:{line} wasn't found"),
            Vec::new(),
        );
    };
    let Expr::MethodCall {
        object,
        method: name,
        args,
        nullsafe: false,
    } = arg
    else {
        return not(
            format!(
                "the class is `{}`, not a method's answer the generator can follow",
                show(arg)
            ),
            vec![format!("{file}:{line}: `app({})`", show(arg))],
        );
    };
    if !args.is_empty() {
        return not(
            format!("`->{name}(..)` takes arguments: its answer may depend on them"),
            vec![format!("{file}:{line}: `->{name}(..)`")],
        );
    }
    let index = Index::new(facts);
    let Some((ty, how)) = receiver_type(&index, &class, &method, object) else {
        return not(
            format!("the type of `{}` isn't known from the code", show(object)),
            vec![format!("{file}:{line}: `{}->{name}()`", show(object))],
        );
    };
    let mut found = vec![format!("{file}:{line}: the receiver is `{ty}` ({how})")];
    let subtypes = concrete_subtypes(&index, &ty);
    if subtypes.is_empty() {
        return not(format!("no class of the app is `{ty}`"), found);
    }
    let mut classes = BTreeSet::new();
    let mut files: Vec<(String, String)> = Vec::new();
    let mut evidence = found.clone();
    let mut why = None;
    for (sub, sub_file) in &subtypes {
        files.push((sub.clone(), sub_file.clone()));
        match class_answer(&index, sub, name) {
            Some((answer, at)) => {
                evidence.push(format!("{at}: `{sub}::{name}()` returns `{answer}::class`"));
                classes.insert(answer);
            }
            None => {
                found.push(format!(
                    "{sub_file}: `{sub}::{name}()` doesn't answer one `return X::class;`"
                ));
                why.get_or_insert_with(|| format!("`{sub}::{name}()` computes its answer"));
            }
        }
    }
    match why {
        None => Outcome::Proved {
            classes: classes.into_iter().collect(),
            evidence,
        },
        Some(why) => {
            found.extend(evidence.into_iter().skip(1));
            Outcome::NotProved {
                why,
                found,
                candidates: classes.into_iter().collect(),
                files,
            }
        }
    }
}

/// The declared type of `object` in `method` of `class`: (type, how it was found).
fn receiver_type(
    facts: &Index<'_>,
    class: &php::Class,
    method: &FunctionLike,
    object: &Expr,
) -> Option<(String, String)> {
    match object {
        Expr::Prop {
            object: this,
            name,
            nullsafe: false,
        } if php::is_this(this) => {
            prop_type(class, name).map(|t| (t, format!("the property `${name}`")))
        }
        Expr::Var(v) => {
            if let Some(p) = method.params.iter().find(|p| &p.name == v) {
                let hint = class_hint(p.hint.as_deref()?)?;
                return Some((hint, format!("the parameter `${v}`")));
            }
            // Exactly one assignment to the variable in the method (closures included).
            let mut values = Vec::new();
            for s in &method.body {
                php::visit_stmt(s, &mut |e| {
                    if let Expr::Assign { target, value, .. } = e
                        && matches!(&**target, Expr::Var(n) if n == v)
                    {
                        values.push((**value).clone());
                    }
                });
            }
            for s in &method.body {
                collect_foreach_targets(s, v, &mut values);
            }
            let [value] = values.as_slice() else {
                return None;
            };
            value_type(facts, class, value).map(|(t, how)| (t, format!("`${v}` = {how}")))
        }
        _ => None,
    }
}

/// A loop that binds `v` makes its type unknown here.
fn collect_foreach_targets(s: &Stmt, v: &str, out: &mut Vec<Expr>) {
    match s {
        Stmt::Foreach {
            key, value, body, ..
        } => {
            for t in [key.as_ref(), Some(value)].into_iter().flatten() {
                if matches!(t, Expr::Var(n) if n == v) {
                    out.push(Expr::Null);
                }
            }
            for b in body {
                collect_foreach_targets(b, v, out);
            }
        }
        Stmt::If {
            branches,
            otherwise,
            ..
        } => {
            for (_, b) in branches {
                for x in b {
                    collect_foreach_targets(x, v, out);
                }
            }
            for x in otherwise.iter().flatten() {
                collect_foreach_targets(x, v, out);
            }
        }
        Stmt::While { body, .. } => {
            for b in body {
                collect_foreach_targets(b, v, out);
            }
        }
        Stmt::Try {
            body,
            catches,
            finally,
            ..
        } => {
            for b in body
                .iter()
                .chain(catches.iter().flat_map(|c| c.body.iter()))
                .chain(finally.iter().flatten())
            {
                collect_foreach_targets(b, v, out);
            }
        }
        _ => {}
    }
}

/// The type of an assigned value: `new X(..)`, `X::m(..)`, `$this->p->m(..)`.
fn value_type(facts: &Index<'_>, class: &php::Class, value: &Expr) -> Option<(String, String)> {
    match value {
        Expr::New { class: c, .. } => {
            let c = c.trim_start_matches('\\').to_owned();
            Some((c.clone(), format!("`new {}`", crate::names::basename(&c))))
        }
        Expr::StaticCall {
            class: c, method, ..
        } => {
            let c = c.trim_start_matches('\\');
            let ret = return_hint(facts, c, method)?;
            Some((
                ret.clone(),
                format!(
                    "`{}::{method}()`, declared `{ret}`",
                    crate::names::basename(c)
                ),
            ))
        }
        Expr::MethodCall { object, method, .. } => {
            let Expr::Prop {
                object: this,
                name,
                nullsafe: false,
            } = &**object
            else {
                return None;
            };
            if !php::is_this(this) {
                return None;
            }
            let owner = prop_type(class, name)?;
            let ret = return_hint(facts, &owner, method)?;
            Some((
                ret.clone(),
                format!(
                    "`$this->{name}->{method}()`, `{}::{method}()` declared `{ret}`",
                    crate::names::basename(&owner)
                ),
            ))
        }
        _ => None,
    }
}

/// A class or interface named by a hint (nullable allowed), not a scalar.
fn class_hint(hint: &str) -> Option<String> {
    let h = hint.trim_start_matches('?').trim_start_matches('\\');
    if h.is_empty()
        || h.contains('|')
        || matches!(
            h,
            "int"
                | "float"
                | "string"
                | "bool"
                | "array"
                | "mixed"
                | "object"
                | "callable"
                | "iterable"
                | "void"
                | "null"
                | "self"
                | "static"
                | "never"
        )
    {
        return None;
    }
    Some(h.to_owned())
}

/// The declared class of `$this->name`: a typed property, or a promoted constructor parameter.
fn prop_type(class: &php::Class, name: &str) -> Option<String> {
    if let Some(p) = class.property(name)
        && let Some(h) = p.hint.as_deref()
    {
        return class_hint(h);
    }
    let ctor = class.method("__construct")?;
    let p = ctor
        .params
        .iter()
        .find(|p| p.name == name && p.promoted.is_some())?;
    class_hint(p.hint.as_deref()?)
}

/// The declared return class of `class::method` (on the class or its app parents).
fn return_hint(facts: &Index<'_>, class: &str, method: &str) -> Option<String> {
    let (_, m) = find_method(facts, class, method)?;
    class_hint(m.returns.as_deref()?)
}

/// `class::method` on the class or one of its app parents: (file of the declaring class, the
/// method).
fn find_method(facts: &Index<'_>, class: &str, method: &str) -> Option<(String, FunctionLike)> {
    let mut owner = class.trim_start_matches('\\').to_owned();
    for _ in 0..8 {
        let (file, c) = facts.class(&owner)?;
        if let Some(m) = c.method(method) {
            return Some((file, m.clone()));
        }
        // PHP takes a trait's before the parent's.
        if hooks::in_traits(facts.facts, &c, method, hooks::LARAVEL) {
            return None;
        }
        owner = c.extends.clone()?.trim_start_matches('\\').to_owned();
    }
    None
}

/// `return X::class;` as the whole body of `class::method`: (X, `file:line`).
fn class_answer(facts: &Index<'_>, class: &str, method: &str) -> Option<(String, String)> {
    let (file, m) = find_method(facts, class, method)?;
    match m.body.as_slice() {
        [Stmt::Return(line, Some(Expr::ClassName(x)))] => Some((
            x.trim_start_matches('\\').to_owned(),
            format!("{file}:{line}"),
        )),
        _ => None,
    }
}

/// The app's concrete classes that are `ty`: `ty` itself when it is a concrete class, its
/// subclasses, and every class that implements it (through parents and interface parents).
/// (class, file), sorted.
fn concrete_subtypes(facts: &Index<'_>, ty: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (fqn, file) in &facts.files {
        let Some((_, c)) = facts.class(fqn) else {
            continue;
        };
        if c.kind != php::ClassKind::Class || c.modifiers.iter().any(|m| m == "abstract") {
            continue;
        }
        if is_a(facts, fqn, ty, 0) {
            out.push((fqn.clone(), file.clone()));
        }
    }
    out
}

/// Whether `class` is `ty` (itself, a parent, an interface it implements, an interface parent).
fn is_a(facts: &Index<'_>, class: &str, ty: &str, depth: u32) -> bool {
    if class == ty {
        return true;
    }
    if depth > 16 {
        return false;
    }
    let Some((_, c)) = facts.class(class) else {
        return false;
    };
    c.extends
        .iter()
        .chain(c.implements.iter())
        .chain(c.parents.iter())
        .any(|p| is_a(facts, p.trim_start_matches('\\'), ty, depth + 1))
}

/// A short source form of the expressions this module reads (`$format->renderer()`,
/// `$this->formats`, `config('exports.driver')`), for evidence.
pub fn show(e: &Expr) -> String {
    match e {
        Expr::Var(v) => format!("${v}"),
        Expr::Prop { object, name, .. } => format!("{}->{name}", show(object)),
        Expr::MethodCall {
            object,
            method,
            args,
            ..
        } => format!(
            "{}->{method}({})",
            show(object),
            if args.is_empty() { "" } else { ".." }
        ),
        Expr::Call(name, args) => match args.first().map(|a| &a.value) {
            Some(Expr::Str(s)) if args.len() == 1 => format!("{name}('{s}')"),
            _ => format!("{name}(..)"),
        },
        other => crate::body::describe(other),
    }
}
