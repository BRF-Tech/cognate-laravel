//! The arguments of PHP's and Laravel's functions. Every translated function is listed with the
//! parameters a translator reads or refuses itself; [`placed`] puts a call's named arguments in
//! their places when the source is read, and marks a call with an argument nobody reads, which
//! answers 501 wherever it is translated. A function that isn't listed isn't translated.

use crate::php::{Arg, Expr};

/// `name`: the parameters in PHP's order. `depth=512` isn't read: only that value, PHP's default,
/// may be written. `...values` takes any number.
const FUNCTIONS: &[(&str, &[&str])] = &[
    ("__", &["key", "replace", "locale"]),
    ("abort", &["code", "message", "headers"]),
    ("abort_if", &["boolean", "code", "message", "headers"]),
    ("abort_unless", &["boolean", "code", "message", "headers"]),
    ("abs", &["num"]),
    ("app", &["abstract", "parameters"]),
    ("app_path", &["path"]),
    ("array_diff_key", &["array", "...arrays"]),
    ("array_fill", &["start_index", "count", "value"]),
    ("array_filter", &["array", "callback", "mode"]),
    ("array_flip", &["array"]),
    ("array_is_list", &["array"]),
    ("array_key_exists", &["key", "array"]),
    ("array_keys", &["array", "filter_value", "strict"]),
    ("array_map", &["callback", "array", "...arrays"]),
    ("array_merge", &["...arrays"]),
    ("array_rand", &["array", "num"]),
    ("array_sum", &["array"]),
    ("array_values", &["array"]),
    ("asset", &["path", "secure"]),
    ("auth", &["guard"]),
    ("back", &["status", "headers", "fallback"]),
    ("base64_decode", &["string", "strict"]),
    ("base64_encode", &["string"]),
    ("base_path", &["path"]),
    ("basename", &["path", "suffix"]),
    ("bin2hex", &["string"]),
    ("boolval", &["value"]),
    ("ceil", &["num"]),
    ("chop", &["string", "characters"]),
    ("collect", &["value"]),
    ("config", &["key", "default"]),
    ("config_path", &["path"]),
    ("count", &["value", "mode=0"]),
    ("csrf_field", &[]),
    ("csrf_token", &[]),
    ("database_path", &["path"]),
    ("dechex", &["num"]),
    ("dirname", &["path", "levels"]),
    ("dispatch", &["job"]),
    ("dispatch_sync", &["job", "handler"]),
    ("e", &["value", "doubleEncode"]),
    ("env", &["key", "default"]),
    ("event", &["...args"]),
    ("explode", &["separator", "string", "limit"]),
    ("extension_loaded", &["extension"]),
    ("file_exists", &["filename"]),
    ("filter_var", &["value", "filter", "options"]),
    ("floatval", &["value"]),
    ("floor", &["num"]),
    ("get_class", &["object"]),
    ("hash", &["algo", "data", "binary", "options=[]"]),
    ("hash_equals", &["known_string", "user_string"]),
    ("hash_hmac", &["algo", "data", "key", "binary"]),
    ("hexdec", &["hex_string"]),
    ("implode", &["separator", "array"]),
    ("in_array", &["needle", "haystack", "strict"]),
    ("intdiv", &["num1", "num2"]),
    ("intval", &["value", "base"]),
    ("is_array", &["value"]),
    ("is_dir", &["filename"]),
    ("is_file", &["filename"]),
    ("is_int", &["value"]),
    ("is_null", &["value"]),
    ("is_numeric", &["value"]),
    ("is_string", &["value"]),
    ("join", &["separator", "array"]),
    (
        "json_decode",
        &["json", "associative", "depth=512", "flags=0"],
    ),
    ("json_encode", &["value", "flags", "depth=512"]),
    ("lang_path", &["path"]),
    ("ltrim", &["string", "characters"]),
    ("max", &["value", "...values"]),
    ("mb_strtolower", &["string", "encoding"]),
    ("mb_strtoupper", &["string", "encoding"]),
    ("mb_substr", &["string", "start", "length", "encoding"]),
    ("min", &["value", "...values"]),
    ("mt_getrandmax", &[]),
    ("mt_rand", &["min", "max"]),
    ("mt_srand", &["seed", "mode"]),
    ("nl2br", &["string", "use_xhtml"]),
    ("now", &["tz"]),
    (
        "number_format",
        &[
            "num",
            "decimals",
            "decimal_separator",
            "thousands_separator",
        ],
    ),
    ("old", &["key", "default"]),
    ("public_path", &["path"]),
    ("random_bytes", &["length"]),
    ("random_int", &["min", "max"]),
    ("redirect", &["to", "status", "headers", "secure"]),
    ("request", &["key", "default"]),
    ("resolve", &["name", "parameters"]),
    ("resource_path", &["path"]),
    ("response", &["content", "status", "headers=[]"]),
    ("round", &["num", "precision", "mode"]),
    ("route", &["name", "parameters", "absolute"]),
    ("rtrim", &["string", "characters"]),
    ("session", &["key", "default"]),
    ("sizeof", &["value", "mode=0"]),
    ("sprintf", &["format", "...values"]),
    ("storage_path", &["path"]),
    ("str_contains", &["haystack", "needle"]),
    ("str_ends_with", &["haystack", "needle"]),
    ("str_pad", &["string", "length", "pad_string", "pad_type"]),
    ("str_repeat", &["string", "times"]),
    ("str_replace", &["search", "replace", "subject", "count"]),
    ("str_starts_with", &["haystack", "needle"]),
    ("strlen", &["string"]),
    ("strtolower", &["string"]),
    ("strtoupper", &["string"]),
    ("strtr", &["string", "from", "to"]),
    ("substr", &["string", "offset", "length"]),
    ("tenancy", &[]),
    ("tenant", &["key"]),
    ("time", &[]),
    ("to_route", &["route", "parameters", "status", "headers"]),
    ("today", &["tz"]),
    ("trans", &["key", "replace", "locale"]),
    ("trans_choice", &["key", "number", "replace", "locale"]),
    ("trim", &["string", "characters"]),
    ("ucfirst", &["string"]),
    ("url", &["path", "parameters", "secure"]),
    ("view", &["view", "data", "mergeData"]),
];

const UNREAD: &str = "() with an argument that isn't read";

fn params(name: &str) -> Option<&'static [&'static str]> {
    FUNCTIONS.iter().find(|(n, _)| *n == name).map(|(_, p)| *p)
}

/// Whether a translator may know the function.
pub(crate) fn listed(name: &str) -> bool {
    params(name).is_some()
}

/// A call's arguments in the order of the function's parameters. A call that names an argument
/// after one it leaves out, spreads one, or gives one nobody reads keeps its arguments, behind one
/// that is never translated ([`refused`]).
pub(crate) fn placed(name: &str, args: Vec<Arg>) -> Vec<Arg> {
    let Some(params) = params(name) else {
        return args;
    };
    if args.is_empty() {
        return args;
    }
    match in_order(params, &args) {
        Some(args) => args,
        None => {
            let mark = Arg {
                name: None,
                value: Expr::Unsupported(format!("{name}{UNREAD}")),
                spread: false,
            };
            std::iter::once(mark).chain(args).collect()
        }
    }
}

/// Why a call's arguments aren't translated, where [`placed`] marked them.
pub(crate) fn refused(args: &[Arg]) -> Option<&str> {
    match args.first().map(|a| &a.value) {
        Some(Expr::Unsupported(why)) if why.ends_with(UNREAD) => Some(why.as_str()),
        _ => None,
    }
}

fn in_order(params: &[&str], args: &[Arg]) -> Option<Vec<Arg>> {
    let any = params.last().is_some_and(|p| p.starts_with("..."));
    let mut given: Vec<Option<&Expr>> = Vec::new();
    for arg in args {
        let at = match &arg.name {
            _ if arg.spread => return None,
            None => given.len(),
            Some(name) => {
                let named = |p: &&str| p.split('=').next() == Some(name.as_str());
                params.iter().position(named)?
            }
        };
        if at >= given.len() {
            given.resize(at + 1, None);
        }
        if given[at].replace(&arg.value).is_some() {
            return None;
        }
    }
    let mut out = Vec::new();
    for (at, value) in given.into_iter().enumerate() {
        let value = value?;
        match params.get(at) {
            Some(param) => match param.split_once('=') {
                Some((_, default)) if !is_default(value, default) => return None,
                Some(_) => continue,
                None => {}
            },
            None if any => {}
            None => return None,
        }
        out.push(Arg {
            name: None,
            value: value.clone(),
            spread: false,
        });
    }
    Some(out)
}

fn is_default(value: &Expr, default: &str) -> bool {
    match value {
        Expr::Int(i) => i.to_string() == default,
        Expr::Array(items) => items.is_empty() && default == "[]",
        _ => false,
    }
}

/// What [`probe`] does to one call of each method of the app's classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Probe {
    /// Adds an argument.
    Added(usize, Extra),
    /// Gives the last argument a name PHP's parameters don't have.
    Named(usize),
}

/// An argument [`Probe::Added`] adds: a plain value, so only what reads it can refuse it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extra {
    Text,
    Number,
    Null,
    False,
}

impl Extra {
    fn value(self) -> Expr {
        match self {
            Extra::Text => Expr::Str("an added argument".to_owned()),
            Extra::Number => Expr::Int(7919),
            Extra::Null => Expr::Null,
            Extra::False => Expr::Bool(false),
        }
    }
}

thread_local! {
    static PROBE: std::cell::Cell<Option<Probe>> = const { std::cell::Cell::new(None) };
    static PROBED: std::cell::RefCell<Vec<(String, String)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Runs `work` with the calls of the files it reads changed, and gives the changed ones: the
/// method (`App\Models\Post::publish`) and the call in it, empty for one that stays as it is. A
/// body that is translated as it was dropped the argument. For the tests only.
pub fn probed<R>(change: Probe, work: impl FnOnce() -> R) -> (R, Vec<(String, String)>) {
    PROBE.set(Some(change));
    let out = work();
    PROBE.set(None);
    (out, PROBED.take())
}

pub(crate) fn probe(file: &mut crate::php::File) {
    let Some(change) = PROBE.get() else {
        return;
    };
    let (Probe::Added(nth, _) | Probe::Named(nth)) = change;
    for class in &mut file.classes {
        for method in &mut class.methods {
            let mut seen = 0;
            for s in &mut method.body {
                crate::php::rewrite_stmt(s, &mut |e| {
                    let (mut shown, args) = match e {
                        Expr::MethodCall { method, args, .. } => (format!("->{method}()"), args),
                        Expr::StaticCall {
                            class,
                            method,
                            args,
                        } => (format!("{class}::{method}()"), args),
                        _ => return,
                    };
                    seen += 1;
                    if seen != nth + 1 {
                        return;
                    }
                    match change {
                        Probe::Added(_, extra) => args.push(Arg {
                            name: None,
                            value: extra.value(),
                            spread: false,
                        }),
                        Probe::Named(_) => match args.last_mut() {
                            Some(last) if last.name.is_none() && !last.spread => {
                                last.name = Some("cognateProbe".to_owned());
                            }
                            _ => shown.clear(),
                        },
                    }
                    PROBED.with_borrow_mut(|all| {
                        all.push((format!("{}::{}", class.fqn, method.name), shown));
                    });
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn call(source: &str) -> Vec<Arg> {
        let file = crate::php::parse(format!("<?php return {source};").as_bytes());
        match file.returned() {
            Some(Expr::Call(_, args)) => args.clone(),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn named_arguments_take_their_places() {
        for (named, plain) in [
            ("env(default: 'a', key: 'B')", "env('B', 'a')"),
            ("env('B', default: 'a')", "env('B', 'a')"),
            ("response(status: 201, content: 'a')", "response('a', 201)"),
            ("count($a, 0)", "count($a)"),
            ("count(mode: 0, value: $a)", "count($a)"),
            ("json_decode($a, true, 512, 0)", "json_decode($a, true)"),
            ("max(1, 2, 3)", "max(1, 2, 3)"),
            ("array_merge($a, $b, $c)", "array_merge($a, $b, $c)"),
        ] {
            assert_eq!(call(named), call(plain), "{named}");
            assert_eq!(refused(&call(named)), None, "{named}");
        }
    }

    #[test]
    fn an_argument_nobody_reads_marks_the_call() {
        for source in [
            "count($a, 1)",
            "sizeof($a, COUNT_RECURSIVE)",
            "json_encode($a, 0, 1)",
            "json_decode($a, true, 1)",
            "json_decode($a, true, 512, JSON_THROW_ON_ERROR)",
            "json_decode($a, true, flags: 1)",
            "response('a', 201, ['X-Probe' => 'yes'])",
            "response('a', headers: [])",
            "env(...$a)",
            "env('A', 'b', 'c')",
            "env('A', key: 'B')",
            "strlen('a', 'b')",
            "strlen(text: 'a')",
            "now('UTC', 1)",
        ] {
            let args = call(source);
            assert!(refused(&args).is_some(), "{source}: {args:?}");
        }
    }

    #[test]
    fn a_function_that_is_not_listed_keeps_its_arguments() {
        let args = call("their_helper(b: 1, a: 2)");
        assert_eq!(args.len(), 2);
        assert_eq!(args[0].name.as_deref(), Some("b"));
        assert!(!listed("their_helper"));
    }

    /// Names the sources compare a call's with, without translating the function: what it may
    /// change, or that it can't be followed.
    const NOT_TRANSLATED: &[&str] = &[
        "call_user_func",
        "call_user_func_array",
        "compact",
        "extract",
        "get_defined_vars",
        "getenv",
        "parse_str",
        "validator",
    ];

    /// Every function a source of this crate compares a call's name with is listed, with the
    /// arguments it reads.
    #[test]
    fn every_translated_function_is_listed() {
        let mut names = BTreeSet::new();
        for entry in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "rs") {
                compared(&std::fs::read_to_string(&path).unwrap(), &mut names);
            }
        }
        assert!(names.contains("env") && names.contains("abort_if") && names.contains("count"));
        // The generator's own calls have a space in their names.
        let php = |n: &str| n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        let missing: Vec<&String> = names
            .iter()
            .filter(|n| php(n))
            .filter(|n| !listed(n) && !NOT_TRANSLATED.contains(&n.as_str()))
            .collect();
        assert!(
            missing.is_empty(),
            "functions without their parameters in FUNCTIONS: {missing:?}"
        );
    }

    /// The names after `Expr::Call(name, ..)` in `name == ".."` and `matches!(name.as_str(), ..)`.
    fn compared(source: &str, names: &mut BTreeSet<String>) {
        for part in source.split("Expr::Call(").skip(1) {
            let var: String = part
                .trim_start()
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            // As one line, up to the next pattern.
            let near: String = part.chars().take(600).collect();
            let near = near.split_whitespace().collect::<Vec<_>>().join(" ");
            let near = near.replace("( ", "(");
            let end = ["Expr::Prop", "Expr::MethodCall", "Expr::StaticCall"]
                .iter()
                .filter_map(|other| near.find(other))
                .min();
            let near = &near[..end.unwrap_or(near.len())];
            if var.is_empty() || var == "_" {
                continue;
            }
            for (at, _) in near.match_indices(&format!("{var} == \"")) {
                let before = near[..at].chars().next_back();
                if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let text = &near[at + var.len() + 5..];
                names.extend(text.split('"').next().map(str::to_owned));
            }
            let listed = format!("matches!({var}.as_str(), ");
            for (at, _) in near.match_indices(&listed) {
                let list = near[at + listed.len()..].split(')').next().unwrap_or("");
                names.extend(list.split('"').skip(1).step_by(2).map(str::to_owned));
            }
        }
    }
}
