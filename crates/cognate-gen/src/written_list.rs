//! `in_array($value, $list)` without `strict`, where the list is known when PHP compiles the file.
//!
//! PHP's optimizer (opcache) turns that call into a look-up of the text's bytes when every value
//! of the list is a text, none of them written as an array key's integer is (`'1'`, `'-5'`). So
//! `in_array('10', ['1e1'])` is false with opcache and true without it, and the same goes for
//! `'1.5'`, `'01'`, `' 1'` and any other number written another way. The list may reach the call
//! through a variable, a constant of the class or a method PHP inlines. A list that arrives as an
//! argument, and `array_search()`, always compare with `==`.

use crate::php::{self, Expr};

/// The gap such a call is.
pub(crate) const GAP: &str = "in_array() without strict in a written list of numbers as text";

/// Its evidence.
pub(crate) const EVIDENCE: &str =
    "PHP compares such a list's texts byte by byte with opcache, and as numbers without it";

/// A value of a list, as far as the source tells.
#[derive(Clone, Copy, PartialEq)]
enum Item {
    /// Not a text, or a text written as an array key's integer: PHP keeps `==`.
    Keeps,
    /// A number written another way.
    Number,
    Word,
    Unknown,
}

/// Whether PHP's answer for `in_array($value, $list)` without `strict` depends on opcache.
/// `numbers` says whether the call's file writes a text that is a number another way
/// ([`writes_numbers`]): asked when the list itself isn't written in the call. `text` says whether
/// a value the source doesn't tell may be a text: an object or a number keeps `==`.
pub(crate) fn depends_on_opcache(
    list: &Expr,
    text: impl Fn(&Expr) -> bool,
    numbers: impl FnOnce() -> bool,
) -> bool {
    let items = match list {
        Expr::Array(items) => items,
        // What a request, a query or a property holds isn't known when the file is compiled.
        Expr::MethodCall { object, .. } if !this(object) => return false,
        Expr::Prop { .. } => return false,
        _ => return numbers(),
    };
    let kinds: Vec<Item> = items
        .iter()
        .map(|i| {
            if i.spread {
                return Item::Unknown;
            }
            match item(&i.value) {
                Item::Unknown if !text(&i.value) => Item::Keeps,
                known => known,
            }
        })
        .collect();
    // A later value may take an earlier one's key.
    let all_kept = items.iter().all(|i| i.key.is_none());
    if all_kept && kinds.contains(&Item::Keeps) {
        false
    } else if kinds.contains(&Item::Number) {
        true
    } else {
        kinds.contains(&Item::Unknown) && numbers()
    }
}

fn this(e: &Expr) -> bool {
    matches!(e, Expr::Var(v) if v == "this")
}

fn item(e: &Expr) -> Item {
    match e {
        Expr::Str(s) if number(s) => Item::Number,
        Expr::Str(s) if s.parse::<i64>().is_ok() => Item::Keeps,
        Expr::Str(_) | Expr::ClassName(_) => Item::Word,
        Expr::Int(_)
        | Expr::Float(_)
        | Expr::Bool(_)
        | Expr::Null
        | Expr::Array(_)
        | Expr::New { .. }
        | Expr::Closure(_) => Item::Keeps,
        Expr::Unary(php::UnOp::Neg | php::UnOp::Plus, x)
            if matches!(**x, Expr::Int(_) | Expr::Float(_)) =>
        {
            Item::Keeps
        }
        _ => Item::Unknown,
    }
}

const SPACE: [char; 6] = [' ', '\t', '\n', '\r', '\x0b', '\x0c'];

/// A text PHP reads as a number (`is_numeric()`) that isn't written as an array key's integer.
fn number(s: &str) -> bool {
    let key = s
        .parse::<i64>()
        .is_ok_and(|n| n != i64::MIN && n.to_string() == s);
    !key && numeric(s.trim_matches(SPACE))
}

fn numeric(s: &str) -> bool {
    let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
    let s = s.strip_prefix(['-', '+']).unwrap_or(s);
    let whole = digits(s);
    let mut rest = &s[whole..];
    if let Some(after) = rest.strip_prefix('.') {
        let part = digits(after);
        if whole + part == 0 {
            return false;
        }
        rest = &after[part..];
    } else if whole == 0 {
        return false;
    }
    let Some(power) = rest.strip_prefix(['e', 'E']) else {
        return rest.is_empty();
    };
    let power = power.strip_prefix(['-', '+']).unwrap_or(power);
    !power.is_empty() && digits(power) == power.len()
}

/// Whether the file writes, anywhere, a text that is a number another way than an array key's.
pub(crate) fn writes_numbers(file: &php::File) -> bool {
    let mut found = false;
    let mut see = |e: &Expr| found |= matches!(e, Expr::Str(s) if number(s));
    let mut function = |f: &php::FunctionLike| {
        for default in f.params.iter().filter_map(|p| p.default.as_ref()) {
            php::visit_expr(default, &mut see);
        }
        for s in &f.body {
            php::visit_stmt(s, &mut see);
        }
    };
    file.functions.iter().for_each(&mut function);
    for c in &file.classes {
        c.methods.iter().for_each(&mut function);
    }
    for c in &file.classes {
        let constants = c.constants.iter().map(|(_, e)| e);
        let cases = c.cases.iter().filter_map(|(_, e)| e.as_ref());
        for e in constants.chain(cases) {
            php::visit_expr(e, &mut see);
        }
    }
    for s in &file.statements {
        php::visit_stmt(s, &mut see);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `depends_on_opcache` for a file that returns the list.
    fn asked(list: &str, numbers: bool) -> bool {
        let file = php::parse(format!("<?php return {list};").as_bytes());
        let text = |e: &Expr| !matches!(e, Expr::Var(v) if v == "object");
        depends_on_opcache(file.returned().unwrap(), text, || numbers)
    }

    #[test]
    fn a_list_of_texts_with_a_number_written_another_way() {
        for list in [
            "['1e1']",
            "['1e1', 'a']",
            "['1.5']",
            "['1.0']",
            "['.5']",
            "['1.']",
            "[' 1']",
            "['1 ']",
            "['1E1']",
            "['01']",
            "['-0']",
            "['+1']",
            "['9223372036854775808']",
            "['1e1', $x]",
            "['a' => '1', 'a' => '1e1']",
        ] {
            assert!(asked(list, false), "{list}");
        }
        for list in [
            "[]",
            "['1', 'a']",
            "['a', '']",
            "['1e1', '1']",
            "['1e1', 1]",
            "['1e1', null]",
            "['1e1', -1]",
            "['-5']",
            "['1e']",
            "['.']",
            "['1x']",
            "['0x1A']",
            "['a', $x]",
            "$list",
            "self::LIST",
            "$this->list()",
        ] {
            assert!(!asked(list, false), "{list}");
        }
    }

    #[test]
    fn a_list_from_elsewhere_in_a_file_that_writes_such_a_number() {
        for list in [
            "$list",
            "self::LIST",
            "$this->list()",
            "['a', $x]",
            "[$x]",
            "[...$x]",
        ] {
            assert!(asked(list, true), "{list}");
        }
        for list in [
            "$request->input('codes')",
            "$this->codes",
            "['1', $x]",
            "['a']",
            "[$object]",
            "['1e1', $object]",
        ] {
            assert!(!asked(list, true), "{list}");
        }
    }

    #[test]
    fn a_number_is_found_wherever_the_file_writes_it() {
        let writes =
            |source: &str| writes_numbers(&php::parse(format!("<?php {source}").as_bytes()));
        for source in [
            "class A { const L = ['1e1']; }",
            "class A { function f() { $l = ['1.5']; } }",
            "class A { function f($l = ['01']) {} }",
            "function f() { return fn () => ' 1'; }",
            "return ['a' => ['1.0']];",
        ] {
            assert!(writes(source), "{source}");
        }
        assert!(!writes(
            "class A { const L = ['1', 'a', 1.5]; function f() { return '-3'; } }"
        ));
    }
}
