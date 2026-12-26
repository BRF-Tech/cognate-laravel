//! What PHP evaluates only sometimes: the right side of `??`, `?:`, `??=`, `&&` and `||`, the
//! branches of `?:` and `match`, a callback's body. A query, a write or an exception there
//! happens only when PHP comes to it, so a target runs it there too. A value that is already
//! made ([`settled`]) may stand before the choice, which keeps the generated code short.

use super::app::AppE;
use super::{E, Ty};
use crate::php::BinOp;

/// Runtime operations that can't fail and leave nothing behind.
const HARMLESS: &[&str] = &[
    "current_tenant_key",
    "empty_vec",
    "filter_bool",
    "json_has",
    "json_of",
    "json_or",
    "null_json",
    "opt_int_json",
    "opt_int_text_or_empty",
    "opt_json",
    "opt_text_json",
    "opt_text_or_empty",
    "opt_time_json",
    "or_else",
    "sent_or",
    "sent_or_int",
    "sent_or_list",
    "sent_value",
    "time_json",
    "unwrap_or_default",
];

/// Whether the JSON of a value of this type is written without a check: not a float's, which
/// PHP refuses when it is infinite, nor an object's.
fn plain(ty: &Ty) -> bool {
    match ty {
        Ty::Str | Ty::Int | Ty::Bool | Ty::Null | Ty::Json => true,
        Ty::Opt(t) => plain(t),
        _ => false,
    }
}

/// Whether `e` is a value the body already has, a constant or a variable (a column of one):
/// evaluating it when PHP doesn't changes nothing.
pub fn settled(e: &E) -> bool {
    match e {
        E::Str(_)
        | E::Int(_)
        | E::Float(_)
        | E::Bool(_)
        | E::Null
        | E::Var(..)
        | E::SelfField(..)
        | E::Locale
        | E::DefaultLocale => true,
        E::Field(of, _, _) | E::Some(of) => settled(of),
        E::ToJson(x) => settled_json(x),
        E::JsonArray(items) => items.iter().all(settled_json),
        E::JsonObject(items) => items.iter().all(|(_, x)| settled_json(x)),
        E::App(a) => match &**a {
            AppE::RecordField { base, .. } => settled(base),
            AppE::Php {
                op:
                    "json_of" | "opt_json" | "opt_text_json" | "opt_int_json" | "null_json" | "empty_vec",
                args,
            } => args.iter().all(settled_json),
            _ => false,
        },
        _ => false,
    }
}

fn settled_json(e: &E) -> bool {
    match e {
        E::Var(_, ty) => plain(ty),
        E::Field(of, _, ty) => plain(ty) && settled(of),
        e => settled(e),
    }
}

/// Whether nothing tells if `e` ran: it can't fail, writes nothing and calls none of the app's
/// code. A related row it reads is one query more, and a value of the request it reads may be one
/// the generated code refuses.
pub fn unnoticed(e: &E) -> bool {
    free(e, true)
}

/// [`unnoticed`], and without such a read.
pub fn costless(e: &E) -> bool {
    free(e, false)
}

fn free(e: &E, reads: bool) -> bool {
    if settled(e) {
        return true;
    }
    let one = |e: &E| free(e, reads);
    let all = |list: &[E]| list.iter().all(one);
    match e {
        E::Header(_) | E::BearerToken | E::Now | E::Uuid => true,
        E::Input(_) => reads,
        // A key the request may have left out is PHP's error where it is read.
        E::InputField(of, _, ty, _, or_null) => (*or_null || !matches!(ty, Ty::Opt(_))) && one(of),
        E::JsonGet { value, strict, .. } => !strict && one(value),
        E::Field(x, _, _)
        | E::Some(x)
        | E::ToJson(x)
        | E::ToText(x)
        | E::Not(x)
        | E::IsNull(x, _)
        | E::JsonTruthy(x)
        | E::Sha256(x) => one(x),
        E::FieldIsNull { object, .. } => one(object),
        E::JsonArray(items) | E::Format(items) => all(items),
        E::JsonObject(items) => items.iter().all(|(_, x)| one(x)),
        E::Func(name, args) => name != super::redirect::INTENDED && all(args),
        E::Binary(op, l, r, _) => {
            !matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul) && one(l) && one(r)
        }
        E::IfElse(c, a, b) => one(c) && one(a) && one(b),
        E::UnwrapOr(a, b) | E::Elvis(a, b, _) => one(a) && one(b),
        E::Trans {
            key,
            replace,
            locale,
            ..
        } => {
            one(key) && replace.iter().all(|(_, x)| one(x)) && locale.as_deref().is_none_or(one)
        }
        E::App(a) => match &**a {
            AppE::QueryParam(_) | AppE::InputValue(_) => reads,
            AppE::RouteParam(_)
            | AppE::ClientIp
            | AppE::HasAttribute(_)
            | AppE::Attribute { .. }
            | AppE::NoneOf(_) => true,
            AppE::Url(x)
            | AppE::Widen(x, _)
            | AppE::PreferredLanguage(x)
            | AppE::RecordField { base: x, .. }
            | AppE::OptField { of: x, .. }
            | AppE::Loaded { of: x, .. } => one(x),
            AppE::Related { of, .. } => reads && one(of),
            AppE::OptChain { of, body } | AppE::OptThen { of, body } => one(of) && one(body),
            AppE::MatchSome { some, none, .. } => one(some) && one(none),
            AppE::Clock { args, .. } => all(args),
            AppE::Php { op, args } => HARMLESS.contains(op) && all(args),
            _ => false,
        },
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find() -> E {
        E::FindOrFail {
            model: "Note".to_owned(),
            class: "App\\Models\\Note".to_owned(),
            key: Box::new(E::Int(999)),
        }
    }

    #[test]
    fn a_constant_or_a_variable_may_stand_before_the_choice() {
        let name = E::Var("name".to_owned(), Ty::Str);
        assert!(settled(&name));
        assert!(settled(&E::ToJson(Box::new(name))));
        assert!(settled(&E::JsonArray(vec![E::Int(1), E::Null])));
        // The JSON of a float can fail.
        let price = E::Var("price".to_owned(), Ty::Float);
        assert!(settled(&price));
        assert!(!settled(&E::ToJson(Box::new(price))));
    }

    #[test]
    fn a_query_a_failure_or_a_sum_may_not() {
        for e in [
            find(),
            E::Field(Box::new(find()), "id".to_owned(), Ty::Int),
            E::JsonArray(vec![find()]),
            E::Format(vec![E::Str("a".to_owned()), find()]),
            E::Binary(
                BinOp::Add,
                Box::new(E::Var("n".to_owned(), Ty::Int)),
                Box::new(E::Int(1)),
                Ty::Int,
            ),
        ] {
            assert!(!settled(&e), "{e:?}");
            assert!(!unnoticed(&e), "{e:?}");
        }
        assert!(!settled(&E::BearerToken));
        assert!(unnoticed(&E::BearerToken));
    }
}
