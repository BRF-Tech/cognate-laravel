//! The keys PHP joins a relation on: the arguments of `belongsTo()`, `hasOne()`, `hasMany()`,
//! `belongsToMany()` and the morph relations, bound to Eloquent's parameters (positional or
//! named), and the defaults Eloquent takes from the models' own key names (laravel/framework 12
//! and 13, `Eloquent/Concerns/HasRelationships.php`). `models` joins on what this module gives,
//! or leaves the relation out: an argument it doesn't read is never dropped.

use crate::facts::Facts;
use crate::models::source_chain;
use crate::names;
use crate::php::{self, Expr};

/// The parameters of the relation method that builds a relation of `kind`, as model:show names
/// the kind, or `None` for a kind that isn't modelled.
fn parameters(kind: &str) -> Option<&'static [&'static str]> {
    Some(match kind {
        "BelongsTo" => &["related", "foreignKey", "ownerKey", "relation"],
        "HasOne" | "HasMany" => &["related", "foreignKey", "localKey"],
        "BelongsToMany" => &[
            "related",
            "table",
            "foreignPivotKey",
            "relatedPivotKey",
            "parentKey",
            "relatedKey",
            "relation",
        ],
        "MorphOne" | "MorphMany" => &["related", "name", "type", "id", "localKey"],
        "MorphTo" => &["name", "type", "id", "ownerKey"],
        _ => return None,
    })
}

/// Whether `method` is the Eloquent method that builds a relation of `kind`
/// (`belongsTo` for `BelongsTo`). Another method's arguments aren't Eloquent's.
pub(crate) fn builds(method: &str, kind: &str) -> bool {
    method.eq_ignore_ascii_case(kind)
}

/// Whether relations of `kind` are modelled, so their arguments are read.
pub(crate) fn modelled(kind: &str) -> bool {
    parameters(kind).is_some()
}

/// A relation call's key arguments by parameter name.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Keys(Vec<(&'static str, String)>);

impl Keys {
    /// The text given for `parameter`; `None` when it is left out or `null`, which Eloquent
    /// treats alike.
    pub(crate) fn get(&self, parameter: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(p, _)| *p == parameter)
            .map(|(_, v)| v.as_str())
    }
}

/// The key arguments of a relation call of `kind`; the related class is model:show's. `Err`: why
/// one of them isn't read.
pub(crate) fn bind(kind: &str, args: &[php::Arg]) -> Result<Keys, String> {
    let Some(parameters) = parameters(kind) else {
        return Ok(Keys::default());
    };
    let mut keys = Keys::default();
    for (i, arg) in args.iter().enumerate() {
        if arg.spread {
            return Err("unpacks its arguments".to_owned());
        }
        let parameter = match &arg.name {
            Some(name) => parameters.iter().find(|p| *p == name),
            None => parameters.get(i),
        };
        let Some(&parameter) = parameter else {
            return Err("passes an argument Eloquent has no parameter for".to_owned());
        };
        match &arg.value {
            _ if parameter == "related" => {}
            Expr::Null => {}
            Expr::Str(text) if !text.is_empty() => keys.0.push((parameter, text.clone())),
            // `morphTo(__FUNCTION__)`: the method's own name, morphTo()'s default.
            Expr::Unsupported(what) if kind == "MorphTo" && i == 0 && what == "magic constant" => {}
            _ => return Err("passes keys that aren't string literals".to_owned()),
        }
    }
    Ok(keys)
}

/// `Str::snake()` of a class or method name: an underscore before every capital but the first
/// (`HTTPClient` is `h_t_t_p_client`, where `names::snake` gives `http_client`).
pub(crate) fn php_snake(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            out.push('_');
        }
        out.extend(c.to_lowercase());
    }
    out
}

/// The first of `methods` the app's own source defines for `class` (its parents and traits
/// included): Eloquent would call that one.
pub(crate) fn overridden(facts: &Facts, class: &str, methods: &[&str]) -> Option<String> {
    source_chain(facts, class).iter().find_map(|(_, c, file)| {
        let found = methods
            .iter()
            .find_map(|m| file.class(c).and_then(|k| k.method(m)))?;
        Some(format!("`{}` defines its own `{}()`", c, found.name))
    })
}

/// The column `getKeyName()` gives for `class`: `$primaryKey` as the app's source declares it,
/// else `id`. `Err`: why it isn't known.
pub(crate) fn key_name(facts: &Facts, class: &str) -> Result<String, String> {
    if let Some(why) = overridden(facts, class, &["getKeyName"]) {
        return Err(why);
    }
    for (_, c, file) in source_chain(facts, class) {
        let Some(p) = file.class(&c).and_then(|k| k.property("primaryKey")) else {
            continue;
        };
        return match &p.default {
            Some(Expr::Str(key)) => Ok(key.clone()),
            _ => Err(format!("`{c}::$primaryKey` isn't a literal")),
        };
    }
    Ok("id".to_owned())
}

/// The foreign key Eloquent derives from `name` (a class's basename, a relation's method) and the
/// key of the model it points at.
pub(crate) fn foreign_key(name: &str, key: &str) -> String {
    format!("{}_{key}", php_snake(name))
}

/// `joiningTable()`: both classes' basenames in snake case, sorted.
pub(crate) fn joining_table(class: &str, related: &str) -> String {
    let mut pair = [
        php_snake(names::basename(class)),
        php_snake(names::basename(related)),
    ];
    pair.sort();
    pair.join("_")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arg(name: Option<&str>, value: Expr) -> php::Arg {
        php::Arg {
            name: name.map(str::to_owned),
            value,
            spread: false,
        }
    }

    fn text(value: &str) -> Expr {
        Expr::Str(value.to_owned())
    }

    #[test]
    fn arguments_bind_to_eloquent_s_parameters_by_place_and_by_name() {
        let related = || arg(None, Expr::ClassName("App\\Models\\Tag".to_owned()));
        let keys = bind(
            "BelongsToMany",
            &[
                related(),
                arg(None, text("post_tag")),
                arg(None, Expr::Null),
                arg(Some("relatedKey"), text("name")),
                arg(Some("parentKey"), text("slug")),
            ],
        )
        .unwrap();
        assert_eq!(keys.get("table"), Some("post_tag"));
        assert_eq!(keys.get("foreignPivotKey"), None);
        assert_eq!(keys.get("parentKey"), Some("slug"));
        assert_eq!(keys.get("relatedKey"), Some("name"));

        let keys = bind(
            "BelongsTo",
            &[related(), arg(Some("ownerKey"), text("code"))],
        )
        .unwrap();
        assert_eq!(keys.get("foreignKey"), None);
        assert_eq!(keys.get("ownerKey"), Some("code"));

        let spread = php::Arg {
            spread: true,
            ..arg(None, text("x"))
        };
        for (args, why) in [
            (vec![related(), spread], "unpacks"),
            (
                vec![related(), arg(Some("owner"), text("x"))],
                "no parameter",
            ),
            (
                vec![related(), arg(None, Expr::Const("KEY".to_owned()))],
                "string literals",
            ),
            (vec![related(), arg(None, text(""))], "string literals"),
            (
                vec![
                    related(),
                    arg(None, text("a")),
                    arg(None, text("b")),
                    arg(None, text("c")),
                ],
                "no parameter",
            ),
        ] {
            let e = bind("HasMany", &args).unwrap_err();
            assert!(e.contains(why), "{e}");
        }
    }

    #[test]
    fn default_names_are_eloquent_s() {
        assert_eq!(foreign_key("author", "id"), "author_id");
        assert_eq!(foreign_key("LedgerLine", "code"), "ledger_line_code");
        assert_eq!(foreign_key("HTTPClient", "id"), "h_t_t_p_client_id");
        assert_eq!(
            joining_table("App\\Models\\Tag", "App\\Models\\BlogPost"),
            "blog_post_tag"
        );
    }
}
