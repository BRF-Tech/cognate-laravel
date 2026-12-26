//! Blade views, which Cognate's IR holds converted to MiniJinja (`App::views`), as Go
//! `text/template` (coordinator's decision: byte parity with Blade's htmlspecialchars, which
//! html/template's escaping doesn't give, `internal/viewset/viewset.go:1-3`). The converter
//! reads the MiniJinja subset Cognate's Blade converter writes: `{{ }}` with `|php`,
//! `|php_truthy`, `|safe`, `|php_iso8601`, `|php_str_replace`, `csrf_token()`, `csrf_field()`,
//! attribute and key reads, `is [not] defined|none`, inline `if/else`, `and`/`or`/`not`, `==`,
//! `!=`, `php_compare()` (PHP's `<`, `<=`, `>`, `>=`: `php.viewCompare`), `~`, list and dict literals; `{% if/elif/else %}`, `{% for %}`, `{% set %}`, `{% block %}`,
//! `{% extends %}`, `{% include %}`. Anything else leaves the view unconverted (its handlers
//! fail closed). The runtime (`php/views.go`) resolves `extends` and `include` from the markers
//! the converter writes.

use std::collections::{BTreeMap, BTreeSet};

use crate::golang::quote;

/// A view's template path in the generated app's embedded files (`views/notes/show.tmpl`,
/// `errors/404.tmpl`, `views-ns/shop/cart.tmpl` of the app's namespace `shop`), from a MiniJinja
/// name (`notes/show.html`, `errors::404.html`, `shop::cart.html`).
pub(super) fn template_path(name: &str) -> Option<String> {
    let (dir, rest) = match name.split_once("::") {
        Some(("errors", rest)) => ("errors".to_owned(), rest),
        Some((ns, rest)) if is_namespace(ns) => (format!("views-ns/{ns}"), rest),
        Some(_) => return None,
        None => ("views".to_owned(), name),
    };
    let stem = rest.strip_suffix(".html").unwrap_or(rest);
    Some(format!("{dir}/{stem}.tmpl"))
}

/// Whether a view namespace can be a directory of the embedded files.
fn is_namespace(ns: &str) -> bool {
    !ns.is_empty()
        && ns != "errors"
        && ns
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The view name PHP uses for an IR view path (`resources/views/notes/show.html` ->
/// `notes.show`, `resources/views-ns/shop/cart.html` -> `shop::cart`), and the embedded template
/// path.
pub(super) fn view_of(path: &str) -> Option<(String, String)> {
    if let Some(rest) = path.strip_prefix("resources/views/") {
        let stem = rest.strip_suffix(".html")?;
        return Some((stem.replace('/', "."), format!("views/{stem}.tmpl")));
    }
    if let Some(rest) = path.strip_prefix("resources/errors/") {
        let stem = rest.strip_suffix(".html")?;
        return Some((format!("errors::{stem}"), format!("errors/{stem}.tmpl")));
    }
    if let Some(rest) = path.strip_prefix("resources/views-ns/") {
        let (ns, rest) = rest.split_once('/')?;
        let stem = rest.strip_suffix(".html")?;
        return is_namespace(ns).then(|| {
            let name = format!("{ns}::{}", stem.replace('/', "."));
            (name, format!("views-ns/{ns}/{stem}.tmpl"))
        });
    }
    None
}

/// A converted template and the templates it names (extends, includes).
pub(super) struct Converted {
    pub text: String,
    pub needs: Vec<String>,
}

pub(super) fn convert(source: &str) -> Result<Converted, String> {
    // MiniJinja drops one trailing newline (keep_trailing_newline is off).
    let source = source
        .strip_suffix("\r\n")
        .or_else(|| source.strip_suffix('\n'))
        .unwrap_or(source);
    let mut c = Conv {
        out: String::new(),
        scopes: vec![BTreeSet::new()],
        stack: Vec::new(),
        saved: Vec::new(),
        extends: false,
        needs: Vec::new(),
        macros: BTreeMap::new(),
        loops: source.contains("loop."),
    };
    if source.contains("{% extends") || source.contains("{%- extends") {
        c.extends = true;
    }
    let mut rest = source;
    while !rest.is_empty() {
        let next = ["{{", "{%", "{#"].iter().filter_map(|t| rest.find(t)).min();
        let Some(at) = next else {
            c.text(rest);
            break;
        };
        c.text(&rest[..at]);
        let open = &rest[at..at + 2];
        let close = match open {
            "{{" => "}}",
            "{%" => "%}",
            _ => "#}",
        };
        let body_start = at + 2;
        let end = rest[body_start..]
            .find(close)
            .ok_or_else(|| format!("an unclosed `{open}`"))?
            + body_start;
        let mut inner = &rest[body_start..end];
        let mut trim_left = false;
        let mut trim_right = false;
        if let Some(x) = inner.strip_prefix('-') {
            trim_left = true;
            inner = x;
        }
        if let Some(x) = inner.strip_suffix('-') {
            trim_right = true;
            inner = x;
        }
        rest = &rest[end + 2..];
        match open {
            "{#" => {}
            "{{" => {
                let e = parse_expr(inner.trim())?;
                let action = match &e {
                    Ex::Str(s)
                        if !s.contains(['&', '<', '>', '"', '\'']) && !trim_left && !trim_right =>
                    {
                        c.text(s);
                        continue;
                    }
                    _ => format!("out {}", c.emit(&e)?),
                };
                c.action(&action, trim_left, trim_right);
            }
            _ => c.tag(inner.trim(), trim_left, trim_right)?,
        }
    }
    if !c.stack.is_empty() {
        return Err(format!(
            "an unclosed `{{% {} %}}`",
            c.stack.last().map(|(k, _)| k.as_str()).unwrap_or("")
        ));
    }
    Ok(Converted {
        text: c.out,
        needs: c.needs,
    })
}

struct Conv {
    out: String,
    /// Template variables in scope (`{% set %}`, loop variables), innermost last.
    scopes: Vec<BTreeSet<String>>,
    /// Open tags: (tag, whether it opened a variable scope).
    /// The variables outside an open block, which it doesn't see.
    saved: Vec<Vec<BTreeSet<String>>>,
    stack: Vec<(String, bool)>,
    /// The template extends another: its top-level blocks are definitions.
    extends: bool,
    needs: Vec<String>,
    /// The template reads `loop`.
    loops: bool,
    /// The components imported (`{% from .. import x_name %}`): macro name -> template path.
    macros: BTreeMap<String, String>,
}

impl Conv {
    fn text(&mut self, s: &str) {
        self.out.push_str(s);
    }

    fn action(&mut self, inner: &str, trim_left: bool, trim_right: bool) {
        self.out.push_str(if trim_left { "{{- " } else { "{{" });
        self.out.push_str(inner);
        self.out.push_str(if trim_right { " -}}" } else { "}}" });
    }

    fn assign(&mut self, var: &str, code: &str, tl: bool, tr: bool) {
        if self.local(var) {
            self.action(&format!("${var} = {code}"), tl, tr);
        } else {
            self.action(&format!("${var} := {code}"), tl, tr);
            if let Some(scope) = self.scopes.last_mut() {
                scope.insert(var.to_owned());
            }
        }
    }

    /// `range` over `list`, with jinja's `loop` where the template reads it.
    fn range(&mut self, var: &str, list: &str, scope: &mut BTreeSet<String>, tl: bool, tr: bool) {
        if !self.loops {
            return self.action(&format!("range ${var} := {list}"), tl, tr);
        }
        scope.insert("loop".to_owned());
        self.action(&format!("range $cognateLoop := (loops {list})"), tl, false);
        self.action("$loop := index $cognateLoop 0", false, false);
        self.action(&format!("${var} := index $cognateLoop 1"), false, tr);
    }

    fn local(&self, name: &str) -> bool {
        self.scopes.iter().any(|s| s.contains(name))
    }

    fn tag(&mut self, inner: &str, tl: bool, tr: bool) -> Result<(), String> {
        let (word, rest) = inner
            .split_once(char::is_whitespace)
            .map(|(a, b)| (a, b.trim()))
            .unwrap_or((inner, ""));
        match word {
            "if" => {
                let e = parse_expr(rest)?;
                let cond = format!("if (jtruthy {})", self.emit(&e)?);
                self.action(&cond, tl, tr);
                self.stack.push(("if".to_owned(), false));
            }
            "elif" => {
                let e = parse_expr(rest)?;
                let cond = format!("else if (jtruthy {})", self.emit(&e)?);
                self.action(&cond, tl, tr);
            }
            "else" => self.action("else", tl, tr),
            "endif" | "endfor" | "endblock" => {
                let (open, scoped) = self
                    .stack
                    .pop()
                    .ok_or_else(|| format!("`{word}` without its tag"))?;
                if open == "block-define" || open == "block" {
                    if let Some(outer) = self.saved.pop() {
                        self.scopes = outer;
                    }
                } else if scoped {
                    self.scopes.pop();
                }
                if open == "block-define" || open == "block" || open == "if" || open == "for" {
                    self.action("end", tl, tr);
                }
            }
            "for" => {
                let (var, iter) = rest
                    .split_once(" in ")
                    .ok_or_else(|| format!("a `for` tag I can't read: {rest}"))?;
                let var = var.trim();
                if let Some((key, value)) = var.split_once(',')
                    && let (key, value) = (key.trim(), value.trim())
                    && is_name(key)
                    && is_name(value)
                    && let Some(items) = iter.trim().strip_suffix("|php_items")
                {
                    let items = self.emit(&parse_expr(items)?)?;
                    let mut scope = BTreeSet::from([key.to_owned(), value.to_owned()]);
                    self.range(
                        "cognatePair",
                        &format!("(items {items})"),
                        &mut scope,
                        tl,
                        false,
                    );
                    self.action(&format!("${key} := index $cognatePair 0"), false, false);
                    self.action(&format!("${value} := index $cognatePair 1"), false, tr);
                    self.scopes.push(scope);
                    self.stack.push(("for".to_owned(), true));
                    return Ok(());
                }
                if !is_name(var) {
                    return Err(format!("a `for` over more than one variable: {var}"));
                }
                let e = parse_expr(iter.trim())?;
                let iter = self.emit(&e)?;
                let mut scope = BTreeSet::from([var.to_owned()]);
                self.range(var, &format!("(iter {iter})"), &mut scope, tl, tr);
                self.scopes.push(scope);
                self.stack.push(("for".to_owned(), true));
            }
            "set" if is_name(rest) => {
                self.action("startSlot", tl, tr);
                self.stack.push((format!("set {rest}"), false));
            }
            "endset" => {
                let (open, _) = self.stack.pop().unwrap_or_default();
                let var = open
                    .strip_prefix("set ")
                    .ok_or("`endset` without its tag")?;
                self.assign(var, "endSlot", tl, tr);
            }
            "with" => {
                let mut p = P {
                    toks: lex(rest)?,
                    at: 0,
                };
                let mut names = BTreeSet::new();
                let mut count = 0;
                loop {
                    let (name, value) = p.named()?;
                    let value = self.emit(&value)?;
                    self.action(&format!("range ${name} := (list {value})"), tl, tr);
                    names.insert(name);
                    count += 1;
                    if !p.is_op(",") {
                        break;
                    }
                    p.at += 1;
                }
                if p.at != p.toks.len() {
                    return Err(format!("a `with` tag I can't read: {rest}"));
                }
                self.scopes.push(names);
                self.stack.push((format!("with {count}"), true));
            }
            "endwith" => {
                let (open, _) = self.stack.pop().unwrap_or_default();
                let count: usize = open
                    .strip_prefix("with ")
                    .and_then(|n| n.parse().ok())
                    .ok_or("`endwith` without its tag")?;
                self.scopes.pop();
                for _ in 0..count {
                    self.action("end", tl, tr);
                }
            }
            "filter" if rest == "php_ltrim" => {
                self.action("startSlot", tl, tr);
                self.stack.push(("filter".to_owned(), false));
            }
            "endfilter" => {
                if self.stack.pop().is_none_or(|(open, _)| open != "filter") {
                    return Err("`endfilter` without its tag".to_owned());
                }
                self.action("endView", tl, tr);
            }
            // A component's file is one macro: its body is the template, and the data has its
            // parameters (php/views.go `component`).
            "macro" => self.stack.push(("macro".to_owned(), false)),
            "endmacro" => {
                if self.stack.pop().is_none_or(|(open, _)| open != "macro") {
                    return Err("`endmacro` without its tag".to_owned());
                }
            }
            "from" => {
                let (file, name) = rest
                    .split_once(" import ")
                    .ok_or_else(|| format!("a `from` tag I can't read: {rest}"))?;
                let Ex::Str(file) = parse_expr(file)? else {
                    return Err("`from` of a computed name".to_owned());
                };
                let path = template_path(&file).ok_or_else(|| {
                    format!("`from` of {file} (a namespace the target doesn't embed)")
                })?;
                self.needs.push(path.clone());
                self.out
                    .push_str(&format!("{{{{/*cognate-go:component {path}*/}}}}"));
                self.macros.insert(name.trim().to_owned(), path);
            }
            "call" => {
                let (name, args) = rest
                    .split_once('(')
                    .ok_or_else(|| format!("a `call` tag I can't read: {rest}"))?;
                let path = self
                    .macros
                    .get(name.trim())
                    .cloned()
                    .ok_or_else(|| format!("`call` of `{name}`, which isn't a component"))?;
                let mut p = P {
                    toks: lex(args)?,
                    at: 0,
                };
                let mut code = format!("component {}", quote(&path));
                while !p.is_op(")") {
                    let (name, value) = p.named()?;
                    code.push_str(&format!(" {} {}", quote(&name), self.emit(&value)?));
                    if p.is_op(",") {
                        p.at += 1;
                    }
                }
                self.action("startSlot", tl, tr);
                self.stack.push((format!("call {code}"), false));
            }
            "endcall" => {
                let (open, _) = self.stack.pop().unwrap_or_default();
                let code = open
                    .strip_prefix("call ")
                    .ok_or("`endcall` without its tag")?;
                self.action(code, tl, tr);
            }
            "set" => {
                let (var, value) = rest
                    .split_once('=')
                    .ok_or_else(|| format!("a `set` block: {rest}"))?;
                let var = var.trim();
                if !is_name(var) {
                    return Err(format!("a `set` of more than one variable: {var}"));
                }
                let e = parse_expr(value.trim())?;
                let code = self.emit(&e)?;
                self.assign(var, &code, tl, tr);
            }
            "block" => {
                let name = rest.trim();
                if !is_name(name) {
                    return Err(format!("a block name I can't read: {name}"));
                }
                // A block sees the data, not the variables set around it.
                let outer = std::mem::replace(&mut self.scopes, vec![BTreeSet::new()]);
                self.saved.push(outer);
                if self.extends {
                    if !self.stack.is_empty() {
                        return Err(
                            "a block inside another in a template that extends one".to_owned()
                        );
                    }
                    self.action(&format!("define {}", quote(name)), tl, tr);
                    self.stack.push(("block-define".to_owned(), true));
                } else {
                    self.action(&format!("block {} .", quote(name)), tl, tr);
                    self.stack.push(("block".to_owned(), true));
                }
            }
            "extends" | "include" => {
                let name = match parse_expr(rest)? {
                    Ex::Str(s) => s,
                    _ => return Err(format!("`{word}` of a computed name")),
                };
                let path = template_path(&name).ok_or_else(|| {
                    format!("`{word}` of {name} (a namespace the target doesn't embed)")
                })?;
                self.needs.push(path.clone());
                self.out
                    .push_str(&format!("{{{{/*cognate-go:{word} {path}*/}}}}"));
                if word == "include" {
                    // The variables around it, which the included view reads too.
                    let mut data = "$".to_owned();
                    let around: BTreeSet<&String> = self.scopes.iter().flatten().collect();
                    if !around.is_empty() {
                        data = "(scope $".to_owned();
                        for name in around {
                            data.push_str(&format!(" {} ${name}", quote(name)));
                        }
                        data.push(')');
                    }
                    self.action(&format!("template {} {data}", quote(&path)), tl, tr);
                }
            }
            other => return Err(format!("the `{other}` tag")),
        }
        Ok(())
    }

    fn emit(&self, e: &Ex) -> Result<String, String> {
        Ok(match e {
            Ex::Str(s) => quote(s),
            Ex::Int(i) => i.to_string(),
            Ex::Float(f) => f.clone(),
            Ex::Bool(b) => b.to_string(),
            Ex::None => "nil".to_owned(),
            Ex::Name(n) if (n == "loop" && !self.local(n)) || n == "self" || n == "super" => {
                return Err(format!("unsupported template variable `{n}`"));
            }
            Ex::Name(n) => {
                if self.local(n) {
                    format!("${n}")
                } else if n == "app_name" {
                    "(appName)".to_owned()
                } else if n == "app_url" {
                    return Err("`config('app.url')`".to_owned());
                } else {
                    format!("(get $ {})", quote(n))
                }
            }
            Ex::Attr(x, name) => format!("(get {} {})", self.emit(x)?, quote(name)),
            Ex::Index(x, k) => format!("(get {} {})", self.emit(x)?, self.emit(k)?),
            Ex::List(items) => {
                let parts: Result<Vec<String>, String> =
                    items.iter().map(|i| self.emit(i)).collect();
                format!("(list {})", parts?.join(" ")).replace("(list )", "(list)")
            }
            Ex::Dict(items) => {
                let mut parts = Vec::new();
                for (k, v) in items {
                    parts.push(self.emit(k)?);
                    parts.push(self.emit(v)?);
                }
                format!("(dict {})", parts.join(" ")).replace("(dict )", "(dict)")
            }
            Ex::Call(name, args) => match (name.as_str(), args.len()) {
                ("csrf_token", 0) => "(csrf_token)".to_owned(),
                ("csrf_field", 0) => "(csrf_field)".to_owned(),
                ("php_locale", 0) => "(locale)".to_owned(),
                // A model method the view calls (php/views.go `ViewCalls`).
                ("cognate_call", 1) if matches!(args[0], Ex::Int(_)) => {
                    format!("(viewCall {})", self.emit(&args[0])?)
                }
                ("php_user", 0) => "(user)".to_owned(),
                ("php_fonts", 0) => "(fonts)".to_owned(),
                ("php_slot", 1) if args[0] == Ex::Call("caller".to_owned(), Vec::new()) => {
                    "(get $ \"slot\")".to_owned()
                }
                ("php_slot", 1) => self.emit(&args[0])?,
                ("url" | "session", 1) | ("old" | "php_errors", 1..=2) | ("php_route", 3) => {
                    let parts: Result<Vec<String>, String> =
                        args.iter().map(|a| self.emit(a)).collect();
                    format!(
                        "({} {})",
                        match name.as_str() {
                            "php_errors" => "errors",
                            "php_route" => "route",
                            other => other,
                        },
                        parts?.join(" ")
                    )
                }
                (
                    "php_e"
                    | "php_nl2br"
                    | "php_public_file"
                    | "php_vite"
                    | "php_vite_navigate"
                    | "php_vite_flat"
                    | "php_vite_navigate_flat"
                    | "cognate_given",
                    1,
                )
                | ("php_limit" | "php_date" | "php_diff_for_humans", 3) => {
                    let parts: Result<Vec<String>, String> =
                        args.iter().map(|a| self.emit(a)).collect();
                    let name = match name.as_str() {
                        "php_e" => "e",
                        "php_nl2br" => "nl2br",
                        "php_limit" => "limit",
                        "php_public_file" => "publicFile",
                        "php_vite" => "vite",
                        "php_vite_navigate" => "viteNavigate",
                        "php_vite_flat" => "viteFlat",
                        "php_vite_navigate_flat" => "viteNavigateFlat",
                        "php_date" => "date",
                        "php_diff_for_humans" => "diffForHumans",
                        _ => "given",
                    };
                    format!("({name} {})", parts?.join(" "))
                }
                ("php_is", 2) => format!("(is {} {})", self.emit(&args[0])?, self.emit(&args[1])?),
                // `get` reads nothing of what isn't there.
                ("php_quiet", 1) => self.emit(&args[0])?,
                ("php_held", 2) => {
                    format!("(held {} {})", self.emit(&args[0])?, self.emit(&args[1])?)
                }
                ("php_enum", 4) => {
                    let parts: Result<Vec<String>, String> =
                        args.iter().map(|a| self.emit(a)).collect();
                    format!("(enum {})", parts?.join(" "))
                }
                ("php_trans", 1..=3) | ("php_trans_choice", 2..=4) => {
                    let f = if name == "php_trans" {
                        "trans"
                    } else {
                        "transChoice"
                    };
                    let parts: Result<Vec<String>, String> =
                        args.iter().map(|a| self.emit(a)).collect();
                    format!("({f} {})", parts?.join(" "))
                }
                ("php_arith", 3) => format!(
                    "(arith {} {} {})",
                    self.emit(&args[0])?,
                    self.emit(&args[1])?,
                    self.emit(&args[2])?
                ),
                // Blade's `$a < $b`: PHP 8's rules.
                ("php_compare", 3) => format!(
                    "(jcmp {} {} {})",
                    self.emit(&args[0])?,
                    self.emit(&args[1])?,
                    self.emit(&args[2])?
                ),
                _ => return Err(format!("the function `{name}()`")),
            },
            // `{!! $x !!}`: the text as it is, where `php` escapes it for `{{ $x }}`.
            Ex::Filter(x, name, _) if name == "safe" => match &**x {
                Ex::Filter(inner, php, _) if php == "php" => {
                    format!("(raw {})", self.emit(inner)?)
                }
                Ex::Filter(inner, line, _) if line == "php_text" => {
                    format!("(raw (lineText {}))", self.emit(inner)?)
                }
                // `@json($x)` and `Js::from($x)`.
                Ex::Filter(_, json, _) if json == "php_json" || json == "php_js" => {
                    format!("(raw {})", self.emit(x)?)
                }
                _ => return Err("the `safe` filter".to_owned()),
            },
            Ex::Filter(x, name, args) => {
                let v = self.emit(x)?;
                match (name.as_str(), args.len()) {
                    ("php", 0) => format!("(php {v})"),
                    ("php_line", 0) => format!("(php (line {v}))"),
                    ("php_text", 0) => format!("(raw (lineText {v}))"),
                    ("php_json", 0) => format!("(json {v})"),
                    ("php_json_plain", 0) => format!("(jsonPlain {v})"),
                    ("php_js", 0) => format!("(js {v})"),
                    ("php_echo", 0) => format!("(phpEcho {v})"),
                    ("php_values", 0) => v,
                    ("length", 0) => format!("(length {v})"),
                    ("php_truthy", 0) => format!("(phpTruthy {v})"),
                    ("php_iso8601", 0) => format!("(iso8601 {v})"),
                    ("php_str_replace", 2) => {
                        let (Ex::Str(a), Ex::Str(b)) = (&args[0], &args[1]) else {
                            return Err("`php_str_replace` of computed text".to_owned());
                        };
                        format!("(strReplace {v} {} {})", quote(a), quote(b))
                    }
                    _ => return Err(format!("the `{name}` filter")),
                }
            }
            Ex::Test(x, name, negated) => {
                let v = self.emit(x)?;
                match (name.as_str(), negated) {
                    ("defined", false) => format!("(defined {v})"),
                    ("defined", true) => format!("(jnot (defined {v}))"),
                    ("even", false) => format!("(even {v})"),
                    ("odd", false) => format!("(jnot (even {v}))"),
                    ("none", false) => format!("(isnone {v})"),
                    ("none", true) => format!("(notnone {v})"),
                    _ => return Err(format!("the `{name}` test")),
                }
            }
            Ex::Cond(c, a, b) => {
                let code = self.emit(c)?;
                let then = self.emit(a)?;
                let then = if can_fail(a) {
                    format!("(and (jtruthy {code}) {then})")
                } else {
                    then
                };
                let otherwise = match b {
                    Some(b) if can_fail(b) => {
                        format!("(and (jnot {code}) {})", self.emit(b)?)
                    }
                    Some(b) => self.emit(b)?,
                    None => "nil".to_owned(),
                };
                format!("(cond {code} {then} {otherwise})")
            }
            Ex::And(a, b) => self.both("and", a, b)?,
            Ex::Or(a, b) => self.both("or", a, b)?,
            Ex::Not(a) => format!("(jnot {})", self.emit(a)?),
            Ex::Cmp(op, a, b) => match op.as_str() {
                "==" => format!("(jeq {} {})", self.emit(a)?, self.emit(b)?),
                "!=" => format!("(jne {} {})", self.emit(a)?, self.emit(b)?),
                other => return Err(format!("the `{other}` operator")),
            },
            // The text of each side as it is: what prints the whole escapes it once.
            Ex::Concat(a, b) => {
                let side = |x: &Ex| match x {
                    Ex::Filter(x, php, _) if php == "php" => {
                        Ok::<_, String>(format!("(raw {})", self.emit(x)?))
                    }
                    x => self.emit(x),
                };
                format!("(concat {} {})", side(a)?, side(b)?)
            }
            Ex::Arith(op, _, _) => return Err(format!("the `{op}` operator")),
        })
    }

    /// `a and b`, `a or b` (`word`). text/template evaluates every argument of a function before it
    /// calls it, but not those of its own `and` and `or`: where the right side can raise an error
    /// PHP raises only when it gets there, one of them guards it.
    fn both(&self, word: &str, a: &Ex, b: &Ex) -> Result<String, String> {
        let (left, right) = (self.emit(a)?, self.emit(b)?);
        Ok(if !can_fail(b) {
            format!("(j{word} {left} {right})")
        } else if is_bool(a) {
            format!("({word} {left} {right})")
        } else if word == "and" {
            format!("(jand {left} (and (jtruthy {left}) {right}))")
        } else {
            format!("(jor {left} (and (jnot {left}) {right}))")
        })
    }
}

/// The functions of a converted view that can end the render with an error.
const CAN_FAIL: &[&str] = &[
    "cognate_call",
    "cognate_given",
    "php_arith",
    "php_compare",
    "php_date",
    "php_diff_for_humans",
    "php_enum",
    "php_held",
    "php_limit",
    "php_route",
    "php_trans_choice",
];

/// Whether evaluating `e` can end the render with an error, which PHP raises only where it
/// evaluates `e`.
fn can_fail(e: &Ex) -> bool {
    match e {
        Ex::Str(_) | Ex::Int(_) | Ex::Float(_) | Ex::Bool(_) | Ex::None | Ex::Name(_) => false,
        Ex::Attr(x, _) | Ex::Test(x, _, _) | Ex::Not(x) => can_fail(x),
        Ex::Index(a, b)
        | Ex::And(a, b)
        | Ex::Or(a, b)
        | Ex::Cmp(_, a, b)
        | Ex::Concat(a, b)
        | Ex::Arith(_, a, b) => can_fail(a) || can_fail(b),
        Ex::List(items) => items.iter().any(can_fail),
        Ex::Dict(items) => items.iter().any(|(k, v)| can_fail(k) || can_fail(v)),
        Ex::Call(name, args) => CAN_FAIL.contains(&name.as_str()) || args.iter().any(can_fail),
        Ex::Filter(x, name, args) => {
            matches!(
                name.as_str(),
                "php_json" | "php_json_plain" | "php_js" | "php_line" | "php_text"
            ) || can_fail(x)
                || args.iter().any(can_fail)
        }
        Ex::Cond(c, a, b) => can_fail(c) || can_fail(a) || b.as_ref().is_some_and(|b| can_fail(b)),
    }
}

/// Whether `e` is always a bool on this target.
fn is_bool(e: &Ex) -> bool {
    match e {
        Ex::Bool(_) | Ex::Not(_) | Ex::Test(..) | Ex::Cmp(..) => true,
        Ex::Call(name, _) => name == "php_compare" || name == "php_is",
        Ex::Filter(_, name, _) => name == "php_truthy",
        Ex::And(a, b) | Ex::Or(a, b) => is_bool(a) && is_bool(b),
        _ => false,
    }
}

fn is_name(s: &str) -> bool {
    !s.is_empty()
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !s.starts_with(|c: char| c.is_ascii_digit())
}

/// A MiniJinja expression.
#[derive(Debug, Clone, PartialEq)]
enum Ex {
    Str(String),
    Int(i64),
    Float(String),
    Bool(bool),
    None,
    Name(String),
    Attr(Box<Ex>, String),
    Index(Box<Ex>, Box<Ex>),
    List(Vec<Ex>),
    Dict(Vec<(Ex, Ex)>),
    Call(String, Vec<Ex>),
    Filter(Box<Ex>, String, Vec<Ex>),
    Test(Box<Ex>, String, bool),
    Cond(Box<Ex>, Box<Ex>, Option<Box<Ex>>),
    And(Box<Ex>, Box<Ex>),
    Or(Box<Ex>, Box<Ex>),
    Not(Box<Ex>),
    Cmp(String, Box<Ex>, Box<Ex>),
    Concat(Box<Ex>, Box<Ex>),
    Arith(String, Box<Ex>, Box<Ex>),
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Str(String),
    Num(String),
    Name(String),
    Op(String),
}

fn lex(s: &str) -> Result<Vec<Tok>, String> {
    let chars: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '"' || c == '\'' {
            let quote_char = c;
            let mut text = String::new();
            i += 1;
            loop {
                let Some(&d) = chars.get(i) else {
                    return Err("an unclosed string".to_owned());
                };
                i += 1;
                if d == quote_char {
                    break;
                }
                if d == '\\' {
                    let Some(&e) = chars.get(i) else {
                        return Err("an unclosed string".to_owned());
                    };
                    i += 1;
                    text.push(match e {
                        'n' => '\n',
                        't' => '\t',
                        'r' => '\r',
                        '0' => '\0',
                        other => other,
                    });
                    continue;
                }
                text.push(d);
            }
            out.push(Tok::Str(text));
            continue;
        }
        if c.is_ascii_digit() {
            let start = i;
            while i < chars.len()
                && (chars[i].is_ascii_digit() || chars[i] == '.' || chars[i] == '_')
            {
                i += 1;
            }
            out.push(Tok::Num(
                chars[start..i].iter().filter(|c| **c != '_').collect(),
            ));
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            out.push(Tok::Name(chars[start..i].iter().collect()));
            continue;
        }
        let two: String = chars[i..chars.len().min(i + 2)].iter().collect();
        if ["==", "!=", "<=", ">=", "//", "**"].contains(&two.as_str()) {
            out.push(Tok::Op(two));
            i += 2;
            continue;
        }
        if "()[]{}.,:|~+-*/%<>=".contains(c) {
            out.push(Tok::Op(c.to_string()));
            i += 1;
            continue;
        }
        return Err(format!("the character `{c}`"));
    }
    Ok(out)
}

struct P {
    toks: Vec<Tok>,
    at: usize,
}

fn parse_expr(s: &str) -> Result<Ex, String> {
    let mut p = P {
        toks: lex(s)?,
        at: 0,
    };
    let e = p.cond()?;
    if p.at != p.toks.len() {
        return Err(format!("an expression I can't read: {s}"));
    }
    Ok(e)
}

impl P {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.at)
    }

    fn is_op(&self, op: &str) -> bool {
        matches!(self.peek(), Some(Tok::Op(o)) if o == op)
    }

    fn is_word(&self, w: &str) -> bool {
        matches!(self.peek(), Some(Tok::Name(n)) if n == w)
    }

    fn expect(&mut self, op: &str) -> Result<(), String> {
        if self.is_op(op) {
            self.at += 1;
            Ok(())
        } else {
            Err(format!("`{op}` expected"))
        }
    }

    fn cond(&mut self) -> Result<Ex, String> {
        let value = self.or()?;
        if self.is_word("if") {
            self.at += 1;
            let c = self.or()?;
            let otherwise = if self.is_word("else") {
                self.at += 1;
                Some(Box::new(self.cond()?))
            } else {
                None
            };
            return Ok(Ex::Cond(Box::new(c), Box::new(value), otherwise));
        }
        Ok(value)
    }

    fn or(&mut self) -> Result<Ex, String> {
        let mut l = self.and()?;
        while self.is_word("or") {
            self.at += 1;
            l = Ex::Or(Box::new(l), Box::new(self.and()?));
        }
        Ok(l)
    }

    fn and(&mut self) -> Result<Ex, String> {
        let mut l = self.not()?;
        while self.is_word("and") {
            self.at += 1;
            l = Ex::And(Box::new(l), Box::new(self.not()?));
        }
        Ok(l)
    }

    fn not(&mut self) -> Result<Ex, String> {
        if self.is_word("not") {
            self.at += 1;
            return Ok(Ex::Not(Box::new(self.not()?)));
        }
        self.compare()
    }

    fn compare(&mut self) -> Result<Ex, String> {
        let mut l = self.concat()?;
        loop {
            if let Some(Tok::Op(o)) = self.peek()
                && ["==", "!=", "<", "<=", ">", ">="].contains(&o.as_str())
            {
                let o = o.clone();
                self.at += 1;
                l = Ex::Cmp(o, Box::new(l), Box::new(self.concat()?));
                continue;
            }
            if self.is_word("in") {
                return Err("the `in` operator".to_owned());
            }
            if self.is_word("is") {
                self.at += 1;
                let negated = if self.is_word("not") {
                    self.at += 1;
                    true
                } else {
                    false
                };
                let Some(Tok::Name(test)) = self.peek().cloned() else {
                    return Err("a test name expected".to_owned());
                };
                self.at += 1;
                l = Ex::Test(Box::new(l), test, negated);
                continue;
            }
            return Ok(l);
        }
    }

    fn concat(&mut self) -> Result<Ex, String> {
        let mut l = self.arith()?;
        while self.is_op("~") {
            self.at += 1;
            l = Ex::Concat(Box::new(l), Box::new(self.arith()?));
        }
        Ok(l)
    }

    fn arith(&mut self) -> Result<Ex, String> {
        let mut l = self.unary()?;
        while let Some(Tok::Op(o)) = self.peek() {
            if !["+", "-", "*", "/", "//", "%", "**"].contains(&o.as_str()) {
                break;
            }
            let o = o.clone();
            self.at += 1;
            l = Ex::Arith(o, Box::new(l), Box::new(self.unary()?));
        }
        Ok(l)
    }

    fn unary(&mut self) -> Result<Ex, String> {
        if self.is_op("-") {
            self.at += 1;
            let inner = self.unary()?;
            return Ok(Ex::Arith(
                "-".to_owned(),
                Box::new(Ex::Int(0)),
                Box::new(inner),
            ));
        }
        let mut e = self.primary()?;
        loop {
            if self.is_op(".") {
                self.at += 1;
                let Some(Tok::Name(n)) = self.peek().cloned() else {
                    return Err("a name expected after `.`".to_owned());
                };
                self.at += 1;
                e = Ex::Attr(Box::new(e), n);
            } else if self.is_op("[") {
                self.at += 1;
                let k = self.cond()?;
                self.expect("]")?;
                e = Ex::Index(Box::new(e), Box::new(k));
            } else if self.is_op("|") {
                self.at += 1;
                let Some(Tok::Name(n)) = self.peek().cloned() else {
                    return Err("a filter name expected".to_owned());
                };
                self.at += 1;
                let args = if self.is_op("(") {
                    self.args(")")?
                } else {
                    Vec::new()
                };
                e = Ex::Filter(Box::new(e), n, args);
            } else {
                return Ok(e);
            }
        }
    }

    /// `name = value`.
    fn named(&mut self) -> Result<(String, Ex), String> {
        let Some(Tok::Name(name)) = self.peek().cloned() else {
            return Err("a name expected".to_owned());
        };
        self.at += 1;
        self.expect("=")?;
        Ok((name, self.cond()?))
    }

    fn args(&mut self, close: &str) -> Result<Vec<Ex>, String> {
        self.at += 1;
        let mut out = Vec::new();
        while !self.is_op(close) {
            out.push(self.cond()?);
            if self.is_op(",") {
                self.at += 1;
            } else if !self.is_op(close) {
                return Err(format!("`,` or `{close}` expected"));
            }
        }
        self.at += 1;
        Ok(out)
    }

    fn primary(&mut self) -> Result<Ex, String> {
        let Some(t) = self.peek().cloned() else {
            return Err("an expression expected".to_owned());
        };
        self.at += 1;
        Ok(match t {
            Tok::Str(s) => Ex::Str(s),
            Tok::Num(n) => match n.parse::<i64>() {
                Ok(i) => Ex::Int(i),
                Err(_) => Ex::Float(n),
            },
            Tok::Name(n) => match n.as_str() {
                "true" | "True" => Ex::Bool(true),
                "false" | "False" => Ex::Bool(false),
                "none" | "None" => Ex::None,
                _ if self.is_op("(") => {
                    let args = self.args(")")?;
                    Ex::Call(n.clone(), args)
                }
                _ => Ex::Name(n.clone()),
            },
            Tok::Op(o) if o == "(" => {
                let e = self.cond()?;
                self.expect(")")?;
                e
            }
            Tok::Op(o) if o == "[" => {
                self.at -= 1;
                Ex::List(self.args("]")?)
            }
            Tok::Op(o) if o == "{" => {
                let mut items = Vec::new();
                while !self.is_op("}") {
                    let k = self.cond()?;
                    self.expect(":")?;
                    let v = self.cond()?;
                    items.push((k, v));
                    if self.is_op(",") {
                        self.at += 1;
                    }
                }
                self.at += 1;
                Ex::Dict(items)
            }
            other => return Err(format!("an expression I can't read at {other:?}")),
        })
    }
}

/// What [`convert_all`] gives: the files (path, text), the converted view names, and the views
/// left out with why.
pub(super) type AllViews = (
    Vec<(String, String)>,
    BTreeSet<String>,
    BTreeMap<String, String>,
);

/// Converts every view; a view that extends or includes one that didn't convert doesn't
/// convert either.
pub(super) fn convert_all(views: &[(String, String)]) -> AllViews {
    let mut done: BTreeMap<String, (String, Converted)> = BTreeMap::new();
    let mut failed: BTreeMap<String, String> = BTreeMap::new();
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    for (path, text) in views {
        let Some((name, file)) = view_of(path) else {
            failed.insert(
                path.clone(),
                "a view outside resources/views and Laravel's error views".to_owned(),
            );
            continue;
        };
        names.insert(file.clone(), name.clone());
        match convert(text) {
            Ok(c) => {
                done.insert(file, (name, c));
            }
            Err(why) => {
                failed.insert(name, why);
            }
        }
    }
    loop {
        let mut changed = false;
        let files: Vec<String> = done.keys().cloned().collect();
        for file in files {
            let needs = done[&file].1.needs.clone();
            if let Some(missing) = needs.iter().find(|n| !done.contains_key(*n))
                && let Some((name, _)) = done.remove(&file)
            {
                failed.insert(name, format!("it needs {missing}, which didn't convert"));
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let converted: BTreeSet<String> = done.values().map(|(n, _)| n.clone()).collect();
    let files = done
        .into_iter()
        .map(|(file, (_, c))| (format!("resources/{file}"), c.text))
        .collect();
    (files, converted, failed)
}

#[test]
fn an_error_view_names_the_unsupported_template_variable() {
    let views = [(
        "resources/errors/404.html".to_owned(),
        "{{ (loop.index)|php }}".to_owned(),
    )];
    let (files, converted, failed) = convert_all(&views);
    assert!(files.is_empty() && converted.is_empty());
    assert_eq!(
        failed["errors::404"],
        "unsupported template variable `loop`"
    );
}

/// What Laravel's pagination views and `links()` ask of a paginator has a form on this target.
#[test]
fn a_page_with_every_read_of_a_paginator_converts() {
    let page = "@if ($p->hasPages())\n@if ($p->onFirstPage())\n1\n@endif\n\
        {{ $p->currentPage() }} {{ $p->firstItem() }} {{ $p->lastItem() }} {{ $p->count() }}\n\
        {{ $p->previousPageUrl() }} {{ $p->nextPageUrl() }} {{ $p->perPage() }}\n\
        @if ($p->hasMorePages() && $p->isNotEmpty())\n{{ $p->total() }} {{ $p->lastPage() }}\n@endif\n\
        @endif\n{{ $p->links() }}\n";
    let laravel = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../cognate-gen/tests/fixtures/routes-app/app/vendor/laravel/framework/src/Illuminate/Pagination/resources/views"
    );
    let read = |name: &str| std::fs::read_to_string(format!("{laravel}/{name}.blade.php")).unwrap();
    for source in [page.to_owned(), read("tailwind"), read("simple-tailwind")] {
        let view = cognate_gen::blade::convert(&source);
        assert!(view.gaps.is_empty(), "{:?}", view.gaps);
        if let Err(why) = convert(&view.template) {
            panic!("{why}: {}", view.template);
        }
    }
}

/// The app's own view namespaces are directories of the embedded files, and a view can use one of
/// another namespace.
#[test]
fn a_view_of_an_apps_namespace_converts() {
    let view = |path: &str, text: &str| (path.to_owned(), text.to_owned());
    let (files, converted, failed) = convert_all(&[
        view(
            "resources/views/home.html",
            "{% include \"shop::parts/row.html\" %}",
        ),
        view(
            "resources/views-ns/shop/parts/row.html",
            "<p>{{ (kind)|php }}</p>",
        ),
    ]);
    assert!(failed.is_empty(), "{failed:?}");
    let names: Vec<&str> = converted.iter().map(String::as_str).collect();
    assert_eq!(names, ["home", "shop::parts.row"]);
    let text = |path: &str| &files.iter().find(|(p, _)| p == path).unwrap().1;
    assert_eq!(
        text("resources/views/home.tmpl"),
        "{{/*cognate-go:include views-ns/shop/parts/row.tmpl*/}}{{template \"views-ns/shop/parts/row.tmpl\" $}}"
    );
    assert_eq!(
        text("resources/views-ns/shop/parts/row.tmpl"),
        "<p>{{out (php (get $ \"kind\"))}}</p>"
    );
}

/// A model method a view calls, which runs only where PHP evaluates it.
#[test]
fn a_model_method_runs_where_the_view_reaches_it() {
    let text = |source: &str| match convert(source) {
        Ok(c) => c.text,
        Err(why) => panic!("{why}: {source}"),
    };
    assert_eq!(
        text("{{ (cognate_call(3))|php }}"),
        "{{out (php (viewCall 3))}}"
    );
    assert_eq!(
        text("{{ ((cognate_call(0) if (open)|php_truthy else \"-\"))|php }}"),
        "{{out (php (cond (phpTruthy (get $ \"open\")) (and (jtruthy (phpTruthy (get $ \"open\"))) (viewCall 0)) \"-\"))}}"
    );
    assert_eq!(
        text("{{ (\"-\" if open else cognate_call(0)) }}"),
        "{{out (cond (get $ \"open\") \"-\" (and (jnot (get $ \"open\")) (viewCall 0)))}}"
    );
    assert_eq!(
        text("{% if ((open)|php_truthy and (cognate_call(1))|php_truthy) %}a{% endif %}"),
        "{{if (jtruthy (and (phpTruthy (get $ \"open\")) (phpTruthy (viewCall 1))))}}a{{end}}"
    );
    assert_eq!(
        text("{% if (open or cognate_call(1)) %}a{% endif %}"),
        "{{if (jtruthy (jor (get $ \"open\") (and (jnot (get $ \"open\")) (viewCall 1))))}}a{{end}}"
    );
}
