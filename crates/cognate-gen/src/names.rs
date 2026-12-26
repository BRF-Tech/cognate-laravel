//! Naming: PHP names to Rust identifiers, deterministically.

use std::collections::BTreeSet;

/// Rust keywords (strict and reserved) that can't be plain identifiers.
const KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
    "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "Self", "static", "struct", "super", "trait", "true", "try", "type",
    "typeof", "union", "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

/// `ListPantryItems` -> `list_pantry_items`, `showMenu` -> `show_menu`, `api.docs` -> `api_docs`,
/// `HTTPClient` -> `http_client`. Anything that isn't a letter or digit separates words.
pub fn snake(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if c.is_alphanumeric() {
            if c.is_uppercase() {
                let prev = i.checked_sub(1).map(|p| chars[p]);
                let next = chars.get(i + 1).copied();
                let boundary = match prev {
                    Some(p) if p.is_lowercase() || p.is_ascii_digit() => true,
                    Some(p) if p.is_uppercase() => next.is_some_and(char::is_lowercase),
                    _ => false,
                };
                if boundary && !out.is_empty() && !out.ends_with('_') {
                    out.push('_');
                }
                out.extend(c.to_lowercase());
            } else {
                out.push(c);
            }
        } else if !out.is_empty() && !out.ends_with('_') {
            out.push('_');
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    out
}

/// `pantry_items` -> `PantryItems`, `pantry-of-spices` -> `PantryOfSpices`.
pub fn pascal(name: &str) -> String {
    snake(name)
        .split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(first) => first.to_uppercase().chain(c).collect::<String>(),
                None => String::new(),
            }
        })
        .collect()
}

/// A snake-case Rust identifier for `name`: keywords get a trailing `_`, a leading digit gets a
/// leading `_`, and an empty name becomes `field`.
pub fn ident(name: &str) -> String {
    let mut s = snake(name);
    if s.is_empty() {
        s = "field".to_owned();
    }
    if s.starts_with(|c: char| c.is_ascii_digit()) {
        s.insert(0, '_');
    }
    if !s.is_ascii() {
        s = s
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
    }
    if KEYWORDS.contains(&s.as_str()) {
        s.push('_');
    }
    s
}

/// `key` as a Rust field that Laravel Rust shows as `key`: a keyword is a raw identifier
/// (`r#type`), except the four Rust takes no raw identifier for.
pub(crate) fn shown_ident(key: &str) -> String {
    if KEYWORDS.contains(&key) && !matches!(key, "crate" | "self" | "Self" | "super") {
        format!("r#{key}")
    } else {
        ident(key)
    }
}

/// A PascalCase type name for `name`; a leading digit gets a leading `T`.
pub fn type_name(name: &str) -> String {
    let mut s: String = pascal(name)
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    if s.is_empty() {
        s = "Unnamed".to_owned();
    }
    if s.starts_with(|c: char| c.is_ascii_digit()) {
        s.insert(0, 'T');
    }
    if KEYWORDS.contains(&s.as_str()) {
        s.push('_');
    }
    s
}

/// Whether `name` is usable as is: snake-case ASCII and not a keyword.
pub fn is_plain_ident(name: &str) -> bool {
    ident(name) == name
}

/// The last segment of a PHP class name: `App\Models\Post` -> `Post`.
pub fn basename(fqn: &str) -> &str {
    fqn.rsplit('\\').next().unwrap_or(fqn)
}

/// `name`, or `name_2`, `name_3`, ... when taken; records the result.
pub fn unique(name: String, taken: &mut BTreeSet<String>) -> String {
    if taken.insert(name.clone()) {
        return name;
    }
    let mut n = 2;
    loop {
        let candidate = format!("{name}_{n}");
        if taken.insert(candidate.clone()) {
            return candidate;
        }
        n += 1;
    }
}

/// A Rust string literal for `text` (`"..."`, escaped).
pub fn string_literal(text: &str) -> String {
    format!("{text:?}")
}

/// A raw Rust string literal (`r"..."`, with as many `#` as needed).
pub fn raw_string_literal(text: &str) -> String {
    let mut hashes = String::new();
    while text.contains(&format!("\"{hashes}")) {
        hashes.push('#');
    }
    format!("r{hashes}\"{text}\"{hashes}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cases() {
        assert_eq!(snake("ListPantryItems"), "list_pantry_items");
        assert_eq!(snake("showMenu"), "show_menu");
        assert_eq!(snake("HTTPClient"), "http_client");
        assert_eq!(snake("api.docs"), "api_docs");
        assert_eq!(snake("pantry-of-spices"), "pantry_of_spices");
        assert_eq!(snake("v1Orders"), "v1_orders");
        assert_eq!(pascal("pantry-of-spices"), "PantryOfSpices");
        assert_eq!(ident("type"), "type_");
        assert_eq!(ident("2fa"), "_2fa");
        assert_eq!(shown_ident("type"), "r#type");
        assert_eq!(shown_ident("crate"), "crate_");
        assert_eq!(shown_ident("parent_i_d"), "parent_i_d");
        assert_eq!(type_name("2fa_codes"), "T2faCodes");
        assert_eq!(raw_string_literal(r#"a"b"#), r##"r#"a"b"#"##);
    }

    #[test]
    fn unique_names() {
        let mut taken = BTreeSet::new();
        assert_eq!(unique("a".into(), &mut taken), "a");
        assert_eq!(unique("a".into(), &mut taken), "a_2");
    }
}
