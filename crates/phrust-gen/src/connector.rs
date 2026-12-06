//! The connector's routing table, `cognate.routes/1` (docs/connector.md): every route of the PHP
//! app in the order PHP's router tries it, each with a Go regular expression (RE2 syntax) that
//! matches what Laravel's compiled route matches, and the app that owns it.
//!
//! Laravel 13 compiles a route with Symfony's `RouteCompiler` (`Route::toSymfonyRoute`): the URI
//! with `{name?}` turned into `{name}`, the optional parameters as defaults, the `where()`
//! constraints as requirements, the domain as the host pattern. [`compile`] writes the regex the
//! same way (symfony/routing 7.4 `RouteCompiler::compilePattern`, `computeRegexp`,
//! `findNextSeparator`, `Route::sanitizeRequirement`). A constraint is written only from a subset
//! of PCRE whose meaning is the same in PCRE2 with PHP's `u` flag (UTF and Unicode properties) and
//! in RE2 ([`requirement`]); any other constraint makes the route approximate: its parameters
//! match anything, a superset, and the connector sends what it matches to PHP. So is a route
//! Symfony refuses to compile: PHP answers it with its own error.
//!
//! [`table`] decides the owners: the target owns a route only when the target's report says it
//! generated the route in full and doesn't forward it; PHP owns everything else. A placement file
//! (`cognate.placement/1`) may move a route to PHP, or give the target a route it registered with
//! gaps; it never gives the target a route the target didn't register.
//!
//! A throttled route (`throttle:..`, `ThrottleRequests`) stays PHP's whatever the report says: the
//! generated app counts its requests in a limiter of its own, not in PHP's cache, so a route group
//! split across the two would allow twice the limit. A placement can't move one either. The
//! throttle is read from php-facts' `middleware_expanded` (groups and aliases resolved); with
//! php-facts from before that field, a route that names a group or an alias may hide one, so it
//! is PHP's too ("throttle unknown").

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::Value;

use crate::facts::PhpRoute;
use crate::{Error, Result};

/// The table's format.
pub const FORMAT: &str = "cognate.routes/1";

/// The placement file's format.
pub const PLACEMENT_FORMAT: &str = "cognate.placement/1";

/// The owner of everything a generated app doesn't own.
pub const PHP: &str = "php";

/// Symfony's `RouteCompiler::SEPARATORS`.
const SEPARATORS: &str = "/,;.:-_~+*=@|";

/// Symfony's `RouteCompiler::VARIABLE_MAXIMUM_LENGTH`, in bytes.
const VARIABLE_MAXIMUM_LENGTH: usize = 32;

/// The largest counted repeat RE2 takes (`{n,m}` with n, m <= 1000).
const MAX_REPEAT: u32 = 1000;

/// What matches anything, slashes and line ends included.
const ANYTHING: &str = "(?s)^.*$";

/// The route's ID in the table: what Laravel's `RouteCollection` files it under (its methods,
/// domain and URI). `GET|HEAD notes/{note}`, `GET|HEAD //{account}.example.com/dashboard`.
pub fn route_id(methods: &[String], domain: Option<&str>, uri: &str) -> String {
    match domain {
        Some(domain) => format!("{} //{domain}/{uri}", methods.join("|")),
        None => format!("{} {uri}", methods.join("|")),
    }
}

/// A route's regexes for the connector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compiled {
    /// The path's regex, against `rawurldecode()` of the path without trailing slashes.
    pub regex: String,
    /// The host's regex, against the lowercased host without its port.
    pub host_regex: Option<String>,
    /// Why the regexes match more than PHP's do, when they do (then they are a superset).
    pub approx: Vec<String>,
}

/// Compiles a route as Laravel does (`Route::toSymfonyRoute()->compile()`), into RE2.
pub fn compile(uri: &str, domain: Option<&str>, wheres: &BTreeMap<String, String>) -> Compiled {
    let refused = |why: String| Compiled {
        regex: ANYTHING.to_owned(),
        host_regex: None,
        approx: vec![format!(
            "{why}: Symfony refuses to compile the route, so PHP answers every request that reaches it"
        )],
    };
    // `Route::sanitizeRequirement`, for every `where()` (the route's constructor checks them all).
    let mut requirements = BTreeMap::new();
    for (name, regex) in wheres {
        let sanitized = sanitize_requirement(regex);
        if sanitized.is_empty() {
            return refused(format!("the `where('{name}')` constraint is empty"));
        }
        requirements.insert(name.clone(), sanitized);
    }
    // Laravel: `{name?}` is `{name}` with a default (`getOptionalParameterNames`, ASCII `\w`).
    let (path, optionals) = laravel_optionals(uri);
    if inline_extras(&path) || domain.is_some_and(inline_extras) {
        return Compiled {
            regex: ANYTHING.to_owned(),
            host_regex: None,
            approx: vec![
                "a placeholder with an inline default, requirement or mapping (`{x<..>}`, `{x?..}`, `{x:..}`)".to_owned(),
            ],
        };
    }
    if php_trim(&path) != path {
        return refused("the URI has leading or trailing whitespace".to_owned());
    }
    let pattern = format!("/{}", path.trim_start_matches('/'));
    let mut approx = Vec::new();
    let host_regex = match domain.filter(|d| !d.is_empty()) {
        Some(host) => match compile_pattern(host, true, &requirements, &BTreeSet::new()) {
            Ok((regex, why)) => {
                approx.extend(why);
                Some(regex)
            }
            Err(why) => return refused(why),
        },
        None => None,
    };
    let regex = match compile_pattern(&pattern, false, &requirements, &optionals) {
        Ok((regex, why)) => {
            approx.extend(why);
            regex
        }
        Err(why) => return refused(why),
    };
    Compiled {
        regex,
        host_regex,
        approx,
    }
}

/// `Route::sanitizeRequirement`: a leading `^` or `\A`, a trailing `$` or `\z` removed.
fn sanitize_requirement(regex: &str) -> String {
    let mut r = regex;
    if let Some(rest) = r.strip_prefix('^') {
        r = rest;
    } else if let Some(rest) = r.strip_prefix("\\A") {
        r = rest;
    }
    if let Some(rest) = r.strip_suffix('$') {
        r = rest;
    } else if r.len() >= 2
        && r.rfind("\\z") == Some(r.len() - 2)
        && r.find("\\z") == Some(r.len() - 2)
    {
        r = &r[..r.len() - 2];
    }
    r.to_owned()
}

/// Laravel's optional parameters: `preg_match_all('/\{(\w+?)\?\}/')` names, and the URI with
/// each `{name?}` written `{name}`.
fn laravel_optionals(uri: &str) -> (String, BTreeSet<String>) {
    let mut out = String::new();
    let mut names = BTreeSet::new();
    let mut rest = uri;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let name_len = after
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
            .count();
        if name_len > 0 && after[name_len..].starts_with("?}") {
            let name = &after[..name_len];
            out.push('{');
            out.push_str(name);
            out.push('}');
            names.insert(name.to_owned());
            rest = &after[name_len + 2..];
        } else {
            out.push('{');
            rest = after;
        }
    }
    out.push_str(rest);
    (out, names)
}

/// Whether Symfony's `Route::extractInlineDefaultsAndRequirements` would rewrite a placeholder:
/// one with `:`, `<..>` or `?` inside its braces.
fn inline_extras(pattern: &str) -> bool {
    if !pattern.contains(['?', '<', ':']) {
        return false;
    }
    let mut rest = pattern;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else {
            return false;
        };
        if after[..close].contains(['?', '<', ':', '>']) {
            return true;
        }
        rest = &after[close + 1..];
    }
    false
}

/// PHP's `trim()` with its default characters.
fn php_trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\n', '\r', '\0', '\x0B'])
}

/// A placeholder's name character: Symfony's `[\w\x80-\xFF]` without the `u` flag.
fn name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || !c.is_ascii()
}

/// Symfony's `#\{(!)?([\w\x80-\xFF]+)\}#` over a pattern: (start, end, important, name).
fn placeholders(pattern: &str, allow_important: bool) -> Vec<(usize, usize, bool, String)> {
    let mut found = Vec::new();
    let mut i = 0;
    while let Some(open) = pattern[i..].find('{').map(|o| o + i) {
        let mut j = open + 1;
        let important = allow_important && pattern[j..].starts_with('!');
        if important {
            j += 1;
        }
        let name: String = pattern[j..].chars().take_while(|c| name_char(*c)).collect();
        let end = j + name.len();
        if !name.is_empty() && pattern[end..].starts_with('}') {
            found.push((open, end + 1, important, name));
            i = end + 1;
        } else {
            i = open + 1;
        }
    }
    found
}

/// Symfony's `findNextSeparator`: the first static character after a placeholder, with every
/// plain placeholder removed first, when it is a separator.
fn next_separator(following: &str) -> Option<char> {
    if following.is_empty() {
        return None;
    }
    let mut stripped = String::new();
    let mut at = 0;
    for (start, end, _, _) in placeholders(following, false) {
        stripped.push_str(&following[at..start]);
        at = end;
    }
    stripped.push_str(&following[at..]);
    stripped.chars().next().filter(|c| SEPARATORS.contains(*c))
}

/// PHP's `preg_quote()` (no delimiter), for RE2: the same backslashes, which RE2 reads as
/// literals, except before `<` and `>`, which neither PCRE nor RE2 treats specially.
fn preg_quote(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if ".\\+*?[^]$(){}=!|:-#".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

enum Token {
    Text(String),
    Var {
        separator: Option<char>,
        regex: String,
        name: String,
        important: bool,
    },
}

/// `RouteCompiler::compilePattern`, for RE2: the regex and why it is a superset, if it is; an
/// error when Symfony throws.
fn compile_pattern(
    pattern: &str,
    is_host: bool,
    requirements: &BTreeMap<String, String>,
    optionals: &BTreeSet<String>,
) -> std::result::Result<(String, Vec<String>), String> {
    let default_separator = if is_host { '.' } else { '/' };
    let mut tokens = Vec::new();
    let mut variables: Vec<String> = Vec::new();
    let mut approx = Vec::new();
    let mut pos = 0;
    for (start, end, important, name) in placeholders(pattern, true) {
        let preceding = &pattern[pos..start];
        pos = end;
        let preceding_char = preceding.chars().last();
        let separator = preceding_char.filter(|c| SEPARATORS.contains(*c));
        if name.starts_with(|c: char| c.is_ascii_digit()) {
            return Err(format!("the placeholder `{{{name}}}` starts with a digit"));
        }
        if variables.contains(&name) {
            return Err(format!(
                "the placeholder `{{{name}}}` appears more than once"
            ));
        }
        if name.len() > VARIABLE_MAXIMUM_LENGTH {
            return Err(format!(
                "the placeholder `{{{name}}}` is longer than {VARIABLE_MAXIMUM_LENGTH} bytes"
            ));
        }
        match separator {
            Some(c) if preceding.len() > c.len_utf8() => {
                tokens.push(Token::Text(
                    preceding[..preceding.len() - c.len_utf8()].to_owned(),
                ));
            }
            Some(_) => {}
            None if !preceding.is_empty() => tokens.push(Token::Text(preceding.to_owned())),
            None => {}
        }
        let regex = match requirements.get(&name) {
            Some(requirement) => match self::requirement(requirement) {
                Ok(re2) => re2,
                Err(why) => {
                    approx.push(format!(
                        "the `where('{name}', '{requirement}')` constraint: {why}"
                    ));
                    "(?s:.*)".to_owned()
                }
            },
            None => {
                let next = next_separator(&pattern[pos..]);
                let mut class = format!("[^{}", preg_quote(&default_separator.to_string()));
                if let Some(next) = next.filter(|n| *n != default_separator) {
                    class.push_str(&preg_quote(&next.to_string()));
                }
                class.push_str("]+");
                class
            }
        };
        tokens.push(Token::Var {
            separator,
            regex,
            name: name.clone(),
            important,
        });
        variables.push(name);
    }
    if pos < pattern.len() {
        tokens.push(Token::Text(pattern[pos..].to_owned()));
    }
    if !is_host && variables.iter().any(|v| v == "_fragment") {
        return Err("a path placeholder named `_fragment`".to_owned());
    }

    // The first optional token: trailing variables that aren't important and have a default.
    let mut first_optional = usize::MAX;
    if !is_host {
        for (i, token) in tokens.iter().enumerate().rev() {
            match token {
                Token::Var {
                    name, important, ..
                } if !important && optionals.contains(name) => first_optional = i,
                _ => break,
            }
        }
    }

    let n = tokens.len();
    let mut regex = String::new();
    for (i, token) in tokens.iter().enumerate() {
        match token {
            Token::Text(text) => regex.push_str(&preg_quote(text)),
            Token::Var {
                separator,
                regex: re,
                ..
            } => {
                let separator = separator
                    .map(|c| preg_quote(&c.to_string()))
                    .unwrap_or_default();
                if i == 0 && first_optional == 0 {
                    regex.push_str(&format!("{separator}(?:{re})?"));
                    continue;
                }
                let mut part = format!("{separator}(?:{re})");
                if i >= first_optional {
                    part = format!("(?:{part}");
                    if i == n - 1 {
                        let closing = n - first_optional - usize::from(first_optional == 0);
                        part.push_str(&")?".repeat(closing));
                    }
                }
                regex.push_str(&part);
            }
        }
    }
    let flags = if is_host { "(?is)" } else { "(?s)" };
    let regex = format!("{flags}^{regex}$");
    if regex::Regex::new(&regex).is_err() {
        return Ok((
            ANYTHING.to_owned(),
            vec![format!("the compiled regex `{regex}` doesn't compile")],
        ));
    }
    if is_host && !regex.is_ascii() {
        return Ok((
            ANYTHING.to_owned(),
            vec![
                "a domain pattern outside ASCII (PHP's case-insensitive match isn't RE2's there)"
                    .to_owned(),
            ],
        ));
    }
    Ok((regex, approx))
}

/// A `where()` constraint, sanitized, in RE2 syntax with the same meaning as in PCRE2 with PHP's
/// `u` flag, or why it can't be written so. Only this subset passes: literals, `.`, `^`, `$`,
/// groups (capturing, named or `(?:`, all written `(?:`), alternation, the quantifiers `*` `+`
/// `?` `{n}` `{n,}` `{n,m}` (n, m <= 1000) greedy or lazy, character classes of characters and
/// ranges, and the escapes of ASCII punctuation, `\n` `\r` `\t` `\f`, `\d` and `\D` (Unicode
/// decimal digits under PHP's `u` flag: `\p{Nd}`).
pub fn requirement(regex: &str) -> std::result::Result<String, String> {
    let chars: Vec<char> = regex.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let mut depth = 0usize;
    // Whether the last item can take a quantifier.
    let mut atom = false;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        match c {
            '\\' => {
                let Some(&n) = chars.get(i) else {
                    return Err("a trailing backslash".to_owned());
                };
                i += 1;
                out.push_str(&escape(n, false)?);
                atom = true;
            }
            '.' => {
                out.push('.');
                atom = true;
            }
            '^' | '$' => {
                out.push(c);
                atom = false;
            }
            '(' => {
                if chars.get(i) == Some(&'*') {
                    return Err("a `(*` verb".to_owned());
                }
                if chars.get(i) == Some(&'?') {
                    i += 1;
                    i = group_opening(&chars, i)?;
                }
                out.push_str("(?:");
                depth += 1;
                atom = false;
            }
            ')' => {
                if depth == 0 {
                    return Err("an unmatched `)`".to_owned());
                }
                depth -= 1;
                out.push(')');
                atom = true;
            }
            '|' => {
                out.push('|');
                atom = false;
            }
            '*' | '+' | '?' => {
                if !atom {
                    return Err(format!("a `{c}` with nothing to repeat"));
                }
                out.push(c);
                i = quantifier_mode(&chars, i, &mut out)?;
                atom = false;
            }
            '{' => {
                let Some((text, next)) = counted_repeat(&chars, i) else {
                    return Err(
                        "a `{` that isn't a counted repeat `{n}`, `{n,}` or `{n,m}`".to_owned()
                    );
                };
                if !atom {
                    return Err("a counted repeat with nothing to repeat".to_owned());
                }
                out.push_str(&text);
                i = quantifier_mode(&chars, next, &mut out)?;
                atom = false;
            }
            '}' | ']' => {
                out.push('\\');
                out.push(c);
                atom = true;
            }
            '[' => {
                let (class, next) = class(&chars, i)?;
                out.push_str(&class);
                i = next;
                atom = true;
            }
            c => {
                out.push(c);
                atom = true;
            }
        }
    }
    if depth != 0 {
        return Err("an unclosed `(`".to_owned());
    }
    Ok(out)
}

/// After `(?`: only `:` and the names of capturing groups (`P<name>`, `<name>`, `'name'`), which
/// Symfony turns into `(?:` anyway. Returns the index after the opening.
fn group_opening(chars: &[char], i: usize) -> std::result::Result<usize, String> {
    let name_end = |from: usize, close: char| -> Option<usize> {
        let mut j = from;
        if !chars
            .get(j)
            .is_some_and(|c| c.is_ascii_alphabetic() || *c == '_')
        {
            return None;
        }
        while chars
            .get(j)
            .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_')
        {
            j += 1;
        }
        (chars.get(j) == Some(&close)).then_some(j + 1)
    };
    match chars.get(i) {
        Some(':') => Ok(i + 1),
        Some('P') if chars.get(i + 1) == Some(&'<') => {
            name_end(i + 2, '>').ok_or_else(|| "a `(?P` group".to_owned())
        }
        Some('<') => name_end(i + 1, '>').ok_or_else(|| "a look-behind `(?<`".to_owned()),
        Some('\'') => name_end(i + 1, '\'').ok_or_else(|| "a `(?'` group".to_owned()),
        Some(other) => Err(format!(
            "a `(?{other}` group (look-around, flags, atomic, ...)"
        )),
        None => Err("an unclosed `(?`".to_owned()),
    }
}

/// After a quantifier: `?` makes it lazy (kept), `+` possessive (refused).
fn quantifier_mode(
    chars: &[char],
    i: usize,
    out: &mut String,
) -> std::result::Result<usize, String> {
    match chars.get(i) {
        Some('?') => {
            out.push('?');
            Ok(i + 1)
        }
        Some('+') => Err("a possessive quantifier".to_owned()),
        Some('*' | '{') => Err("a quantifier after a quantifier".to_owned()),
        _ => Ok(i),
    }
}

/// `{n}`, `{n,}` or `{n,m}` at `i` (after the `{`), with n <= m <= 1000: the text and the index
/// after it.
fn counted_repeat(chars: &[char], i: usize) -> Option<(String, usize)> {
    let close = chars[i..].iter().position(|c| *c == '}')? + i;
    let inner: String = chars[i..close].iter().collect();
    let (low, high) = match inner.split_once(',') {
        Some((low, high)) => (low, Some(high)),
        None => (inner.as_str(), None),
    };
    let number = |s: &str| -> Option<u32> {
        (!s.is_empty() && s.len() <= 4 && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse().ok())
            .flatten()
    };
    let low = number(low)?;
    if low > MAX_REPEAT {
        return None;
    }
    if let Some(high) = high
        && !high.is_empty()
    {
        let high = number(high)?;
        if high > MAX_REPEAT || high < low {
            return None;
        }
    }
    Some((format!("{{{inner}}}"), close + 1))
}

/// An escape `\n` in the requirement (in a class or not), in RE2.
fn escape(n: char, in_class: bool) -> std::result::Result<String, String> {
    match n {
        'd' => Ok("\\p{Nd}".to_owned()),
        'D' => Ok("\\P{Nd}".to_owned()),
        'n' | 'r' | 't' | 'f' => Ok(format!("\\{n}")),
        c if c.is_ascii_punctuation() => Ok(format!("\\{c}")),
        c if in_class && c == 'b' => Err("`\\b` in a class".to_owned()),
        c => Err(format!("the escape `\\{c}`")),
    }
}

enum ClassItem {
    Char(char),
    Escape(String),
    Dash,
}

/// A character class at `i` (after the `[`): RE2 text and the index after the `]`.
fn class(chars: &[char], mut i: usize) -> std::result::Result<(String, usize), String> {
    let mut out = String::from("[");
    if chars.get(i) == Some(&'^') {
        out.push('^');
        i += 1;
    }
    if chars.get(i) == Some(&']') {
        return Err("a `]` first in a class".to_owned());
    }
    let mut items = Vec::new();
    loop {
        let Some(&c) = chars.get(i) else {
            return Err("an unclosed `[`".to_owned());
        };
        i += 1;
        match c {
            ']' => break,
            '[' => return Err("a `[` in a class (POSIX class or nesting)".to_owned()),
            '-' => items.push(ClassItem::Dash),
            '\\' => {
                let Some(&n) = chars.get(i) else {
                    return Err("an unclosed `[`".to_owned());
                };
                i += 1;
                match n {
                    'd' | 'D' => items.push(ClassItem::Escape(escape(n, true)?)),
                    'n' => items.push(ClassItem::Char('\n')),
                    'r' => items.push(ClassItem::Char('\r')),
                    't' => items.push(ClassItem::Char('\t')),
                    'f' => items.push(ClassItem::Char('\x0C')),
                    n if n.is_ascii_punctuation() => items.push(ClassItem::Char(n)),
                    n => return Err(format!("the escape `\\{n}` in a class")),
                }
            }
            c => items.push(ClassItem::Char(c)),
        }
    }
    if items.is_empty() {
        return Err("an empty class".to_owned());
    }
    let last = items.len() - 1;
    let mut k = 0;
    while k < items.len() {
        match (&items[k], items.get(k + 1), items.get(k + 2)) {
            (ClassItem::Char(a), Some(ClassItem::Dash), Some(ClassItem::Char(b))) => {
                if a > b {
                    return Err(format!("the range `{a}-{b}` is out of order"));
                }
                out.push_str(&class_char(*a));
                out.push('-');
                out.push_str(&class_char(*b));
                k += 3;
            }
            (ClassItem::Char(a), _, _) => {
                out.push_str(&class_char(*a));
                k += 1;
            }
            (ClassItem::Escape(e), Some(ClassItem::Dash), _) if k + 1 != last => {
                return Err(format!("a range from `{e}`"));
            }
            (ClassItem::Escape(e), _, _) => {
                out.push_str(e);
                k += 1;
            }
            (ClassItem::Dash, _, _) if k == 0 || k == last => {
                out.push_str("\\-");
                k += 1;
            }
            (ClassItem::Dash, _, _) => return Err("a `-` that isn't a range".to_owned()),
        }
    }
    out.push(']');
    Ok((out, i))
}

/// A character in an RE2 class.
fn class_char(c: char) -> String {
    match c {
        '\\' | ']' | '[' | '^' | '-' => format!("\\{c}"),
        '\n' => "\\n".to_owned(),
        '\r' => "\\r".to_owned(),
        '\t' => "\\t".to_owned(),
        '\x0C' => "\\f".to_owned(),
        c => c.to_string(),
    }
}

/// One route of the table.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Route {
    pub id: String,
    pub order: usize,
    pub methods: Vec<String>,
    pub domain: Option<String>,
    pub uri: String,
    /// `http` or `https` when the route is restricted to one.
    pub scheme: Option<String>,
    pub regex: String,
    pub host_regex: Option<String>,
    /// The regexes are a superset of PHP's: what they match goes to PHP.
    pub approx: bool,
    /// The route's middleware starts a session (the `web` group).
    pub session: bool,
    pub owner: String,
    /// Why the owner is PHP, or why the route is approximate.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub why: Vec<String>,
}

/// A package prefix (`http_forward`), whose paths go to PHP before any route is tried.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Prefix {
    pub prefix: String,
    pub owner: String,
}

/// The generator that wrote the table.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Generator {
    pub name: &'static str,
    pub version: &'static str,
}

/// The table as the generator writes it: no addresses, version, digest or signature yet
/// (`cognate-connector table sign` adds them at deploy time).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Table {
    pub format: &'static str,
    pub generator: Generator,
    pub target: String,
    pub prefixes: Vec<Prefix>,
    pub routes: Vec<Route>,
    pub unmatched: &'static str,
}

impl Table {
    /// The table as pretty JSON with a final newline.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default() + "\n"
    }
}

/// What [`table`] reads.
pub struct Inputs<'a> {
    /// php-facts' routes, with the router's order.
    pub routes: &'a [PhpRoute],
    /// The generated app's `phrust/report.json`.
    pub report: &'a Value,
    /// The target's owner name in the table (`rust`).
    pub target: &'a str,
    /// The forwarded package prefixes (the generated app's `PHRUST_BRIDGE_FORWARD`).
    pub forward: &'a [String],
    /// A `cognate.placement/1` document.
    pub placement: Option<&'a Value>,
}

/// Compiles the table. Fails, naming the cause, on anything it can't decide by rule: a route
/// without the router's order, a report of another kind, a placement that names an unknown route
/// or gives the target a route it didn't register.
pub fn table(inputs: &Inputs<'_>) -> Result<Table> {
    if inputs.report["schema"].as_str() != Some(crate::report::SCHEMA) {
        return Err(Error::new(format!(
            "the report isn't a {} report (schema {:?})",
            crate::report::SCHEMA,
            inputs.report["schema"]
        )));
    }
    if !is_owner_name(inputs.target) || inputs.target == PHP {
        return Err(Error::new(format!(
            "`{}` can't own routes: owners are lowercase names other than `php`",
            inputs.target
        )));
    }
    let mut ordered: Vec<&PhpRoute> = Vec::new();
    for r in inputs.routes {
        if r.order.is_none() {
            return Err(Error::new(format!(
                "the route `{}` has no router order: these php-facts are from before the router stage; run php-facts again",
                r.label()
            )));
        }
        ordered.push(r);
    }
    ordered.sort_by_key(|r| r.order);
    if ordered.windows(2).any(|w| w[0].order == w[1].order) {
        return Err(Error::new("two routes share a router order".to_owned()));
    }

    // The target's units, by route label: (status, body), and labels more than one route has.
    let mut units: BTreeMap<String, (String, String)> = BTreeMap::new();
    for u in inputs.report["units"].as_array().into_iter().flatten() {
        if let Some(label) = u["id"].as_str().and_then(|id| id.strip_prefix("route:")) {
            units.insert(
                label.to_owned(),
                (
                    u["status"].as_str().unwrap_or("").to_owned(),
                    u["details"]["body"].as_str().unwrap_or("").to_owned(),
                ),
            );
        }
    }
    let mut labels: BTreeMap<String, usize> = BTreeMap::new();
    for r in &ordered {
        *labels.entry(r.label()).or_default() += 1;
    }
    // Laravel files a route per method under its domain and URI: a later route with the same
    // method, domain and URI replaces an earlier one there, which php-facts doesn't show.
    let mut shared: BTreeMap<(String, String), usize> = BTreeMap::new();
    for r in &ordered {
        for m in &r.methods {
            *shared
                .entry((
                    m.clone(),
                    format!("{}{}", r.domain.as_deref().unwrap_or(""), r.uri),
                ))
                .or_default() += 1;
        }
    }

    let mut routes = Vec::new();
    let mut registered: BTreeMap<String, bool> = BTreeMap::new();
    let mut throttled: BTreeMap<String, String> = BTreeMap::new();
    for r in &ordered {
        let id = route_id(&r.methods, r.domain.as_deref(), &r.uri);
        let compiled = compile(&r.uri, r.domain.as_deref(), &r.wheres);
        let mut why = compiled.approx.clone();
        let mut approx = !compiled.approx.is_empty();
        let scheme = match r.scheme.as_deref() {
            None => None,
            Some(s @ ("http" | "https")) => Some(s.to_owned()),
            Some(other) => {
                approx = true;
                why.push(format!("an unknown scheme restriction `{other}`"));
                None
            }
        };
        let domain_uri = format!("{}{}", r.domain.as_deref().unwrap_or(""), r.uri);
        if r.methods.iter().any(|m| {
            shared
                .get(&(m.clone(), domain_uri.clone()))
                .copied()
                .unwrap_or(0)
                > 1
        }) {
            approx = true;
            why.push(
                "another route has a method, domain and URI of this one: which of them PHP's router keeps for that method isn't in php-facts".to_owned(),
            );
        }
        let label = r.label();
        let unit = units.get(&label);
        let throttle = throttle(r);
        match &throttle {
            Throttle::Limited(limiter) => {
                throttled.insert(id.clone(), format!("throttled by `{limiter}`"));
            }
            Throttle::Unknown(name) => {
                throttled.insert(
                    id.clone(),
                    format!("possibly throttled inside `{name}` (throttle unknown)"),
                );
            }
            Throttle::None => {}
        }
        let (owner, own_why) = if approx {
            (PHP.to_owned(), None)
        } else if let Throttle::Limited(limiter) = &throttle {
            (
                PHP.to_owned(),
                Some(format!(
                    "throttled by `{limiter}`: the {} app's limiter doesn't count in PHP's cache, so the limit would count twice",
                    inputs.target
                )),
            )
        } else if let Throttle::Unknown(name) = &throttle {
            (
                PHP.to_owned(),
                Some(format!(
                    "throttle unknown: these php-facts don't resolve the middleware group or alias `{name}` (no middleware_expanded), which may hold a throttle; run php-facts again"
                )),
            )
        } else if labels.get(&label).copied().unwrap_or(0) > 1 {
            (
                PHP.to_owned(),
                Some(format!(
                    "the report names more than one route `{label}` (different domains)"
                )),
            )
        } else {
            match unit {
                Some((status, body)) if status == "generated" && body != "forwarded" => {
                    (inputs.target.to_owned(), None)
                }
                Some((status, body)) if body == "forwarded" => (
                    PHP.to_owned(),
                    Some(format!("the {} app forwards it ({status})", inputs.target)),
                ),
                Some((status, _)) => (
                    PHP.to_owned(),
                    Some(format!("{status} in the {} app's report", inputs.target)),
                ),
                None => (
                    PHP.to_owned(),
                    Some(format!("not in the {} app's report", inputs.target)),
                ),
            }
        };
        why.extend(own_why);
        registered.insert(
            id.clone(),
            !approx
                && labels.get(&label).copied().unwrap_or(0) == 1
                && unit.is_some_and(|(status, body)| {
                    (status == "generated" || status == "partial") && body != "forwarded"
                }),
        );
        routes.push(Route {
            id,
            order: r.order.unwrap_or_default(),
            methods: r.methods.clone(),
            domain: r.domain.clone(),
            uri: r.uri.clone(),
            scheme,
            regex: compiled.regex,
            host_regex: compiled.host_regex,
            approx,
            session: crate::routes::is_web(&r.middleware),
            owner,
            why,
        });
    }

    if let Some(placement) = inputs.placement {
        apply_placement(
            &mut routes,
            placement,
            inputs.target,
            &registered,
            &throttled,
        )?;
    }

    let mut prefixes = Vec::new();
    for p in inputs.forward {
        let p = p.trim();
        if p.is_empty() {
            continue;
        }
        let valid = p == "{livewire}"
            || (p.starts_with('/')
                && !p.contains(['{', '}', '?', '#', ' '])
                && !p
                    .trim_end_matches('$')
                    .split('/')
                    .any(|s| s == "." || s == ".."));
        if !valid {
            return Err(Error::new(format!(
                "the forwarded prefix `{p}` isn't a path prefix (`/admin`), an exact path (`/up$`) or `{{livewire}}`"
            )));
        }
        prefixes.push(Prefix {
            prefix: p.to_owned(),
            owner: PHP.to_owned(),
        });
    }

    Ok(Table {
        format: FORMAT,
        generator: Generator {
            name: "phrust-gen",
            version: env!("CARGO_PKG_VERSION"),
        },
        target: inputs.target.to_owned(),
        prefixes,
        routes,
        unmatched: PHP,
    })
}

/// What the facts say of a route's rate limiting.
enum Throttle {
    /// A limiter: the middleware that names it.
    Limited(String),
    /// None, with the whole middleware known.
    None,
    /// Not known: php-facts from before `middleware_expanded`, and the route names a group or an
    /// alias (the name) that may hold one.
    Unknown(String),
}

/// A route's throttle: from the resolved middleware when php-facts has it; from the names
/// otherwise, where only fully qualified classes (and inline closures) are known not to hide one.
fn throttle(r: &PhpRoute) -> Throttle {
    if let Some(expanded) = &r.middleware_expanded {
        return throttle_of(expanded).map_or(Throttle::None, Throttle::Limited);
    }
    if let Some(limiter) = throttle_of(&r.middleware) {
        return Throttle::Limited(limiter);
    }
    match r
        .middleware
        .iter()
        .find(|m| !m.contains('\\') && m.as_str() != "Closure")
    {
        Some(name) => Throttle::Unknown(name.clone()),
        None => Throttle::None,
    }
}

/// The rate limiter a route's middleware names: `throttle:60,1`, `throttle:api`, or Laravel's
/// `ThrottleRequests` / `ThrottleRequestsWithRedis` class (with its parameters).
fn throttle_of(middleware: &[String]) -> Option<String> {
    middleware
        .iter()
        .find(|m| {
            let name = m.split(':').next().unwrap_or("");
            name == "throttle"
                || name == "Illuminate\\Routing\\Middleware\\ThrottleRequests"
                || name == "Illuminate\\Routing\\Middleware\\ThrottleRequestsWithRedis"
        })
        .cloned()
}

/// An owner's name: lowercase letters, digits and `-`.
fn is_owner_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// `{"format": "cognate.placement/1", "routes": {"<route id>": "php" | "<target>"}}`.
fn apply_placement(
    routes: &mut [Route],
    placement: &Value,
    target: &str,
    registered: &BTreeMap<String, bool>,
    throttled: &BTreeMap<String, String>,
) -> Result<()> {
    if placement["format"].as_str() != Some(PLACEMENT_FORMAT) {
        return Err(Error::new(format!(
            "the placement isn't {PLACEMENT_FORMAT} (format {:?})",
            placement["format"]
        )));
    }
    if let Some(object) = placement.as_object()
        && let Some(key) = object.keys().find(|k| *k != "format" && *k != "routes")
    {
        return Err(Error::new(format!(
            "the placement has an unknown key `{key}`"
        )));
    }
    let Some(entries) = placement["routes"].as_object() else {
        return Err(Error::new(
            "the placement's `routes` must be an object of route IDs".to_owned(),
        ));
    };
    for (id, owner) in entries {
        let Some(owner) = owner.as_str() else {
            return Err(Error::new(format!(
                "the placement of `{id}` isn't an owner name"
            )));
        };
        let Some(route) = routes.iter_mut().find(|r| &r.id == id) else {
            return Err(Error::new(format!(
                "the placement names `{id}`, which isn't a route of the app"
            )));
        };
        if owner == PHP {
            if route.owner != PHP {
                route.owner = PHP.to_owned();
                route.why.push("placed in PHP".to_owned());
            }
        } else if owner == target {
            if let Some(limiter) = throttled.get(id) {
                return Err(Error::new(format!(
                    "the placement gives `{id}` to {target}, but the route is {limiter}: {target}'s limiter doesn't count in PHP's cache, so routes of that limiter in two apps would allow twice the limit; throttled routes stay PHP's"
                )));
            }
            if !registered.get(id).copied().unwrap_or(false) {
                return Err(Error::new(format!(
                    "the placement gives `{id}` to {target}, which didn't register it (it can only be PHP's)"
                )));
            }
            route.owner = target.to_owned();
            route.why.clear();
            route.why.push(format!("placed in {target}"));
        } else {
            return Err(Error::new(format!(
                "the placement gives `{id}` to `{owner}`: the owners are `php` and `{target}`"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wheres(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn plain_uris_compile_as_symfony_does() {
        let c = compile("things/{thing}", None, &BTreeMap::new());
        assert_eq!(c.regex, "(?s)^/things/(?:[^/]+)$");
        assert!(c.approx.is_empty());
        assert_eq!(compile("/", None, &BTreeMap::new()).regex, "(?s)^/$");
        assert_eq!(
            compile("assets/{component}.css", None, &BTreeMap::new()).regex,
            "(?s)^/assets/(?:[^/\\.]+)\\.css$"
        );
        assert_eq!(
            compile("posts/{post?}", None, &BTreeMap::new()).regex,
            "(?s)^/posts(?:/(?:[^/]+))?$"
        );
        assert_eq!(
            compile("{a?}/{b?}", None, &BTreeMap::new()).regex,
            "(?s)^/(?:[^/]+)?(?:/(?:[^/]+))?$"
        );
    }

    #[test]
    fn hosts_compile_case_insensitive() {
        let c = compile("dashboard", Some("{account}.example.com"), &BTreeMap::new());
        assert_eq!(
            c.host_regex.as_deref(),
            Some("(?is)^(?:[^\\.]+)\\.example\\.com$")
        );
    }

    #[test]
    fn requirements_translate_or_say_why_not() {
        assert_eq!(requirement("[0-9]+").unwrap(), "[0-9]+");
        assert_eq!(requirement("\\d+").unwrap(), "\\p{Nd}+");
        assert_eq!(requirement("(foo|bar)").unwrap(), "(?:foo|bar)");
        assert_eq!(requirement("(?P<y>\\d{4})").unwrap(), "(?:\\p{Nd}{4})");
        assert_eq!(requirement("[a-z\\-_]{2,8}?").unwrap(), "[a-z\\-_]{2,8}?");
        for bad in [
            "\\w+",
            "a++",
            "(?=a)",
            "(?i)a",
            "[[:alpha:]]",
            "a{,3}",
            "a{1001}",
            "\\1",
            "[\\d-z]",
            "(a",
            "a)",
            "*a",
            "a**",
            "[]a]",
            "\\s",
        ] {
            assert!(requirement(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn approximate_routes_match_a_superset() {
        let c = compile("users/{id}", None, &wheres(&[("id", "(?=\\d)\\w+")]));
        assert_eq!(c.regex, "(?s)^/users/(?:(?s:.*))$");
        assert_eq!(c.approx.len(), 1);
        let c = compile("users/{1d}", None, &BTreeMap::new());
        assert_eq!(c.regex, ANYTHING);
        let c = compile("users/{id}", None, &wheres(&[("id", "^$")]));
        assert_eq!(c.regex, ANYTHING);
    }

    /// The shared vectors (php/tests/fixtures/connector-vectors.json), read by the PHP and Go
    /// suites too.
    fn vectors() -> Value {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../php/tests/fixtures/connector-vectors.json"
        );
        serde_json::from_str(&std::fs::read_to_string(path).expect("the shared vectors"))
            .expect("JSON")
    }

    fn facts_route(v: &Value) -> PhpRoute {
        PhpRoute {
            domain: v["domain"].as_str().map(str::to_owned),
            methods: v["methods"]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| m.as_str().unwrap().to_owned())
                .collect(),
            uri: v["uri"].as_str().unwrap().to_owned(),
            name: None,
            action: "Closure".to_owned(),
            middleware: vec!["web".to_owned()],
            path: None,
            wheres: v["wheres"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, w)| (k.clone(), w.as_str().unwrap().to_owned()))
                .collect(),
            order: v["order"].as_u64().map(|o| o as usize),
            excluded_middleware: None,
            scheme: v["scheme"].as_str().map(str::to_owned),
            middleware_expanded: Some(Vec::new()),
        }
    }

    fn report(units: &[(&str, &str, &str)]) -> Value {
        serde_json::json!({
            "schema": crate::report::SCHEMA,
            "units": units.iter().map(|(label, status, body)| serde_json::json!({
                "id": format!("route:{label}"), "status": status, "details": {"body": body},
            })).collect::<Vec<_>>(),
        })
    }

    #[test]
    fn the_vectors_routes_compile_as_the_vectors_say() {
        let v = vectors();
        let routes: Vec<PhpRoute> = v["matching"]["routes"]
            .as_array()
            .unwrap()
            .iter()
            .map(facts_route)
            .collect();
        for (r, expected) in routes
            .iter()
            .zip(v["matching"]["routes"].as_array().unwrap())
        {
            let c = compile(&r.uri, r.domain.as_deref(), &r.wheres);
            let want = &expected["compiled"];
            assert_eq!(c.regex, want["regex"].as_str().unwrap(), "{}", r.label());
            assert_eq!(
                c.host_regex.as_deref(),
                want["host_regex"].as_str(),
                "{}",
                r.label()
            );
            assert_eq!(
                !c.approx.is_empty(),
                want["approx"].as_bool().unwrap(),
                "{}: {:?}",
                r.label(),
                c.approx
            );
            assert_eq!(
                route_id(&r.methods, r.domain.as_deref(), &r.uri),
                expected["id"].as_str().unwrap()
            );
        }
        // Every route generated in full: the table gives each to rust, except the approximate
        // and the shared ones, and keeps the scheme.
        let units: Vec<(String, &str, &str)> = routes
            .iter()
            .map(|r| (r.label(), "generated", "translated"))
            .collect();
        let units: Vec<(&str, &str, &str)> =
            units.iter().map(|(l, s, b)| (l.as_str(), *s, *b)).collect();
        let report = report(&units);
        let table = table(&Inputs {
            routes: &routes,
            report: &report,
            target: "rust",
            forward: &[],
            placement: None,
        })
        .unwrap();
        for ((r, expected), facts) in table
            .routes
            .iter()
            .zip(v["matching"]["routes"].as_array().unwrap())
            .zip(&routes)
        {
            let approx = expected["compiled"]["approx"].as_bool().unwrap()
                || expected["shared"].as_bool().unwrap();
            // Two routes with one label (the domain's dashboard and the plain one) can't be told
            // apart in the report: both stay PHP's.
            let label_shared = routes.iter().filter(|o| o.label() == facts.label()).count() > 1;
            assert_eq!(r.approx, approx, "{}", r.id);
            assert_eq!(
                r.owner,
                if approx || label_shared { PHP } else { "rust" },
                "{}",
                r.id
            );
            assert_eq!(r.scheme.as_deref(), expected["scheme"].as_str(), "{}", r.id);
        }
    }

    fn route(label: &str, order: usize, middleware: &[&str]) -> PhpRoute {
        let (methods, uri) = label.split_once(' ').unwrap();
        PhpRoute {
            domain: None,
            methods: methods.split('|').map(str::to_owned).collect(),
            uri: uri.to_owned(),
            name: None,
            action: "Closure".to_owned(),
            middleware: middleware.iter().map(|m| (*m).to_owned()).collect(),
            path: None,
            wheres: BTreeMap::new(),
            order: Some(order),
            excluded_middleware: None,
            scheme: None,
            middleware_expanded: Some(middleware.iter().map(|m| (*m).to_owned()).collect()),
        }
    }

    fn owners(t: &Table) -> Vec<(&str, &str)> {
        t.routes
            .iter()
            .map(|r| (r.id.as_str(), r.owner.as_str()))
            .collect()
    }

    #[test]
    fn the_target_owns_only_what_it_generated_in_full() {
        let routes = vec![
            route("GET|HEAD notes", 0, &["web"]),
            route("GET|HEAD notes/{note}", 1, &["web", "auth"]),
            route("GET|HEAD admin/panel", 2, &["web"]),
            route("GET|HEAD reports", 3, &["web"]),
            route("POST notes", 4, &["web", "throttle:60,1"]),
            route(
                "GET|HEAD api/stats",
                5,
                &[
                    "api",
                    "Illuminate\\Routing\\Middleware\\ThrottleRequests:api",
                ],
            ),
            route("GET|HEAD unknown", 6, &[]),
        ];
        let report = report(&[
            ("GET|HEAD notes", "generated", "translated"),
            ("GET|HEAD notes/{note}", "partial", "stub"),
            ("GET|HEAD admin/panel", "generated", "forwarded"),
            ("GET|HEAD reports", "kept-in-PHP", ""),
            ("POST notes", "generated", "translated"),
            ("GET|HEAD api/stats", "generated", "translated"),
        ]);
        let forward = vec!["/admin".to_owned(), "{livewire}".to_owned()];
        let run = |placement: Option<&Value>| {
            table(&Inputs {
                routes: &routes,
                report: &report,
                target: "rust",
                forward: &forward,
                placement,
            })
        };
        let t = run(None).unwrap();
        assert_eq!(
            owners(&t),
            vec![
                ("GET|HEAD notes", "rust"),
                ("GET|HEAD notes/{note}", PHP),
                ("GET|HEAD admin/panel", PHP),
                ("GET|HEAD reports", PHP),
                ("POST notes", PHP),
                ("GET|HEAD api/stats", PHP),
                ("GET|HEAD unknown", PHP),
            ]
        );
        assert!(
            t.routes[4].why[0].contains("throttle:60,1"),
            "{:?}",
            t.routes[4].why
        );
        assert!(t.routes[0].session && !t.routes[6].session);
        assert_eq!(t.prefixes.len(), 2);
        assert_eq!(t.format, FORMAT);

        // A placement moves a route to PHP, and gives the target a route it registered with gaps.
        let placement = serde_json::json!({"format": PLACEMENT_FORMAT, "routes": {
            "GET|HEAD notes": "php", "GET|HEAD notes/{note}": "rust",
        }});
        let t = run(Some(&placement)).unwrap();
        assert_eq!(owners(&t)[0], ("GET|HEAD notes", PHP));
        assert_eq!(owners(&t)[1], ("GET|HEAD notes/{note}", "rust"));

        // It never gives the target a route it didn't register, a forwarded one or a throttled
        // one, and names no route the app doesn't have.
        for (id, owner, why) in [
            ("GET|HEAD reports", "rust", "didn't register"),
            ("GET|HEAD admin/panel", "rust", "didn't register"),
            ("POST notes", "rust", "throttle:60,1"),
            ("GET|HEAD api/stats", "rust", "ThrottleRequests:api"),
            ("GET|HEAD nowhere", "php", "isn't a route"),
            ("GET|HEAD notes", "go", "owners are"),
        ] {
            let placement = serde_json::json!({"format": PLACEMENT_FORMAT, "routes": {id: owner}});
            let err = run(Some(&placement)).unwrap_err().to_string();
            assert!(err.contains(why), "{id} -> {owner}: {err}");
        }
    }

    #[test]
    fn a_throttle_is_read_from_the_resolved_middleware_and_unknown_without_it() {
        let mut api = route("GET|HEAD api/stats", 0, &["api"]);
        api.middleware_expanded = Some(vec![
            "Illuminate\\Routing\\Middleware\\SubstituteBindings".to_owned(),
            "Illuminate\\Routing\\Middleware\\ThrottleRequests:api".to_owned(),
        ]);
        let mut known = route("GET|HEAD notes", 1, &["web"]);
        known.middleware_expanded = Some(vec![
            "Illuminate\\Cookie\\Middleware\\EncryptCookies".to_owned(),
            "Illuminate\\Session\\Middleware\\StartSession".to_owned(),
        ]);
        let mut old_group = route("GET|HEAD reports", 2, &["web"]);
        old_group.middleware_expanded = None;
        let mut old_class = route("GET|HEAD feed", 3, &["App\\Http\\Middleware\\Track"]);
        old_class.middleware_expanded = None;
        let mut old_none = route("GET|HEAD ping", 4, &[]);
        old_none.middleware_expanded = None;
        let routes = vec![api, known, old_group, old_class, old_none];
        let units: Vec<String> = routes.iter().map(PhpRoute::label).collect();
        let units: Vec<(&str, &str, &str)> = units
            .iter()
            .map(|l| (l.as_str(), "generated", "translated"))
            .collect();
        let report = report(&units);
        let run = |placement: Option<&Value>| {
            table(&Inputs {
                routes: &routes,
                report: &report,
                target: "rust",
                forward: &[],
                placement,
            })
        };
        let t = run(None).unwrap();
        assert_eq!(
            owners(&t),
            vec![
                ("GET|HEAD api/stats", PHP),
                ("GET|HEAD notes", "rust"),
                ("GET|HEAD reports", PHP),
                ("GET|HEAD feed", "rust"),
                ("GET|HEAD ping", "rust"),
            ]
        );
        assert!(
            t.routes[0].why[0].contains("ThrottleRequests:api"),
            "{:?}",
            t.routes[0].why
        );
        assert!(
            t.routes[2].why[0].starts_with("throttle unknown"),
            "{:?}",
            t.routes[2].why
        );
        let placement =
            serde_json::json!({"format": PLACEMENT_FORMAT, "routes": {"GET|HEAD reports": "rust"}});
        let err = run(Some(&placement)).unwrap_err().to_string();
        assert!(err.contains("throttle unknown"), "{err}");
    }

    #[test]
    fn what_the_compiler_cant_decide_is_an_error() {
        let mut routes = vec![route("GET|HEAD a", 0, &[])];
        routes[0].order = None;
        let report = report(&[]);
        let err = table(&Inputs {
            routes: &routes,
            report: &report,
            target: "rust",
            forward: &[],
            placement: None,
        })
        .unwrap_err();
        assert!(err.to_string().contains("router order"), "{err}");
        let routes = vec![route("GET|HEAD a", 0, &[])];
        for forward in [vec!["admin".to_owned()], vec!["/a/../b".to_owned()]] {
            assert!(
                table(&Inputs {
                    routes: &routes,
                    report: &report,
                    target: "rust",
                    forward: &forward,
                    placement: None,
                })
                .is_err(),
                "{forward:?}"
            );
        }
        let other = serde_json::json!({"schema": "something/1"});
        assert!(
            table(&Inputs {
                routes: &routes,
                report: &other,
                target: "rust",
                forward: &[],
                placement: None,
            })
            .is_err()
        );
    }

    #[test]
    fn php_facts_without_a_scheme_still_load() {
        let facts = serde_json::json!({"laravel": {"routes": [
            {"domain": null, "method": "GET|HEAD", "uri": "a", "action": "Closure", "middleware": ["web"], "wheres": {}, "order": 0},
            {"domain": null, "method": "GET|HEAD", "uri": "b", "action": "Closure", "middleware": ["web"], "wheres": {}, "order": 1, "scheme": "https"},
        ]}});
        let routes = crate::facts::routes_of(&facts);
        assert_eq!(routes[0].scheme, None);
        assert_eq!(routes[1].scheme.as_deref(), Some("https"));
        let report = report(&[("GET|HEAD a", "generated", "translated")]);
        let t = table(&Inputs {
            routes: &routes,
            report: &report,
            target: "rust",
            forward: &[],
            placement: None,
        })
        .unwrap();
        assert_eq!(t.routes[0].scheme, None);
        assert_eq!(t.routes[1].scheme.as_deref(), Some("https"));
    }

    #[test]
    fn sanitize_is_symfonys() {
        assert_eq!(sanitize_requirement("^[0-9]+$"), "[0-9]+");
        assert_eq!(sanitize_requirement("\\A[0-9]+\\z"), "[0-9]+");
        assert_eq!(sanitize_requirement("a\\$"), "a\\");
    }
}
