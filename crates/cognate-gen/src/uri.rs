//! A PHP route URI, read the way Laravel matches it: Laravel compiles each route with Symfony's
//! `RouteCompiler`, which gives every parameter a regex (its `where()` constraint, or a default
//! that stops at `/` and at the separator that follows the parameter), and tries the routes in
//! the order the router holds them; the first match wins.
//!
//! laravel-rust 0.1.4 matches a parameter as a whole segment (`routing/pattern.rs`: "a parameter
//! must end its segment") and has no `where()` (`docs/routing.md`: "the type you choose is also
//! the parameter's constraint"). A segment it can't express, such as `{component}.js`, or a
//! constrained parameter, becomes a plain parameter segment whose value the generated dispatcher
//! checks against the regex PHP compiles. Same match, same captured value, and the same 404 when
//! nothing matches.

use std::collections::BTreeMap;

/// Symfony's `RouteCompiler::SEPARATORS`.
const SEPARATORS: &str = "/,;.:-_~+*=@|";

/// One part of a URI segment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Text(String),
    Param { name: String, optional: bool },
}

/// A PHP route URI, split into segments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhpUri {
    pub segments: Vec<Vec<Part>>,
}

/// How a PHP route URI becomes a Laravel Rust one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RustUri {
    /// The Laravel Rust URI, with a leading `/`.
    pub uri: String,
    /// Checks on Laravel Rust parameters: (Laravel Rust parameter, anchored regex). Every check
    /// must pass for the PHP route to match.
    pub checks: Vec<(String, String)>,
    /// The PHP parameters in URI order: (PHP name, the Laravel Rust parameter that holds it,
    /// whether it is a capture group of that parameter's check rather than its whole value).
    pub params: Vec<(String, String, bool)>,
    /// `{path?}` with a constraint that spans segments (`(.*)`): Laravel Rust's wildcard
    /// `{*path}` needs at least one character, so the URI without it is registered too.
    pub bare: Option<String>,
}

impl PhpUri {
    pub fn parse(uri: &str) -> PhpUri {
        let trimmed = uri.trim_matches('/');
        let segments = if trimmed.is_empty() {
            Vec::new()
        } else {
            trimmed.split('/').map(parse_segment).collect()
        };
        PhpUri { segments }
    }

    /// The parameter names, in URI order.
    pub fn params(&self) -> Vec<String> {
        self.segments
            .iter()
            .flatten()
            .filter_map(|p| match p {
                Part::Param { name, .. } => Some(name.clone()),
                Part::Text(_) => None,
            })
            .collect()
    }

    /// The parameters in URI order, an optional one ending in `?` (`body::translate`).
    pub fn params_marked(&self) -> Vec<String> {
        self.segments
            .iter()
            .flatten()
            .filter_map(|p| match p {
                Part::Param {
                    name,
                    optional: true,
                } => Some(format!("{name}?")),
                Part::Param { name, .. } => Some(name.clone()),
                Part::Text(_) => None,
            })
            .collect()
    }

    /// The text that follows part `part` of segment `segment`, as Symfony sees it: the rest of
    /// the pattern, from the character after the parameter.
    fn following(&self, segment: usize, part: usize) -> String {
        let mut s = String::new();
        for p in &self.segments[segment][part + 1..] {
            push_part(&mut s, p);
        }
        for seg in &self.segments[segment + 1..] {
            s.push('/');
            for p in seg {
                push_part(&mut s, p);
            }
        }
        s
    }

    /// The regex Laravel gives a parameter: its `where()` constraint as Symfony sanitizes it
    /// (`connector::per_value_constraint`; as written where a check of the value can't use it,
    /// [`PhpUri::unchecked`]), or Symfony's default.
    pub fn requirement(
        &self,
        segment: usize,
        part: usize,
        wheres: &BTreeMap<String, String>,
    ) -> String {
        let Part::Param { name, .. } = &self.segments[segment][part] else {
            return String::new();
        };
        if let Some(w) = wheres.get(name) {
            return crate::connector::per_value_constraint(w).unwrap_or_else(|_| w.clone());
        }
        let following = self.following(segment, part);
        let separator = next_separator(&following);
        match separator {
            Some(c) if c != '/' => format!("[^/{}]+", regex_escape_char(c)),
            _ => "[^/]+".to_owned(),
        }
    }

    /// Why a check of this URI's parameter values can't decide what PHP's compiled route regex
    /// does: the first parameter whose constraint `connector::per_value_constraint` refuses (an
    /// anchor or a word boundary left once Symfony sanitizes it, a trailing backslash, or nothing
    /// left). The target answers the route with 501. `None` when every check can.
    pub fn unchecked(&self, wheres: &BTreeMap<String, String>) -> Option<String> {
        let params = self.params();
        wheres
            .iter()
            .filter(|(name, _)| params.contains(name))
            .find_map(|(name, w)| {
                crate::connector::per_value_constraint(w)
                    .err()
                    .map(|why| format!("the `where('{name}', '{w}')` constraint: {why}"))
            })
    }

    /// The regex a check puts for parameter `name`: its requirement, or `.*` for a constraint a
    /// check can't use ([`PhpUri::unchecked`]): the route answers 501, on any value.
    fn check_text(name: &str, req: &str, wheres: &BTreeMap<String, String>) -> String {
        match wheres.get(name) {
            Some(w) if crate::connector::per_value_constraint(w).is_err() => ".*".to_owned(),
            _ => req.to_owned(),
        }
    }

    /// The Laravel Rust URI and the checks that make it match what PHP matches, or why Laravel
    /// Rust can't express it.
    pub fn to_rust(&self, wheres: &BTreeMap<String, String>) -> Result<RustUri, String> {
        let mut uri = String::new();
        let mut checks = Vec::new();
        let mut params = Vec::new();
        let mut bare = None;
        let last = self.segments.len().saturating_sub(1);
        for (i, seg) in self.segments.iter().enumerate() {
            uri.push('/');
            let param_count = seg
                .iter()
                .filter(|p| matches!(p, Part::Param { .. }))
                .count();
            if param_count == 0 {
                for p in seg {
                    if let Part::Text(t) = p {
                        uri.push_str(&escape_braces(t));
                    }
                }
                continue;
            }
            // Optional parameters: Laravel Rust takes `{name?}` as a whole trailing segment.
            if let [
                Part::Param {
                    name,
                    optional: true,
                },
            ] = seg.as_slice()
            {
                if !self.segments[i + 1..]
                    .iter()
                    .all(|s| matches!(s.as_slice(), [Part::Param { optional: true, .. }]))
                {
                    return Err("an optional parameter before a required segment; laravel-rust-http 0.1.4 routing/pattern.rs: \"only trailing parameters may be optional\"".to_owned());
                }
                let req = self.requirement(i, 0, wheres);
                if can_span_segments(&req) {
                    if i != last {
                        return Err(format!(
                            "optional parameter `{name}` whose constraint `{req}` spans segments, before other segments; laravel-rust-http 0.1.4 allows a wildcard only as the last segment"
                        ));
                    }
                    // `horizon/{view?}` with `(.*)`: `/horizon` and `/horizon/{*view}`.
                    let without = if uri.len() > 1 {
                        uri[..uri.len() - 1].to_owned()
                    } else {
                        "/".to_owned()
                    };
                    bare = Some(without);
                    uri.push_str(&format!("{{*{name}}}"));
                    checks.push((
                        name.clone(),
                        format!(
                            "(?s)^(?P<{}>{})$",
                            group(name),
                            Self::check_text(name, &req, wheres)
                        ),
                    ));
                    params.push((name.clone(), name.clone(), true));
                    continue;
                }
                uri.push_str(&format!("{{{name}?}}"));
                if !is_default(&req) {
                    checks.push((
                        name.clone(),
                        format!(
                            "(?s)^(?P<{}>{})$",
                            group(name),
                            Self::check_text(name, &req, wheres)
                        ),
                    ));
                    params.push((name.clone(), name.clone(), true));
                } else {
                    params.push((name.clone(), name.clone(), false));
                }
                continue;
            }
            if seg
                .iter()
                .any(|p| matches!(p, Part::Param { optional: true, .. }))
            {
                return Err("an optional parameter that shares its segment with text or another parameter; laravel-rust-http 0.1.4 routing/pattern.rs: \"optional parameters must occupy a whole trailing segment\"".to_owned());
            }
            // The segment's regex, as Symfony compiles it.
            let first = seg
                .iter()
                .find_map(|p| match p {
                    Part::Param { name, .. } => Some(name.clone()),
                    Part::Text(_) => None,
                })
                .unwrap_or_default();
            let mut regex = String::new();
            let mut spans = false;
            let mut plain = true;
            let mut prefix = String::new();
            let mut seen_param = false;
            for (j, p) in seg.iter().enumerate() {
                match p {
                    Part::Text(t) => {
                        if seen_param {
                            plain = false;
                        } else {
                            prefix.push_str(t);
                        }
                        regex.push_str(&regex_escape(t));
                    }
                    Part::Param { name, .. } => {
                        if seen_param {
                            plain = false;
                        }
                        seen_param = true;
                        let req = self.requirement(i, j, wheres);
                        if can_span_segments(&req) {
                            spans = true;
                        }
                        if !is_default(&req) {
                            plain = false;
                        }
                        regex.push_str(&format!(
                            "(?P<{}>{})",
                            group(name),
                            Self::check_text(name, &req, wheres)
                        ));
                    }
                }
            }
            if spans {
                // `->where('path', '.*')`: the parameter takes the rest of the URI, slashes and
                // all. Laravel Rust's `{*name}` does the same, as the last segment.
                let single = matches!(seg.as_slice(), [Part::Param { .. }]);
                if i != last || !single {
                    return Err(format!(
                        "parameter `{first}` matches across segments (its constraint allows `/`) but isn't the whole last segment; laravel-rust-http 0.1.4 allows a wildcard only as the last segment"
                    ));
                }
                uri.push_str(&format!("{{*{first}}}"));
                checks.push((first.clone(), format!("(?s)^{regex}$")));
                params.push((first.clone(), first.clone(), true));
                continue;
            }
            if plain {
                uri.push_str(&escape_braces(&prefix));
                uri.push_str(&format!("{{{first}}}"));
                params.push((first.clone(), first.clone(), false));
                continue;
            }
            // Text before the first parameter stays in the Laravel Rust segment (`post-{id}`); the
            // check sees the value after it.
            let after_prefix = regex
                .strip_prefix(&regex_escape(&prefix))
                .unwrap_or(&regex)
                .to_owned();
            uri.push_str(&escape_braces(&prefix));
            uri.push_str(&format!("{{{first}}}"));
            checks.push((first.clone(), format!("(?s)^{after_prefix}$")));
            for p in seg {
                if let Part::Param { name, .. } = p {
                    params.push((name.clone(), first.clone(), true));
                }
            }
        }
        if uri.is_empty() {
            uri.push('/');
        }
        Ok(RustUri {
            uri,
            checks,
            params,
            bare,
        })
    }
}

/// The capture group name for a parameter (Rust's regex takes `[_0-9a-zA-Z]` names).
pub fn group(name: &str) -> String {
    let g: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    if g.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        format!("p{g}")
    } else {
        g
    }
}

fn parse_segment(s: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut text = String::new();
    let mut rest = s;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else {
            break;
        };
        text.push_str(&rest[..open]);
        if !text.is_empty() {
            parts.push(Part::Text(std::mem::take(&mut text)));
        }
        let inner = &rest[open + 1..open + close];
        let optional = inner.ends_with('?');
        let name = inner
            .trim_end_matches('?')
            .split(':')
            .next()
            .unwrap_or("")
            .to_owned();
        parts.push(Part::Param { name, optional });
        rest = &rest[open + close + 1..];
    }
    text.push_str(rest);
    if !text.is_empty() {
        parts.push(Part::Text(text));
    }
    parts
}

fn push_part(s: &mut String, p: &Part) {
    match p {
        Part::Text(t) => s.push_str(t),
        Part::Param { name, .. } => {
            s.push('{');
            s.push_str(name);
            s.push('}');
        }
    }
}

/// Symfony's `findNextSeparator`: the first static character after the parameter, if it is a
/// separator. Placeholders are removed first.
fn next_separator(following: &str) -> Option<char> {
    let mut stripped = String::new();
    let mut rest = following;
    while let Some(open) = rest.find('{') {
        match rest[open..].find('}') {
            Some(close)
                if rest[open + 1..open + close]
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '_') =>
            {
                stripped.push_str(&rest[..open]);
                rest = &rest[open + close + 1..];
            }
            _ => break,
        }
    }
    stripped.push_str(rest);
    stripped.chars().next().filter(|c| SEPARATORS.contains(*c))
}

/// Whether a requirement is what Laravel Rust's parameter already matches: one whole segment.
fn is_default(req: &str) -> bool {
    req == "[^/]+" || req == "[^/]++"
}

/// Whether a requirement can match text with a `/` in it (`.*`, `.+`, `[\w/]+`).
pub fn can_span_segments(req: &str) -> bool {
    match regex::Regex::new(&format!("(?s)^(?:{req})$")) {
        Ok(r) => r.is_match("a/b") || r.is_match("/"),
        Err(_) => false,
    }
}

/// Whether a PHP route requirement compiles as a Rust regex.
pub fn compiles(regex: &str) -> bool {
    regex::Regex::new(regex).is_ok()
}

fn regex_escape(t: &str) -> String {
    regex::escape(t)
}

fn regex_escape_char(c: char) -> String {
    regex::escape(&c.to_string())
}

fn escape_braces(t: &str) -> String {
    t.replace('{', "{{").replace('}', "}}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rust(uri: &str, wheres: &[(&str, &str)]) -> RustUri {
        let w = wheres
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        PhpUri::parse(uri).to_rust(&w).expect("expressible")
    }

    #[test]
    fn plain_uris_need_no_checks() {
        let r = rust("api/notes/{note}", &[]);
        assert_eq!(r.uri, "/api/notes/{note}");
        assert!(r.checks.is_empty());
        let r = rust("/", &[]);
        assert_eq!(r.uri, "/");
        let r = rust("post-{id}", &[]);
        assert_eq!(r.uri, "/post-{id}");
        assert!(r.checks.is_empty());
    }

    #[test]
    fn optional_parameters_are_marked_for_the_handler() {
        let u = PhpUri::parse("docks/{dock}/{berth?}");
        assert_eq!(u.params(), vec!["dock", "berth"]);
        assert_eq!(u.params_marked(), vec!["dock", "berth?"]);
    }

    #[test]
    fn text_after_a_parameter_is_checked_with_symfonys_default() {
        // Symfony: `{component}.css` gives `[^/\.]++\.css`: the name can't hold a dot, so
        // `a.global.css` doesn't match it.
        let r = rust("assets/css/{component}.css", &[]);
        assert_eq!(r.uri, "/assets/css/{component}");
        assert_eq!(
            r.checks,
            vec![(
                "component".to_owned(),
                r"(?s)^(?P<component>[^/\.]+)\.css$".to_owned()
            )]
        );
        let re = regex::Regex::new(&r.checks[0].1).unwrap();
        assert_eq!(&re.captures("app.css").unwrap()["component"], "app");
        assert!(!re.is_match("app.global.css"));
        let g = rust("assets/css/{component}.global.css", &[]);
        let re = regex::Regex::new(&g.checks[0].1).unwrap();
        assert_eq!(&re.captures("app.global.css").unwrap()["component"], "app");
    }

    #[test]
    fn where_constraints_are_checked() {
        let r = rust("users/{id}", &[("id", "[0-9]+")]);
        assert_eq!(r.uri, "/users/{id}");
        assert_eq!(r.checks[0].1, "(?s)^(?P<id>[0-9]+)$");
        let r = rust("storage/{path}", &[("path", ".*")]);
        assert_eq!(r.uri, "/storage/{*path}");
        let r = rust("panel/{view?}", &[("view", "(.*)")]);
        assert_eq!(r.uri, "/panel/{*view}");
        assert_eq!(r.bare.as_deref(), Some("/panel"));
    }

    #[test]
    fn two_parameters_in_one_segment() {
        let r = rust("files/{name}.{ext}", &[]);
        assert_eq!(r.uri, "/files/{name}");
        assert_eq!(r.params.len(), 2);
        let re = regex::Regex::new(&r.checks[0].1).unwrap();
        let c = re.captures("report.pdf").unwrap();
        assert_eq!((&c["name"], &c["ext"]), ("report", "pdf"));
    }

    #[test]
    fn what_laravel_rust_cant_express() {
        assert!(PhpUri::parse("a/{x?}/b").to_rust(&BTreeMap::new()).is_err());
        let w: BTreeMap<String, String> = [("p".to_owned(), ".*".to_owned())].into();
        assert!(PhpUri::parse("a/{p}/b").to_rust(&w).is_err());
    }

    /// Symfony sanitizes a constraint before it compiles the route (`Route::sanitizeRequirement`),
    /// so a trailing `$` on a parameter that text follows in its segment matches as in PHP.
    #[test]
    fn constraints_are_sanitized_as_symfony_does() {
        let r = rust("plies/{ply}-{fold}", &[("ply", "[a-z]+$")]);
        let re = regex::Regex::new(&r.checks[0].1).unwrap();
        assert!(re.is_match("ab-cd") && !re.is_match("a1-cd"));
        let r = rust("users/{id}", &[("id", "^[0-9]+$")]);
        assert_eq!(r.checks[0].1, "(?s)^(?P<id>[0-9]+)$");
    }

    /// A constraint that keeps an anchor once sanitized means the whole path in PHP's compiled
    /// route regex: no check of the value can decide it, so the route answers 501 on any value.
    /// A constraint on a name the URI doesn't have (a global `Route::pattern()`) doesn't count.
    #[test]
    fn a_constraint_a_value_check_cant_decide_is_unchecked() {
        let w: BTreeMap<String, String> = [("id".to_owned(), "^\\d+$|^new$".to_owned())].into();
        let uri = PhpUri::parse("things/{id}");
        assert!(uri.unchecked(&w).is_some_and(|why| why.contains("`$`")));
        assert_eq!(uri.to_rust(&w).unwrap().checks[0].1, "(?s)^(?P<id>.*)$");
        let w: BTreeMap<String, String> = [("id".to_owned(), "^[0-9]+$".to_owned())].into();
        assert_eq!(uri.unchecked(&w), None);
        let w: BTreeMap<String, String> = [("pin".to_owned(), "a$|b".to_owned())].into();
        assert_eq!(uri.unchecked(&w), None);
    }
}
