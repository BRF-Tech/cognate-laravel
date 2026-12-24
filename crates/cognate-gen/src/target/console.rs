//! The v0.11 console rules' expressions (`crate::body::console`), for laravel-rust 0.1.

use super::{expr, json, names};
use crate::body::console::{ConsoleE, EntryKey};

/// A console rule's expression as Rust.
pub fn expr_of(c: &ConsoleE) -> String {
    match c {
        ConsoleE::PhpJson(v) => format!("crate::errors::php_json(&{})?", expr(v)),
        ConsoleE::Central | ConsoleE::CacheRemember { .. } => "()".to_owned(),
        ConsoleE::CacheForget(key) => format!("crate::php_cache::forget(&{}).await?", key_of(key)),
        // The generated enum serializes to its case's PHP value (`#[serde(rename = ..)]`).
        ConsoleE::EnumValue {
            model,
            field,
            nullable: true,
        } => format!(
            "serde_json::to_value(({}).{field}).ok().and_then(|cognate_v| cognate_v.as_str().map(str::to_owned))",
            expr(model)
        ),
        ConsoleE::EnumValue { model, field, .. } => format!(
            "serde_json::to_value(({}).{field}).ok().and_then(|cognate_v| cognate_v.as_str().map(str::to_owned)).unwrap_or_default()",
            expr(model)
        ),
        ConsoleE::ObjEntries { value, iface, key } => {
            let conv = format!(
                "crate::services::{}::dyn_{}",
                iface.module,
                names::snake(&iface.name)
            );
            let k = match key {
                EntryKey::Text => {
                    "match cognate_k { crate::php_rt::Key::Str(s) => s.to_string_lossy(), crate::php_rt::Key::Int(i) => i.to_string() }"
                }
                EntryKey::Int => {
                    "match cognate_k { crate::php_rt::Key::Int(i) => *i, crate::php_rt::Key::Str(_) => return Err(crate::php::not_translated(\"a string key where the docblock gives integers isn't translated\")) }"
                }
                EntryKey::None => "()",
            };
            format!(
                "{{ let cognate_all = {}; let mut cognate_out = Vec::new(); match cognate_all.as_array() {{ Some(cognate_a) => {{ for (cognate_k, cognate_v) in cognate_a.iter() {{ cognate_out.push(({k}, {conv}(cognate_v).map_err(crate::errors::Exception::php)?)); }} }} None => return Err(crate::errors::Exception::app(&[\"ErrorException\", \"Exception\", \"Throwable\"], format!(\"foreach() argument must be of type array|object, {{}} given\", cognate_all.type_name()), Vec::new())), }} cognate_out }}",
                expr(value)
            )
        }
        ConsoleE::EntryPart(var, i) => format!("{}.{i}", names::ident(var)),
        ConsoleE::Random { list, keyed } => {
            let pick = format!("crate::php::random_pick(&{})?", owned(list));
            if *keyed { format!("{pick}.1") } else { pick }
        }
        ConsoleE::GroupBy { list, field, .. } => format!(
            "crate::php::group_by({}, |cognate_m| crate::php::json_finite(&cognate_m.{field}))?",
            owned(list)
        ),
        ConsoleE::GroupGet { groups, key } => format!(
            "crate::php::keyed_get(&{}, {})?.unwrap_or_default()",
            expr(groups),
            expr(key)
        ),
        ConsoleE::PackageWrite {
            service,
            method,
            args,
            model,
            key_field,
            int_key,
        } => {
            let key = if *int_key {
                "cognate_key.as_i64().ok_or_else(|| laravel::abort_with(500, \"cognate: the PHP app's adapter didn't return an integer key\"))?"
            } else {
                "match cognate_key { serde_json::Value::String(s) => s, other => other.to_string() }"
            };
            format!(
                "{{ let cognate_key = crate::bridge::call({}, {}, {}).await?; let cognate_key = {key}; {model}::query().filter({model}::{key_field}.eq(cognate_key)).first().await?.ok_or_else(|| laravel::abort_with(500, \"cognate: the row the PHP app wrote through the bridge isn't in the database\"))? }}",
                names::string_literal(service),
                names::string_literal(method),
                json(args)
            )
        }
        ConsoleE::SortBy { list, keyed, field } => {
            let pairs = if *keyed {
                owned(list)
            } else {
                format!("crate::php::with_positions({})", owned(list))
            };
            format!("crate::php::sort_by_int({pairs}, |cognate_m| i64::from(cognate_m.{field}))")
        }
    }
}

/// A cache key: the variable the rule bound it to, borrowed as it is.
pub fn key_of(e: &crate::body::E) -> String {
    match e {
        crate::body::E::Var(name, _) => names::ident(name),
        other => expr(other),
    }
}

/// A list as an owned value: a variable's copy (the code may read it again).
fn owned(e: &crate::body::E) -> String {
    match e {
        crate::body::E::Var(..) => format!("{}.clone()", expr(e)),
        _ => expr(e),
    }
}
