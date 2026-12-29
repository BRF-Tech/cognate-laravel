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
//! [`table`] decides the owners, among PHP and one or more generated apps (a Laravel Rust app, a
//! Laravel Go app): an app can own a route only when its report says it generated the route in full
//! and doesn't forward it. Where several can, the first of them has it, in the order they are
//! given; where none can, PHP. A placement file (`cognate.placement/1`) may move a route to PHP or
//! to another app, one that registered it with gaps too; it never gives an app a route the app
//! didn't register.
//!
//! A throttled route (`throttle:..`, `ThrottleRequests`) stays PHP's whatever the report says: the
//! generated app answers 501 on it, because its limiter wouldn't count as PHP's does. A placement
//! can't move one either. The throttle is read from php-facts' `middleware_expanded` (groups and
//! aliases resolved); with php-facts from before that field, a route that names a group or an
//! alias may hide one, so it is PHP's too ("throttle unknown").
//!
//! So does a route that takes the session's lock (`->block()`, `session.block`): the bridge takes none,
//! and two requests of one visitor would run side by side.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::Value;

use crate::facts::PhpRoute;
use crate::route_order;
use crate::{Error, Result};

/// Why a route that takes the session's lock is PHP's.
const SESSION_LOCK: &str = "it takes the session's lock (`->block()`, or `session.block`), and the bridge takes none: PHP runs one visitor's requests one after the other";

/// The table's format.
pub const FORMAT: &str = "cognate.routes/1";

/// The placement file's format.
pub const PLACEMENT_FORMAT: &str = "cognate.placement/1";

/// The owner of everything a generated app doesn't own.
pub const PHP: &str = "php";

/// The owner name of a generated Laravel Rust app. Its router has an order of its own
/// ([`order_pinned`]).
pub const RUST: &str = "rust";

/// The owner name of a generated Laravel Go app, which keeps PHP's order with its own routing.
pub const GO: &str = "go";

/// Symfony's `RouteCompiler::SEPARATORS`.
const SEPARATORS: &str = "/,;.:-_~+*=@|";

/// Symfony's `RouteCompiler::VARIABLE_MAXIMUM_LENGTH`, in bytes.
const VARIABLE_MAXIMUM_LENGTH: usize = 32;

/// The largest counted repeat RE2 takes (`{n,m}` with n, m <= 1000).
const MAX_REPEAT: u32 = 1000;

/// What matches anything, slashes and line ends included.
const ANYTHING: &str = "(?s)^.*$";

/// Stands in a path for the 8 hex digits Livewire computes from `APP_KEY`. The facts write it, and
/// each side of the bridge puts in the running app's value: `cognate::keyed`, `bridge.Keyed` in Go,
/// `ForwardedRequests::keyed` in PHP.
pub const LIVEWIRE_KEY: &str = "@livewire_key@";

/// Stands in a path for a part that is another in every app, computed in a way Cognate doesn't
/// know. Only PHP's router can tell such a route.
pub const APP_KEY: &str = "@app_key@";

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
    let regex = if regex.contains(APP_KEY) {
        approx.push("a part of its path is another in every app".to_owned());
        regex.replace(APP_KEY, "[^/]+")
    } else {
        regex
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

/// A parameter's constraint (a `where()`, or a global `Route::pattern()`, which Laravel merges
/// into the route's constraints when it registers the route) as an RE2 regex that matches the
/// parameter's whole value where PHP's compiled route regex does: the constraint sanitized as
/// Symfony does (`Route::sanitizeRequirement`), then [`requirement`]'s subset, under the `s` flag
/// Symfony compiles with; or why it can't be written so. The Laravel Go target checks a route's
/// parameters with it, and answers a route whose constraint fails here with 501.
pub fn parameter_check(constraint: &str) -> std::result::Result<String, String> {
    value_check(&per_value_constraint(constraint)?)
}

/// A constraint [`per_value_constraint`] gave (a Laravel Rust check carries it) as the RE2 regex
/// the Laravel Go target checks the parameter's whole value with: [`requirement`]'s subset, under
/// the `s` flag Symfony compiles with; or why it can't be written so. Not sanitized again: a
/// second `sanitizeRequirement` would strip what PHP keeps (`a\$` of `a\$$`).
pub fn value_check(constraint: &str) -> std::result::Result<String, String> {
    if let Some(why) = whole_path_assertion(constraint) {
        return Err(why);
    }
    requirement(constraint).map(|re| format!("(?s)^(?:{re})$"))
}

/// A parameter's constraint (a `where()`, or a global `Route::pattern()`) as a check of the
/// parameter's value alone can use it, for both targets: sanitized as Symfony does
/// (`Route::sanitizeRequirement`: one leading `^` or else `\A`, one trailing `$` or else `\z`);
/// or why a check of the value can't decide what PHP's compiled route regex does. PHP puts the
/// constraint inside the whole path's regex (`{^/...(?P<name>CONSTRAINT)...$}sDu`): an assertion
/// left in it reads the whole path there (`^` its start, `$` its end, under the `D` flag), and a
/// word boundary reads the text around the value, where a check of the value reads the value. The
/// route then answers 501 on both targets. Empty once sanitized, Symfony refuses to compile the
/// route; a trailing backslash left by the sanitize (`a\$`) joins the compiled regex's next
/// character, which isn't proven here.
pub fn per_value_constraint(constraint: &str) -> std::result::Result<String, String> {
    let sanitized = sanitize_requirement(constraint);
    if sanitized.is_empty() {
        return Err(
            "it is empty once Symfony strips its anchors (`Route::sanitizeRequirement` throws)"
                .to_owned(),
        );
    }
    if let Some(why) = whole_path_assertion(&sanitized) {
        return Err(why);
    }
    Ok(sanitized)
}

/// The first assertion in a sanitized constraint that reads more than the parameter's value in
/// PHP's compiled route regex, outside a character class and unescaped: `^`, `$`, `\A`, `\z`,
/// `\Z`, `\G`, `\b`, `\B` (and `\<`, `\>`, which Rust's `regex` reads as word boundaries); or a
/// trailing backslash.
fn whole_path_assertion(constraint: &str) -> Option<String> {
    let chars: Vec<char> = constraint.chars().collect();
    let mut i = 0;
    let mut in_class = false;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' {
            let Some(&n) = chars.get(i + 1) else {
                return Some(
                    "a trailing backslash once Symfony strips the trailing `$` (it joins the compiled route regex's next character)"
                        .to_owned(),
                );
            };
            if !in_class && matches!(n, 'A' | 'z' | 'Z' | 'G' | 'b' | 'B' | '<' | '>') {
                return Some(format!(
                    "the assertion `\\{n}`, which PHP's compiled route regex reads against the whole path or the text around the value, not the value"
                ));
            }
            i += 2;
            continue;
        }
        if in_class {
            if c == ']' {
                in_class = false;
            }
        } else if c == '[' {
            in_class = true;
            // A `]` first in the class (after a `^`) is a literal.
            if chars.get(i + 1) == Some(&'^') {
                i += 1;
            }
            if chars.get(i + 1) == Some(&']') {
                i += 1;
            }
        } else if c == '^' || c == '$' {
            return Some(format!(
                "the anchor `{c}` left once Symfony strips the outer ones, which PHP's compiled route regex reads against the whole path, not the value"
            ));
        }
        i += 1;
    }
    None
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
    /// The owner looks at the input first and leaves the requests to PHP whose input only PHP can
    /// judge.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub input: bool,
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
    /// The generated apps' owner names, joined by `+` in their order: `rust`, `go`, `rust+go`.
    pub target: String,
    pub prefixes: Vec<Prefix>,
    pub routes: Vec<Route>,
    pub unmatched: &'static str,
    /// `None`: the apps' php-facts don't say, and files and raw bodies pass on every route.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub forward_guard: Option<ForwardGuard>,
}

impl Table {
    /// The table as pretty JSON with a final newline.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default() + "\n"
    }
}

/// A generated app that may own routes.
pub struct App<'a> {
    /// Its owner name in the table ([`owner_of`] its report).
    pub name: &'a str,
    /// Its `cognate/report.json`.
    pub report: &'a Value,
    /// Its forwarded package prefixes (`COGNATE_BRIDGE_FORWARD`).
    pub forward: &'a [String],
    /// Its `cognate/forward-guard.json`, if it has one.
    pub policy: Option<&'a Value>,
}

/// What the PHP routes read of a request that the check before PHP doesn't let through by itself
/// (docs/bridge.md, "The check before PHP").
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct ForwardGuard {
    /// Request headers.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub headers: BTreeSet<String>,
    /// The routes that read the raw body.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub raw: BTreeSet<String>,
    /// The routes that take files.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub uploads: BTreeSet<String>,
}

/// The lists of all the apps' policies together; `None` when no app has one.
fn forward_guard(apps: &[App<'_>]) -> Option<ForwardGuard> {
    let mut guard = None;
    for policy in apps.iter().filter_map(|app| app.policy) {
        let guard: &mut ForwardGuard = guard.get_or_insert_default();
        for (key, list) in [
            ("headers", &mut guard.headers),
            ("raw", &mut guard.raw),
            ("uploads", &mut guard.uploads),
        ] {
            let entries = policy[key].as_array().into_iter().flatten();
            list.extend(entries.filter_map(Value::as_str).map(str::to_owned));
        }
    }
    guard
}

/// What [`table`] reads.
pub struct Inputs<'a> {
    /// php-facts' routes, with the router's order.
    pub routes: &'a [PhpRoute],
    /// The generated apps. The first that generated a route in full owns it.
    pub apps: &'a [App<'a>],
    /// A `cognate.placement/1` document.
    pub placement: Option<&'a Value>,
}

/// The owner name of the app a report is about: its target's ID without `laravel-`.
///
/// # Errors
///
/// A report of a target the connector has no owner name for.
pub fn owner_of(report: &Value) -> Result<&'static str> {
    let id = report["target"]["id"].as_str();
    let named = id.and_then(|id| id.strip_prefix("laravel-"));
    [RUST, GO]
        .into_iter()
        .find(|name| named == Some(*name))
        .ok_or_else(|| {
            Error::new(format!(
                "the report is of the target {id:?}; the connector knows `laravel-{RUST}` and `laravel-{GO}`"
            ))
        })
}

/// What a generated app's report says of its routes.
struct Generated<'a> {
    name: &'a str,
    /// The route units by label: their status and body.
    units: BTreeMap<String, (String, String)>,
    /// Whose session its `web` routes use: `php` or its `own`.
    session: Option<&'a str>,
    /// The routes whose input it looks at first, by their ID.
    looks: BTreeSet<&'a str>,
    /// The routes its router can't keep in PHP's order, and why.
    pinned: BTreeMap<String, String>,
}

impl<'a> Generated<'a> {
    fn read(app: &App<'a>, ordered: &[&PhpRoute]) -> Result<Generated<'a>> {
        if app.report["schema"].as_str() != Some(crate::report::SCHEMA) {
            return Err(Error::new(format!(
                "the report isn't a {} report (schema {:?})",
                crate::report::SCHEMA,
                app.report["schema"]
            )));
        }
        if !is_owner_name(app.name) || app.name == PHP {
            return Err(Error::new(format!(
                "`{}` can't own routes: owners are lowercase names other than `php`",
                app.name
            )));
        }
        let mut units = BTreeMap::new();
        for u in app.report["units"].as_array().into_iter().flatten() {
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
        Ok(Generated {
            name: app.name,
            units,
            session: app.report["session"].as_str(),
            looks: app
                .report
                .pointer("/routes/php/looked_at")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect(),
            // Laravel Go keeps PHP's order with its own routing; where it can't, the route's unit
            // has the gap.
            pinned: if app.name == RUST {
                order_pinned(ordered, app.name)
            } else {
                BTreeMap::new()
            },
        })
    }

    /// Whether the app can own a route. `limited` says why PHP keeps it whatever the app generated (its
    /// throttle, the session's lock), `single` that
    /// no other route has its label, `approx` that PHP answers what its regex matches.
    fn candidate(
        &self,
        id: &str,
        label: &str,
        limited: Option<&str>,
        single: bool,
        approx: bool,
    ) -> Candidate {
        let name = self.name;
        let unit = self
            .units
            .get(label)
            .map(|(status, body)| (status.as_str(), body.as_str()));
        let pinned = self.pinned.get(id);
        let full = match (pinned, unit) {
            (Some(why), _) => Err(why.clone()),
            (None, Some((_, "forwarded"))) => Err(format!("the {name} app forwards it")),
            (None, Some(("generated", _))) => Ok(()),
            (None, Some((status, _))) => Err(format!("{status} in the {name} app's report")),
            (None, None) => Err(format!("not in the {name} app's report")),
        };
        let registered = matches!(
            unit,
            Some(("generated" | "partial", body)) if body != "forwarded"
        );
        let placeable = if let Some(limited) = limited {
            Err(limited.to_owned())
        } else if let Some(why) = pinned {
            Err(format!(
                "{name}'s router doesn't keep PHP's order for it: {why}"
            ))
        } else if approx || !single || !registered {
            Err(format!("{name} didn't register it (it can only be PHP's)"))
        } else {
            Ok(())
        };
        Candidate { full, placeable }
    }
}

/// Whether one app can own one route.
struct Candidate {
    /// The app answers the route in full, or why it doesn't.
    full: std::result::Result<(), String>,
    /// A placement can give the app the route, or why it can't.
    placeable: std::result::Result<(), String>,
}

/// An owner: a generated app, by its place in the order, or PHP.
type Owner = Option<usize>;

/// What decides a route's owner.
struct Choice {
    /// The route starts a session.
    session: bool,
    /// PHP owns the route, whatever the apps generated.
    php: bool,
    /// Why, and why the route is approximate.
    why: Vec<String>,
    /// The apps, in their order.
    apps: Vec<Candidate>,
    /// The owner the placement names.
    placed: Option<Owner>,
}

impl Choice {
    /// The owner, and why it isn't an app that comes before it. `out` has the apps that own no
    /// route with a session, and why.
    fn owner(&self, apps: &[Generated<'_>], out: &[Option<String>]) -> (Owner, Vec<String>) {
        if let Some(Some(app)) = self.placed {
            return (Some(app), vec![format!("placed in {}", apps[app].name)]);
        }
        let mut why = self.why.clone();
        if self.php {
            return (None, why);
        }
        for (i, candidate) in self.apps.iter().enumerate() {
            match (&candidate.full, &out[i]) {
                (Err(gap), _) => why.push(gap.clone()),
                (Ok(()), _) if self.placed.is_some() => {
                    why.push("placed in PHP".to_owned());
                    break;
                }
                (Ok(()), Some(split)) if self.session => why.push(split.clone()),
                (Ok(()), _) => return (Some(i), why),
            }
        }
        (None, why)
    }
}

/// Compiles the table. Fails, naming the cause, on anything it can't decide by rule: a route
/// without the router's order, a report of another kind, a placement that names an unknown route
/// or gives an app a route it didn't register.
pub fn table(inputs: &Inputs<'_>) -> Result<Table> {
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
    let apps = inputs
        .apps
        .iter()
        .map(|app| Generated::read(app, &ordered))
        .collect::<Result<Vec<_>>>()?;
    if apps.is_empty() {
        return Err(Error::new("no generated app is given".to_owned()));
    }
    let mut names = BTreeSet::new();
    for app in &apps {
        if !names.insert(app.name) {
            return Err(Error::new(format!(
                "two generated apps are `{}`: an owner is one app",
                app.name
            )));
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
    let mut choices = Vec::new();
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
        let single = labels.get(&label).copied() == Some(1);
        // Why PHP owns the route whatever the apps generated.
        let limits = |how: String| {
            format!(
                "the route is {how}: a generated app's limiter doesn't count as PHP's does; throttled routes stay PHP's"
            )
        };
        let session = crate::routes::starts_session(r);
        let (limited, only_php) = match throttle(r) {
            Throttle::Limited(limiter) => (
                Some(limits(format!("throttled by `{limiter}`"))),
                Some(format!(
                    "throttled by `{limiter}`: a generated app's limiter doesn't count as PHP's does"
                )),
            ),
            Throttle::Unknown(name) => (
                Some(limits(format!(
                    "possibly throttled inside `{name}` (throttle unknown)"
                ))),
                Some(format!(
                    "throttle unknown: these php-facts don't resolve the middleware group or alias `{name}` (no middleware_expanded), which may hold a throttle; run php-facts again"
                )),
            ),
            Throttle::None if session && r.session_lock => (
                Some(SESSION_LOCK.to_owned()),
                Some(SESSION_LOCK.to_owned()),
            ),
            Throttle::None if !single => (
                None,
                Some(format!(
                    "the report names more than one route `{label}` (different domains)"
                )),
            ),
            Throttle::None if r.uri.contains(LIVEWIRE_KEY) => {
                (None, Some("its path is computed from `APP_KEY`".to_owned()))
            }
            Throttle::None => (None, None),
        };
        let php = approx || only_php.is_some();
        // An approximate route's reasons say it all.
        why.extend(only_php.filter(|_| !approx));
        choices.push(Choice {
            session,
            php,
            why,
            apps: apps
                .iter()
                .map(|app| app.candidate(&id, &label, limited.as_deref(), single, approx))
                .collect(),
            placed: None,
        });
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
            session,
            input: false,
            owner: String::new(),
            why: Vec::new(),
        });
    }

    if let Some(placement) = inputs.placement {
        apply_placement(&routes, &mut choices, placement, &apps)?;
    }
    let owners = owners(&routes, &choices, &apps)?;
    for (route, (owner, why)) in routes.iter_mut().zip(owners) {
        route.input = owner.is_some_and(|app| apps[app].looks.contains(route.id.as_str()));
        route.owner = owner_name(&apps, owner).to_owned();
        route.why = why;
    }

    let mut prefixes: Vec<Prefix> = Vec::new();
    for p in inputs.apps.iter().flat_map(|app| app.forward) {
        let p = p.trim();
        if p.is_empty() || prefixes.iter().any(|known| known.prefix == p) {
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
            name: "cognate-gen",
            version: env!("CARGO_PKG_VERSION"),
        },
        target: apps.iter().map(|a| a.name).collect::<Vec<_>>().join("+"),
        prefixes,
        routes,
        unmatched: PHP,
        forward_guard: forward_guard(inputs.apps),
    })
}

fn owner_name<'a>(apps: &[Generated<'a>], owner: Owner) -> &'a str {
    owner.map_or(PHP, |app| apps[app].name)
}

/// Every route's owner, and why. A visitor's session has one owner.
///
/// Split between two, a login on one side is a guest on the other, a message flashed for a page of
/// the other side never shows, and a logout ends half of it. PHP and the apps that keep PHP's
/// session through the bridge share one. An app with a session of its own owns the routes with a
/// session only when it answers all of them: otherwise the apps after it have them, and PHP the
/// rest.
///
/// # Errors
///
/// A report that doesn't say whose session the app uses, when the routes would be split, and a
/// placement that asks for the split.
fn owners(
    routes: &[Route],
    choices: &[Choice],
    apps: &[Generated<'_>],
) -> Result<Vec<(Owner, Vec<String>)>> {
    let mut out: Vec<Option<String>> = apps.iter().map(|_| None).collect();
    loop {
        let owners: Vec<_> = choices.iter().map(|c| c.owner(apps, &out)).collect();
        // The routes with a session: their place and their owner.
        let sessions: Vec<(usize, Owner)> = (0..routes.len())
            .filter(|i| choices[*i].session)
            .map(|i| (i, owners[i].0))
            .collect();
        let split = apps.iter().enumerate().find_map(|(app, generated)| {
            if generated.session == Some("php") || !sessions.iter().any(|(_, o)| *o == Some(app)) {
                return None;
            }
            let (kept, owner) = sessions.iter().find(|(_, o)| *o != Some(app))?;
            Some((app, &routes[*kept].id, *owner))
        });
        let Some((app, kept, owner)) = split else {
            return Ok(owners);
        };
        let name = apps[app].name;
        let other = match owner {
            Some(o) => format!("the {} app", apps[o].name),
            None => "PHP".to_owned(),
        };
        if apps[app].session != Some("own") {
            return Err(Error::new(format!(
                "the report doesn't say whose session the {name} app uses, and {other} answers `{kept}`: generate the app again"
            )));
        }
        if let Some((i, _)) = sessions
            .iter()
            .find(|(i, _)| choices[*i].placed == Some(Some(app)))
        {
            return Err(Error::new(format!(
                "the placement gives `{}` to {name}, which keeps a session of its own, but {other} answers `{kept}`: a visitor would have two sessions",
                routes[*i].id
            )));
        }
        out[app] = Some(format!(
            "the {name} app keeps a session of its own, and {other} answers `{kept}`: a visitor would have two sessions"
        ));
    }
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
        .find(|m| crate::routes::is_throttle(m))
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

/// The routes a pair keeps on PHP (route id -> why), `ordered` in the router's order: the pairs
/// the target's router orders differently from PHP's (`route_order::order_differs`: it takes the
/// later route first, or the earlier one where PHP passes over it for a method no route on its
/// pattern takes, or where a constraint fails) that the generated app can't keep in PHP's order
/// (`route_order::order_resolution`, `route_order::pass_resolution`), so it answers with 501
/// both routes, or the later one where PHP passes over the earlier (which answers the requests
/// PHP gives it as PHP does). A route with a constraint a check of its value can't decide
/// ([`per_value_constraint`]) answers 501 too. The generator decides by the same rule
/// (`routes.rs`), so these are exactly the routes its report gives the route-order gap.
pub fn order_pinned(ordered: &[&PhpRoute], target: &str) -> BTreeMap<String, String> {
    use route_order::OrderDiffers::{LaterFirst, PassedOver};
    let mut order_pinned: BTreeMap<String, String> = BTreeMap::new();
    let facts: Vec<route_order::Facts> =
        ordered.iter().map(|r| route_order::Facts::of(r)).collect();
    for (r, f) in ordered.iter().zip(&facts) {
        if let Some(why) = &f.unchecked {
            order_pinned.insert(
                route_id(&r.methods, r.domain.as_deref(), &r.uri),
                format!(
                    "rust-route-order: a check of the parameter's value can't decide what PHP matches ({why}), so the {target} app answers the route with 501"
                ),
            );
        }
    }
    for (i, a) in ordered.iter().enumerate() {
        for (j, b) in ordered.iter().enumerate().skip(i + 1) {
            let taken = route_order::taken(
                &facts[i],
                facts[..j]
                    .iter()
                    .enumerate()
                    .filter(|(k, _)| *k != i)
                    .map(|(_, f)| f),
            );
            let Some(how) = route_order::order_differs(&facts[i], &facts[j], &taken) else {
                continue;
            };
            let resolved = match how {
                LaterFirst => route_order::order_resolution(&facts[i], &facts[j]),
                PassedOver => route_order::pass_resolution(&facts[i], &facts[j]),
            };
            let Err(cause) = resolved else {
                continue;
            };
            let (why, pinned) = match how {
                LaterFirst => (
                    format!(
                        "rust-route-order: PHP tries `{}` before `{}`, but the {target} app's router prefers the later route's more specific segment, and a dispatcher can't keep PHP's order there ({cause}), so the generated app answers both with 501",
                        a.label(),
                        b.label(),
                    ),
                    vec![a, b],
                ),
                PassedOver => (
                    format!(
                        "rust-route-order: PHP passes over `{}` to `{}` on a path both match (another method, or a constraint that fails), but the {target} app's router takes the first, and a dispatcher can't run the second there ({cause}), so the generated app answers the second with 501",
                        a.label(),
                        b.label(),
                    ),
                    vec![b],
                ),
            };
            for r in pinned {
                order_pinned
                    .entry(route_id(&r.methods, r.domain.as_deref(), &r.uri))
                    .or_insert_with(|| why.clone());
            }
        }
    }
    order_pinned
}

/// `{"format": "cognate.placement/1", "routes": {"<route id>": "php" | "<app>"}}`.
fn apply_placement(
    routes: &[Route],
    choices: &mut [Choice],
    placement: &Value,
    apps: &[Generated<'_>],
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
        let Some(route) = routes.iter().position(|r| &r.id == id) else {
            return Err(Error::new(format!(
                "the placement names `{id}`, which isn't a route of the app"
            )));
        };
        let choice = &mut choices[route];
        if owner == PHP {
            choice.placed = Some(None);
        } else if let Some(app) = apps.iter().position(|a| a.name == owner) {
            if let Err(why) = &choice.apps[app].placeable {
                return Err(Error::new(format!(
                    "the placement gives `{id}` to {owner}, but {why}"
                )));
            }
            choice.placed = Some(Some(app));
        } else {
            let names: Vec<String> = apps.iter().map(|a| format!("`{}`", a.name)).collect();
            return Err(Error::new(format!(
                "the placement gives `{id}` to `{owner}`: the owners are `php` and {}",
                names.join(" and ")
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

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
            session_lock: false,
            middleware_expanded: Some(Vec::new()),
            defaults: Some(Vec::new()),
            explicit_bindings: None,
            bindings: None,
            unapplied: Vec::new(),
        }
    }

    fn report(units: &[(&str, &str, &str)]) -> Value {
        serde_json::json!({
            "schema": crate::report::SCHEMA,
            "session": "php",
            "units": units.iter().map(|(label, status, body)| serde_json::json!({
                "id": format!("route:{label}"), "status": status, "details": {"body": body},
            })).collect::<Vec<_>>(),
        })
    }

    /// The table of a Rust app alone.
    fn compile_for(
        routes: &[PhpRoute],
        report: &Value,
        forward: &[String],
        placement: Option<&Value>,
    ) -> Result<Table> {
        table(&Inputs {
            routes,
            apps: &[App {
                name: RUST,
                report,
                forward,
                policy: None,
            }],
            placement,
        })
    }

    /// The table of several apps, by name and report.
    fn compile_apps(
        routes: &[PhpRoute],
        apps: &[(&str, &Value)],
        placement: Option<&Value>,
    ) -> Result<Table> {
        let apps: Vec<App<'_>> = apps
            .iter()
            .map(|(name, report)| App {
                name,
                report,
                forward: &[],
                policy: None,
            })
            .collect();
        table(&Inputs {
            routes,
            apps: &apps,
            placement,
        })
    }

    #[test]
    fn the_table_lists_what_php_reads_of_a_request() {
        let routes = [route("POST photos", 0, &[])];
        let rust = report(&[]);
        let go = report(&[]);
        let policies = [
            json!({"headers": ["x-region"], "uploads": ["POST photos"], "routes": []}),
            json!({"headers": ["x-region", "x-other"], "raw": ["POST hooks"]}),
        ];
        let compiled = |policies: [Option<&Value>; 2]| {
            let table = table(&Inputs {
                routes: &routes,
                apps: &[
                    App {
                        name: RUST,
                        report: &rust,
                        forward: &[],
                        policy: policies[0],
                    },
                    App {
                        name: GO,
                        report: &go,
                        forward: &[],
                        policy: policies[1],
                    },
                ],
                placement: None,
            });
            serde_json::to_value(table.unwrap()).unwrap()
        };
        assert_eq!(
            compiled([Some(&policies[0]), Some(&policies[1])])["forward_guard"],
            json!({"headers": ["x-other", "x-region"], "raw": ["POST hooks"], "uploads": ["POST photos"]})
        );
        // Facts that name nothing are a list too; none at all isn't.
        assert_eq!(
            compiled([Some(&json!({})), None])["forward_guard"],
            json!({})
        );
        assert!(compiled([None, None]).get("forward_guard").is_none());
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
        let table = compile_for(&routes, &report, &[], None).unwrap();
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
            // PHP passes over `POST things` to the fallback for a GET of `/things` (and over
            // `codes/{code}` and `slugs/{slug}` where their constraints fail), and a dispatcher
            // can't run a wildcard route on another pattern: the fallback stays PHP's.
            let order_pinned = r.id == "GET|HEAD {fallbackPlaceholder}";
            assert_eq!(r.approx, approx, "{}", r.id);
            assert_eq!(
                r.owner,
                if approx || label_shared || order_pinned {
                    PHP
                } else {
                    "rust"
                },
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
            session_lock: false,
            middleware_expanded: Some(middleware.iter().map(|m| (*m).to_owned()).collect()),
            defaults: Some(Vec::new()),
            explicit_bindings: None,
            bindings: None,
            unapplied: Vec::new(),
        }
    }

    fn shape(label: &str, wheres_: &[(&str, &str)]) -> route_order::Shape {
        let mut r = route(label, 0, &[]);
        r.wheres = wheres(wheres_);
        route_order::Shape::of(&r)
    }

    fn disagree(a: &str, b: &str) -> bool {
        route_order::order_disagrees(&shape(a, &[]), &shape(b, &[]))
    }

    /// rust-route-order: PHP tries routes in registration order, the target's router (matchit) a literal
    /// segment before a parameter before a wildcard.
    #[test]
    fn route_pairs_the_targets_router_orders_differently_are_found() {
        // A parameter route, then a route with a literal where it has the parameter and a
        // parameter after it: `/api/racks/spare/bottom` is the first route's in PHP.
        assert!(disagree(
            "GET|HEAD api/racks/{rack}/bottom",
            "GET|HEAD api/racks/spare/{level}"
        ));
        // A parameter route, then a literal one: `/api/tags/fresh` is the first route's in PHP.
        assert!(disagree(
            "GET|HEAD api/tags/{tag}",
            "GET|HEAD api/tags/fresh"
        ));
        // Methods aren't compared: the target looks the path up first, then answers 405.
        assert!(disagree("GET|HEAD api/tags/{tag}", "POST api/tags/fresh"));
        // A wildcard route, then a parameter route or one that ends where the wildcard starts.
        assert!(route_order::order_disagrees(
            &shape("GET|HEAD files/{path}", &[("path", ".*")]),
            &shape("GET|HEAD files/{file}/meta", &[])
        ));
        assert!(disagree("GET|HEAD posts/{post?}", "GET|HEAD posts/new"));
        assert!(disagree("GET|HEAD shelf/{slot?}", "GET|HEAD shelf"));
        // A bare parameter, then one with static text before it in the same segment.
        assert!(disagree("GET|HEAD v/{any}", "GET|HEAD v/draft-{id}"));
        // A constraint the target's regex engine can't read is taken to cover the rest.
        assert!(route_order::order_disagrees(
            &shape("GET|HEAD docs/{page}", &[("page", "(?=x)[a-z]+")]),
            &shape("GET|HEAD docs/index", &[])
        ));
        // No domain overlaps every domain, a domain with a parameter overlaps any.
        let mut on_shop = route("GET|HEAD tags/fresh", 1, &[]);
        on_shop.domain = Some("shop.test".to_owned());
        assert!(route_order::order_disagrees(
            &shape("GET|HEAD tags/{tag}", &[]),
            &route_order::Shape::of(&on_shop)
        ));
        let mut on_any = route("GET|HEAD tags/{tag}", 0, &[]);
        on_any.domain = Some("{account}.shop.test".to_owned());
        assert!(route_order::order_disagrees(
            &route_order::Shape::of(&on_any),
            &route_order::Shape::of(&on_shop)
        ));
    }

    #[test]
    fn route_pairs_both_routers_order_alike_are_left_alone() {
        // The literal first: both routers take it first.
        assert!(!disagree(
            "GET|HEAD api/tags/fresh",
            "GET|HEAD api/tags/{tag}"
        ));
        // The first differing segment is a literal in the earlier route: both take its branch.
        assert!(!disagree("GET|HEAD a/{x}", "GET|HEAD {y}/b"));
        // Two different literals never match one path.
        assert!(!disagree("GET|HEAD tags/{tag}/x", "GET|HEAD labels/fresh"));
        // A parameter against a literal, but the rest can't match one path.
        assert!(!disagree(
            "GET|HEAD racks/{rack}/top",
            "GET|HEAD racks/spare/bottom"
        ));
        // Different lengths, no wildcard.
        assert!(!disagree(
            "GET|HEAD tags/{tag}",
            "GET|HEAD tags/fresh/today"
        ));
        // Equal shapes (the generator's dispatchers keep PHP's order there).
        assert!(!disagree("GET|HEAD tags/{tag}", "POST tags/{label}"));
        // A parameter before a wildcard, static text before a bare parameter.
        assert!(!route_order::order_disagrees(
            &shape("GET|HEAD files/{file}/meta", &[]),
            &shape("GET|HEAD files/{path}", &[("path", ".*")])
        ));
        assert!(!disagree("GET|HEAD v/draft-{id}", "GET|HEAD v/{any}"));
        // Two parameters with the same text before them: one pattern position, where the
        // generated dispatcher keeps PHP's order, constraints and all.
        assert!(!route_order::order_disagrees(
            &shape("GET|HEAD people/{id}", &[("id", "[0-9]+")]),
            &shape("GET|HEAD people/{name}", &[])
        ));
        assert!(!disagree(
            "GET|HEAD files/{name}.{ext}",
            "GET|HEAD files/{file}"
        ));
        // A literal the parameter's text can't start, texts that don't extend each other.
        assert!(!disagree("GET|HEAD v/draft-{id}", "GET|HEAD v/final"));
        assert!(!disagree("GET|HEAD v/draft-{id}", "GET|HEAD v/final-{id}"));
        // Two different explicit domains.
        let mut a = route("GET|HEAD tags/{tag}", 0, &[]);
        a.domain = Some("shop.test".to_owned());
        let mut b = route("GET|HEAD tags/fresh", 1, &[]);
        b.domain = Some("blog.test".to_owned());
        assert!(!route_order::order_disagrees(
            &route_order::Shape::of(&a),
            &route_order::Shape::of(&b)
        ));
    }

    /// A pair the generated app can't keep in PHP's order (here: different middleware) is answered
    /// with 501 there, so both routes stay PHP's; a pair it keeps with a dispatcher (the same
    /// middleware) moves like any other route.
    #[test]
    fn both_routes_of_such_a_pair_stay_php_s_and_a_placement_cant_move_them() {
        let routes = vec![
            route("GET|HEAD api/tags/{tag}", 0, &["api"]),
            route("GET|HEAD api/tags/fresh", 1, &["api", "auth"]),
            route("GET|HEAD api/racks/fresh", 2, &["api"]),
            route("GET|HEAD api/racks/{rack}", 3, &["api"]),
            route("GET|HEAD api/labels/{label}", 4, &["api"]),
            route("GET|HEAD api/labels/new", 5, &["api"]),
        ];
        let report = report(&[
            ("GET|HEAD api/tags/{tag}", "generated", "translated"),
            ("GET|HEAD api/tags/fresh", "generated", "translated"),
            ("GET|HEAD api/racks/fresh", "generated", "translated"),
            ("GET|HEAD api/racks/{rack}", "generated", "translated"),
            ("GET|HEAD api/labels/{label}", "generated", "translated"),
            ("GET|HEAD api/labels/new", "generated", "translated"),
        ]);
        let run = |placement: Option<&Value>| compile_for(&routes, &report, &[], placement);
        let t = run(None).unwrap();
        assert_eq!(
            owners(&t),
            vec![
                ("GET|HEAD api/tags/{tag}", PHP),
                ("GET|HEAD api/tags/fresh", PHP),
                ("GET|HEAD api/racks/fresh", "rust"),
                ("GET|HEAD api/racks/{rack}", "rust"),
                ("GET|HEAD api/labels/{label}", "rust"),
                ("GET|HEAD api/labels/new", "rust"),
            ]
        );
        for r in &t.routes[..2] {
            assert!(
                r.why.iter().any(|w| w.starts_with("rust-route-order")
                    && w.contains("they run different middleware")
                    && w.ends_with("answers both with 501")),
                "{:?}",
                r.why
            );
        }
        let placement = serde_json::json!({
            "format": PLACEMENT_FORMAT,
            "routes": {"GET|HEAD api/tags/fresh": "rust"},
        });
        let error = run(Some(&placement)).unwrap_err().to_string();
        assert!(error.contains("doesn't keep PHP's order"), "{error}");
    }

    fn owners(t: &Table) -> Vec<(&str, &str)> {
        t.routes
            .iter()
            .map(|r| (r.id.as_str(), r.owner.as_str()))
            .collect()
    }

    #[test]
    fn a_path_computed_from_the_app_key_is_php_s() {
        let routes = vec![
            route("POST livewire-@livewire_key@/update", 0, &["web"]),
            route("GET|HEAD files/@app_key@/show", 1, &["web"]),
        ];
        let report = report(&[
            (
                "POST livewire-@livewire_key@/update",
                "generated",
                "translated",
            ),
            ("GET|HEAD files/@app_key@/show", "generated", "translated"),
        ]);
        let t = compile_for(&routes, &report, &[], None).unwrap();
        assert!(t.routes.iter().all(|r| r.owner == PHP));
        assert_eq!(t.routes[0].regex, r"(?s)^/livewire\-@livewire_key@/update$");
        assert!(!t.routes[0].approx);
        assert_eq!(t.routes[1].regex, "(?s)^/files/[^/]+/show$");
        assert!(t.routes[1].approx);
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
            ("GET|HEAD admin/panel", "forwarded", "forwarded"),
            ("GET|HEAD reports", "kept-in-PHP", ""),
            ("POST notes", "generated", "translated"),
            ("GET|HEAD api/stats", "generated", "translated"),
        ]);
        let forward = vec!["/admin".to_owned(), "{livewire}".to_owned()];
        let run = |placement: Option<&Value>| compile_for(&routes, &report, &forward, placement);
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

    /// A lock counts only where there is a session, and a placement can't move the route either.
    #[test]
    fn a_route_that_takes_the_sessions_lock_is_phps() {
        let mut routes = vec![
            route("GET|HEAD notes", 0, &["web"]),
            route("GET|HEAD desk", 1, &["web"]),
            route("GET|HEAD api/stats", 2, &["api"]),
        ];
        routes[1].session_lock = true;
        routes[2].session_lock = true;
        let report = report(&[
            ("GET|HEAD notes", "generated", "translated"),
            ("GET|HEAD desk", "generated", "translated"),
            ("GET|HEAD api/stats", "generated", "translated"),
        ]);
        let t = compile_for(&routes, &report, &[], None).unwrap();
        assert_eq!(owner_names(&t), ["rust", PHP, "rust"]);
        assert_eq!(t.routes[1].why, [SESSION_LOCK]);
        let placement = serde_json::json!({"format": PLACEMENT_FORMAT, "routes": {"GET|HEAD desk": "rust"}});
        let err = compile_for(&routes, &report, &[], Some(&placement)).unwrap_err();
        assert!(err.to_string().contains("session's lock"), "{err}");
    }

    fn owner_names(t: &Table) -> Vec<String> {
        t.routes.iter().map(|r| r.owner.clone()).collect()
    }

    /// The first app that generated a route in full owns it; a placement picks another.
    #[test]
    fn two_apps_share_the_routes_by_their_order_and_the_placement() {
        let routes = vec![
            route("GET|HEAD notes", 0, &["web"]),
            route("POST notes", 1, &["web"]),
            route("GET|HEAD tags", 2, &["web"]),
            route("GET|HEAD reports", 3, &["web"]),
            route("GET|HEAD api/stats", 4, &["api", "throttle:60,1"]),
        ];
        let rust = report(&[
            ("GET|HEAD notes", "generated", "translated"),
            ("POST notes", "generated", "translated"),
            ("GET|HEAD tags", "partial", "stub"),
            ("GET|HEAD reports", "partial", "stub"),
            ("GET|HEAD api/stats", "generated", "translated"),
        ]);
        let go = report(&[
            ("GET|HEAD notes", "generated", "translated"),
            ("POST notes", "partial", "stub"),
            ("GET|HEAD tags", "generated", "translated"),
            ("GET|HEAD reports", "forwarded", "forwarded"),
            ("GET|HEAD api/stats", "generated", "translated"),
        ]);

        let t = compile_apps(&routes, &[(RUST, &rust), (GO, &go)], None).unwrap();
        assert_eq!(t.target, "rust+go");
        assert_eq!(owner_names(&t), [RUST, RUST, GO, PHP, PHP]);
        assert_eq!(t.routes[2].why, ["partial in the rust app's report"]);
        assert_eq!(t.routes[3].why[1], "the go app forwards it");
        let t = compile_apps(&routes, &[(GO, &go), (RUST, &rust)], None).unwrap();
        assert_eq!(t.target, "go+rust");
        assert_eq!(owner_names(&t), [GO, RUST, GO, PHP, PHP]);
        // Alone, each has what it generated.
        let t = compile_apps(&routes, &[(GO, &go)], None).unwrap();
        assert_eq!(t.target, "go");
        assert_eq!(owner_names(&t), [GO, PHP, GO, PHP, PHP]);

        let both = [(RUST, &rust), (GO, &go)];
        let placed = |id: &str, owner: &str| {
            let placement = serde_json::json!({"format": PLACEMENT_FORMAT, "routes": {id: owner}});
            compile_apps(&routes, &both, Some(&placement))
        };
        assert_eq!(placed("GET|HEAD notes", GO).unwrap().routes[0].owner, GO);
        assert_eq!(placed("GET|HEAD tags", PHP).unwrap().routes[2].owner, PHP);
        for (id, owner, why) in [
            ("GET|HEAD reports", GO, "go didn't register it"),
            ("GET|HEAD api/stats", GO, "throttle:60,1"),
            ("GET|HEAD notes", "java", "`php` and `rust` and `go`"),
        ] {
            let error = placed(id, owner).unwrap_err().to_string();
            assert!(error.contains(why), "{id} -> {owner}: {error}");
        }
        let error = compile_apps(&routes, &[(GO, &go), (GO, &go)], None).unwrap_err();
        assert!(error.to_string().contains("two generated apps"), "{error}");
    }

    /// Only laravel-rust's router has an order of its own: a pair it can't keep in PHP's order is
    /// the Go app's, or PHP's where Go has a gap.
    #[test]
    fn a_pair_only_the_rust_router_cant_keep_goes_to_the_go_app() {
        let routes = vec![
            route("GET|HEAD api/tags/{tag}", 0, &["api"]),
            route("GET|HEAD api/tags/fresh", 1, &["api", "auth"]),
        ];
        let rust = report(&[
            ("GET|HEAD api/tags/{tag}", "generated", "translated"),
            ("GET|HEAD api/tags/fresh", "generated", "translated"),
        ]);
        let go = report(&[
            ("GET|HEAD api/tags/{tag}", "generated", "translated"),
            ("GET|HEAD api/tags/fresh", "partial", "translated"),
        ]);
        let t = compile_apps(&routes, &[(RUST, &rust), (GO, &go)], None).unwrap();
        assert_eq!(
            owners(&t),
            [
                ("GET|HEAD api/tags/{tag}", GO),
                ("GET|HEAD api/tags/fresh", PHP),
            ]
        );
        assert!(t.routes[0].why[0].starts_with("rust-route-order"));
    }

    /// One visitor, one session: the apps that keep PHP's share it with PHP and with each other; an
    /// app with its own has every page or none.
    #[test]
    fn a_session_has_one_owner_among_several_apps() {
        let routes = vec![
            route("GET|HEAD login", 0, &["web"]),
            route("GET|HEAD account", 1, &["web"]),
            route("GET|HEAD api/notes", 2, &["api"]),
        ];
        let app = |session: &str, login: &str, account: &str| {
            let mut report = report(&[
                ("GET|HEAD login", login, "translated"),
                ("GET|HEAD account", account, "translated"),
                ("GET|HEAD api/notes", "generated", "translated"),
            ]);
            report["session"] = session.into();
            report
        };
        let of = |rust: &Value, go: &Value, placement: Option<&Value>| {
            compile_apps(&routes, &[(RUST, rust), (GO, go)], placement)
                .map(|t| owner_names(&t))
                .map_err(|e| e.to_string())
        };
        let (full, part) = ("generated", "partial");

        // PHP's session: any split.
        let shared = app("php", full, part);
        assert_eq!(
            of(&shared, &app("php", full, full), None).unwrap(),
            [RUST, GO, RUST]
        );
        // The Rust app's own session, and a page it can't answer: the Go app has the pages, with
        // PHP's session or with one of its own that covers them all.
        let own = app("own", full, part);
        for go in [app("php", full, full), app("own", full, full)] {
            assert_eq!(of(&own, &go, None).unwrap(), [GO, GO, RUST]);
        }
        // Neither has them all: with PHP's session the Go app keeps its page, without it PHP has
        // both.
        assert_eq!(
            of(&own, &app("php", full, part), None).unwrap(),
            [GO, PHP, RUST]
        );
        assert_eq!(
            of(&own, &app("own", full, part), None).unwrap(),
            [PHP, PHP, RUST]
        );
        // A session of its own that covers every page stays whole.
        let whole = app("own", full, full);
        assert_eq!(of(&whole, &shared, None).unwrap(), [RUST, RUST, RUST]);
        // A page placed in the other app takes the others along where that app has them all, and is
        // an error where a session of its own would be split.
        let placement = serde_json::json!({
            "format": PLACEMENT_FORMAT,
            "routes": {"GET|HEAD login": GO},
        });
        assert_eq!(
            of(&whole, &whole, Some(&placement)).unwrap(),
            [GO, GO, RUST]
        );
        let error = of(&whole, &own, Some(&placement)).unwrap_err();
        assert!(error.contains("two sessions"), "{error}");
        // A report that doesn't name the session: the app is generated again before a split.
        let mut unnamed = app("own", full, part);
        unnamed["session"] = Value::Null;
        let error = of(&unnamed, &shared, None).unwrap_err();
        assert!(error.contains("generate the app again"), "{error}");
    }

    /// A visitor's session has one owner where the target app keeps its own: a login, a flashed
    /// message or a form's token of one side isn't there on the other.
    #[test]
    fn an_app_with_a_session_of_its_own_gets_every_route_with_one_or_none() {
        let routes = vec![
            route("GET|HEAD login", 0, &["web"]),
            route("POST login", 1, &["web"]),
            route("GET|HEAD account", 2, &["web", "auth"]),
            route("GET|HEAD api/notes", 3, &["api"]),
            route("GET|HEAD api/tags", 4, &["api"]),
        ];
        let units = |account: &'static str, tags: &'static str| {
            [
                ("GET|HEAD login", "generated", "translated"),
                ("POST login", "generated", "translated"),
                ("GET|HEAD account", account, "translated"),
                ("GET|HEAD api/notes", "generated", "translated"),
                ("GET|HEAD api/tags", tags, "translated"),
            ]
        };
        let run =
            |units: &[(&str, &str, &str)], session: Option<&str>, placement: Option<&Value>| {
                let mut report = report(units);
                report["session"] = session.map_or(Value::Null, Value::from);
                compile_for(&routes, &report, &[], placement)
            };
        let all_php = [
            ("GET|HEAD login", PHP),
            ("POST login", PHP),
            ("GET|HEAD account", PHP),
            ("GET|HEAD api/notes", "rust"),
            ("GET|HEAD api/tags", "rust"),
        ];

        // One page isn't generated: PHP keeps every page with a session, and the API doesn't move.
        let split = units("partial", "generated");
        let t = run(&split, Some("own"), None).unwrap();
        assert_eq!(owners(&t), all_php);
        assert!(
            t.routes[0].why[0].contains("PHP answers `GET|HEAD account`"),
            "{:?}",
            t.routes[0].why
        );
        // With PHP's session the pages may be split.
        let t = run(&split, Some("php"), None).unwrap();
        assert_eq!(owners(&t)[0], ("GET|HEAD login", "rust"));
        assert_eq!(owners(&t)[2], ("GET|HEAD account", PHP));

        // Every page is generated: the app gets them all, whatever PHP keeps of the API.
        let whole = units("generated", "partial");
        let t = run(&whole, Some("own"), None).unwrap();
        assert_eq!(
            owners(&t)[..4].iter().filter(|(_, o)| *o == "rust").count(),
            4
        );
        assert_eq!(owners(&t)[4], ("GET|HEAD api/tags", PHP));
        // A placement that leaves one of them in PHP takes the others there, too.
        let one =
            serde_json::json!({"format": PLACEMENT_FORMAT, "routes": {"GET|HEAD account": "php"}});
        let t = run(&whole, Some("own"), Some(&one)).unwrap();
        assert_eq!(owners(&t)[..3], all_php[..3]);
        // One that asks for the split is an error.
        let asks = serde_json::json!({"format": PLACEMENT_FORMAT, "routes": {
            "GET|HEAD account": "php", "POST login": "rust",
        }});
        let error = run(&whole, Some("own"), Some(&asks))
            .unwrap_err()
            .to_string();
        assert!(error.contains("two sessions"), "{error}");

        // A report from before it named the session: only a split needs to know.
        assert!(run(&whole, None, None).is_ok());
        let error = run(&split, None, None).unwrap_err().to_string();
        assert!(error.contains("generate the app again"), "{error}");
    }

    #[test]
    fn a_session_is_read_from_the_resolved_middleware_and_assumed_without_it() {
        use crate::routes::starts_session;
        let start = "Illuminate\\Session\\Middleware\\StartSession";
        assert!(starts_session(&route("GET|HEAD a", 0, &["web"])));
        assert!(starts_session(&route("GET|HEAD a", 0, &[start])));
        assert!(starts_session(&route(
            "GET|HEAD a",
            0,
            &["App\\Http\\Middleware\\StartSession"]
        )));
        assert!(starts_session(&route(
            "GET|HEAD a",
            0,
            &["Laravel\\Sanctum\\Http\\Middleware\\EnsureFrontendRequestsAreStateful"]
        )));
        assert!(!starts_session(&route(
            "GET|HEAD a",
            0,
            &["api", "Illuminate\\Auth\\Middleware\\Authenticate"]
        )));
        assert!(!starts_session(&route("GET|HEAD a", 0, &[])));
        // Older facts: a group or an alias may hold it, a class and `api` don't.
        let old = |middleware: &[&str]| {
            let mut r = route("GET|HEAD a", 0, middleware);
            r.middleware_expanded = None;
            starts_session(&r)
        };
        assert!(old(&["panel"]) && old(&["web"]) && old(&[start]));
        assert!(!old(&["api", "App\\Http\\Middleware\\Audit"]) && !old(&[]));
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
        let run = |placement: Option<&Value>| compile_for(&routes, &report, &[], placement);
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
        let err = compile_for(&routes, &report, &[], None).unwrap_err();
        assert!(err.to_string().contains("router order"), "{err}");
        let routes = vec![route("GET|HEAD a", 0, &[])];
        for forward in [vec!["admin".to_owned()], vec!["/a/../b".to_owned()]] {
            assert!(
                compile_for(&routes, &report, &forward, None).is_err(),
                "{forward:?}"
            );
        }
        let other = serde_json::json!({"schema": "something/1"});
        assert!(compile_for(&routes, &other, &[], None).is_err());
        let err = table(&Inputs {
            routes: &routes,
            apps: &[],
            placement: None,
        })
        .unwrap_err();
        assert!(err.to_string().contains("no generated app"), "{err}");
        // An app is its target's: the table knows two.
        let of = |id: &str| owner_of(&serde_json::json!({"target": {"id": id}}));
        assert_eq!(of("laravel-rust").unwrap(), RUST);
        assert_eq!(of("laravel-go").unwrap(), GO);
        assert!(of("laravel-php").is_err() && owner_of(&other).is_err());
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
        let t = compile_for(&routes, &report, &[], None).unwrap();
        assert_eq!(t.routes[0].scheme, None);
        assert_eq!(t.routes[1].scheme.as_deref(), Some("https"));
    }

    #[test]
    fn sanitize_is_symfonys() {
        assert_eq!(sanitize_requirement("^[0-9]+$"), "[0-9]+");
        assert_eq!(sanitize_requirement("\\A[0-9]+\\z"), "[0-9]+");
        assert_eq!(sanitize_requirement("a\\$"), "a\\");
    }

    /// A parameter's constraint as the Laravel Go target checks it: the whitelist, `\d` as any
    /// Unicode decimal digit (PHP's `u` flag), `.` taking a newline (Symfony's `s` flag); anything
    /// else is refused, never approximated.
    #[test]
    fn parameter_checks_are_the_whitelist() {
        assert_eq!(parameter_check("\\d+").unwrap(), "(?s)^(?:\\p{Nd}+)$");
        assert_eq!(parameter_check("^[0-9]+$").unwrap(), "(?s)^(?:[0-9]+)$");
        assert_eq!(parameter_check(".*").unwrap(), "(?s)^(?:.*)$");
        let check = regex::Regex::new(&parameter_check("\\d+").unwrap()).unwrap();
        assert!(check.is_match("\u{663}") && !check.is_match("\u{e9}"));
        assert!(
            regex::Regex::new(&parameter_check(".*").unwrap())
                .unwrap()
                .is_match("a\nb")
        );
        for refused in [
            "\\w+",
            "(?=[a-z])[a-z0-9-]+",
            "[[:alpha:]]+",
            "a++",
            "(a)\\1",
            "\\s",
            "^\\d+$|^new$",
            "a$|b",
        ] {
            assert!(parameter_check(refused).is_err(), "{refused}");
        }
        // The Laravel Rust check carries the sanitized constraint: not sanitized a second time.
        assert_eq!(parameter_check("a\\$$").unwrap(), "(?s)^(?:a\\$)$");
        assert_eq!(value_check("a\\$").unwrap(), "(?s)^(?:a\\$)$");
        assert!(value_check("\\d+$|^new").is_err());
    }

    /// What a check of a parameter's value alone can decide: the constraint as Symfony sanitizes
    /// it, with no assertion left that PHP's compiled route regex reads against the whole path (or
    /// the text around the value), no trailing backslash and not empty.
    #[test]
    fn per_value_constraints_keep_only_what_the_value_decides() {
        for (constraint, sanitized) in [
            ("^[0-9]+$", "[0-9]+"),
            ("\\A[0-9]+\\z", "[0-9]+"),
            ("[a-z]+$", "[a-z]+"),
            ("[$^]+", "[$^]+"),
            ("[^$]+", "[^$]+"),
            ("[]$]+", "[]$]+"),
            ("a\\$b", "a\\$b"),
            ("a\\$$", "a\\$"),
            ("a\\\\$", "a\\\\"),
            ("\\^a", "\\^a"),
        ] {
            assert_eq!(
                per_value_constraint(constraint).as_deref(),
                Ok(sanitized),
                "{constraint}"
            );
        }
        for refused in [
            "^\\d+$|^new$",
            "a$|b",
            "(^a)|b",
            "^^a",
            "a$$",
            "^\\Aa",
            "a\\z$",
            "a\\Z",
            "\\Ga",
            "\\ba",
            "a\\B",
            "\\<a",
            "^",
            "$",
            "^$",
            "a\\$",
            "a\\\\\\$",
        ] {
            assert!(per_value_constraint(refused).is_err(), "{refused}");
        }
    }
}
