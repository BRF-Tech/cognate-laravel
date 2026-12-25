//! Laravel's form requests. The container validates one when it resolves it for a handler
//! (`ValidatesWhenResolvedTrait::validateResolved()`): `authorize()`, then `rules()`, before the
//! handler's first statement and after the middleware (the route's models are bound by then).
//!
//! A handler that takes one is translated as the handler PHP runs without the class:
//!
//! ```php
//! public function store(StorePost $request, Blog $blog)
//! // is
//! public function store(Request $request, Blog $blog)
//! {
//!     if (! /* authorize()'s value */) {
//!         abort(403, 'This action is unauthorized.');
//!     }
//!     $validated = $request->validate(/* rules(), messages(), attributes() */);
//! ```
//!
//! with `$this` read as the request, and `$request->validated()` as `$validated`. What of a class
//! that says more than this is refused by name, and its handler keeps answering `501`.

use std::collections::BTreeSet;

use crate::facts::Facts;
use crate::php::{self, Arg, ArrayItem, Attr, BinOp, Expr, FunctionLike, Stmt, UnOp};

/// The base class.
pub(crate) const FORM_REQUEST: &str = "Illuminate\\Foundation\\Http\\FormRequest";

/// The attribute the opened handler's request parameter carries: PHP resolves the form request
/// before it calls the handler, so an `int` parameter is coerced after the validation. No PHP
/// attribute has this name.
pub(crate) const OPENED: &str = "form request, opened";

/// `$request->safe()->only([..])` and `except([..])` of the validated input, as calls no PHP
/// function's name can be.
pub(crate) const ONLY: &str = "validated only";
pub(crate) const EXCEPT: &str = "validated except";

const REQUEST: &str = "Illuminate\\Http\\Request";
const REFUSED: &str = "This action is unauthorized.";

/// The methods of a form request this module reads. Any other one either changes how Laravel
/// validates (`withValidator()`, `after()`, `failedValidation()`, ...),
/// changes what the request answers (`all()`, `input()`), or is the app's own.
const READ: &[&str] = &[
    "prepareForValidation",
    "authorize",
    "rules",
    "messages",
    "attributes",
];

/// The base class's own properties, which `$this->x` inside the class would read before the input.
const OWN: &[&str] = &[
    "container",
    "redirector",
    "redirect",
    "redirectRoute",
    "redirectAction",
    "errorBag",
    "stopOnFirstFailure",
    "validator",
    "attributes",
    "request",
    "query",
    "server",
    "files",
    "cookies",
    "headers",
];

/// Whether the app's class `class` is a form request.
pub(crate) fn is(facts: &Facts, class: &str) -> bool {
    let class = class.trim_start_matches('\\');
    class == FORM_REQUEST || facts.ancestors(class).iter().any(|c| c == FORM_REQUEST)
}

/// A handler whose form request was opened.
#[derive(Debug)]
pub(crate) struct Opened {
    pub handler: FunctionLike,
    /// `App\Http\Requests\StorePost`.
    pub class: String,
    /// The class's file, which its rules and `authorize()` are in, and the line of its rules.
    pub file: String,
    pub line: u32,
    /// `authorize()`'s `file:line`, when the class or an app parent has one.
    pub authorize: Option<String>,
}

/// The handler `f` with its form request opened: `None` when it takes none, else why the class
/// or the way the handler uses it isn't translated.
pub(crate) fn open(facts: &Facts, f: &FunctionLike) -> Option<Result<Opened, String>> {
    let mut taken = f
        .params
        .iter()
        .enumerate()
        .filter(|(_, p)| p.hint.as_deref().is_some_and(|h| is(facts, h)));
    let (at, param) = taken.next()?;
    if taken.next().is_some() {
        return Some(Err("the handler takes two form requests".to_owned()));
    }
    let class = param
        .hint
        .as_deref()
        .unwrap_or_default()
        .trim_start_matches('\\')
        .to_owned();
    Some(opened(facts, f, at, class))
}

fn opened(facts: &Facts, f: &FunctionLike, at: usize, class: String) -> Result<Opened, String> {
    let read = Class::read(facts, &class)?;
    let param = &f.params[at].name;
    let models: BTreeSet<&str> = f
        .params
        .iter()
        .filter(|p| p.hint.as_deref().is_some_and(|h| h.contains('\\')))
        .map(|p| p.name.as_str())
        .collect();
    let mut body = f.body.clone();
    if param != "request" {
        rename(&f.params, &mut body, param)?;
    }

    // The class's code, `$this` read as the request.
    let line = f.line;
    let mut head = Vec::new();
    if let Some((_, prepare)) = &read.prepare {
        for stmt in &prepare.body {
            let Stmt::Expr(
                _,
                e @ Expr::MethodCall {
                    object,
                    method,
                    nullsafe: false,
                    ..
                },
            ) = stmt
            else {
                return Err("prepareForValidation() does more than merge input".to_owned());
            };
            if !matches!(&**object, Expr::Var(v) if v == "this") || method != "merge" {
                return Err("prepareForValidation() does more than merge input".to_owned());
            }
            let mut e = e.clone();
            read.this_to_request("prepareForValidation", &mut e, &models)?;
            head.push(Stmt::Expr(line, e));
        }
    }
    if let Some((_, authorize)) = &read.authorize {
        head.extend(refusal(&read, authorize, line, &models)?);
    }
    let mut args = Vec::new();
    for (what, method) in [
        ("rules", &read.rules),
        ("messages", &read.messages),
        ("attributes", &read.attributes),
    ] {
        let array = match method {
            Some((_, m)) => read.array(what, m, &models)?,
            None => Expr::Array(Vec::new()),
        };
        args.push(Arg {
            name: None,
            value: array,
            spread: false,
        });
    }
    // An empty third or second argument is the default.
    while args.len() > 1
        && args
            .last()
            .is_some_and(|a| a.value == Expr::Array(Vec::new()))
    {
        args.pop();
    }
    let rules = rule_texts(&args[0].value);

    // The validated input's variable: the handler's own, when it gives it one once.
    let var = match own_variable(&body) {
        Some((i, name)) => {
            body.remove(i);
            name
        }
        None => {
            let mut used = BTreeSet::new();
            for s in &body {
                names_in(s, &mut used);
            }
            used.extend(f.params.iter().map(|p| p.name.clone()));
            let mut name = "validated".to_owned();
            while used.contains(&name) {
                name.push_str("_input");
            }
            name
        }
    };
    use_validated(&mut body, &var, &rules)?;
    let validate = Expr::MethodCall {
        object: Box::new(Expr::Var("request".to_owned())),
        method: "validate".to_owned(),
        args,
        nullsafe: false,
    };
    head.push(Stmt::Expr(
        line,
        Expr::Assign {
            op: php::AssignOp::Assign,
            target: Box::new(Expr::Var(var)),
            value: Box::new(validate),
        },
    ));
    head.extend(body);

    let mut handler = f.clone();
    handler.body = head;
    let p = &mut handler.params[at];
    p.name = "request".to_owned();
    p.hint = Some(REQUEST.to_owned());
    p.attributes = vec![Attr {
        name: OPENED.to_owned(),
        args: Vec::new(),
        line,
    }];
    let (file, line) = match (&read.rules, &read.authorize) {
        (Some((file, m)), _) | (None, Some((file, m))) => (file.clone(), m.line),
        (None, None) => (read.file, read.line),
    };
    let authorize = read.authorize.map(|(file, m)| format!("{file}:{}", m.line));
    Ok(Opened {
        authorize,
        handler,
        class,
        file,
        line,
    })
}

/// Whether `open()` rewrote this handler.
pub(crate) fn is_opened(f: &FunctionLike) -> bool {
    f.params
        .iter()
        .any(|p| p.attributes.iter().any(|a| a.name == OPENED))
}

type Method = Option<(String, FunctionLike)>;

/// What a form request's class and its app parents say.
struct Class {
    fqn: String,
    file: String,
    line: u32,
    prepare: Method,
    authorize: Method,
    rules: Method,
    messages: Method,
    attributes: Method,
}

impl Class {
    fn read(facts: &Facts, class: &str) -> Result<Class, String> {
        let mut out = Class {
            fqn: class.to_owned(),
            file: String::new(),
            line: 0,
            prepare: None,
            authorize: None,
            rules: None,
            messages: None,
            attributes: None,
        };
        if let Some(site) = unknown_fields(facts) {
            return Err(format!(
                "`FormRequest::failOnUnknownFields()` ({site}) refuses fields no rule names"
            ));
        }
        let mut chain = vec![class.to_owned()];
        chain.extend(facts.ancestors(class));
        for name in chain.iter().filter(|c| *c != FORM_REQUEST) {
            let Some((file, parsed)) = facts.class(name) else {
                return Err(format!("`{name}`'s source isn't the app's"));
            };
            let Some(c) = parsed.class(name) else {
                return Err(format!("`{name}`'s source isn't the app's"));
            };
            if let Some(a) = c.attributes.first() {
                return Err(format!("`{name}` has the attribute `{}`", a.name));
            }
            if let Some(t) = c.traits.first() {
                return Err(format!("`{name}` uses the trait `{t}`"));
            }
            if let Some(i) = c.implements.first() {
                return Err(format!("`{name}` implements `{i}`"));
            }
            if let Some(p) = c.properties.iter().map(|p| &p.name).chain(&c.hooked).next() {
                return Err(format!("`{name}` sets the property `${p}`"));
            }
            for m in &c.methods {
                let Some(known) = READ.iter().find(|r| r.eq_ignore_ascii_case(&m.name)) else {
                    return Err(format!("`{name}` has the method `{}()`", m.name));
                };
                let slot = match *known {
                    "prepareForValidation" => &mut out.prepare,
                    "authorize" => &mut out.authorize,
                    "rules" => &mut out.rules,
                    "messages" => &mut out.messages,
                    _ => &mut out.attributes,
                };
                if slot.is_some() {
                    continue;
                }
                if !m.params.is_empty() || m.is_static || m.is_abstract || !m.attributes.is_empty()
                {
                    return Err(format!(
                        "`{name}::{}()` takes parameters, is static or abstract, or has an attribute",
                        m.name
                    ));
                }
                *slot = Some((file.clone(), m.clone()));
            }
            if out.file.is_empty() {
                out.file = file;
                out.line = c.line;
            }
        }
        Ok(out)
    }

    /// The literal array `rules()`, `messages()` or `attributes()` returns.
    fn array(&self, what: &str, m: &FunctionLike, models: &BTreeSet<&str>) -> Result<Expr, String> {
        let [Stmt::Return(_, Some(Expr::Array(items)))] = m.body.as_slice() else {
            return Err(format!(
                "`{}::{what}()` isn't one `return` of an array",
                self.fqn
            ));
        };
        if items.iter().any(|i: &ArrayItem| i.spread) {
            return Err(format!("`{}::{what}()` spreads an array", self.fqn));
        }
        let mut array = Expr::Array(items.clone());
        self.this_to_request(what, &mut array, models)?;
        Ok(array)
    }

    /// `$this` of the class's code as the handler's request, `$this->route('post')` as the model
    /// bound to the handler's `$post`, and `self::` as the class.
    fn this_to_request(
        &self,
        what: &str,
        e: &mut Expr,
        models: &BTreeSet<&str>,
    ) -> Result<(), String> {
        let mut bad: Option<String> = None;
        let no = |bad: &mut Option<String>, why: String| {
            bad.get_or_insert(format!("`{}::{what}()` {why}", self.fqn));
        };
        php::rewrite_expr(e, &mut |e| match e {
            Expr::MethodCall {
                object,
                method,
                args,
                ..
            } if **object == Expr::Var("this".to_owned()) => {
                if READ.iter().any(|r| r.eq_ignore_ascii_case(method))
                    || ["validated", "safe", "validator"]
                        .iter()
                        .any(|r| r.eq_ignore_ascii_case(method))
                {
                    no(&mut bad, format!("calls `$this->{method}()`"));
                    return;
                }
                let bound = match args.as_slice() {
                    [
                        Arg {
                            name: None,
                            value: Expr::Str(key),
                            spread: false,
                        },
                    ] if method == "route" && models.contains(key.as_str()) => Some(key.clone()),
                    _ => None,
                };
                match bound {
                    Some(key) => *e = Expr::Var(key),
                    None => **object = Expr::Var("request".to_owned()),
                }
            }
            Expr::Prop { object, name, .. } if **object == Expr::Var("this".to_owned()) => {
                if OWN.contains(&name.as_str()) {
                    no(&mut bad, format!("reads `$this->{name}`"));
                    return;
                }
                **object = Expr::Var("request".to_owned());
            }
            Expr::Var(v) if v == "this" => no(&mut bad, "passes `$this` on".to_owned()),
            Expr::ClassConst(class, _)
            | Expr::StaticCall { class, .. }
            | Expr::StaticProp { class, .. }
                if matches!(class.as_str(), "self" | "static") =>
            {
                *class = self.fqn.clone();
            }
            Expr::ClassName(class)
            | Expr::ClassConst(class, _)
            | Expr::StaticCall { class, .. }
            | Expr::StaticProp { class, .. }
                if matches!(class.as_str(), "self" | "static" | "parent") =>
            {
                no(&mut bad, format!("names `{class}`"));
            }
            _ => {}
        });
        bad.map_or(Ok(()), Err)
    }
}

/// The app's call of Laravel 13's `FormRequest::failOnUnknownFields()`, which every form request
/// answers to.
fn unknown_fields(facts: &Facts) -> Option<String> {
    facts.app_php_files().into_iter().find(|rel| {
        !rel.ends_with(".blade.php")
            && facts
                .parse(rel)
                .is_some_and(|f| calls_statically(&f, "failOnUnknownFields"))
    })
}

fn calls_statically(file: &php::File, name: &str) -> bool {
    let mut found = false;
    let bodies = file
        .classes
        .iter()
        .flat_map(|c| &c.methods)
        .chain(&file.functions)
        .flat_map(|m| &m.body)
        .chain(&file.statements);
    for s in bodies {
        php::visit_stmt(s, &mut |e| {
            found |=
                matches!(e, Expr::StaticCall { method, .. } if method.eq_ignore_ascii_case(name));
        });
    }
    found
}

/// The statements that refuse a request `authorize()` refuses. Laravel throws its
/// `AuthorizationException`, whose answer is this `abort()`'s.
fn refusal(
    class: &Class,
    m: &FunctionLike,
    line: u32,
    models: &BTreeSet<&str>,
) -> Result<Vec<Stmt>, String> {
    let deny = |cond: Expr| Stmt::If {
        line,
        branches: vec![(
            cond,
            vec![Stmt::Expr(
                line,
                Expr::Call(
                    "abort".to_owned(),
                    [Expr::Int(403), Expr::Str(REFUSED.to_owned())]
                        .into_iter()
                        .map(|value| Arg {
                            name: None,
                            value,
                            spread: false,
                        })
                        .collect(),
                ),
            )],
        )],
        otherwise: None,
    };
    let [Stmt::Return(_, Some(value))] = m.body.as_slice() else {
        return Err(format!(
            "`{}::authorize()` isn't one `return` of a condition",
            class.fqn
        ));
    };
    let mut value = value.clone();
    class.this_to_request("authorize", &mut value, models)?;
    Ok(match value {
        Expr::Bool(true) => Vec::new(),
        Expr::Bool(false) => {
            let Stmt::If { mut branches, .. } = deny(Expr::Bool(true)) else {
                return Ok(Vec::new());
            };
            branches.pop().map(|(_, b)| b).unwrap_or_default()
        }
        value => vec![deny(Expr::Unary(UnOp::Not, Box::new(value)))],
    })
}

/// The handler's `$param` as `$request`.
fn rename(params: &[php::Param], body: &mut [Stmt], param: &str) -> Result<(), String> {
    let mut used = BTreeSet::new();
    for s in body.iter() {
        names_in(s, &mut used);
    }
    if used.contains("request") || params.iter().any(|p| p.name == "request") {
        return Err(format!(
            "the handler has a `$request` beside the form request `${param}`"
        ));
    }
    for s in body {
        php::rewrite_stmt(s, &mut |e| match e {
            Expr::Var(v) if v == param => *v = "request".to_owned(),
            Expr::Closure(c) => {
                for u in &mut c.uses {
                    if u == param {
                        *u = "request".to_owned();
                    }
                }
            }
            _ => {}
        });
    }
    Ok(())
}

fn names_in(s: &Stmt, out: &mut BTreeSet<String>) {
    php::visit_stmt(s, &mut |e| match e {
        Expr::Var(v) => {
            out.insert(v.clone());
        }
        Expr::Closure(c) => {
            out.extend(c.params.iter().map(|p| p.name.clone()));
            out.extend(c.uses.iter().cloned());
        }
        _ => {}
    });
}

/// `$request->validated()` with no key.
fn is_validated(e: &Expr) -> bool {
    matches!(e, Expr::MethodCall { object, method, args, .. }
        if method == "validated" && args.is_empty() && **object == Expr::Var("request".to_owned()))
}

/// The variable of a top-level `$data = $request->validated();` that is `$data`'s only write.
fn own_variable(body: &[Stmt]) -> Option<(usize, String)> {
    only_variable(body, &is_validated)
}

/// The variable of the first top-level `$x = {value};` that is `$x`'s only write.
fn only_variable(body: &[Stmt], is: &dyn Fn(&Expr) -> bool) -> Option<(usize, String)> {
    let (i, name) = body.iter().enumerate().find_map(|(i, s)| match s {
        Stmt::Expr(
            _,
            Expr::Assign {
                op: php::AssignOp::Assign,
                target,
                value,
            },
        ) if is(value) => match &**target {
            Expr::Var(v) => Some((i, v.clone())),
            _ => None,
        },
        _ => None,
    })?;
    let mut writes = 0;
    for s in body {
        php::visit_stmt(s, &mut |e| {
            if let Expr::Assign { target, .. } = e {
                let mut at = &**target;
                while let Expr::Index(of, _) | Expr::Prop { object: of, .. } = at {
                    at = of;
                }
                writes += usize::from(*at == Expr::Var(name.clone()));
            }
        });
    }
    let mut before = BTreeSet::new();
    for s in &body[..i] {
        names_in(s, &mut before);
    }
    (writes == 1 && !before.contains(&name)).then_some((i, name))
}

/// A text lookup may read only the unmodified result of the preceding validation.
pub(crate) fn validated_text(prefix: &[Stmt], variable: &str, column: &str) -> bool {
    let Some((at, name)) = only_variable(prefix, &|e| {
        matches!(e, Expr::MethodCall { object, method, .. }
            if method == "validate" && crate::inputs::is_request(object))
    }) else {
        return false;
    };
    if name != variable || changes_input(&prefix[at + 1..], Some(variable)) {
        return false;
    }
    let Stmt::Expr(_, Expr::Assign { value, .. }) = &prefix[at] else {
        return false;
    };
    let Expr::MethodCall { args, .. } = value.as_ref() else {
        return false;
    };
    Expr::positional(args, 0).is_some_and(|rules| {
        rule_texts(rules).iter().any(|(key, texts)| {
            key == column
                && texts.as_ref().is_some_and(|rules| {
                    rules.iter().any(|r| r == "required")
                        && rules
                            .iter()
                            .any(|r| matches!(r.as_str(), "string" | "email"))
                })
        })
    })
}

/// `$request->x` and `$request['x']` after `$data = $request->validate(..)`, for a field a rule
/// names: `Request::__get()` answers `$request->all()`'s value, else the route's parameter `x`.
/// The validator passed that value on in `$data`, unless a rule may have left it out, so they
/// read `$data['x'] ?? null`. Any other read stays as it is, a named gap.
pub(crate) fn read_fields(f: &mut FunctionLike, uri_params: &[String]) {
    let of_request = |e: &Expr| *e == Expr::Var("request".to_owned());
    let is_validate = |e: &Expr| {
        matches!(e, Expr::MethodCall { object, method, .. }
            if method == "validate" && of_request(object))
    };
    let Some((at, var)) = only_variable(&f.body, &is_validate) else {
        return;
    };
    let Stmt::Expr(_, Expr::Assign { value, .. }) = &f.body[at] else {
        return;
    };
    let Expr::MethodCall { args, .. } = &**value else {
        return;
    };
    let Some(Expr::Array(items)) = Expr::positional(args, 0) else {
        return;
    };
    let rules = rule_texts(&Expr::Array(items.clone()));
    let mut fields = BTreeSet::new();
    for i in items {
        let Some(key) = i.key.as_ref().and_then(Expr::as_str) else {
            return;
        };
        let nested = |k: &Expr| {
            k.as_str()
                .and_then(|k| k.strip_prefix(key))
                .is_some_and(|rest| rest.starts_with('.'))
        };
        if !key.contains(['.', '*'])
            && !OF_REQUEST.contains(&key)
            && !uri_params.iter().any(|p| p == key)
            && !items.iter().any(|i| i.key.as_ref().is_some_and(nested))
            && keeps_value(&i.value)
        {
            fields.insert(key.to_owned());
        }
    }
    let rest = &mut f.body[at + 1..];
    if changes_input(rest, Some(&var)) {
        return;
    }
    for s in rest {
        php::rewrite_stmt(s, &mut |e| {
            if let Expr::Closure(c) = e
                && !c.arrow
                && c.uses.iter().any(|u| u == "request")
                && !c.uses.contains(&var)
            {
                c.uses.push(var.clone());
            }
            let Some(name) = field_name(e).filter(|n| fields.contains(*n)) else {
                return;
            };
            if let Ok(read) = field(&Expr::Str(name.to_owned()), None, &var, &rules) {
                *e = read;
            }
        });
    }
}

/// Whether the request's input changes in `stmts`, or something the reads of its fields don't
/// follow takes the request or the variable `var`.
fn changes_input(stmts: &[Stmt], var: Option<&str>) -> bool {
    let of_request = |e: &Expr| *e == Expr::Var("request".to_owned());
    let mut changes = false;
    for s in stmts {
        php::visit_stmt(s, &mut |e| {
            changes |= match e {
                Expr::MethodCall { object, method, .. } => {
                    of_request(object)
                        && matches!(
                            method.as_str(),
                            "merge"
                                | "mergeIfMissing"
                                | "replace"
                                | "offsetSet"
                                | "offsetUnset"
                                | "setJson"
                                | "initialize"
                                | "validate"
                        )
                }
                Expr::Assign { target, .. } => {
                    let mut at = &**target;
                    while let Expr::Index(of, _) | Expr::Prop { object: of, .. } = at {
                        at = of;
                    }
                    of_request(at)
                }
                Expr::Isset(_) | Expr::Empty(_) => {
                    let mut asked = false;
                    php::visit_expr(e, &mut |e| asked |= field_name(e).is_some());
                    asked
                }
                Expr::Closure(c) => c
                    .params
                    .iter()
                    .any(|p| p.name == "request" || Some(p.name.as_str()) == var),
                _ => false,
            };
        });
    }
    changes
}

/// The other reads of `$request->x` and `$request['x']` as `$request->input('x')`: a key without
/// dots that is no public property of the request and no parameter of the route. A field the app
/// takes a file in stays as it is: `all()` has the file, `input()` hasn't.
pub(crate) fn read_input(f: &mut FunctionLike, uri_params: &[String]) {
    if !f.params.iter().any(|p| p.name == "request") {
        return;
    }
    let mut changes = f.body.clone();
    // validate() reads the input and leaves it as it is.
    for s in &mut changes {
        php::rewrite_stmt(s, &mut |e| {
            if let Expr::MethodCall { method, .. } = e
                && method == "validate"
            {
                *e = Expr::Null;
            }
        });
    }
    if changes_input(&changes, None) {
        return;
    }
    let mut files = BTreeSet::new();
    for s in &f.body {
        php::visit_stmt(s, &mut |e| match e {
            Expr::Array(items) => {
                for i in items {
                    if let Some(key) = i.key.as_ref().and_then(Expr::as_str)
                        && names_a_file(&i.value)
                    {
                        files.insert(key.to_owned());
                    }
                }
            }
            Expr::MethodCall { method, args, .. }
                if matches!(method.as_str(), "file" | "hasFile" | "allFiles") =>
            {
                if let Some(key) = Expr::positional(args, 0).and_then(Expr::as_str) {
                    files.insert(key.to_owned());
                }
            }
            _ => {}
        });
    }
    for s in &mut f.body {
        php::rewrite_stmt(s, &mut |e| {
            let Some(name) = field_name(e).filter(|n| {
                !n.contains(['.', '*'])
                    && !OF_REQUEST.contains(n)
                    && !files.contains(*n)
                    && !uri_params.iter().any(|p| p == n)
            }) else {
                return;
            };
            *e = Expr::MethodCall {
                object: Box::new(Expr::Var("request".to_owned())),
                method: "input".to_owned(),
                args: vec![Arg {
                    name: None,
                    value: Expr::Str(name.to_owned()),
                    spread: false,
                }],
                nullsafe: false,
            };
        });
    }
}

/// Whether a field's rules ask for a file, or can't be read.
fn names_a_file(rules: &Expr) -> bool {
    let file = |text: &str| {
        text.split('|').any(|r| {
            matches!(
                r.split(':').next().unwrap_or(r),
                "file" | "image" | "mimes" | "mimetypes" | "extensions" | "dimensions"
            )
        })
    };
    let mut found = false;
    php::visit_expr(rules, &mut |e| match e {
        Expr::Str(s) => found |= file(s),
        Expr::StaticCall { class, .. } => found |= class.ends_with("File"),
        _ => {}
    });
    found
}

/// The public properties of the request, which `$request->x` reads before the input.
pub(crate) const OF_REQUEST: &[&str] = &[
    "attributes",
    "request",
    "query",
    "server",
    "files",
    "cookies",
    "headers",
];

/// The `x` of `$request->x` and `$request['x']`.
fn field_name(e: &Expr) -> Option<&str> {
    match e {
        Expr::Prop {
            object,
            name,
            nullsafe: false,
        } if **object == Expr::Var("request".to_owned()) => Some(name),
        Expr::Index(object, Some(key)) if **object == Expr::Var("request".to_owned()) => {
            key.as_str()
        }
        _ => None,
    }
}

/// Whether a field's rules leave its value in the validated data as it was sent: no `exclude`,
/// no file (which the input's text isn't), no rule an app's code picks at run time.
fn keeps_value(rules: &Expr) -> bool {
    let kept = |text: &str| {
        !text.split('|').any(|r| {
            r.starts_with("exclude")
                || matches!(
                    r.split(':').next().unwrap_or(r),
                    "file" | "image" | "mimes" | "mimetypes" | "extensions" | "dimensions"
                )
        })
    };
    match rules {
        Expr::Str(s) => kept(s),
        Expr::Array(list) => list.iter().all(|r| match &r.value {
            Expr::Str(s) => kept(s),
            other => {
                let mut fixed = true;
                php::visit_expr(other, &mut |e| {
                    if let Expr::StaticCall { method, .. } = e {
                        fixed &= matches!(
                            method.as_str(),
                            "unique"
                                | "exists"
                                | "in"
                                | "notIn"
                                | "enum"
                                | "min"
                                | "default"
                                | "defaults"
                        );
                    }
                });
                fixed && matches!(other, Expr::StaticCall { .. } | Expr::MethodCall { .. })
            }
        }),
        _ => false,
    }
}

/// A rule key and its rules' texts; `None` for one that isn't a literal.
type RuleTexts = Vec<(String, Option<Vec<String>>)>;

fn rule_texts(rules: &Expr) -> RuleTexts {
    let Expr::Array(items) = rules else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|i| {
            let key = i.key.as_ref()?.as_str()?.to_owned();
            let texts = match &i.value {
                Expr::Str(s) => Some(s.split('|').map(str::to_owned).collect()),
                Expr::Array(list) => Some(
                    list.iter()
                        .filter_map(|r| r.value.as_str().map(str::to_owned))
                        .collect(),
                ),
                _ => None,
            };
            Some((key, texts))
        })
        .collect()
}

/// The handler's reads of the validated input as reads of `$var`.
fn use_validated(body: &mut [Stmt], var: &str, rules: &RuleTexts) -> Result<(), String> {
    let mut bad = None;
    for s in body.iter_mut() {
        php::rewrite_stmt(s, &mut |e| {
            match read_of(e, var, rules) {
                Ok(Some(new)) => *e = new,
                Ok(None) => {}
                Err(why) => {
                    bad.get_or_insert(why);
                }
            }
            if let Expr::Closure(c) = e
                && !c.arrow
                && c.body.iter().any(|s| {
                    let mut found = false;
                    php::visit_stmt(s, &mut |e| {
                        found |= matches!(e, Expr::MethodCall { object, method, .. }
                            if matches!(method.as_str(), "validated" | "safe")
                                && **object == Expr::Var("request".to_owned()));
                    });
                    found
                })
                && !c.uses.iter().any(|u| u == var)
            {
                c.uses.push(var.to_owned());
            }
        });
    }
    bad.map_or(Ok(()), Err)
}

/// What a use of the form request's own methods reads, as an expression on `$var`.
fn read_of(e: &Expr, var: &str, rules: &RuleTexts) -> Result<Option<Expr>, String> {
    let whole = || Expr::Var(var.to_owned());
    let of_request = |e: &Expr, m: &str| {
        matches!(e, Expr::MethodCall { object, method, .. }
            if method == m && **object == Expr::Var("request".to_owned()))
    };
    let (object, method, args) = match e {
        Expr::MethodCall {
            object,
            method,
            args,
            ..
        } => (&**object, method.as_str(), args.as_slice()),
        Expr::Prop { object, name, .. } if safe(object) => {
            return field(&Expr::Str(name.clone()), None, var, rules).map(Some);
        }
        Expr::Index(object, Some(key)) if safe(object) => {
            return field(key, None, var, rules).map(Some);
        }
        _ => return Ok(None),
    };
    if *object == Expr::Var("request".to_owned()) {
        return match (method, args.len()) {
            ("validated", 0) => Ok(Some(whole())),
            ("validated", 1 | 2) => field(
                Expr::positional(args, 0).unwrap_or(&Expr::Null),
                Expr::positional(args, 1),
                var,
                rules,
            )
            .map(Some),
            ("safe", 1) => pick(ONLY, args, var).map(Some),
            ("safe", 0) => Ok(None),
            (m, _) if READ.iter().any(|r| r.eq_ignore_ascii_case(m)) => {
                Err(format!("the handler calls `$request->{m}()`"))
            }
            _ => Ok(None),
        };
    }
    if !of_request(object, "safe") || !safe(object) {
        return Ok(None);
    }
    match (method, args.len()) {
        ("all" | "toArray", 0) => Ok(Some(whole())),
        ("only", 1..) => pick(ONLY, args, var).map(Some),
        ("except", 1..) => pick(EXCEPT, args, var).map(Some),
        ("input", 1 | 2) => field(
            Expr::positional(args, 0).unwrap_or(&Expr::Null),
            Expr::positional(args, 1),
            var,
            rules,
        )
        .map(Some),
        _ => Err(format!("the handler calls `$request->safe()->{method}()`")),
    }
}

/// `$request->safe()`.
fn safe(e: &Expr) -> bool {
    matches!(e, Expr::MethodCall { object, method, args, .. }
        if method == "safe" && args.is_empty() && **object == Expr::Var("request".to_owned()))
}

/// The keys of `only()` and `except()`: names, or one array of them.
fn pick(what: &str, args: &[Arg], var: &str) -> Result<Expr, String> {
    let names: Option<Vec<&Expr>> = match Expr::positional(args, 0) {
        Some(Expr::Array(items)) if args.len() == 1 => items
            .iter()
            .map(|i| (i.key.is_none() && !i.spread).then_some(&i.value))
            .collect(),
        Some(_) => Some(args.iter().map(|a| &a.value).collect()),
        None => None,
    };
    let names = names
        .filter(|n| {
            n.iter()
                .all(|k| k.as_str().is_some_and(|k| !k.contains(['.', '*'])))
        })
        .ok_or("the handler takes validated fields by keys that aren't plain names")?;
    let mut call = vec![Expr::Var(var.to_owned())];
    call.extend(names.into_iter().cloned());
    Ok(Expr::Call(
        what.to_owned(),
        call.into_iter()
            .map(|value| Arg {
                name: None,
                value,
                spread: false,
            })
            .collect(),
    ))
}

/// `$request->validated('x')`: null, or the default, when the request hasn't got it. A field that
/// may be null keeps its null beside a default (`data_get()`), which `??` doesn't.
fn field(key: &Expr, default: Option<&Expr>, var: &str, rules: &RuleTexts) -> Result<Expr, String> {
    let Some(name) = key.as_str().filter(|k| !k.contains(['.', '*'])) else {
        return Err("the handler reads a validated field by a key that isn't a plain name".into());
    };
    let Some((_, texts)) = rules.iter().find(|(k, _)| k == name) else {
        return Err(format!(
            "the handler reads the validated field `{name}`, which no rule names"
        ));
    };
    let typed = texts.as_ref().is_some_and(|t| {
        let has = |names: &[&str]| t.iter().any(|r| names.contains(&r.as_str()));
        !has(&["nullable"])
            && has(&[
                "string", "array", "integer", "int", "numeric", "boolean", "bool", "required",
            ])
    });
    let default = match default {
        None | Some(Expr::Null) => Expr::Null,
        Some(d) if typed => d.clone(),
        Some(_) => {
            return Err(format!(
                "the handler gives the validated field `{name}` a default beside its null"
            ));
        }
    };
    Ok(Expr::Binary(
        BinOp::Coalesce,
        Box::new(Expr::Index(
            Box::new(Expr::Var(var.to_owned())),
            Some(Box::new(key.clone())),
        )),
        Box::new(default),
    ))
}
