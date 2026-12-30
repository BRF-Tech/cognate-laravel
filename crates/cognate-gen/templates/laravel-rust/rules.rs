//! `$request->validate([...])` as Laravel's validator answers it. The generated inputs
//! (src/http/inputs/) carry PHP's rules as the app wrote them; this file runs them on the request's
//! input the way `Illuminate\Validation\Validator` does: field by field, rule by rule, on the value
//! as it came (`7` and `"7"` stay what they are), with Laravel's English messages.
//!
//! What it doesn't follow answers `501`, and only when PHP would have run it: a rule, an argument or
//! a kind of value that isn't here. A rule is never skipped.
//!
//! The rules, the messages and the pattern of `url` follow Laravel's (MIT, Copyright (c) Taylor
//! Otwell); that pattern is Symfony's UrlValidator's (MIT, Copyright (c) Fabien Potencier).

#![allow(dead_code)]

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::OnceLock;

use laravel::http::{Request, UploadedFile};
use laravel::validation::regex::{Regex, bytes};
use laravel::validation::{InvalidInput, ValidatesRequest, ValidationError};
use serde_json::{Map, Value};

use crate::php::not_translated;

/// One rule as PHP has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule<'a> {
    /// `max:3`.
    Text(&'a str),
    /// `Rule::enum()` with the values of the enum's cases, `whole` when they are ints.
    Enum { values: &'a [&'a str], whole: bool },
    /// `unique` but for the row whose `column` holds the call's `at`th ignored value.
    Ignoring { rule: &'a str, column: &'a str, at: usize },
    /// A rule object or a closure; the text says which.
    Unread(&'a str),
}

/// The arguments of one `validate()` call, in PHP's order.
#[derive(Debug, Clone, Copy, Default)]
pub struct Rules<'a> {
    pub fields: &'a [(&'a str, &'a [Rule<'a>])],
    pub messages: &'a [(&'a str, &'a str)],
    pub attributes: &'a [(&'a str, &'a str)],
    /// Why the call can't be read; every request answers `501` then.
    pub unread: Option<&'a str>,
    /// Why Laravel's own English lines aren't the app's; only a refused request answers `501` then.
    pub lines: Option<&'a str>,
}

/// The uploaded files under rule keys: the one laravel-rust took, or its messages.
pub type Files = Vec<(&'static str, Result<UploadedFile, Vec<String>>)>;

/// A `validate()` call: its rules, and the uploaded files laravel-rust read for it.
pub trait Input: ValidatesRequest {
    const RULES: Rules<'static>;
    /// The keys whose rules ask for a file.
    const FILES: &'static [&'static str] = &[];
    /// The files that came, with their keys.
    fn files(&self) -> Vec<(&'static str, UploadedFile)> {
        Vec::new()
    }
}

/// `$data` of `$data = $request->validate([...])`: the values as the request sent them.
#[derive(Debug, Clone)]
pub struct Valid {
    data: Map<String, Value>,
    files: BTreeMap<&'static str, UploadedFile>,
}

/// PHP's `$request->validate([...])`: who may submit it, the input as PHP's middleware leaves it,
/// the rules. `ignored` is what its `unique` rules leave out, as text. An answer `422` or a redirect
/// back with the messages is laravel-rust's own.
pub async fn validate<T>(request: &mut Request, ignored: &[String]) -> laravel::Result<Valid>
where
    T: serde::de::DeserializeOwned + Input + Send,
{
    let rules = &T::RULES;
    let odd = rules.fields.iter().any(|(key, _)| key.starts_with('*') || digits(key));
    crate::http::php_input::before_validate(request, odd).await?;
    if !T::authorize(request).await? {
        return Err(laravel::abort_with(403, "This action is unauthorized."));
    }
    let data = request_data(request).await?;
    let mut files: Files = Vec::new();
    // The input tree has no uploaded files: laravel-rust reads them, and checks their size.
    if crate::http::php_input::multipart(request) {
        let file = |rule: &Rule| matches!(rule, Rule::Text(t) if ["file", "image", "mimes", "mimetypes", "extensions", "dimensions"].contains(&t.split(':').next().unwrap_or_default()));
        if rules.fields.iter().any(|(key, list)| key.contains(['.', '*']) && list.iter().any(file)) {
            return Err(not_translated("the rules of a list of uploaded files"));
        }
        match request.validate::<T>().await {
            // An empty client filename is a browser's unselected file input.
            Ok(valid) => files.extend(valid.files().into_iter()
                .filter(|(_, file)| !file.client_name().is_empty())
                .map(|(key, file)| (key, Ok(file)))),
            Err(ValidationError::Failed(error)) => return Err(error),
            Err(ValidationError::Invalid(invalid)) => {
                if T::FILES.len() > 1 {
                    return Err(not_translated("an uploaded file that is refused beside another one's rules"));
                }
                for (key, messages) in invalid.errors() {
                    match T::FILES.iter().find(|file| *file == key) {
                        Some(file) => files.push((file, Err(messages.clone()))),
                        // Laravel Rust reports duplicate uploads even on a text-only
                        // form. An unrelated conflict cannot affect its validated fields.
                        None if T::FILES.is_empty() && !rules.fields.iter().any(|(field, _)| {
                            let root = field.split('.').next().unwrap_or_default();
                            root == "*" || key.split('.').next() == Some(root)
                        }) => continue,
                        None => return Err(not_translated(format!("an uploaded file under a key whose rules ask for none: {key}"))),
                    }
                }
            }
        }
    }
    match check(rules, &data, &files, ignored).await? {
        Ok(valid) => {
            // cognate: passed
            Ok(Valid { data: valid, files: files.into_iter().filter_map(|(key, file)| Some((key, file.ok()?))).collect() })
        }
        Err(invalid) => {
            // cognate: refused
            // PHP's old input has the query's keys; without a body to merge them into,
            // laravel-rust's hasn't.
            if !request.expects_json() && !crate::http::php_input::merges_query(request) {
                return Err(crate::http::php_input::not_here(request, "a validation redirect with old query input"));
            }
            if !request.expects_json() && data.get("_error_bag").is_some_and(Value::is_string) {
                return Err(crate::http::php_input::not_here(request, "a validation redirect into a named error bag"));
            }
            Err(ValidationError::Invalid(invalid).into())
        }
    }
}

/// The input as PHP's `TrimStrings` and `ConvertEmptyStringsToNull` leave it, its JSON objects as
/// PHP's arrays.
pub fn input(tree: Map<String, Value>) -> Map<String, Value> {
    tree.into_iter()
        .map(|(key, value)| {
            let value = php_value(crate::php::cleaned(&key, value));
            (key, value)
        })
        .collect()
}

/// Validation sees merge() replacements exactly as supplied by the handler, including empty text.
pub async fn request_data(request: &mut Request) -> laravel::Result<Map<String, Value>> {
    let mut tree = crate::http::php_input::input_tree(request).await?;
    for (key, value) in &mut tree {
        if crate::http::php_input::merged(request, key).is_none() {
            *value = crate::php::cleaned(key, value.take());
        }
        *value = php_value(value.take());
    }
    Ok(tree)
}

fn php_value(v: Value) -> Value {
    match v {
        Value::Array(a) => Value::Array(a.into_iter().map(php_value).collect()),
        Value::Object(o) => {
            // PHP has one array type: the keys 0, 1, .. in order are a list, and `{}` is `[]`.
            let list = o.keys().enumerate().all(|(i, k)| *k == i.to_string());
            let mut entries = o.into_iter().map(|(k, v)| (k, php_value(v)));
            if list {
                Value::Array(entries.by_ref().map(|(_, v)| v).collect())
            } else {
                Value::Object(entries.collect())
            }
        }
        other => other,
    }
}

// The rules -----------------------------------------------------------------------------------

/// A rule read: its name in snake case and its arguments.
#[derive(Clone)]
struct Read<'a> {
    name: &'a str,
    args: Vec<String>,
}

/// A key's rules, `None` for one PHP can't read here.
struct Field<'a> {
    key: String,
    /// The rule key with `*` it comes from (`$implicitAttributes`).
    star: Option<&'a str>,
    rules: Vec<Result<Read<'a>, &'a str>>,
}

struct Checker<'a> {
    rules: &'a Rules<'a>,
    data: &'a Map<String, Value>,
    files: &'a Files,
    fields: Vec<Field<'a>>,
}

/// Runs the rules: PHP's `$validator->validated()`, or its messages.
pub async fn check(
    rules: &Rules<'_>,
    data: &Map<String, Value>,
    files: &Files,
    ignored: &[String],
) -> laravel::Result<Result<Map<String, Value>, InvalidInput>> {
    if let Some(why) = rules.unread {
        return Err(not_translated(why));
    }
    if rules.fields.iter().any(|(key, _)| key.contains(['.', '*'])) && data.iter().any(|(k, v)| dotted(k, v)) {
        return Err(not_translated("nested validation keys of an input whose own keys have a dot or `*`"));
    }
    let mut fields: Vec<Field> = Vec::new();
    let mut opened = Vec::new();
    for (key, list) in rules.fields {
        let mut read = Vec::new();
        for rule in *list {
            read.push(match rule {
                Rule::Text(text) => Ok(read_rule(text)?),
                Rule::Enum { values, whole } => Ok(Read {
                    name: if *whole { WHOLE_ENUM } else { ENUM },
                    args: values.iter().map(|v| (*v).to_owned()).collect(),
                }),
                Rule::Ignoring { rule, column, at } => {
                    let mut rule = read_rule(rule)?;
                    if rule.name == "current_password" {
                        rule.args = vec![THE_USERS.to_owned(), ignored.get(*at).cloned().unwrap_or_default()];
                    } else if rule.args.len() == 1 {
                        rule.args.push("NULL".to_owned());
                    }
                    if rule.name != "current_password" {
                        rule.args.extend([ignored.get(*at).cloned().unwrap_or_default(), (*column).to_owned()]);
                    }
                    Ok(rule)
                }
                Rule::Unread(what) => Err(*what),
            });
        }
        if key.contains('*') {
            opened.push((*key, read));
        } else {
            fields.push(Field { key: (*key).to_owned(), star: None, rules: read });
        }
    }
    // PHP opens the keys with `*` in the data and puts what it finds after the others.
    let explicit = fields.len();
    for (star, read) in opened {
        for key in open(star, data, WILDCARDS_IN_ORDER)? {
            match fields.iter().position(|f| f.key == key) {
                None => fields.push(Field { key, star: Some(star), rules: read.clone() }),
                Some(at) if at >= explicit => fields[at].rules.extend(read.iter().cloned()),
                Some(_) => return Err(not_translated(format!("the validation key {key} beside {star}"))),
            }
        }
    }
    let v = Checker { rules, data, files, fields };
    let mut invalid = InvalidInput::new();
    // PHP's bag holds a field's message once.
    let mut said: Vec<(String, String)> = Vec::new();
    let mut add = |key: &str, message: String| {
        let message = (key.to_owned(), message);
        if !said.contains(&message) {
            invalid.add(key, message.1.clone());
            said.push(message);
        }
    };
    for Field { key, star, rules: list } in &v.fields {
        let key = key.as_str();
        if key.contains('.') && v.file(key.split('.').next().unwrap_or_default()) {
            return Err(not_translated(format!("the validation key {key} under an uploaded file")));
        }
        let mut failed = false;
        let mut implicit_failed = false;
        for rule in list {
            let rule = match rule {
                Ok(rule) => rule,
                Err(what) => {
                    if v.unread_runs(key, what) {
                        return Err(not_translated(format!("a validation rule that isn't translated: {what}")));
                    }
                    continue;
                }
            };
            if star.is_some() && depends(rule.name) && rule.args.iter().any(|a| a.contains('*')) {
                return Err(not_translated(format!("the rule {} of a field under `*`", rule.name)));
            }
            // PHP doesn't ask the database about a field that failed already.
            if failed && matches!(rule.name, "exists" | "unique") {
                continue;
            }
            let Some(numeric) = v.run(key, rule).await? else {
                continue;
            };
            failed = true;
            implicit_failed |= implicit(rule.name);
            add(key, v.message(key, rule, numeric)?);
            if v.has(key, &["bail"]) || implicit_failed {
                break;
            }
        }
        // The file's own messages, after the rules this file runs.
        if !(failed && (implicit_failed || v.has(key, &["bail"])))
            && let Some((_, Err(messages))) = files.iter().find(|(k, _)| *k == key)
        {
            for message in messages {
                add(key, message.clone());
            }
        }
    }
    // PHP writes a bag whose first key is 0 as a list.
    if said.first().is_some_and(|(key, _)| key == "0") {
        return Err(not_translated("a validation message of the field `0`"));
    }
    if !invalid.errors().is_empty() {
        return Ok(Err(invalid));
    }
    let mut out = Value::Object(Map::new());
    for Field { key, rules, .. } in &v.fields {
        let Some(value) = v.get(key) else { continue };
        // `$excludeUnvalidatedArrayKeys`: of an array whose keys have rules, those keys alone.
        let list = rules.iter().flatten().any(|r| matches!(r.name, "array" | "list") && r.args.is_empty());
        let under = |f: &Field| f.key.strip_prefix(key.as_str()).is_some_and(|rest| rest.starts_with('.'));
        if list && !value.is_null() && v.fields.iter().any(under) {
            continue;
        }
        put(&mut out, key, value.clone());
    }
    let Value::Object(out) = out else { return Ok(Ok(Map::new())) };
    Ok(Ok(out.into_iter().map(|(key, value)| (key, php_value(value))).collect()))
}

/// Whether a key of the input, at any depth, has a dot or `*`.
fn dotted(key: &str, v: &Value) -> bool {
    key.contains(['.', '*'])
        || match v {
            Value::Array(a) => a.iter().any(|v| dotted("", v)),
            Value::Object(o) => o.iter().any(|(k, v)| dotted(k, v)),
            _ => false,
        }
}

/// An array's values under their keys; none for another value.
fn items(v: &Value) -> Vec<(String, &Value)> {
    match v {
        Value::Array(a) => a.iter().enumerate().map(|(i, v)| (i.to_string(), v)).collect(),
        Value::Object(o) => o.iter().map(|(k, v)| (k.clone(), v)).collect(),
        _ => Vec::new(),
    }
}

/// Whether the app's Laravel (php-facts) keeps the data's order for a rule key that ends in `*`
/// (since 13.50, and on Laravel's 12.x branch after 12.78). Before, the items that hold keys come after the others.
const WILDCARDS_IN_ORDER: bool = false;

/// Whether `date_equals` is one of the app's Laravel's `$dependentRules` (since 13.50).
const DATE_EQUALS_DEPENDS: bool = false;

/// `explodeWildcardRules`: the keys of the data a rule key with `*` stands for, in PHP's order
/// (`in_order`: [`WILDCARDS_IN_ORDER`]).
fn open(star: &str, data: &Map<String, Value>, in_order: bool) -> laravel::Result<Vec<String>> {
    let gap = || not_translated(format!("the validation key {star}"));
    let mut parts = star.split('.');
    let top = parts.next().unwrap_or_default();
    let parts: Vec<&str> = parts.collect();
    if top.contains('*') || parts.iter().any(|p| p.is_empty() || (p.contains('*') && *p != "*")) {
        return Err(gap());
    }
    let Some(value) = data.get(top) else {
        return Ok(Vec::new());
    };
    // A name after the last `*` is there for each item, whatever the item is.
    let last = parts.iter().rposition(|p| *p == "*").unwrap_or_default();
    let mut found: Vec<(String, &Value)> = vec![(top.to_owned(), value)];
    for part in &parts[..=last] {
        found = found
            .iter()
            .flat_map(|(at, value)| {
                items(value)
                    .into_iter()
                    .filter(|(k, _)| *part == "*" || k == part)
                    .map(move |(k, v)| (format!("{at}.{k}"), v))
            })
            .collect();
    }
    let tail: String = parts[last + 1..].iter().flat_map(|p| [".", *p]).collect();
    // Under a last `*` earlier releases find the items that hold keys after those that don't.
    let holds = |v: &Value| !in_order && tail.is_empty() && !items(v).is_empty();
    let (after, first): (Vec<_>, Vec<_>) = found.into_iter().partition(|(_, v)| holds(v));
    Ok(first.into_iter().chain(after).map(|(key, _)| key + &tail).collect())
}

/// `Arr::set()`.
fn put(out: &mut Value, key: &str, value: Value) {
    if let Value::Array(a) = out {
        *out = Value::Object(std::mem::take(a).into_iter().enumerate().map(|(i, v)| (i.to_string(), v)).collect());
    } else if !out.is_object() {
        *out = Value::Object(Map::new());
    }
    let Value::Object(map) = out else { return };
    match key.split_once('.') {
        None => {
            map.insert(key.to_owned(), value);
        }
        Some((first, rest)) => put(map.entry(first).or_insert(Value::Null), rest, value),
    }
}

/// `$dependentRules`: their arguments name other fields.
fn depends(name: &str) -> bool {
    name.starts_with("required_")
        || (DATE_EQUALS_DEPENDS && name == "date_equals")
        || matches!(name, "after" | "after_or_equal" | "before" | "before_or_equal" | "confirmed" | "different" | "gt" | "gte" | "lt" | "lte" | "same" | "unique")
}

/// `ValidationRuleParser::parseStringRule`: the name, and the arguments as `str_getcsv` cuts them.
fn read_rule(text: &str) -> laravel::Result<Read<'_>> {
    let (name, args) = match text.split_once(':') {
        Some((name, args)) => (name.trim(), Some(args)),
        None => (text.trim(), None),
    };
    let name = match name {
        "int" => "integer",
        "bool" => "boolean",
        "notregex" => "not_regex",
        name => name,
    };
    if name == ENUM || !name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') {
        return Err(not_translated(format!("a validation rule that isn't translated: {name}")));
    }
    let args = match args {
        None => Vec::new(),
        Some(args) if matches!(name, "regex" | "not_regex") => vec![args.to_owned()],
        Some(args) => csv(args).ok_or_else(|| not_translated(format!("the arguments of the rule {name}")))?,
    };
    Ok(Read { name, args })
}

/// `str_getcsv($text, escape: '\\')` for fields without quotes, or quoted as a whole.
fn csv(text: &str) -> Option<Vec<String>> {
    if text.is_empty() {
        return None;
    }
    if !text.contains('"') {
        return Some(text.split(',').map(str::to_owned).collect());
    }
    if text.contains('\\') {
        return None;
    }
    let mut out = Vec::new();
    let mut rest = text;
    loop {
        let field;
        if let Some(quoted) = rest.strip_prefix('"') {
            let mut value = String::new();
            let mut at = quoted;
            loop {
                let end = at.find('"')?;
                value.push_str(&at[..end]);
                at = &at[end + 1..];
                match at.strip_prefix('"') {
                    Some(more) => {
                        value.push('"');
                        at = more;
                    }
                    None => break,
                }
            }
            field = value;
            rest = at;
        } else {
            let end = rest.find(',').unwrap_or(rest.len());
            if rest[..end].contains('"') {
                return None;
            }
            field = rest[..end].to_owned();
            rest = &rest[end..];
        }
        out.push(field);
        match rest.strip_prefix(',') {
            Some(more) => rest = more,
            None => return rest.is_empty().then_some(out),
        }
    }
}

/// Laravel's `$implicitRules`: they run on a missing or an empty value too.
fn implicit(name: &str) -> bool {
    name == "filled" || ["required", "present", "missing", "accepted", "declined"].iter().any(|p| name == *p || name.starts_with(&format!("{p}_")) && name != "required_array_keys")
}

/// What `accepted` and `declined` take for a yes and a no.
fn answers(value: &Value, yes: bool) -> bool {
    match value {
        Value::String(s) if yes => ["yes", "on", "1", "true"].contains(&s.as_str()),
        Value::String(s) => ["no", "off", "0", "false"].contains(&s.as_str()),
        Value::Bool(b) => *b == yes,
        Value::Number(n) => n.as_i64() == Some(i64::from(yes)),
        _ => false,
    }
}

/// `Rule::enum()`, which has no name a text can call it by.
const ENUM: &str = "enum";
const WHOLE_ENUM: &str = "enum of ints";

/// What a `current_password` rule's first argument is when the call gave the user's hash; a guard's
/// name is another text.
const THE_USERS: &str = "the user's";

const NUMERIC: [&str; 3] = ["numeric", "integer", "decimal"];

impl Checker<'_> {
    fn has(&self, key: &str, names: &[&str]) -> bool {
        self.fields
            .iter()
            .any(|f| f.key == key && f.rules.iter().flatten().any(|r| names.contains(&r.name)))
    }

    fn file(&self, key: &str) -> bool {
        self.files.iter().any(|(k, _)| *k == key)
    }

    /// `Arr::get($this->data, $key)`: a key with dots reads into arrays.
    fn get(&self, key: &str) -> Option<&Value> {
        let mut parts = key.split('.');
        let mut at = self.data.get(parts.next()?)?;
        for part in parts {
            at = match at {
                Value::Array(list) => list.get(part.parse::<usize>().ok().filter(|i| i.to_string() == part)?)?,
                Value::Object(map) => map.get(part)?,
                _ => return None,
            };
        }
        Some(at)
    }

    /// Whether PHP calls a rule object that isn't translated. The framework's own objects here
    /// aren't implicit; any other may be.
    fn unread_runs(&self, key: &str, what: &str) -> bool {
        let plain = matches!(
            what,
            "a closure" | "new Password" | "Password::min()" | "Password::defaults()" | "new Enum" | "new In" | "new NotIn"
                | "new Exists" | "new Unique" | "Rule::in()" | "Rule::notIn()" | "Rule::enum()" | "Rule::exists()"
                | "Rule::unique()" | "Rule::dimensions()"
        );
        !plain || self.runs(key, "")
    }

    /// `Validator::isValidatable`.
    fn runs(&self, key: &str, name: &str) -> bool {
        if name.starts_with("exclude") || self.file(key) {
            return true;
        }
        let value = self.get(key);
        if value.is_none() && self.has(key, &["sometimes"]) {
            return false;
        }
        if implicit(name) {
            return true;
        }
        match value {
            None => false,
            Some(Value::String(s)) if php_trim(s).is_empty() => false,
            Some(Value::Null) => !self.has(key, &["nullable"]),
            Some(_) => true,
        }
    }

    /// The rule key with `*` the key comes from.
    fn star(&self, key: &str) -> Option<&str> {
        self.fields.iter().find(|f| f.key == key).and_then(|f| f.star)
    }

    /// `validateRequired`.
    fn required(&self, key: &str) -> bool {
        match self.get(key) {
            None => self.file(key),
            Some(Value::Null) => false,
            Some(Value::String(s)) => !php_trim(s).is_empty(),
            Some(Value::Array(a)) => !a.is_empty(),
            Some(_) => true,
        }
    }

    /// Runs one rule. `None`: it passes or PHP doesn't run it. `Some(numeric)`: it fails;
    /// `numeric` says whether the rule itself made the field a number (`shouldBeNumeric`).
    async fn run(&self, key: &str, rule: &Read<'_>) -> laravel::Result<Option<bool>> {
        let name = rule.name;
        if matches!(name, "" | "nullable" | "sometimes" | "bail") || !self.runs(key, name) {
            return Ok(None);
        }
        if let Some((_, sent)) = self.files.iter().find(|(k, _)| *k == key) {
            return match name {
                "required" | "present" | "filled" => Ok(None),
                // laravel-rust ran these two.
                "file" => Ok(None),
                "max" if rule.args.first().is_some_and(|a| digits(a)) => Ok(None),
                "image" if rule.args.is_empty() => match sent {
                    Ok(file) => Ok((!is_image(file)?).then_some(false)),
                    Err(_) => Err(not_translated("the rule image of an uploaded file another rule refuses")),
                },
                _ => Err(not_translated(format!("the rule {name} of an uploaded file"))),
            };
        }
        let null = Value::Null;
        let value = self.get(key).unwrap_or(&null);
        let args = &rule.args;
        let gap = |what: &str| not_translated(format!("the rule {name} of {what}"));
        let least = |n: usize| {
            if args.len() < n || args.iter().take(n).any(String::is_empty) {
                Err(not_translated(format!("the rule {name} without its arguments")))
            } else {
                Ok(())
            }
        };
        let mut numeric = false;
        let pass = match name {
            "required" => self.required(key),
            "present" => self.get(key).is_some(),
            "filled" => self.get(key).is_none() || self.required(key),
            "accepted" | "declined" if args.is_empty() => answers(value, name == "accepted"),
            "accepted_if" | "declined_if" => {
                least(2)?;
                !self.in_values(&args[0], self.get(&args[0]).unwrap_or(&null), &args[1..])?
                    || answers(value, name == "accepted_if")
            }
            "required_with" | "required_without" | "required_with_all" | "required_without_all" => {
                least(1)?;
                let count = args.iter().filter(|a| self.required(a)).count();
                let asks = match name {
                    "required_with" => count > 0,
                    "required_with_all" => count == args.len(),
                    "required_without" => count < args.len(),
                    _ => count == 0,
                };
                !asks || self.required(key)
            }
            "required_if" | "required_unless" => {
                least(2)?;
                let other = self.get(&args[0]);
                if name == "required_if" && other.is_none() {
                    true
                } else {
                    let matched = self.in_values(&args[0], other.unwrap_or(&null), &args[1..])?;
                    matched != (name == "required_if") || self.required(key)
                }
            }
            "prohibited" => !self.required(key),
            "string" => value.is_string(),
            "integer" if args.is_empty() => scalar(value)?.is_some_and(|s| filter_int(&s)),
            "numeric" if args.is_empty() => is_numeric(value),
            "decimal" => {
                least(1)?;
                match numeric_text(value)? {
                    None => false,
                    Some(text) => {
                        let body = text.strip_prefix(['+', '-']).unwrap_or(&text);
                        let (int, frac) = body.split_once('.').unwrap_or((body, ""));
                        let bound = |a: &String| a.parse::<usize>().map_err(|_| gap("this argument"));
                        let all = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
                        all(int) && all(frac) && {
                            let low = bound(&args[0])?;
                            match args.get(1) {
                                None => frac.len() == low,
                                Some(high) => frac.len() >= low && frac.len() <= bound(high)?,
                            }
                        }
                    }
                }
            }
            "boolean" if args.is_empty() => match value {
                Value::Bool(_) => true,
                Value::Number(n) => matches!(n.as_i64(), Some(0 | 1)),
                Value::String(s) => s == "0" || s == "1",
                _ => false,
            },
            "array" => match value {
                Value::Array(a) => args.is_empty() || (0..a.len()).all(|i| args.contains(&i.to_string())),
                Value::Object(o) => args.is_empty() || o.keys().all(|k| args.contains(k)),
                _ => false,
            },
            "list" => value.is_array(),
            "max" | "min" | "size" | "between" => {
                least(if name == "between" { 2 } else { 1 })?;
                // Laravel 12 throws on an argument that is no number, and 13 refuses the value.
                if args.iter().any(|a| parts(php_trim(a)).is_none()) {
                    return Err(gap("this argument"));
                }
                let size = self.size(key, value, false)?;
                let ask = |arg: &String| size.as_ref().and_then(|s| decimal_cmp(s, php_trim(arg)));
                match name {
                    "max" => ask(&args[0]).is_some_and(Ordering::is_le),
                    "min" => ask(&args[0]).is_some_and(Ordering::is_ge),
                    "size" => ask(&args[0]).is_some_and(Ordering::is_eq),
                    _ => ask(&args[0]).is_some_and(Ordering::is_ge) && ask(&args[1]).is_some_and(Ordering::is_le),
                }
            }
            "gt" | "gte" | "lt" | "lte" => {
                least(1)?;
                numeric = is_numeric(value);
                self.beside(key, value, name, &args[0], numeric)?
            }
            "in" => match value {
                Value::Array(_) | Value::Object(_) => {
                    self.has(key, &["array"]) && {
                        let mut all = true;
                        for item in members(value) {
                            all = all && scalar(item)?.is_some_and(|s| args.contains(&s));
                        }
                        all
                    }
                }
                _ => scalar(value)?.is_some_and(|s| args.contains(&s)),
            },
            "not_in" => {
                let list = if matches!(value, Value::Array(_) | Value::Object(_)) { members(value) } else { vec![value] };
                let mut free = true;
                for item in list {
                    if let Some(text) = scalar(item)? {
                        for arg in args {
                            free = free && !loose_text(&text, arg).ok_or_else(|| gap("this value"))?;
                        }
                    }
                }
                free
            }
            "email" if args.is_empty() || args.iter().all(|a| a == "rfc") => match value {
                Value::String(s) => email(s).ok_or_else(|| gap("this text"))?,
                _ => false,
            },
            "url" => match value {
                Value::String(s) => {
                    if !args.iter().all(|a| !a.is_empty() && a.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())) {
                        return Err(gap("these protocols"));
                    }
                    settled(s)? && url(s, args)?
                }
                _ => false,
            },
            "uuid" if args.is_empty() => value.as_str().is_some_and(|s| {
                s.len() == 36
                    && s.bytes().enumerate().all(|(i, b)| if matches!(i, 8 | 13 | 18 | 23) { b == b'-' } else { b.is_ascii_hexdigit() })
            }),
            "ulid" => value.as_str().is_some_and(|s| {
                s.len() == 26
                    && s.as_bytes()[0] <= b'7'
                    && s.bytes().all(|b| b.is_ascii_alphanumeric() && !matches!(b.to_ascii_lowercase(), b'i' | b'l' | b'o' | b'u'))
            }),
            "ip" | "ipv4" | "ipv6" => match scalar(value)? {
                None => false,
                Some(s) => {
                    let four = || s.parse::<std::net::Ipv4Addr>().is_ok();
                    let six = || {
                        // PHP counts the groups beside a `::` its own way when hardly any is left out.
                        let groups = s.split(':').filter(|g| !g.is_empty()).count() + usize::from(s.contains('.'));
                        if s.contains("::") && groups > 6 {
                            return Err(gap("this address"));
                        }
                        Ok(s.parse::<std::net::Ipv6Addr>().is_ok())
                    };
                    (name != "ipv6" && four()) || (name != "ipv4" && six()?)
                }
            },
            "mac_address" => value.as_str().is_some_and(mac),
            "hex_color" => value.as_str().is_some_and(|s| {
                s.strip_prefix('#').is_some_and(|h| matches!(h.len(), 3 | 4 | 6 | 8) && h.bytes().all(|b| b.is_ascii_hexdigit()))
            }),
            "json" => match scalar(value)? {
                _ if value.is_null() => false,
                None => false,
                Some(s) => json(&s).ok_or_else(|| gap("this text"))?,
            },
            "alpha" | "alpha_num" | "alpha_dash" => {
                let ascii = args.first().is_some_and(|a| a == "ascii");
                let text = match value {
                    Value::String(s) => Some(s.clone()),
                    Value::Number(_) if name != "alpha" => scalar(value)?,
                    _ => None,
                };
                match text {
                    None => false,
                    Some(s) if ascii => {
                        !s.is_empty()
                            && s.bytes().all(|b| match name {
                                "alpha" => b.is_ascii_alphabetic(),
                                "alpha_num" => b.is_ascii_alphanumeric(),
                                _ => b.is_ascii_alphanumeric() || b == b'_' || b == b'-',
                            })
                    }
                    Some(s) => settled(&s)? && letters(name).is_match(&s),
                }
            }
            // `voku\helper\ASCII::is_ascii`, whose set also holds two control characters.
            "ascii" => value
                .as_str()
                .is_some_and(|s| s.bytes().all(|b| matches!(b, 0x09 | 0x0a | 0x0d | 0x10 | 0x13 | 0x20..=0x7e))),
            "lowercase" | "uppercase" => match value {
                Value::String(s) if name == "lowercase" => crate::php::mb_strtolower(s)? == *s,
                Value::String(s) => crate::php::mb_strtoupper(s)? == *s,
                _ => false,
            },
            "regex" | "not_regex" => {
                least(1)?;
                match value {
                    Value::String(_) | Value::Number(_) => {
                        let text = scalar(value)?.unwrap_or_default();
                        let found = pattern(&args[0], &text).ok_or_else(|| gap("this pattern or text"))?;
                        found == (name == "regex")
                    }
                    _ => false,
                }
            }
            "confirmed" => {
                let other = args.first().cloned().unwrap_or_else(|| format!("{key}_confirmation"));
                identical(value, self.get(&other).unwrap_or(&null))
            }
            "same" => {
                least(1)?;
                identical(value, self.get(&args[0]).unwrap_or(&null))
            }
            "different" => {
                least(1)?;
                !args.iter().filter_map(|a| self.get(a)).any(|other| identical(value, other))
            }
            "digits" | "digits_between" | "min_digits" | "max_digits" => {
                least(if name == "digits_between" { 2 } else { 1 })?;
                match value {
                    Value::String(_) | Value::Number(_) => {
                        let text = scalar(value)?.unwrap_or_default();
                        let bound = |a: &String| a.parse::<usize>().map_err(|_| gap("this argument"));
                        let first = bound(&args[0])?;
                        let (low, high) = match name {
                            "digits" => (first, first),
                            "min_digits" => (first, usize::MAX),
                            "max_digits" => (0, first),
                            _ => (first, bound(&args[1])?),
                        };
                        text.bytes().all(|b| b.is_ascii_digit()) && text.len() >= low && text.len() <= high
                    }
                    _ if name != "digits_between" => false,
                    // Laravel 12 and 13 don't answer these alike.
                    _ => return Err(gap("a value that is no text or number")),
                }
            }
            "starts_with" | "ends_with" | "doesnt_start_with" | "doesnt_end_with" => {
                let found = match value {
                    Value::String(_) | Value::Number(_) => {
                        let text = scalar(value)?.unwrap_or_default();
                        Some(args.iter().filter(|a| !a.is_empty()).any(|a| {
                            if name.ends_with("start_with") || name == "starts_with" { text.starts_with(a.as_str()) } else { text.ends_with(a.as_str()) }
                        }))
                    }
                    _ => None,
                };
                found.is_some_and(|found| found != name.starts_with("doesnt"))
            }
            "multiple_of" => {
                least(1)?;
                match (numeric_text(value)?, numeric_text(&Value::String(args[0].clone()))?) {
                    (Some(a), Some(b)) => multiple(&a, &b).ok_or_else(|| gap("this number"))?,
                    _ => false,
                }
            }
            "distinct" => {
                let strict = !args.is_empty();
                if args.iter().any(|a| a != "strict") {
                    return Err(gap("this argument"));
                }
                self.distinct(key, value, strict)?
            }
            "timezone" if args.is_empty() => match value {
                Value::String(s) if ZONES.contains(&s.as_str()) => true,
                Value::String(s) if ZONES_UNSETTLED.contains(&s.as_str()) => return Err(gap("this zone")),
                _ => false,
            },
            "date" => match value {
                Value::String(s) => valid_calendar(s)?,
                Value::Number(n) => valid_calendar(&n.to_string())?,
                _ => false,
            },
            "date_format" => {
                least(1)?;
                match value {
                    Value::String(_) | Value::Number(_) => {
                        let text = scalar(value)?.unwrap_or_default();
                        let mut found = false;
                        for format in args {
                            found = found || date_format(format, &text).ok_or_else(|| gap("this format or text"))?;
                        }
                        found
                    }
                    _ => false,
                }
            }
            "after" | "after_or_equal" | "before" | "before_or_equal" | "date_equals" => {
                least(1)?;
                match value {
                    Value::String(s) if !self.has(key, &["date_format"]) => {
                        let first = moment(s)?;
                        let second = match moment(&args[0])? {
                            None => match self.get(&args[0]) {
                                Some(Value::String(s)) => moment(s)?,
                                Some(Value::Number(_)) => return Err(date_gap()),
                                _ => None,
                            },
                            some => some,
                        };
                        // Laravel 12 takes no date for the first second of 1970, and 13 doesn't.
                        if name == "date_equals" && matches!((first, second), (Some(0), None) | (None, Some(0))) {
                            return Err(date_gap());
                        }
                        // PHP compares null with a number as booleans.
                        let order = match (first, second) {
                            (Some(a), Some(b)) => a.cmp(&b),
                            (a, b) => a.is_some_and(|a| a != 0).cmp(&b.is_some_and(|b| b != 0)),
                        };
                        match name {
                            "after" => order.is_gt(),
                            "after_or_equal" => order.is_ge(),
                            "before" => order.is_lt(),
                            "before_or_equal" => order.is_le(),
                            _ => (first.is_none() && second.is_none()) || (order.is_eq() && first.is_some() && second.is_some()),
                        }
                    }
                    Value::String(_) | Value::Number(_) => return Err(date_gap()),
                    _ => false,
                }
            }
            "file" | "image" | "mimes" | "mimetypes" | "dimensions" | "extensions" => false,
            "current_password" => {
                let [who, hash] = args.as_slice() else {
                    return Err(gap("another guard"));
                };
                if who != THE_USERS {
                    return Err(gap("another guard"));
                }
                let given = match value {
                    Value::String(s) if !s.contains('\0') => s.clone(),
                    Value::Number(n) if n.is_i64() => n.to_string(),
                    _ => return Err(gap("a value that is no text or whole number")),
                };
                // PHP refuses a hash that isn't bcrypt's `$2y$` with an exception; nobody logged
                // in, or no password, is a wrong one.
                if !hash.is_empty() && !(hash.starts_with("$2y$") && hash.len() == 60) {
                    return Err(gap("a password hash that isn't bcrypt's"));
                }
                !hash.is_empty() && laravel::hash::check(given, hash).await
            }
            "exists" | "unique" => {
                if args.is_empty() || args.len() > if name == "exists" { 2 } else { 4 } || args[0].contains(['.', '\\']) {
                    return Err(gap("these arguments"));
                }
                // `guessColumnForQuery`: a key under `*` gives its last name.
                let guess = match key.rsplit_once('.') {
                    Some((_, last)) if self.star(key).is_some() && !is_numeric(&Value::from(last)) => last,
                    _ => key,
                };
                let column = args.get(1).filter(|c| *c != "NULL").map_or(guess, String::as_str);
                let skip = match args.get(2).map(String::as_str) {
                    None => None,
                    Some(id) if id.eq_ignore_ascii_case("null") => None,
                    Some(id) if id.is_empty() || id.contains(['[', '\\']) => return Err(gap("this ignored value")),
                    Some(id) => Some((args.get(3).map_or("id", String::as_str), id)),
                };
                let texts = match value {
                    Value::Array(all) if name == "exists" => {
                        let mut texts: Vec<&Value> = Vec::new();
                        for v in all {
                            if !texts.contains(&v) {
                                texts.push(v);
                            }
                        }
                        texts
                    }
                    value => vec![value],
                };
                let mut found = 0;
                for value in &texts {
                    if !value.is_string() && value.as_i64().is_none() {
                        return Err(gap("a value that is no text or whole number"));
                    }
                    found += usize::from(row_exists(&args[0], column, value, skip).await?);
                }
                if name == "exists" { found == texts.len() } else { found == 0 }
            }
            // `Enum::passes`: `tryFrom()` takes what PHP's parameters convert.
            ENUM => match value {
                Value::Array(_) | Value::Object(_) => false,
                value => scalar(value)?.is_some_and(|s| args.contains(&s)),
            },
            WHOLE_ENUM => match value {
                Value::Number(n) if whole(n) => args.contains(&n.to_string()),
                Value::String(s) if s.parse::<i64>().is_ok_and(|i| i.to_string() == *s) => args.contains(s),
                Value::Bool(b) => args.contains(&u8::from(*b).to_string()),
                Value::Number(_) => return Err(gap("a number that isn't whole")),
                Value::String(s) if s.bytes().any(|b| b.is_ascii_digit()) => return Err(gap("this text")),
                _ => false,
            },
            _ => return Err(not_translated(format!("a validation rule that isn't translated: {name}"))),
        };
        Ok((!pass).then_some(numeric))
    }

    /// `validateDistinct`: whether no other key of the same `*` has the value. A plain key has no
    /// other.
    fn distinct(&self, key: &str, value: &Value, strict: bool) -> laravel::Result<bool> {
        let Some(star) = self.star(key) else { return Ok(true) };
        for other in open(star, self.data, WILDCARDS_IN_ORDER)? {
            // `Arr::dot` leaves out an array that holds something.
            let Some(sent) = self.get(&other).filter(|v| other != key && items(v).is_empty()) else {
                continue;
            };
            let equal = if strict {
                identical(value, sent)
            } else {
                loosely(value, sent).ok_or_else(|| not_translated("the rule distinct of these numbers"))?
            };
            if equal {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// `parseDependentRuleParameters` and `in_array`: whether the other field's value is listed.
    fn in_values(&self, field: &str, other: &Value, values: &[String]) -> laravel::Result<bool> {
        let booleans = other.is_boolean() || self.has(field, &["boolean"]);
        let mut found = false;
        for text in values {
            found = found
                || match other {
                    Value::Bool(b) => *text == b.to_string(),
                    Value::Null => text.eq_ignore_ascii_case("null"),
                    _ if booleans && (text == "true" || text == "false") => truthy(other) == (text == "true"),
                    Value::Array(_) | Value::Object(_) => false,
                    _ => loose_text(&scalar(other)?.unwrap_or_default(), text)
                        .ok_or_else(|| not_translated("a comparison of these numbers in a validation rule"))?,
                };
        }
        Ok(found)
    }

    /// `getSize`; `None` where brick/math throws, which fails the rule. `numeric`: the rule made
    /// the field a number itself.
    fn size(&self, key: &str, value: &Value, numeric: bool) -> laravel::Result<Option<String>> {
        if (numeric || self.has(key, &NUMERIC))
            && let Some(text) = numeric_text(value)?
        {
            let scale = text.to_ascii_lowercase().split_once('e').map(|(_, e)| e.parse::<i64>().unwrap_or(i64::MAX));
            return Ok(scale.is_none_or(|e| (-1000..=1000).contains(&e)).then_some(text));
        }
        Ok(Some(match value {
            Value::Array(_) | Value::Object(_) => items(value).len().to_string(),
            _ => scalar(value)?.unwrap_or_default().chars().count().to_string(),
        }))
    }

    /// `gt`, `gte`, `lt`, `lte`: against a number, or against another field.
    fn beside(&self, key: &str, value: &Value, name: &str, arg: &str, numeric: bool) -> laravel::Result<bool> {
        let holds = |a: Option<String>, b: Option<String>| {
            a.zip(b).and_then(|(a, b)| decimal_cmp(&a, &b)).is_some_and(|o| match name {
                "gt" => o.is_gt(),
                "gte" => o.is_ge(),
                "lt" => o.is_lt(),
                _ => o.is_le(),
            })
        };
        let other = self.get(arg).filter(|v| !v.is_null());
        let number = is_numeric(&Value::String(arg.to_owned()));
        if number {
            if other.is_some() || !numeric {
                return Ok(false);
            }
            return Ok(holds(self.size(key, value, numeric)?, Some(php_trim(arg).to_owned())));
        }
        let null = Value::Null;
        let other = other.unwrap_or(&null);
        let same = matches!(
            (value, other),
            (Value::String(_), Value::String(_))
                | (Value::Bool(_), Value::Bool(_))
                | (Value::Null, Value::Null)
                | (Value::Array(_) | Value::Object(_), Value::Array(_) | Value::Object(_))
        ) || matches!((value, other), (Value::Number(a), Value::Number(b)) if whole(a) == whole(b));
        if !same && !(numeric && is_numeric(other)) {
            return Ok(false);
        }
        Ok(holds(self.size(key, value, numeric)?, self.size(key, other, numeric)?))
    }

    // Messages --------------------------------------------------------------------------------

    /// `addFailure`'s message for one failed rule.
    fn message(&self, key: &str, rule: &Read<'_>, numeric: bool) -> laravel::Result<String> {
        let name = rule.name;
        let kind = if numeric || self.has(key, &NUMERIC) {
            "numeric"
        } else if self.has(key, &["array", "list"]) {
            "array"
        } else {
            "string"
        };
        // The app's messages know a rule object by its class.
        let class = if matches!(name, ENUM | WHOLE_ENUM) { "Illuminate\\Validation\\Rules\\Enum" } else { name };
        let line = [format!("{key}.{class}"), class.to_owned(), key.to_owned()]
            .iter()
            .find_map(|wanted| self.rules.messages.iter().find(|(k, _)| wild(k, wanted)))
            .map(|(_, text)| *text);
        let line = match line {
            Some(line) => line,
            None => {
                self.own_lines()?;
                default_line(name, kind)
                    .ok_or_else(|| not_translated(format!("the message of the rule {name}")))?
            }
        };
        if key.contains('.') && [":index", ":position", ":ordinal"].iter().any(|mark| line.contains(mark) || line.contains(&mark.replacen(':', "-", 1))) {
            return Err(not_translated("a validation message with an item's place"));
        }
        let args = &rule.args;
        if !key.is_ascii() || line.contains('\0') {
            return Err(not_translated("a validation message of a field whose name isn't ASCII"));
        }
        // Laravel puts the field's names in last, so that nothing in them is replaced again.
        let field = self.attribute(key)?;
        let mut last = cases("attribute", &field)?;
        if line.contains(":input") {
            let shown = match self.get(key).unwrap_or(&Value::Null) {
                Value::Array(_) | Value::Object(_) => ":input".to_owned(),
                value => self.shown(value)?,
            };
            last.push((":input".to_owned(), shown));
        }
        let marks: Vec<(String, String)> = last.iter().enumerate().map(|(i, (k, _))| (k.clone(), format!("\0{i}\0"))).collect();
        let mut text = strtr(line, &marks);
        let first = args.first().cloned().unwrap_or_default();
        text = match name {
            "between" | "digits_between" => text.replace(":min", &first).replace(":max", &args[1]),
            "min" | "min_digits" => text.replace(":min", &first),
            "max" | "max_digits" => text.replace(":max", &first),
            "size" => text.replace(":size", &first),
            "digits" => text.replace(":digits", &first),
            "multiple_of" => text.replace(":value", &first),
            "date_format" => text.replace(":format", &first),
            "decimal" => text.replace(":decimal", &args.iter().take(2).cloned().collect::<Vec<_>>().join("-")),
            "mimes" | "mimetypes" | "extensions" => text.replace(":values", &args.join(", ")),
            "in" | "not_in" | "starts_with" | "ends_with" | "doesnt_start_with" | "doesnt_end_with" => {
                if text.contains(":values") || text.contains(":VALUES") || text.contains(":Values") {
                    self.own_lines()?;
                }
                strtr(&text, &listed(args, ", ")?)
            }
            "gt" | "gte" | "lt" | "lte" => {
                let value = match self.get(&first).filter(|v| !v.is_null()) {
                    None => self.attribute(&first)?,
                    Some(other) => self.size(key, other, numeric)?.unwrap_or_default(),
                };
                text.replace(":value", &value)
            }
            "same" | "different" => {
                let other = self.attribute(&first)?;
                strtr(&text, &cases("other", &other)?)
            }
            "after" | "after_or_equal" | "before" | "before_or_equal" | "date_equals" => {
                let shown = if moment(&first)?.is_none() { self.attribute(&first)? } else { first };
                text.replace(":date", &shown)
            }
            "accepted_if" | "declined_if" | "required_if" => {
                let other = self.attribute(&first)?;
                let value = match self.get(&first).unwrap_or(&Value::Null) {
                    Value::Array(_) | Value::Object(_) => "array".to_owned(),
                    value => self.shown(value)?,
                };
                let mut pairs = cases("other", &other)?;
                pairs.extend(cases("value", &value)?);
                strtr(&text, &pairs)
            }
            "required_unless" => {
                self.own_lines()?;
                let mut pairs = cases("other", &self.attribute(&first)?)?;
                pairs.extend(listed(&args[1..], ", ")?);
                strtr(&text, &pairs)
            }
            "required_with" | "required_without" | "required_with_all" | "required_without_all" => {
                let names = args.iter().map(|a| self.attribute(a)).collect::<laravel::Result<Vec<_>>>()?;
                strtr(&text, &listed(&names, " / ")?)
            }
            _ => text,
        };
        for (i, (_, value)) in last.iter().enumerate() {
            text = text.replace(&format!("\0{i}\0"), value);
        }
        Ok(text)
    }

    /// Only Laravel's own English lines are here.
    fn own_lines(&self) -> laravel::Result<()> {
        match self.rules.lines {
            Some(why) => Err(not_translated(why)),
            None => Ok(()),
        }
    }

    /// `getDisplayableAttribute`.
    fn attribute(&self, key: &str) -> laravel::Result<String> {
        // An empty name is no name.
        let named = || self.rules.attributes.iter().filter(|(_, name)| !matches!(*name, "" | "0"));
        if let Some((_, name)) = named().find(|(k, _)| *k == key) {
            return Ok((*name).to_owned());
        }
        if let Some((_, name)) = named().find(|(k, _)| k.contains('*') && wild(k, key)) {
            return Ok((*name).to_owned());
        }
        self.own_lines()?;
        if self.star(key).is_some() {
            return Ok(key.to_owned());
        }
        if !key.is_ascii() {
            return Err(not_translated("a validation message of a field whose name isn't ASCII"));
        }
        // `Str::snake`, then a space for each `_`.
        let mut out = String::new();
        if key.bytes().all(|b| b.is_ascii_lowercase()) {
            return Ok(key.to_owned());
        }
        let mut word = true;
        let mut joined = String::new();
        for c in key.chars() {
            if c.is_ascii_whitespace() {
                word = true;
                continue;
            }
            joined.push(if word { c.to_ascii_uppercase() } else { c });
            word = false;
        }
        for (i, c) in joined.chars().enumerate() {
            if i > 0 && c.is_ascii_uppercase() {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        }
        Ok(out.replace('_', " "))
    }

    /// `getDisplayableValue` of a scalar.
    fn shown(&self, value: &Value) -> laravel::Result<String> {
        self.own_lines()?;
        Ok(match value {
            Value::Bool(b) => b.to_string(),
            Value::Null => "empty".to_owned(),
            value => scalar(value)?.unwrap_or_default(),
        })
    }
}

/// `:name`, `:NAME` and `:Name` with the value in the same letters.
fn cases(name: &str, value: &str) -> laravel::Result<Vec<(String, String)>> {
    Ok(vec![
        (format!(":{name}"), value.to_owned()),
        (format!(":{}", name.to_ascii_uppercase()), crate::php::mb_strtoupper(value)?),
        (format!(":{}", ucfirst(name)?), ucfirst(value)?),
    ])
}

fn listed(values: &[String], separator: &str) -> laravel::Result<Vec<(String, String)>> {
    let first: laravel::Result<Vec<String>> = values.iter().map(|v| ucfirst(v)).collect();
    Ok(vec![
        (":values".to_owned(), values.join(separator)),
        (":VALUES".to_owned(), crate::php::mb_strtoupper(&values.join(separator))?),
        (":Values".to_owned(), first?.join(separator)),
    ])
}

/// `Str::ucfirst`.
fn ucfirst(text: &str) -> laravel::Result<String> {
    if !crate::php_case::ucfirst_settled(text) {
        return Err(not_translated(crate::php_case::GAP));
    }
    let mut chars = text.chars();
    Ok(match chars.next() {
        Some(first) if first.is_ascii() => first.to_ascii_uppercase().to_string() + chars.as_str(),
        Some(first) => crate::php::mb_strtoupper(&first.to_string())? + chars.as_str(),
        None => String::new(),
    })
}

/// PHP's `strtr($text, $pairs)`: the longest key at each place, once.
fn strtr(text: &str, pairs: &[(String, String)]) -> String {
    let mut out = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        let found = pairs.iter().filter(|(k, _)| rest.starts_with(k.as_str())).max_by_key(|(k, _)| k.len());
        match found {
            Some((k, v)) => {
                out.push_str(v);
                rest = &rest[k.len()..];
            }
            None => {
                let c = rest.chars().next().unwrap_or_default();
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    out
}

/// A message's key with `*` for the characters of one segment.
fn wild(key: &str, wanted: &str) -> bool {
    match key.split_once('*') {
        None => key == wanted,
        Some((head, tail)) => wanted.strip_prefix(head).is_some_and(|rest| {
            let end = rest.find('.').unwrap_or(rest.len());
            (0..=end).filter(|i| rest.is_char_boundary(*i)).any(|i| wild(tail, &rest[i..]))
        }),
    }
}

/// Laravel's lang/en/validation.php, the same lines on 12 and 13.
fn default_line(name: &str, kind: &str) -> Option<&'static str> {
    Some(match (name, kind) {
        ("accepted", _) => "The :attribute field must be accepted.",
        ("accepted_if", _) => "The :attribute field must be accepted when :other is :value.",
        ("after", _) => "The :attribute field must be a date after :date.",
        ("after_or_equal", _) => "The :attribute field must be a date after or equal to :date.",
        ("alpha", _) => "The :attribute field must only contain letters.",
        ("alpha_dash", _) => "The :attribute field must only contain letters, numbers, dashes, and underscores.",
        ("alpha_num", _) => "The :attribute field must only contain letters and numbers.",
        ("array", _) => "The :attribute field must be an array.",
        ("ascii", _) => "The :attribute field must only contain single-byte alphanumeric characters and symbols.",
        ("before", _) => "The :attribute field must be a date before :date.",
        ("before_or_equal", _) => "The :attribute field must be a date before or equal to :date.",
        ("between", "array") => "The :attribute field must have between :min and :max items.",
        ("between", "numeric") => "The :attribute field must be between :min and :max.",
        ("between", _) => "The :attribute field must be between :min and :max characters.",
        ("boolean", _) => "The :attribute field must be true or false.",
        ("confirmed", _) => "The :attribute field confirmation does not match.",
        ("date", _) => "The :attribute field must be a valid date.",
        ("date_equals", _) => "The :attribute field must be a date equal to :date.",
        ("date_format", _) => "The :attribute field must match the format :format.",
        ("decimal", _) => "The :attribute field must have :decimal decimal places.",
        ("declined", _) => "The :attribute field must be declined.",
        ("declined_if", _) => "The :attribute field must be declined when :other is :value.",
        ("different", _) => "The :attribute field and :other must be different.",
        ("digits", _) => "The :attribute field must be :digits digits.",
        ("digits_between", _) => "The :attribute field must be between :min and :max digits.",
        ("distinct", _) => "The :attribute field has a duplicate value.",
        ("dimensions", _) => "The :attribute field has invalid image dimensions.",
        ("doesnt_end_with", _) => "The :attribute field must not end with one of the following: :values.",
        ("doesnt_start_with", _) => "The :attribute field must not start with one of the following: :values.",
        ("email", _) => "The :attribute field must be a valid email address.",
        ("ends_with", _) => "The :attribute field must end with one of the following: :values.",
        ("exists" | "enum" | "enum of ints", _) => "The selected :attribute is invalid.",
        ("extensions", _) => "The :attribute field must have one of the following extensions: :values.",
        ("file", _) => "The :attribute field must be a file.",
        ("filled", _) => "The :attribute field must have a value.",
        ("gt", "array") => "The :attribute field must have more than :value items.",
        ("gt", "numeric") => "The :attribute field must be greater than :value.",
        ("gt", _) => "The :attribute field must be greater than :value characters.",
        ("gte", "array") => "The :attribute field must have :value items or more.",
        ("gte", "numeric") => "The :attribute field must be greater than or equal to :value.",
        ("gte", _) => "The :attribute field must be greater than or equal to :value characters.",
        ("hex_color", _) => "The :attribute field must be a valid hexadecimal color.",
        ("image", _) => "The :attribute field must be an image.",
        ("in", _) => "The selected :attribute is invalid.",
        ("integer", _) => "The :attribute field must be an integer.",
        ("ip", _) => "The :attribute field must be a valid IP address.",
        ("ipv4", _) => "The :attribute field must be a valid IPv4 address.",
        ("ipv6", _) => "The :attribute field must be a valid IPv6 address.",
        ("json", _) => "The :attribute field must be a valid JSON string.",
        ("list", _) => "The :attribute field must be a list.",
        ("lowercase", _) => "The :attribute field must be lowercase.",
        ("lt", "array") => "The :attribute field must have less than :value items.",
        ("lt", "numeric") => "The :attribute field must be less than :value.",
        ("lt", _) => "The :attribute field must be less than :value characters.",
        ("lte", "array") => "The :attribute field must not have more than :value items.",
        ("lte", "numeric") => "The :attribute field must be less than or equal to :value.",
        ("lte", _) => "The :attribute field must be less than or equal to :value characters.",
        ("mac_address", _) => "The :attribute field must be a valid MAC address.",
        ("max", "array") => "The :attribute field must not have more than :max items.",
        ("max", "numeric") => "The :attribute field must not be greater than :max.",
        ("max", _) => "The :attribute field must not be greater than :max characters.",
        ("max_digits", _) => "The :attribute field must not have more than :max digits.",
        ("mimes" | "mimetypes", _) => "The :attribute field must be a file of type: :values.",
        ("min", "array") => "The :attribute field must have at least :min items.",
        ("min", "numeric") => "The :attribute field must be at least :min.",
        ("min", _) => "The :attribute field must be at least :min characters.",
        ("min_digits", _) => "The :attribute field must have at least :min digits.",
        ("multiple_of", _) => "The :attribute field must be a multiple of :value.",
        ("not_in", _) => "The selected :attribute is invalid.",
        ("not_regex" | "regex", _) => "The :attribute field format is invalid.",
        ("numeric", _) => "The :attribute field must be a number.",
        ("present", _) => "The :attribute field must be present.",
        ("prohibited", _) => "The :attribute field is prohibited.",
        ("required", _) => "The :attribute field is required.",
        ("required_if", _) => "The :attribute field is required when :other is :value.",
        ("required_unless", _) => "The :attribute field is required unless :other is in :values.",
        ("required_with", _) => "The :attribute field is required when :values is present.",
        ("required_with_all", _) => "The :attribute field is required when :values are present.",
        ("required_without", _) => "The :attribute field is required when :values is not present.",
        ("required_without_all", _) => "The :attribute field is required when none of :values are present.",
        ("current_password", _) => "The password is incorrect.",
        ("same", _) => "The :attribute field must match :other.",
        ("size", "array") => "The :attribute field must contain :size items.",
        ("size", "numeric") => "The :attribute field must be :size.",
        ("size", _) => "The :attribute field must be :size characters.",
        ("starts_with", _) => "The :attribute field must start with one of the following: :values.",
        ("string", _) => "The :attribute field must be a string.",
        ("timezone", _) => "The :attribute field must be a valid timezone.",
        ("ulid", _) => "The :attribute field must be a valid ULID.",
        ("unique", _) => "The :attribute has already been taken.",
        ("uppercase", _) => "The :attribute field must be uppercase.",
        ("url", _) => "The :attribute field must be a valid URL.",
        ("uuid", _) => "The :attribute field must be a valid UUID.",
        _ => return None,
    })
}

// PHP's values --------------------------------------------------------------------------------

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// PHP's `trim()`.
fn php_trim(s: &str) -> &str {
    s.trim_matches([' ', '\t', '\n', '\r', '\0', '\x0b'])
}

fn members(v: &Value) -> Vec<&Value> {
    match v {
        Value::Array(a) => a.iter().collect(),
        Value::Object(o) => o.values().collect(),
        _ => Vec::new(),
    }
}

/// Whether PHP has the JSON number as an int.
fn whole(n: &serde_json::Number) -> bool {
    n.as_i64().is_some()
}

/// `(string) $value`; `None` for an array.
fn scalar(v: &Value) -> laravel::Result<Option<String>> {
    Ok(Some(match v {
        Value::Null | Value::Bool(false) => String::new(),
        Value::Bool(true) => "1".to_owned(),
        Value::String(s) => s.clone(),
        Value::Number(n) => match n.as_i64() {
            Some(i) => i.to_string(),
            None => crate::php::float_text(n.as_f64().unwrap_or_default())?,
        },
        Value::Array(_) | Value::Object(_) => return Ok(None),
    }))
}

fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty() && s != "0",
        Value::Array(a) => !a.is_empty(),
        Value::Object(_) => true,
    }
}

/// PHP's `===`, for arrays with their keys and order.
fn identical(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => match (a.as_i64(), b.as_i64()) {
            (Some(a), Some(b)) => a == b,
            (None, None) => a.as_f64() == b.as_f64(),
            _ => false,
        },
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| identical(a, b)),
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|((j, a), (k, b))| j == k && identical(a, b))
        }
        (Value::String(a), Value::String(b)) => a == b,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Null, Value::Null) => true,
        _ => false,
    }
}

/// `is_numeric` of a text: spaces around it, a sign, digits with a point, an exponent.
fn numeric_str(s: &str) -> bool {
    let s = s.trim_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    parts(s).is_some_and(|(int, frac, _, dot)| !int.is_empty() || (dot && !frac.is_empty()))
}

/// Sign and digits before the point, digits after it, the exponent, and whether there is a point.
fn parts(s: &str) -> Option<(&str, &str, i64, bool)> {
    let body = s.strip_prefix(['+', '-']).unwrap_or(s);
    let (mantissa, exponent) = match body.find(['e', 'E']) {
        Some(at) => {
            let e = &body[at + 1..];
            if !digits(e.strip_prefix(['+', '-']).unwrap_or(e)) {
                return None;
            }
            (&body[..at], e.parse::<i64>().ok()?)
        }
        None => (body, 0),
    };
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let all = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    (all(int) && all(frac) && !(int.is_empty() && frac.is_empty())).then_some((int, frac, exponent, mantissa.contains('.')))
}

/// `Validator::isNumeric`, which refuses a vertical tab and a form feed.
fn is_numeric(v: &Value) -> bool {
    match v {
        Value::Number(_) => true,
        Value::String(s) => !s.contains(['\x0b', '\x0c']) && numeric_str(s),
        _ => false,
    }
}

/// A numeric value's text, trimmed.
fn numeric_text(v: &Value) -> laravel::Result<Option<String>> {
    if !is_numeric(v) {
        return Ok(None);
    }
    Ok(scalar(v)?.map(|s| php_trim(&s).to_owned()))
}

/// `filter_var($text, FILTER_VALIDATE_INT)`.
fn filter_int(s: &str) -> bool {
    let s = php_trim(s);
    let body = s.strip_prefix(['+', '-']).unwrap_or(s);
    digits(body) && (body == "0" || !body.starts_with('0')) && s.parse::<i64>().is_ok()
}

/// Digits without leading or trailing zeros, the power of ten of the last one, and the sign.
fn big(s: &str) -> Option<(bool, Vec<u8>, i64)> {
    let (int, frac, exponent, _) = parts(s)?;
    let all: Vec<u8> = int.bytes().chain(frac.bytes()).skip_while(|b| *b == b'0').collect();
    let zeros = all.iter().rev().take_while(|b| **b == b'0').count();
    let scale = exponent - i64::try_from(frac.len()).ok()? + i64::try_from(zeros).ok()?;
    let kept = all[..all.len() - zeros].to_vec();
    let negative = s.starts_with('-') && !kept.is_empty();
    Some((negative, kept, scale))
}

/// brick/math's comparison of two numbers' texts; `None` where one isn't a number.
fn decimal_cmp(a: &str, b: &str) -> Option<Ordering> {
    let ((an, ad, asc), (bn, bd, bsc)) = (big(a)?, big(b)?);
    let sign = |n: bool, d: &[u8]| if d.is_empty() { 0 } else if n { -1 } else { 1 };
    let (sa, sb) = (sign(an, &ad), sign(bn, &bd));
    if sa != sb || sa == 0 {
        return Some(sa.cmp(&sb));
    }
    let top = |d: &[u8], scale: i64| i64::try_from(d.len()).unwrap_or(i64::MAX).saturating_add(scale);
    let order = top(&ad, asc).cmp(&top(&bd, bsc)).then_with(|| {
        let n = ad.len().max(bd.len());
        let at = |d: &[u8], i: usize| d.get(i).copied().unwrap_or(b'0');
        (0..n).map(|i| at(&ad, i).cmp(&at(&bd, i))).find(|o| o.is_ne()).unwrap_or(Ordering::Equal)
    });
    Some(if sa < 0 { order.reverse() } else { order })
}

/// PHP's `==` of two texts; `None` for numbers past what a float holds exactly.
fn loose_text(a: &str, b: &str) -> Option<bool> {
    if a == b {
        return Some(true);
    }
    if !numeric_str(a) || !numeric_str(b) {
        return Some(false);
    }
    let (a, b) = (php_trim(a), php_trim(b));
    let small = |s: &str| big(s).is_some_and(|(_, d, scale)| d.len() <= 15 && (-200..200).contains(&scale));
    if small(a) && small(b) {
        return decimal_cmp(a, b).map(Ordering::is_eq);
    }
    None
}

/// PHP's `==` of a value and one that is no filled array; `None` as [`loose_text`].
fn loosely(a: &Value, b: &Value) -> Option<bool> {
    match (a, b) {
        (Value::Null, Value::String(s)) | (Value::String(s), Value::Null) => Some(s.is_empty()),
        (Value::Null | Value::Bool(_), _) | (_, Value::Null | Value::Bool(_)) => Some(truthy(a) == truthy(b)),
        (Value::Number(a), Value::Number(b)) if !(whole(a) && whole(b)) => Some(a.as_f64() == b.as_f64()),
        (Value::Array(_) | Value::Object(_), _) | (_, Value::Array(_) | Value::Object(_)) => Some(identical(a, b)),
        _ => loose_text(&scalar(a).ok()??, &scalar(b).ok()??),
    }
}

/// Whether `a` is a multiple of `b`; two zeros aren't.
fn multiple(a: &str, b: &str) -> Option<bool> {
    let ((_, ad, asc), (_, bd, bsc)) = (big(a)?, big(b)?);
    if bd.is_empty() {
        return Some(false);
    }
    if ad.is_empty() {
        return Some(true);
    }
    let low = asc.min(bsc);
    let int = |d: &[u8], scale: i64| {
        let n: i128 = std::str::from_utf8(d).ok()?.parse().ok()?;
        n.checked_mul(10_i128.checked_pow(u32::try_from(scale - low).ok()?)?)
    };
    Some(int(&ad, asc)? % int(&bd, bsc)? == 0)
}

// Texts ---------------------------------------------------------------------------------------

/// `Ok(true)` when the letter tables of every PHP this app may run on hold the text's characters.
fn settled(s: &str) -> laravel::Result<bool> {
    static NEW: OnceLock<Regex> = OnceLock::new();
    if !s.is_ascii() && NEW.get_or_init(|| Regex::new(r"[^\p{Age=14.0}]").expect("a pattern")).is_match(s) {
        return Err(not_translated("a text with a character newer than Unicode 14 in a validation rule"));
    }
    Ok(true)
}

fn letters(name: &str) -> &'static Regex {
    static ALPHA: OnceLock<Regex> = OnceLock::new();
    static NUM: OnceLock<Regex> = OnceLock::new();
    static DASH: OnceLock<Regex> = OnceLock::new();
    let (cell, text) = match name {
        "alpha" => (&ALPHA, r"\A[\pL\pM]+\z"),
        "alpha_num" => (&NUM, r"\A[\pL\pM\pN]+\z"),
        _ => (&DASH, r"\A[\pL\pM\pN_-]+\z"),
    };
    cell.get_or_init(|| Regex::new(text).expect("a pattern"))
}

/// `RFCValidation` for a plain address; `None` for one with comments, quotes, a literal or
/// another form this doesn't decide.
fn email(s: &str) -> Option<bool> {
    if s.len() > 254 || s.contains(['\r', '\n']) || !s.contains('@') {
        return Some(false);
    }
    let (local, domain) = s.split_once('@')?;
    if local.is_empty() || domain.is_empty() {
        return Some(false);
    }
    if !local.chars().all(|c| {
        c.is_ascii_alphanumeric()
            || ".!#$%&'*+-/=?^_`{|}~".contains(c)
            || matches!(c, 'À'..='Ö' | 'Ø'..='ö' | 'ø'..='ſ')
    })
        || !domain.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
        || local.len() > 64
        || domain.split('.').any(|l| l.len() >= 63)
        || domain.to_ascii_lowercase().contains("ipv6")
    {
        return None;
    }
    let dots = |s: &str| s.starts_with('.') || s.ends_with('.') || s.contains("..");
    if dots(local) || dots(domain) {
        return Some(false);
    }
    Some(!domain.starts_with('-') && !domain.ends_with('-') && !domain.contains("-."))
}

#[test]
fn latin_email_local_part() {
    for name in ["test+tag", "élève", "Český", "Özışık", "søren"] {
        assert_eq!(email(&format!("{name}@example.test")), Some(true));
    }
    assert_eq!(email("é..e@example.test"), Some(false));
    assert_eq!(email("a×b@example.test"), None);
    assert_eq!(email("a÷b@example.test"), None);
    assert_eq!(email("a@é.test"), None);
}

fn mac(s: &str) -> bool {
    let (group, sep) = match s.as_bytes() {
        b if b.len() == 14 && b[4] == b'.' => (4, b'.'),
        b if b.len() == 17 && (b[2] == b'-' || b[2] == b':') => (2, b[2]),
        _ => return false,
    };
    s.bytes().enumerate().all(|(i, b)| if i % (group + 1) == group { b == sep } else { b.is_ascii_hexdigit() })
}

/// `json_validate`; `None` for what serde_json reads otherwise (its depth, a number too large).
fn json(s: &str) -> Option<bool> {
    if serde_json::from_str::<Value>(s).is_ok() {
        return Some(true);
    }
    let deep = s.bytes().filter(|b| matches!(b, b'[' | b'{')).count() > 100;
    if deep || serde_json::from_str::<serde::de::IgnoredAny>(s).is_ok() {
        return None;
    }
    Some(false)
}

/// `preg_match($pattern, $text) > 0`. `None` for a pattern the regex crate reads otherwise.
fn pattern(arg: &str, text: &str) -> Option<bool> {
    let open = arg.chars().next().filter(|c| c.is_ascii_punctuation() && *c != '\\')?;
    let close = match open {
        '(' => ')',
        '{' => '}',
        '[' => ']',
        '<' => '>',
        c => c,
    };
    let end = arg.rfind(close).filter(|end| *end > 0)?;
    let body = &arg[open.len_utf8()..end];
    let (mut flags, mut unicode, mut dollar_end) = (String::new(), false, false);
    for f in arg[end + 1..].chars() {
        match f {
            'i' | 'm' | 's' | 'x' => flags.push(f),
            'u' => unicode = true,
            'D' => dollar_end = true,
            _ => return None,
        }
    }
    let multi = flags.contains('m');
    if flags.contains('x') && body.contains('#') {
        return None;
    }
    // `kept`: 1 after a repetition, 2 after a lazy or whole one, which takes no other.
    let (mut out, mut class, mut start, mut kept) = (String::new(), false, false, 0);
    let mut at = 0;
    while let Some(c) = body[at..].chars().next() {
        let rest = &body[at + c.len_utf8()..];
        let next = rest.chars().next();
        let mut take = c.len_utf8();
        let was = std::mem::replace(&mut kept, 0);
        let first = std::mem::replace(&mut start, false);
        match c {
            '\\' => {
                let e = next?;
                take += e.len_utf8();
                if unicode && !text.is_ascii() && matches!(e, 'w' | 'W' | 'b' | 'B') {
                    return None;
                }
                match e {
                    // In the regex crate these are a word's edges.
                    '<' | '>' => out.push(e),
                    'p' | 'P' if unicode => {
                        if next.is_some() && rest[1..].starts_with('{') {
                            take += rest[1..].find('}')? + 1;
                        } else {
                            take += rest[1..].chars().next().filter(char::is_ascii_alphabetic)?.len_utf8();
                        }
                        out.push_str(&body[at..at + take]);
                    }
                    'd' | 'D' | 's' | 'S' | 'n' | 'r' | 't' | 'f' | 'w' | 'W' => out.push_str(&body[at..at + take]),
                    'b' | 'B' | 'A' | 'z' if !class => out.push_str(&body[at..at + take]),
                    e if e.is_ascii_punctuation() => out.push_str(&body[at..at + take]),
                    _ => return None,
                }
            }
            '[' if class => {
                if next != Some(':') {
                    return None;
                }
                take += rest.find(":]")? + 2;
                out.push_str(&body[at..at + take]);
            }
            '[' => {
                class = true;
                start = true;
                if next == Some('^') {
                    take += 1;
                }
                out.push_str(&body[at..at + take]);
            }
            ']' if class && first => out.push_str("\\]"),
            ']' if class => {
                class = false;
                out.push(']');
            }
            '&' | '~' | '-' if class && next == Some(c) => return None,
            c if class => out.push(c),
            // At the end, or before a last line break.
            '$' if !multi && !dollar_end => {
                if !matches!(next, None | Some(')' | '|')) {
                    return None;
                }
                out.push_str("(?:\\n?\\z)");
            }
            '+' | '?' | '*' => {
                // `a++` takes and keeps in PCRE, and repeats a repetition here.
                if was == 2 || (was == 1 && c != '?') {
                    return None;
                }
                kept = was + 1;
                out.push(c);
            }
            '{' => {
                let count = &rest[..rest.find('}')?];
                let (low, high) = count.split_once(',').unwrap_or((count, "0"));
                if was != 0 || !digits(low) || !(high.is_empty() || digits(high)) {
                    return None;
                }
                take += count.len() + 1;
                kept = 1;
                out.push_str(&body[at..at + take]);
            }
            // The `?` of `(?:` isn't a repetition.
            '(' if next == Some('?') => {
                take += 1;
                out.push_str("(?");
            }
            c => out.push(c),
        }
        at += take;
    }
    if !flags.is_empty() {
        out = format!("(?{flags}){out}");
    }
    if unicode {
        settled(text).ok()?;
        return Regex::new(&out).ok().map(|r| r.is_match(text));
    }
    // Without `u` PCRE reads bytes.
    bytes::RegexBuilder::new(&out)
        .unicode(false)
        .build()
        .ok()
        .map(|r| r.is_match(text.as_bytes()))
}

/// `Str::isUrl`.
fn url(s: &str, protocols: &[String]) -> laravel::Result<bool> {
    static ANY: OnceLock<Regex> = OnceLock::new();
    let build = |protocols: &str| {
        Regex::new(&URL.replace("LARAVEL_PROTOCOLS", protocols)).map_err(|_| not_translated("the rule url of these protocols"))
    };
    if protocols.is_empty() {
        if ANY.get().is_none() {
            let _ = ANY.set(build(PROTOCOLS)?);
        }
        return Ok(ANY.get().is_some_and(|r| r.is_match(s)));
    }
    Ok(build(&protocols.join("|"))?.is_match(s))
}

// Dates ---------------------------------------------------------------------------------------

enum Date {
    /// `strtotime()` is false, and so is `Date::parse()`.
    No,
    /// A date; `real` when the calendar has the day (`checkdate`), `at` when it has.
    At { real: bool, at: Option<i64> },
}

fn date_gap() -> laravel::Error {
    not_translated("a date outside the supported calendar and timestamp formats")
}

fn valid_calendar(text: &str) -> laravel::Result<bool> {
    use std::sync::LazyLock;
    static NO_DAY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:-?(?:[0-9]{1,4}|[0-9]{1,2}\.[0-9]{1,2})|[0-9]{1,2}:[0-9]{2}(?::[0-9]{2})?(?: *(?:am|pm))?)\z").unwrap()
    });
    if !text.bytes().any(|b| b.is_ascii_digit()) || NO_DAY.is_match(text.trim()) {
        return Ok(false);
    }
    // Laravel checks the original day, even when PHP normalizes hour 24
    // or accepts a numeric offset outside the range we store.
    static DAY_WITH_TIME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^([0-9]{4}-[0-9]{2}-[0-9]{2})[Tt ](?:[01][0-9]|2[0-4]):[0-5][0-9](?::[0-5][0-9])?(?:[Zz]|[+-](?:[01][0-9]|2[0-3]):[0-5][0-9])?\z").unwrap()
    });
    let parsed = date(text).or_else(|| {
        let parts = DAY_WITH_TIME.captures(text.trim())?;
        date(parts.get(1)?.as_str())
    });
    match parsed.ok_or_else(date_gap)? {
        Date::At { real, .. } => Ok(real),
        Date::No => Ok(false),
    }
}

#[test]
fn date_rule_accepts_24_01_and_plus_15_00_without_relaxing_timestamps() {
    for text in ["2024-02-29 24:01", "2024-02-29T12:00:00+15:00"] {
        assert!(valid_calendar(text).unwrap(), "{text}");
        assert!(date(text).is_none(), "{text}");
        assert!(crate::php::calendar(text).is_none(), "{text}");
    }
    for text in ["2023-02-29 24:01", "2023-02-29T12:00:00+15:00"] {
        assert!(!valid_calendar(text).unwrap(), "{text}");
    }
}

#[test]
fn calendar_rule_checks_the_day_before_writing() {
    for text in [
        "2026-1-5",
        "2026/12/31",
        "12/31/2026",
        "01/02/2026",
        "31.12.2026",
        "31-12-2026",
        "20261231",
        "31 December 2026",
        "December 31, 2026",
        "31 Dec 2026 10:30 PM",
        "Thu, 31 Dec 2026 12:01 AM UTC",
        "Thursday, December 31, 2026",
        "2026-12-31T10:30Z",
        "2026-12-31T10:30:45.123456+03:00",
        "2026-12-31 10:30 UTC",
        "2026-12-31 24:00",
        " 2026-12-31 ",
    ] {
        assert!(valid_calendar(text).unwrap(), "{text}");
    }
    for text in ["tomorrow", "10:30 PM", "2026-02-31", "2025-02-29", "31.02.2026", "123"] {
        assert!(!valid_calendar(text).unwrap(), "{text}");
    }
    for text in ["2026-12-31 +1 day", "@123", "2026W53", "2026-12-31 10:30 Europe/Berlin", "2026-12-31 10:30 CET", "first day of December 2026", "12/31/26"] {
        assert_eq!(valid_calendar(text).unwrap_err().status().as_u16(), 501, "{text}");
    }
}

/// A text as `strtotime()` reads it, in the forms this app's code knows; `None` for any other.
fn date(s: &str) -> Option<Date> {
    if !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphabetic() || b == b'_') {
        // A longer word is read as a word it starts with, or as a zone's name of six letters.
        let lower = s.to_ascii_lowercase();
        let known = WORDS
            .iter()
            .any(|w| lower == *w || (lower.len() > 6 && w.len() >= 6 && lower.starts_with(w)));
        return (!known && (!s.contains('_') || lower == s)).then_some(Date::No);
    }
    let parsed = crate::php::calendar(s)?;
    let real = parsed.wall.is_some();
    let at = parsed.instant();
    Some(Date::At { real, at })
}

/// `getDateTimestamp`: the second a text names, `None` when PHP reads no date in it.
fn moment(s: &str) -> laravel::Result<Option<i64>> {
    let days = match s {
        "now" => return Ok(Some(crate::clock::now().as_second())),
        "today" => 0,
        "tomorrow" => 1,
        "yesterday" => -1,
        _ => {
            return match date(s) {
                Some(Date::No) => Ok(None),
                Some(Date::At { at: Some(at), .. }) => Ok(Some(at)),
                _ => Err(date_gap()),
            };
        }
    };
    let day = crate::clock::now().to_zoned_datetime(crate::clock::timezone().clone()).date();
    let day = match days {
        1 => day.tomorrow(),
        -1 => day.yesterday(),
        _ => Ok(day),
    }
    .map_err(|_| date_gap())?;
    match date(&day.to_string()) {
        Some(Date::At { at: Some(at), .. }) => Ok(Some(at)),
        _ => Err(date_gap()),
    }
}

/// `createFromFormat('!'.$format, $text)` whose own text is `$text` again; `None` for a format
/// letter that isn't here, and for a number PHP's `==` may still take.
fn date_format(format: &str, text: &str) -> Option<bool> {
    let known = "YymdjnHGis";
    let separators = "-/:., ";
    // `T` is a zone's name; `\T` is the letter.
    if format.is_empty() || !format.replace("\\T", "").chars().all(|c| known.contains(c) || separators.contains(c)) {
        return None;
    }
    let mut seen = std::collections::BTreeSet::new();
    let (mut year, mut month, mut day) = (1970, 1, 1);
    let mut rest = text;
    let mut ok = true;
    let mut letters = format.chars();
    while let Some(c) = letters.next() {
        if c == '\\' || separators.contains(c) {
            let c = if c == '\\' { letters.next()? } else { c };
            match rest.strip_prefix(c) {
                Some(more) => rest = more,
                None => ok = false,
            }
        } else {
            // The same part twice: the later one wins in PHP.
            let part = match c {
                'y' => 'Y',
                'j' => 'd',
                'n' => 'm',
                'G' => 'H',
                c => c,
            };
            if !seen.insert(part) {
                return None;
            }
            let wide = match c {
                'Y' => 4,
                'j' | 'n' | 'G' => rest.bytes().take(2).take_while(u8::is_ascii_digit).count(),
                _ => 2,
            };
            let head = rest.get(..wide).filter(|h| digits(h) && !(matches!(c, 'j' | 'n' | 'G') && h.len() > 1 && h.starts_with('0')));
            match head {
                None => ok = false,
                Some(head) => {
                    let n: i64 = head.parse().ok()?;
                    match c {
                        'Y' => year = n,
                        'y' => year = if n < 70 { 2000 + n } else { 1900 + n },
                        'm' | 'n' => month = n,
                        'd' | 'j' => day = n,
                        'H' | 'G' => ok = n < 24,
                        _ => ok = n < 60,
                    }
                    rest = &rest[wide..];
                }
            }
        }
        if !ok {
            break;
        }
    }
    if ok && rest.is_empty() {
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let last = match month {
            2 => 28 + i64::from(leap),
            4 | 6 | 9 | 11 => 30,
            1..=12 => 31,
            _ => 0,
        };
        if day >= 1 && day <= last {
            return Some(true);
        }
    }
    // PHP's `==` takes `999` for a format's `0999`: only a format of digits can meet a number.
    if numeric_str(text) && !format.contains(['-', '/', ':', ' ', ',', '\\']) {
        return None;
    }
    Some(false)
}

// Reads ---------------------------------------------------------------------------------------

impl Valid {
    /// `$data` itself.
    pub fn all(&self) -> laravel::Result<Value> {
        if let Some(key) = self.files.keys().next() {
            return Err(not_translated(format!("an uploaded file as a value: {key}")));
        }
        Ok(if self.data.is_empty() { Value::Array(Vec::new()) } else { Value::Object(self.data.clone()) })
    }

    /// The fields under `keys` the request sent, in that order: `$request->safe()->only($keys)`.
    pub fn only(&self, keys: &[&str]) -> laravel::Result<Value> {
        let mut out = Map::new();
        for key in keys {
            if self.data.contains_key(*key) || self.files.contains_key(key) {
                out.insert((*key).to_owned(), self.value(key)?);
            }
        }
        Ok(if out.is_empty() { Value::Array(Vec::new()) } else { Value::Object(out) })
    }

    /// `$data[$key] ?? null` as PHP has it.
    pub fn value(&self, key: &str) -> laravel::Result<Value> {
        if self.files.contains_key(key) {
            return Err(not_translated(format!("an uploaded file as a value: {key}")));
        }
        Ok(self.data.get(key).cloned().unwrap_or(Value::Null))
    }

    /// `$data[$key]`: a key the request didn't send is PHP's "Undefined array key".
    pub fn index(&self, key: &str) -> laravel::Result<Value> {
        if self.data.contains_key(key) || self.files.contains_key(key) {
            return self.value(key);
        }
        crate::php::json_index(Value::Object(Map::new()), Value::String(key.to_owned()))
    }
}

/// The value isn't of the PHP type the code below was generated for.
fn other_type(key: &str) -> laravel::Error {
    not_translated(format!("a validated value of another PHP type: {key}"))
}

pub fn text(key: &str, v: Value) -> laravel::Result<String> {
    opt_text(key, v)?.ok_or_else(|| other_type(key))
}

pub fn opt_text(key: &str, v: Value) -> laravel::Result<Option<String>> {
    match v {
        Value::Null => Ok(None),
        Value::String(s) => Ok(Some(s)),
        _ => Err(other_type(key)),
    }
}

pub fn int(key: &str, v: Value) -> laravel::Result<i64> {
    opt_int(key, v)?.ok_or_else(|| other_type(key))
}

pub fn opt_int(key: &str, v: Value) -> laravel::Result<Option<i64>> {
    match v {
        Value::Null => Ok(None),
        v => v.as_i64().map(Some).ok_or_else(|| other_type(key)),
    }
}

pub fn float(key: &str, v: Value) -> laravel::Result<f64> {
    opt_float(key, v)?.ok_or_else(|| other_type(key))
}

pub fn opt_float(key: &str, v: Value) -> laravel::Result<Option<f64>> {
    match v {
        Value::Null => Ok(None),
        Value::Number(n) if !whole(&n) => Ok(n.as_f64()),
        _ => Err(other_type(key)),
    }
}

pub fn boolean(key: &str, v: Value) -> laravel::Result<bool> {
    opt_boolean(key, v)?.ok_or_else(|| other_type(key))
}

pub fn opt_boolean(key: &str, v: Value) -> laravel::Result<Option<bool>> {
    match v {
        Value::Null => Ok(None),
        Value::Bool(b) => Ok(Some(b)),
        _ => Err(other_type(key)),
    }
}

/// A whole number on its way to a number column, where the database reads its text: the number, or
/// its digits as PHP writes them.
pub fn column_int(key: &str, v: Value) -> laravel::Result<i64> {
    opt_column_int(key, v)?.ok_or_else(|| other_type(key))
}

pub fn opt_column_int(key: &str, v: Value) -> laravel::Result<Option<i64>> {
    match v {
        Value::String(s) => match s.parse::<i64>() {
            Ok(i) if i.to_string() == s => Ok(Some(i)),
            _ => Err(other_type(key)),
        },
        v => opt_int(key, v),
    }
}

/// The same for a number column with a fraction.
pub fn column_float(key: &str, v: Value) -> laravel::Result<f64> {
    opt_column_float(key, v)?.ok_or_else(|| other_type(key))
}

pub fn opt_column_float(key: &str, v: Value) -> laravel::Result<Option<f64>> {
    match &v {
        Value::Number(n) if n.as_i64().is_some_and(|i| i.unsigned_abs() < 100_000_000_000_000) => Ok(n.as_f64()),
        Value::String(s) => {
            let body = s.strip_prefix('-').unwrap_or(s);
            let (int, frac) = body.split_once('.').unwrap_or((body, "0"));
            // What PHP binds as text the driver binds as a float, which keeps 14 digits.
            if digits(int) && digits(frac) && int.len() + frac.len() <= 14 {
                return Ok(s.parse().ok());
            }
            Err(other_type(key))
        }
        _ => opt_float(key, v),
    }
}

/// `1`, `0`, `"1"` and `"0"` on their way to a boolean column, which both databases read.
pub fn column_boolean(key: &str, v: Value) -> laravel::Result<bool> {
    opt_column_boolean(key, v)?.ok_or_else(|| other_type(key))
}

pub fn opt_column_boolean(key: &str, v: Value) -> laravel::Result<Option<bool>> {
    match &v {
        Value::Number(n) if matches!(n.as_i64(), Some(0 | 1)) => Ok(Some(n.as_i64() == Some(1))),
        Value::String(s) if s == "0" || s == "1" => Ok(Some(s == "1")),
        _ => opt_boolean(key, v),
    }
}
