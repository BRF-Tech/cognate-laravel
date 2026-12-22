//! What Eloquent does on a model's write beyond the values the code gives: the timestamps it
//! stamps (`HasTimestamps`). They are read from the classes the model is built from, in PHP's
//! order (the class, its traits, its parent), and are known exactly or not at all: what isn't
//! proven answers 501 on the write that depends on it.

use crate::facts::{Facts, PhpModel};
use crate::models::{self, declared};
use crate::php::{self, Expr};

/// The write rules of a model (`ir::Model::writes`).
#[derive(Debug, Clone)]
pub struct Writes {
    created: Stamp,
    updated: Stamp,
}

/// What PHP does with one of a model's two timestamps on a write.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Stamp {
    /// Stamps the column of that name.
    On,
    /// `$timestamps = false`, or the constant that names the column is null.
    Off,
    /// Not known, or another column; why.
    Unknown(String),
}

impl Writes {
    /// Whether PHP stamps the column `created_at` or `updated_at`, when it is known.
    pub fn stamps(&self, column: &str) -> bool {
        match column {
            "created_at" => self.created == Stamp::On,
            "updated_at" => self.updated == Stamp::On,
            _ => false,
        }
    }

    /// Why what a write stamps isn't known (`insert`: the write may insert a row).
    pub fn stamps_unknown(&self, insert: bool) -> Option<&str> {
        [insert.then_some(&self.created), Some(&self.updated)]
            .into_iter()
            .flatten()
            .find_map(|s| match s {
                Stamp::Unknown(why) => Some(why.as_str()),
                _ => None,
            })
    }
}

/// Methods whose override decides what `HasTimestamps` stamps.
const STAMP_METHODS: &[&str] = &[
    "usesTimestamps",
    "getCreatedAtColumn",
    "getUpdatedAtColumn",
    "updateTimestamps",
    "setCreatedAt",
    "setUpdatedAt",
    "freshTimestamp",
    "freshTimestampString",
    "isIgnoringTimestamps",
    "initializeHasTimestamps",
];

/// The write rules of model `m`.
pub(crate) fn of(facts: &Facts, m: &PhpModel) -> Writes {
    let chain = match chain(facts, &m.class) {
        Ok(chain) => chain,
        Err(why) => {
            return Writes {
                created: Stamp::Unknown(why.clone()),
                updated: Stamp::Unknown(why),
            };
        }
    };
    let (created, updated) = stamps(&chain);
    Writes { created, updated }
}

/// The classes a model is built from, in the order PHP looks a property or a constant up.
struct Chain {
    classes: Vec<php::Class>,
}

/// `class`, its traits, its parent and so on up to a class of the framework's a model may extend,
/// whose own rules are Eloquent's defaults. `Err`: the class on the way whose rules aren't known
/// (a package's).
fn chain(facts: &Facts, class: &str) -> Result<Chain, String> {
    let mut classes = Vec::new();
    let mut current = class.trim_start_matches('\\').to_owned();
    for _ in 0..16 {
        let Some(c) = source(facts, &current) else {
            return Err(if current == class.trim_start_matches('\\') {
                "no source for the model".to_owned()
            } else {
                format!("its parent `{current}` isn't the app's")
            });
        };
        let (parent, traits) = (c.extends.clone(), c.traits.clone());
        classes.push(c);
        for t in &traits {
            add_trait(facts, t.trim_start_matches('\\'), &mut classes)?;
        }
        match parent.as_deref().map(|p| p.trim_start_matches('\\')) {
            Some(p) if models::cast_base(p) => {
                return Ok(Chain { classes });
            }
            Some(p) => current = p.to_owned(),
            None => return Err("it extends no class".to_owned()),
        }
    }
    Err("its parents go on too long".to_owned())
}

fn source(facts: &Facts, class: &str) -> Option<php::Class> {
    facts
        .class(class)
        .and_then(|(_, file)| file.class(class).cloned())
}

/// A trait and the traits it uses. The framework's and the checked packages' (`MODEL_CLASSES`)
/// declare none of the properties, constants and methods read here.
fn add_trait(facts: &Facts, name: &str, classes: &mut Vec<php::Class>) -> Result<(), String> {
    if name.starts_with("Illuminate\\") || models::known_trait(name) {
        return Ok(());
    }
    if classes.iter().any(|c| c.fqn == name) {
        return Ok(());
    }
    let Some(c) = source(facts, name) else {
        return Err(format!("its trait `{name}` isn't the app's"));
    };
    let inner = c.traits.clone();
    classes.push(c);
    for t in &inner {
        add_trait(facts, t.trim_start_matches('\\'), classes)?;
    }
    Ok(())
}

impl Chain {
    /// The first declaration of `$name`, or of the constant `name`.
    fn declared(&self, name: &str) -> Option<Expr> {
        self.classes
            .iter()
            .find_map(|c| declared(c, name))
            .map(|(_, e)| e)
    }

    /// Why the app's code decides on it at run time: a class overrides one of `methods`, or
    /// writes or hooks one of the properties `props`.
    fn decided(&self, methods: &[&str], props: &[&str]) -> Option<String> {
        for c in &self.classes {
            if let Some(m) = c
                .methods
                .iter()
                .find(|m| methods.iter().any(|n| n.eq_ignore_ascii_case(&m.name)))
            {
                return Some(format!("`{}::{}()` overrides Eloquent's", c.fqn, m.name));
            }
            if let Some(p) = c.hooked.iter().find(|p| props.contains(&p.as_str())) {
                return Some(format!("`{}` hooks its property `${p}`", c.fqn));
            }
            for m in &c.methods {
                let mut found = None;
                for s in &m.body {
                    php::visit_stmt(s, &mut |e| {
                        if let Expr::Assign { target, .. } = e
                            && let Some(p) = props.iter().find(|p| writes(target, p))
                        {
                            found.get_or_insert_with(|| format!("writes `${p}`"));
                        }
                    });
                }
                if let Some(what) = found {
                    return Some(format!("`{}::{}()` {what}", c.fqn, m.name));
                }
            }
        }
        None
    }
}

/// Whether an assignment to `e` writes the property `prop`, or an item of it, of some object.
fn writes(e: &Expr, prop: &str) -> bool {
    match e {
        Expr::Prop { name, .. } => name == prop,
        Expr::Index(inner, _) => writes(inner, prop),
        _ => false,
    }
}

fn stamps(chain: &Chain) -> (Stamp, Stamp) {
    let why = chain.decided(STAMP_METHODS, &["timestamps"]).or_else(|| {
        match chain.declared("timestamps") {
            None | Some(Expr::Bool(_)) => None,
            Some(_) => Some("`$timestamps` isn't a literal".to_owned()),
        }
    });
    if let Some(why) = why {
        return (Stamp::Unknown(why.clone()), Stamp::Unknown(why));
    }
    if chain.declared("timestamps") == Some(Expr::Bool(false)) {
        return (Stamp::Off, Stamp::Off);
    }
    let one = |constant: &str, column: &str| match chain.declared(constant) {
        None => Stamp::On,
        Some(Expr::Null) => Stamp::Off,
        Some(Expr::Str(s)) if s == column => Stamp::On,
        Some(Expr::Str(s)) => Stamp::Unknown(format!("`{constant}` names the column `{s}`")),
        Some(_) => Stamp::Unknown(format!("`{constant}` isn't a literal")),
    };
    (
        one("CREATED_AT", "created_at"),
        one("UPDATED_AT", "updated_at"),
    )
}
