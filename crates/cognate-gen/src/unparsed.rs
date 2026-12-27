//! App files the PHP parser can't read in full. Its error recovery leaves out what it couldn't
//! read and goes on, so what is left of such a file can look like a whole one: a method without
//! its first statements, a model without its `$fillable`, a config file without a key. Nothing
//! read from it is a fact, and neither is anything that isn't in it.
//!
//! [`read`] looks at every file the generator may read before the first one is used, and
//! `Facts::parse`, which every reader goes through, hands out the result:
//!
//! - A controller only its own routes reach ([`only_its_routes`]): its routes answer 501. The
//!   file's bodies are replaced by a statement no translator takes.
//! - Any other file: a provider, a model, a config or route file changes what the rest of the app
//!   does without being named there. Every function body of the app is replaced, so every handler,
//!   job, command, policy, middleware and service is a named gap, and the routes answer 501.
//!
//! What a package owns still goes to PHP whole. Blade templates aren't PHP files: `blade` checks
//! the PHP in them itself. The test directories of the app and its modules, `node_modules` and
//! `vendor` aren't the app's running code, though some readers walk them: a file there that
//! doesn't parse is read as an empty one, and refuses the app if running code names what it
//! declares. The one part of `vendor` whose PHP the generator reads, the framework's default
//! config files, counts like the app's own.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::facts::Facts;
use crate::php::{self, Expr, File, Stmt};
use crate::report::{Gap, GapClass, Kind, Status, Unit};

/// The construct of every gap this module names.
pub const CONSTRUCT: &str = "a PHP file the parser can't read in full";

const FRAMEWORK_CONFIG: &str = "vendor/laravel/framework/config";

/// The first error of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Broken {
    pub line: u32,
    pub message: String,
    pub errors: usize,
    /// Only the file's own routes are refused, not the whole app.
    pub local: bool,
}

/// The files that don't parse, by path.
#[derive(Debug, Clone, Default)]
pub struct Unparsed {
    pub files: BTreeMap<String, Broken>,
    /// Those outside the running app that no running code names: nothing is read from them.
    pub outside: BTreeSet<String>,
}

impl Unparsed {
    /// The file that keeps the whole app from being translated, if one does.
    pub fn refuses_app(&self) -> Option<(&str, &Broken)> {
        self.files
            .iter()
            .find(|(_, b)| !b.local)
            .map(|(f, b)| (f.as_str(), b))
    }

    /// Why nothing may be translated from `file`.
    pub fn gap(&self, file: Option<&str>) -> Option<Gap> {
        file.and_then(|f| self.files.get_key_value(f))
            .map(|(f, b)| (f.as_str(), b))
            .or_else(|| self.refuses_app())
            .map(|(f, b)| gap(f, b))
    }

    /// What replaces a function body of `file`; `None` when the file stays as it is.
    pub fn replacement(&self, file: &str) -> Option<String> {
        let gap = self.gap(Some(file))?;
        Some(format!("{CONSTRUCT}: {}", gap.location.unwrap_or_default()))
    }
}

fn gap(file: &str, b: &Broken) -> Gap {
    let rest = match b.errors {
        0 | 1 => String::new(),
        n => format!(" (the first of {n} errors)"),
    };
    let reach = if b.local {
        "the routes of this controller aren't translated"
    } else {
        "the rest of the app may depend on what it says, so nothing of the app is translated"
    };
    Gap {
        class: GapClass::NotYet,
        construct: CONSTRUCT.to_owned(),
        location: Some(format!("{file}:{}", b.line)),
        evidence: format!(
            "the PHP parser stops at {file}:{}: {}{rest}. It leaves out what it can't read, so {reach}",
            b.line, b.message
        ),
        bridge: None,
    }
}

/// Whether a file isn't the running app's code (the module's doc says why). Only the test
/// directory of the app or of a module counts as one: deeper down (`app/Console/Commands/Tests`)
/// Laravel may find a class without anything naming it.
pub fn outside(rel: &str) -> bool {
    if rel
        .strip_prefix(FRAMEWORK_CONFIG)
        .is_some_and(|r| r.starts_with('/'))
    {
        return false;
    }
    rel.split('/')
        .any(|d| matches!(d, "vendor" | "node_modules"))
        || in_tests(rel)
}

fn in_tests(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    let dir = match parts[0] {
        "app" => parts.get(1),
        "Modules" => parts.get(2),
        _ => parts.first(),
    };
    dir.is_some_and(|d| matches!(*d, "tests" | "Tests"))
}

pub fn is_blade(rel: &str) -> bool {
    rel.ends_with(".blade.php")
}

/// Every PHP file the generator may parse, Blade templates included.
pub(crate) fn candidates(facts: &Facts) -> BTreeSet<String> {
    fn walk(app: &Path, rel: &str, depth: usize, out: &mut BTreeSet<String>) {
        let Ok(entries) = std::fs::read_dir(app.join(rel)) else {
            return;
        };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let path = format!("{rel}/{name}");
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_dir() {
                if depth < 32 && !name.starts_with('.') && !outside(&path) {
                    walk(app, &path, depth + 1, out);
                }
            } else if name.ends_with(".php") {
                out.insert(path);
            }
        }
    }
    let mut out: BTreeSet<String> = facts.app_php_files().into_iter().collect();
    for dir in [
        "app",
        "Modules",
        "bootstrap",
        "config",
        "lang",
        "resources/lang",
        "resources/views",
        "routes",
        FRAMEWORK_CONFIG,
    ] {
        walk(&facts.app_dir, dir, 0, &mut out);
    }
    out
}

/// Parses every candidate file and finds those that don't parse. The parsed files go to `parsed`,
/// by path, so they aren't parsed again.
pub fn read(facts: &Facts, parsed: &mut Vec<(String, File)>) -> Unparsed {
    let candidates = candidates(facts);
    let mut out = Unparsed::default();
    let mut not_running = Vec::new();
    for rel in candidates.iter().filter(|f| !is_blade(f)) {
        let Ok(source) = std::fs::read(facts.app_dir.join(rel)) else {
            continue;
        };
        let file = php::parse(&source);
        if let Some(b) = broken(&file) {
            if outside(rel) {
                not_running.push((
                    rel.clone(),
                    b,
                    String::from_utf8_lossy(&source).into_owned(),
                ));
            } else {
                out.files.insert(rel.clone(), b);
            }
        }
        parsed.push((rel.clone(), file));
    }
    for (rel, b, source) in not_running {
        let mut names = declared(&source);
        if in_tests(&rel) {
            names.extend(stem(&rel));
        }
        if named_by_running_code(facts, &names, &candidates, |_| true) {
            out.files.insert(rel, b);
        } else {
            out.outside.insert(rel);
        }
    }
    let local: Vec<String> = out
        .files
        .keys()
        .filter(|f| only_its_routes(facts, f, &candidates))
        .cloned()
        .collect();
    for f in local {
        if let Some(b) = out.files.get_mut(&f) {
            b.local = true;
        }
    }
    out
}

pub fn broken(file: &File) -> Option<Broken> {
    (file.parse_errors > 0).then(|| {
        let (line, message) = file
            .first_error
            .clone()
            .unwrap_or((1, "a syntax error".to_owned()));
        Broken {
            line,
            message,
            errors: file.parse_errors,
            local: false,
        }
    })
}

/// Whether nothing but its own routes reaches the code of `rel`: a controller that is the action
/// of a route, and none of whose names is a word of any other file but the route files.
fn only_its_routes(facts: &Facts, rel: &str, candidates: &BTreeSet<String>) -> bool {
    if !rel.contains("/Http/Controllers/") {
        return false;
    }
    let is_action = facts.routes.iter().any(|r| {
        let class = r.action.split('@').next().unwrap_or(&r.action);
        facts.class_file(class).as_deref() == Some(rel)
    });
    if !is_action {
        return false;
    }
    let Ok(source) = std::fs::read(facts.app_dir.join(rel)) else {
        return false;
    };
    let mut names = declared(&String::from_utf8_lossy(&source));
    names.extend(stem(rel));
    !named_by_running_code(facts, &names, candidates, |f| f != rel && !is_route_file(f))
}

fn stem(rel: &str) -> Option<String> {
    Path::new(rel)
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
}

/// Whether one of `names` is a word of a file of the running app that `look` takes, Blade
/// templates included. A file that can't be read may name it.
fn named_by_running_code(
    facts: &Facts,
    names: &BTreeSet<String>,
    candidates: &BTreeSet<String>,
    look: impl Fn(&str) -> bool,
) -> bool {
    !candidates
        .iter()
        .filter(|f| !outside(f) && look(f))
        .all(|f| {
            std::fs::read(facts.app_dir.join(f)).is_ok_and(|text| {
                !words(&String::from_utf8_lossy(&text))
                    .any(|w| names.contains(&w.to_ascii_lowercase()))
            })
        })
}

fn is_route_file(rel: &str) -> bool {
    let mut parts = rel.split('/');
    match parts.next() {
        Some("routes") => true,
        Some("Modules") => parts
            .nth(1)
            .is_some_and(|d| d.eq_ignore_ascii_case("routes")),
        _ => false,
    }
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|w| !w.is_empty())
}

/// The names a source declares, lower case, read from its text (the parser may have left the
/// declaration out): the word after `class`, `trait`, `interface`, `enum`, or a `function` at the
/// start of a line without indentation.
fn declared(source: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for line in source.lines() {
        let mut parts = line.split_whitespace().peekable();
        while parts
            .next_if(|w| {
                ["abstract", "final", "readonly"]
                    .iter()
                    .any(|m| w.eq_ignore_ascii_case(m))
            })
            .is_some()
        {}
        let Some(keyword) = parts.next().map(str::to_ascii_lowercase) else {
            continue;
        };
        let declares = matches!(keyword.as_str(), "class" | "trait" | "interface" | "enum")
            || keyword == "function" && !line.starts_with(char::is_whitespace);
        if declares && let Some(name) = parts.next().and_then(|w| words(w).next()) {
            out.insert(name.to_ascii_lowercase());
        }
    }
    out
}

/// Replaces every function body and top-level statement of `file` by one statement no translator
/// takes. A class of a file that doesn't parse also loses its parent and traits: a
/// method missing from it may be one the parser left out, not an inherited one.
pub fn replace_bodies(file: &mut File, why: &str) {
    let broken = file.parse_errors > 0;
    let body = |line: u32| vec![Stmt::Unsupported(line, why.to_owned())];
    for f in &mut file.functions {
        f.body = body(f.line);
    }
    for c in &mut file.classes {
        for m in c.methods.iter_mut().filter(|m| !m.is_abstract) {
            m.body = body(m.line);
        }
        if broken {
            c.extends = None;
            c.traits.clear();
        }
    }
    // Route and bootstrap files: a statement may hold closures anywhere. The returned array of a
    // config or language file stays, for the units that describe the file.
    for s in &mut file.statements {
        if !matches!(s, Stmt::Return(_, Some(Expr::Array(_)))) {
            *s = Stmt::Unsupported(s.line(), why.to_owned());
        }
    }
}

/// Leaves nothing of a file outside the running app to read. Its errors stay counted.
pub fn empty(file: &mut File) {
    file.classes.clear();
    file.functions.clear();
    file.statements.clear();
}

/// Names the files that don't parse on the units read from them, and on every unit when the whole
/// app is refused: none of those is complete. One warning per file, for what has no unit left.
pub fn note(facts: &Facts, units: &mut [Unit], warnings: &mut Vec<String>) {
    let unparsed = facts.unparsed();
    if unparsed.files.is_empty() {
        return;
    }
    let refused = unparsed.refuses_app().is_some();
    for u in units {
        // What runs in PHP, and the tables, which come from the database.
        if u.kind == Kind::Migration
            || u.details.get("body").and_then(serde_json::Value::as_str) == Some("forwarded")
        {
            continue;
        }
        let source = u
            .source
            .as_deref()
            .map(|s| match s.rsplit_once(':') {
                Some((f, l)) if l.parse::<u32>().is_ok() => f,
                _ => s,
            })
            .map(str::to_owned);
        let file = source
            .filter(|f| unparsed.files.contains_key(f))
            .or_else(|| {
                let class = u.id.split_once(':')?.1.split(['@', '#', ':']).next()?;
                facts
                    .class_file(class)
                    .filter(|f| unparsed.files.contains_key(f))
            });
        if file.is_none() && (!refused || u.status == Status::KeptInPhp) {
            continue;
        }
        let Some(gap) = unparsed.gap(file.as_deref()) else {
            continue;
        };
        if u.status == Status::Generated {
            u.status = Status::Partial;
        }
        if !u.gaps.contains(&gap) {
            u.gaps.push(gap);
        }
    }
    for (f, b) in &unparsed.files {
        warnings.push(gap(f, b).evidence);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_with_an_error_says_where_the_first_one_is() {
        let file = php::parse(b"<?php\nfunction f()\n{\n    $a = ;\n    return 1;\n}\n");
        let b = broken(&file).unwrap();
        assert_eq!(b.line, 4, "{b:?}");
        assert!(!b.message.is_empty() && b.errors > 0, "{b:?}");
        assert_eq!(broken(&php::parse(b"<?php\nreturn 1;\n")), None);
    }

    #[test]
    fn only_running_app_code_counts() {
        for f in [
            "tests/T.php",
            "app/tests/Unit/T.php",
            "Modules/Blog/Tests/T.php",
            "app/node_modules/x/a.php",
            "vendor/laravel/framework/src/A.php",
            "vendor/laravel/framework/config-x/a.php",
        ] {
            assert!(outside(f), "{f}");
        }
        for f in [
            "app/A.php",
            "app/Console/Commands/Tests/RunTests.php",
            "src/Tests/Exam.php",
            "config/app.php",
            "vendor/laravel/framework/config/app.php",
        ] {
            assert!(!outside(f), "{f}");
        }
    }

    #[test]
    fn declared_names_are_read_from_the_text() {
        let names = declared(
            "<?php\n// class of its own\nfinal readonly class Post extends Base {\n  function show() {}\n}\nenum Kind: string {}\nfunction helper($a) {}\n",
        );
        assert_eq!(
            names.into_iter().collect::<Vec<_>>(),
            ["helper", "kind", "post"]
        );
    }

    #[test]
    fn replaced_bodies_hold_nothing_to_translate() {
        let mut file = php::parse(
            b"<?php\nclass A extends B {\n  use T;\n  function f() { return 1; }\n  function g() {}\n}\nRoute::get('/', fn () => 1);\n",
        );
        file.parse_errors = 1;
        replace_bodies(&mut file, "why");
        let c = &file.classes[0];
        assert!(c.extends.is_none() && c.traits.is_empty());
        for m in &c.methods {
            assert_eq!(m.body, [Stmt::Unsupported(m.line, "why".to_owned())]);
        }
        assert!(file.closures().is_empty());
    }
}
