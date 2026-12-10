//! PHP attributes (`#[..]`) on the app's classes: default-deny.
//!
//! An attribute changes what PHP does only through whoever reads it: the framework (Eloquent's
//! model attributes, the container's, the queue's, the console's, the router's), a package or
//! the app's own code. The generator reads Eloquent's model attributes
//! (`models::model_attributes`). Any other attribute of a class it translates, on the class, a
//! method, a parameter, a property or a closure in a method's body, stops that class's
//! translation where it stands (`unread_in_chain`), and the gap names the attribute. Each kind
//! of class fails closed the way it already does when a construct isn't translated: a handler
//! or a middleware answers 501, a job's or a command's `handle()` fails, a policy's abilities
//! deny, a service's methods fail with `Cognate\NotTranslated`, a call of an app function or a
//! dispatch of an event isn't translated. `ALLOWED` lists the attributes proven to change
//! nothing the generator translates.

use std::collections::BTreeSet;

use crate::facts::Facts;
use crate::php::{self, Expr};
use crate::report::{Gap, GapClass};

/// Attributes proven to change nothing the generator translates, for every kind of class:
/// `Override` only asks PHP to check, when it compiles the class, that a parent or an interface
/// declares the method. Each kind passes the list it allows (`unread`); today every kind passes
/// this one. A model's cast set and visibility also allow Eloquent's `Fillable`, `Guarded` and
/// `Unguarded` (`models::ATTRIBUTES_GUARDS`).
pub(crate) const ALLOWED: &[&str] = &["Override"];

/// The construct of the gap an attribute `unread` names.
pub(crate) const CONSTRUCT: &str = "attribute the generator doesn't read";

/// Where an attribute stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Site {
    Class,
    Method(String),
    Property(String),
    /// A parameter (`$p`) of a method (`m`), a promoted constructor parameter included.
    Param(String, String),
    /// A closure in a method's body (the method), or one of the closure's parameters.
    Closure(String, Option<String>),
    /// A route's closure, or one of its parameters.
    Route(Option<String>),
}

impl Site {
    /// The words naming the attribute `name` where it stands.
    pub(crate) fn reason(&self, name: &str) -> String {
        match self {
            Site::Class => format!("attribute `{name}`"),
            Site::Method(m) => format!("attribute `{name}` on `{m}()`"),
            Site::Property(p) => format!("attribute `{name}` on `${p}`"),
            Site::Param(m, p) => format!("attribute `{name}` on `${p}` of `{m}()`"),
            Site::Closure(m, None) => format!("attribute `{name}` on a closure in `{m}()`"),
            Site::Closure(m, Some(p)) => {
                format!("attribute `{name}` on `${p}` of a closure in `{m}()`")
            }
            Site::Route(None) => format!("attribute `{name}` on the route's closure"),
            Site::Route(Some(p)) => format!("attribute `{name}` on `${p}` of the route's closure"),
        }
    }
}

/// Every attribute of class `c` with where it stands: the class's; each method's, its
/// parameters' and those of the closures in its body (theirs and their parameters'); each
/// property's.
pub(crate) fn of_class(c: &php::Class) -> Vec<(Site, php::Attr)> {
    let mut out: Vec<(Site, php::Attr)> = c
        .attributes
        .iter()
        .map(|a| (Site::Class, a.clone()))
        .collect();
    for m in &c.methods {
        out.extend(
            m.attributes
                .iter()
                .map(|a| (Site::Method(m.name.clone()), a.clone())),
        );
        for p in &m.params {
            out.extend(
                p.attributes
                    .iter()
                    .map(|a| (Site::Param(m.name.clone(), p.name.clone()), a.clone())),
            );
        }
        closures(&m.body, &|p| Site::Closure(m.name.clone(), p), &mut out);
    }
    for p in &c.properties {
        out.extend(
            p.attributes
                .iter()
                .map(|a| (Site::Property(p.name.clone()), a.clone())),
        );
    }
    out
}

/// The attributes of the closures in `body` (nested ones included) and of their parameters,
/// each where `site` puts it (`None`: on the closure; `Some($p)`: on its parameter).
fn closures(
    body: &[php::Stmt],
    site: &dyn Fn(Option<String>) -> Site,
    out: &mut Vec<(Site, php::Attr)>,
) {
    for s in body {
        php::visit_stmt(s, &mut |e| {
            if let Expr::Closure(k) = e {
                out.extend(k.attributes.iter().map(|a| (site(None), a.clone())));
                for p in &k.params {
                    out.extend(
                        p.attributes
                            .iter()
                            .map(|a| (site(Some(p.name.clone())), a.clone())),
                    );
                }
            }
        });
    }
}

/// Default-deny: the words naming each attribute of class `c` that `allowed` doesn't list, in
/// `of_class`'s order. Empty: `c` carries none the generator doesn't read.
pub(crate) fn unread(c: &php::Class, allowed: &[&str]) -> Vec<String> {
    of_class(c)
        .into_iter()
        .filter(|(_, a)| !allowed.contains(&a.name.as_str()))
        .map(|(s, a)| s.reason(&a.name))
        .collect()
}

/// `unread` for a route's closure `f`: its own attributes, its parameters' and those of the
/// closures in its body.
pub(crate) fn unread_route(f: &php::FunctionLike, allowed: &[&str]) -> Vec<String> {
    let mut found: Vec<(Site, php::Attr)> = f
        .attributes
        .iter()
        .map(|a| (Site::Route(None), a.clone()))
        .collect();
    for p in &f.params {
        found.extend(
            p.attributes
                .iter()
                .map(|a| (Site::Route(Some(p.name.clone())), a.clone())),
        );
    }
    closures(&f.body, &|_| Site::Route(None), &mut found);
    found
        .into_iter()
        .filter(|(_, a)| !allowed.contains(&a.name.as_str()))
        .map(|(s, a)| s.reason(&a.name))
        .collect()
}

/// `unread` over the app's class `class`, its ancestors whose source the app has
/// (`Facts::ancestors`: their methods and attributes come with it) and the app traits any of
/// them uses; a reason from one of those names it. A class whose source the app hasn't got adds
/// nothing here: a construct of it fails on its own where it is used.
pub(crate) fn unread_in_chain(facts: &Facts, class: &str, allowed: &[&str]) -> Vec<String> {
    let class = class.trim_start_matches('\\');
    let mut names = vec![class.to_owned()];
    names.extend(facts.ancestors(class));
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let mut i = 0;
    while i < names.len() {
        let name = names[i].clone();
        i += 1;
        if !seen.insert(name.clone()) {
            continue;
        }
        let Some((_, file)) = facts.class(&name) else {
            continue;
        };
        let Some(c) = file.class(&name) else {
            continue;
        };
        names.extend(
            c.traits
                .iter()
                .map(|t| t.trim_start_matches('\\').to_owned()),
        );
        for why in unread(c, allowed) {
            out.push(if name == class {
                why
            } else {
                format!("{why} (in `{name}`)")
            });
        }
    }
    out
}

/// The evidence of the gap of an attribute `unread` names (`why`).
pub(crate) fn evidence(why: &str) -> String {
    format!(
        "{why}: the framework, a package or the app's own code may read it and change what PHP does; the generator doesn't read it, so nothing of the class is translated"
    )
}

/// One gap per reason `unread` gave, at `location` (`file:line`).
pub(crate) fn gaps(unread: &[String], location: &str) -> Vec<Gap> {
    unread
        .iter()
        .map(|why| Gap {
            class: GapClass::NotYet,
            construct: CONSTRUCT.to_owned(),
            location: Some(location.to_owned()),
            evidence: evidence(why),
            bridge: None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn class(source: &str) -> php::Class {
        php::parse(source.as_bytes())
            .classes
            .into_iter()
            .next()
            .expect("a class")
    }

    #[test]
    fn every_attribute_but_an_allowed_one_is_named_where_it_stands() {
        let c = class(
            r#"<?php
namespace App\Jobs;

use Illuminate\Queue\Attributes\Tries;
use Illuminate\Container\Attributes\Config;

#[Tries(5)]
final class Sweep
{
    #[\Deprecated]
    public string $label = '';

    public function __construct(#[Config('app.name')] public string $app) {}

    #[\Override]
    public function handle(): void
    {
        $f = fn (#[\SensitiveParameter] $v) => $v;
        $g = #[Pure] function () { return 1; };
    }
}
"#,
        );
        assert_eq!(
            unread(&c, ALLOWED),
            vec![
                "attribute `Illuminate\\Queue\\Attributes\\Tries`".to_owned(),
                "attribute `Illuminate\\Container\\Attributes\\Config` on `$app` of `__construct()`"
                    .to_owned(),
                "attribute `SensitiveParameter` on `$v` of a closure in `handle()`".to_owned(),
                "attribute `App\\Jobs\\Pure` on a closure in `handle()`".to_owned(),
                "attribute `Deprecated` on `$label`".to_owned(),
            ]
        );
        assert!(unread(&c, &["Override", "Illuminate\\Queue\\Attributes\\Tries"]).len() == 4);
    }
}
