//! `adapter_call`: PHP adapter classes from a manifest of third-party package calls.
//!
//! When a handler calls a package that has no Rust counterpart (`$post->addMedia($file)
//! ->toMediaCollection('photos')`, `Cashier::findBillable($id)`, ...), the generator writes the
//! call into `cognate/bridge-adapters.json` (format `cognate.bridge-adapters/1`, see
//! `docs/bridge.md`). [`generate_adapters`] turns the manifest into PHP classes whose methods
//! carry `#[Expose]`: one method per call, which takes plain data, makes exactly the call the
//! manifest describes, and returns plain data. The PHP app lists them in
//! `cognate-bridge.services`; `php artisan cognate:schema` and `cargo cognate bridge generate` then
//! give Rust typed clients for them, like any exposed method.
//!
//! The manifest is a description, not code: names are checked against PHP's identifier rules,
//! literals are JSON scalars, and there is no way to write an expression the grammar doesn't
//! have. A generated adapter exposes the calls in the manifest and nothing else.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde_json::{Map, Value};

use crate::Error;

/// The manifest format this generator reads.
pub const ADAPTERS_FORMAT: &str = "cognate.bridge-adapters/1";

/// Functions an adapter may never call: they run code or commands from data, or reach outside
/// the app. The manifest comes from the app's own code, but the adapter is an entry point.
const DENIED_FUNCTIONS: &[&str] = &[
    "assert",
    "call_user_func",
    "call_user_func_array",
    "create_function",
    "eval",
    "exec",
    "extract",
    "forward_static_call",
    "forward_static_call_array",
    "include",
    "include_once",
    "parse_str",
    "passthru",
    "pcntl_exec",
    "popen",
    "proc_open",
    "require",
    "require_once",
    "shell_exec",
    "system",
    "unserialize",
];

/// PHP's reserved words that can't be a class, function or parameter name.
const RESERVED: &[&str] = &[
    "abstract",
    "and",
    "array",
    "as",
    "break",
    "callable",
    "case",
    "catch",
    "class",
    "clone",
    "const",
    "continue",
    "declare",
    "default",
    "do",
    "echo",
    "else",
    "elseif",
    "empty",
    "enddeclare",
    "endfor",
    "endforeach",
    "endif",
    "endswitch",
    "endwhile",
    "enum",
    "extends",
    "final",
    "finally",
    "fn",
    "for",
    "foreach",
    "function",
    "global",
    "goto",
    "if",
    "implements",
    "instanceof",
    "insteadof",
    "interface",
    "isset",
    "list",
    "match",
    "namespace",
    "new",
    "or",
    "parent",
    "print",
    "private",
    "protected",
    "public",
    "readonly",
    "return",
    "self",
    "static",
    "switch",
    "this",
    "throw",
    "trait",
    "try",
    "unset",
    "use",
    "var",
    "while",
    "xor",
    "yield",
];

/// One generated PHP file: its name in the output directory and its content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhpFile {
    /// The file name, such as `MedialibraryAdapter.php`.
    pub name: String,
    /// The file's content.
    pub content: String,
}

/// The PHP files for a manifest's PHP-hosted adapters: one class per adapter, one per `fields`
/// result, and `services.php`, which returns the adapter classes for `cognate-bridge.services`.
/// A `cognate.bridge-adapters/2` manifest's adapters of other hosts are checked
/// ([`crate::manifest::parse`]) and left to their own generator.
///
/// # Errors
///
/// Fails, naming the place, when the manifest isn't `cognate.bridge-adapters/1` or `/2`, has no
/// PHP-hosted adapters (a `/2` manifest without a `namespace`), or describes something the
/// grammar doesn't allow.
pub fn generate_adapters(manifest: &Value) -> Result<Vec<PhpFile>, Error> {
    let parsed = crate::manifest::parse(manifest)?;
    let Some(namespace) = parsed.namespace.as_deref() else {
        return Err(Error(
            "the manifest has no PHP-hosted adapters (and no `namespace` for them)".into(),
        ));
    };
    let header = header(parsed.format);

    let mut files = BTreeMap::new();
    let mut classes = Vec::new();
    for (index, adapter) in &parsed.php {
        let generated = Adapter::read(adapter, &format!("adapters[{index}]"))?;
        for (name, content) in generated.files(namespace, &header) {
            if files.insert(name.clone(), content).is_some() {
                return Err(Error(format!(
                    "adapters[{index}]: two classes would be written to `{name}`"
                )));
            }
        }
        classes.push(format!("\\{namespace}\\{}", generated.class));
    }

    let mut list = header.clone();
    list.push_str("// The adapter classes, for config/cognate-bridge.php:\n");
    list.push_str("//\n");
    list.push_str("//     'services' => [\n");
    list.push_str("//         ...require app_path('Cognate/Adapters/services.php'),\n");
    list.push_str("//     ],\n\n");
    list.push_str("return [\n");
    for class in &classes {
        let _ = writeln!(list, "    {class}::class,");
    }
    list.push_str("];\n");
    files.insert("services.php".to_owned(), list);

    Ok(files
        .into_iter()
        .map(|(name, content)| PhpFile { name, content })
        .collect())
}

/// The head of every generated PHP file, naming the manifest's format.
fn header(format: &str) -> String {
    format!(
        "<?php

// Generated by `cargo cognate bridge adapters` from the adapter manifest
// ({format}). Don't edit: change the manifest and generate again.
// No strict_types: values are coerced the way the app's own code passed them to the package.

"
    )
}

/// Checks a PHP-hosted adapter of a manifest with the `/1` grammar, writing nothing.
pub(crate) fn check_php_adapter(adapter: &Value, at: &str) -> Result<(), Error> {
    Adapter::read(adapter, at).map(drop)
}

struct Adapter {
    service: String,
    class: String,
    package: Option<String>,
    description: Option<String>,
    methods: Vec<Method>,
    /// Data classes for `fields` results: class name and fields.
    results: Vec<(String, Vec<Field>)>,
    uses_inbox: bool,
}

struct Method {
    name: String,
    description: Option<String>,
    source: Option<String>,
    idempotent: bool,
    /// `#[Expose(actingAs: 'required')]`: the call must name a user.
    requires_user: bool,
    params: Vec<Param>,
    call: String,
    returns: Returns,
}

struct Param {
    name: String,
    kind: ParamKind,
    default: Option<String>,
}

enum ParamKind {
    /// A PHP type: `int`, `?string`, `\App\Models\Post`, with a PHPDoc type for arrays.
    Typed { php: String, doc: Option<String> },
    /// A file name in the bridge's inbox; the call gets its path.
    InboxFile,
    /// A file sent with the call (multipart); the call gets an `UploadedFile`.
    Upload { nullable: bool },
}

enum Returns {
    Void,
    Value {
        php: String,
        doc: Option<String>,
    },
    Fields {
        class: String,
        fields: Vec<Field>,
    },
    /// A file: the call's result (bytes, a Symfony response, a file) becomes a
    /// `Cognate\Bridge\Download`, with an optional name and type (PHP expressions from the
    /// argument grammar).
    Download {
        name: String,
        content_type: String,
    },
}

#[derive(Clone)]
struct Field {
    name: String,
    php: String,
    from: String,
}

impl Adapter {
    fn read(value: &Value, at: &str) -> Result<Self, Error> {
        let adapter = object(value, at)?;
        let service = string(adapter, "service", at)?.to_owned();
        if !is_service(&service) {
            return Err(Error(format!(
                "{at}: the service `{service}` must be lowercase letters, digits and underscores"
            )));
        }
        let class = string(adapter, "class", at)?.to_owned();
        if !is_class_name(&class) {
            return Err(Error(format!(
                "{at}: `{class}` isn't a PHP class name (start with an uppercase letter)"
            )));
        }
        let package = optional_string(adapter, "package", at)?;
        let description = optional_string(adapter, "description", at)?;
        let methods = adapter
            .get("methods")
            .and_then(Value::as_array)
            .ok_or_else(|| Error(format!("{at}: needs a `methods` list")))?;

        let mut read = Self {
            service,
            class,
            package,
            description,
            methods: Vec::new(),
            results: Vec::new(),
            uses_inbox: false,
        };
        let mut names = BTreeSet::new();
        for (index, method) in methods.iter().enumerate() {
            let method_at = format!("{at}.methods[{index}]");
            let method = read.method(method, &method_at)?;
            if !names.insert(method.name.to_ascii_lowercase()) {
                return Err(Error(format!(
                    "{method_at}: the method `{}` is described twice",
                    method.name
                )));
            }
            read.methods.push(method);
        }
        if read.methods.is_empty() {
            return Err(Error(format!("{at}: has no methods")));
        }

        Ok(read)
    }

    fn method(&mut self, value: &Value, at: &str) -> Result<Method, Error> {
        let method = object(value, at)?;
        let name = string(method, "name", at)?.to_owned();
        if !is_method_name(&name) || name.starts_with("__") {
            return Err(Error(format!(
                "{at}: `{name}` isn't a method name the bridge exposes (letters, digits, `_`, starting with a letter)"
            )));
        }
        let description = optional_string(method, "description", at)?;
        let source = optional_string(method, "source", at)?;
        let idempotent = method.get("idempotent").map_or(Ok(false), |value| {
            value
                .as_bool()
                .ok_or_else(|| Error(format!("{at}.idempotent: must be true or false")))
        })?;
        let requires_user = match method.get("acting_as").and_then(Value::as_str) {
            None if method.get("acting_as").is_none() => false,
            Some("optional") => false,
            Some("required") => true,
            _ => {
                return Err(Error(format!(
                    "{at}.acting_as: must be `required` or `optional`"
                )));
            }
        };

        let mut params = Vec::new();
        let mut seen = BTreeSet::new();
        let mut optional_seen = false;
        for (index, param) in method
            .get("params")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .enumerate()
        {
            let param_at = format!("{at}.params[{index}]");
            let param = Param::read(param, &param_at)?;
            if !seen.insert(param.name.clone()) {
                return Err(Error(format!(
                    "{param_at}: the parameter `{}` is listed twice",
                    param.name
                )));
            }
            if param.default.is_some() {
                optional_seen = true;
            } else if optional_seen {
                return Err(Error(format!(
                    "{param_at}: a parameter without a default can't follow one with a default"
                )));
            }
            if matches!(param.kind, ParamKind::InboxFile) {
                self.uses_inbox = true;
            }
            params.push(param);
        }

        let call = object(
            method
                .get("call")
                .ok_or_else(|| Error(format!("{at}: needs a `call`")))?,
            &format!("{at}.call"),
        )?;
        let call = render_call(call, &params, &format!("{at}.call"))?;

        let returns_at = format!("{at}.returns");
        let returns = match method.get("returns") {
            None => Returns::Void,
            Some(returns) => self.returns(returns, &params, &returns_at)?,
        };

        Ok(Method {
            name,
            description,
            source,
            idempotent,
            requires_user,
            params,
            call,
            returns,
        })
    }

    fn returns(&mut self, value: &Value, params: &[Param], at: &str) -> Result<Returns, Error> {
        let returns = object(value, at)?;
        match string(returns, "kind", at)? {
            "void" => Ok(Returns::Void),
            "download" => {
                let argument = |key: &str| -> Result<String, Error> {
                    match returns.get(key) {
                        None | Some(Value::Null) => Ok("null".to_owned()),
                        Some(value) => render_args(
                            Some(&Value::Array(vec![value.clone()])),
                            params,
                            &format!("{at}.{key}"),
                        ),
                    }
                };
                Ok(Returns::Download {
                    name: argument("name")?,
                    content_type: argument("type")?,
                })
            }
            "value" => {
                let (php, doc) = php_type(string(returns, "type", at)?, &format!("{at}.type"))?;
                Ok(Returns::Value { php, doc })
            }
            "fields" => {
                let class = string(returns, "class", at)?.to_owned();
                if !is_class_name(&class) || class == self.class {
                    return Err(Error(format!(
                        "{at}.class: `{class}` isn't a PHP class name, or is the adapter's own"
                    )));
                }
                let mut fields = Vec::new();
                let mut names = BTreeSet::new();
                for (index, field) in returns
                    .get("fields")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice)
                    .unwrap_or_default()
                    .iter()
                    .enumerate()
                {
                    let field_at = format!("{at}.fields[{index}]");
                    let field = object(field, &field_at)?;
                    let name = string(field, "name", &field_at)?.to_owned();
                    if !is_variable(&name) || !names.insert(name.clone()) {
                        return Err(Error(format!(
                            "{field_at}: `{name}` isn't a property name, or is listed twice"
                        )));
                    }
                    let php = scalar_type(string(field, "type", &field_at)?)
                        .ok_or_else(|| {
                            Error(format!(
                                "{field_at}.type: a field is int, float, string or bool, optionally nullable (`?int`)"
                            ))
                        })?;
                    let from =
                        optional_string(field, "from", &field_at)?.unwrap_or_else(|| name.clone());
                    if !from.split('.').all(is_variable) {
                        return Err(Error(format!(
                            "{field_at}.from: `{from}` must be property names joined by `.`"
                        )));
                    }
                    fields.push(Field { name, php, from });
                }
                if fields.is_empty() {
                    return Err(Error(format!("{at}: `fields` needs at least one field")));
                }
                if self.results.iter().any(|(known, _)| *known == class) {
                    return Err(Error(format!(
                        "{at}.class: `{class}` is used by two methods; give each its own"
                    )));
                }
                self.results.push((class.clone(), fields.clone()));
                Ok(Returns::Fields { class, fields })
            }
            other => Err(Error(format!(
                "{at}.kind: `{other}` isn't void, value, fields or download"
            ))),
        }
    }

    fn files(&self, namespace: &str, header: &str) -> Vec<(String, String)> {
        let mut files = vec![(
            format!("{}.php", self.class),
            self.class_file(namespace, header),
        )];
        for (class, fields) in &self.results {
            files.push((
                format!("{class}.php"),
                result_file(namespace, header, class, fields),
            ));
        }
        files
    }

    fn class_file(&self, namespace: &str, header: &str) -> String {
        let mut out = header.to_owned();
        let _ = writeln!(out, "namespace {namespace};\n");
        out.push_str("use Cognate\\Bridge\\Expose;\n");
        if self.uses_inbox {
            out.push_str("use Cognate\\Bridge\\Inbox;\n");
        }
        out.push('\n');
        out.push_str("/**\n");
        match (&self.description, &self.package) {
            (Some(description), _) => doc_lines(&mut out, "", description),
            (None, Some(package)) => {
                let _ = writeln!(
                    out,
                    " * Calls into {package} for the Rust app (adapter_call)."
                );
            }
            (None, None) => out.push_str(" * Package calls for the Rust app (adapter_call).\n"),
        }
        out.push_str(" */\n");
        let _ = writeln!(out, "#[Expose('{}')]", self.service);
        let _ = writeln!(out, "final class {}\n{{", self.class);
        if self.uses_inbox {
            out.push_str(
                "    public function __construct(private readonly Inbox $inbox)\n    {\n    }\n\n",
            );
        }
        for (index, method) in self.methods.iter().enumerate() {
            if index > 0 {
                out.push('\n');
            }
            method.write(&mut out);
        }
        out.push_str("}\n");
        out
    }
}

impl Method {
    fn write(&self, out: &mut String) {
        let mut doc = Vec::new();
        if let Some(description) = &self.description {
            doc.push(description.clone());
        }
        if let Some(source) = &self.source {
            if !doc.is_empty() {
                doc.push(String::new());
            }
            doc.push(format!("Source: {source}"));
        }
        let mut tags = Vec::new();
        for param in &self.params {
            if let ParamKind::Typed { doc: Some(doc), .. } = &param.kind {
                tags.push(format!("@param {doc} ${}", param.name));
            }
        }
        if let Returns::Value { doc: Some(doc), .. } = &self.returns {
            tags.push(format!("@return {doc}"));
        }
        if !tags.is_empty() {
            if !doc.is_empty() {
                doc.push(String::new());
            }
            doc.extend(tags);
        }
        if !doc.is_empty() {
            out.push_str("    /**\n");
            for line in &doc {
                if line.is_empty() {
                    out.push_str("     *\n");
                } else {
                    doc_lines(out, "    ", line);
                }
            }
            out.push_str("     */\n");
        }
        match (self.idempotent, self.requires_user) {
            (true, true) => out.push_str("    #[Expose(idempotent: true, actingAs: 'required')]\n"),
            (true, false) => out.push_str("    #[Expose(idempotent: true)]\n"),
            (false, true) => out.push_str("    #[Expose(actingAs: 'required')]\n"),
            (false, false) => out.push_str("    #[Expose]\n"),
        }

        let params = self
            .params
            .iter()
            .map(Param::signature)
            .collect::<Vec<_>>()
            .join(", ");
        let returns = match &self.returns {
            Returns::Void => "void".to_owned(),
            Returns::Value { php, .. } => php.clone(),
            Returns::Fields { class, .. } => class.clone(),
            Returns::Download { .. } => "\\Cognate\\Bridge\\Download".to_owned(),
        };
        let _ = writeln!(
            out,
            "    public function {}({params}): {returns}\n    {{",
            self.name
        );
        for param in &self.params {
            if matches!(param.kind, ParamKind::InboxFile) {
                let _ = writeln!(
                    out,
                    "        ${name} = $this->inbox->path(${name}, '{name}');",
                    name = param.name
                );
            }
        }
        match &self.returns {
            Returns::Void => {
                let _ = writeln!(out, "        {};", self.call);
            }
            Returns::Value { .. } => {
                let _ = writeln!(out, "        return {};", self.call);
            }
            Returns::Download { name, content_type } => {
                let _ = writeln!(
                    out,
                    "        return \\Cognate\\Bridge\\Download::of({}, {name}, {content_type});",
                    self.call
                );
            }
            Returns::Fields { class, fields } => {
                let _ = writeln!(out, "        $result = {};\n", self.call);
                let _ = writeln!(out, "        return new {class}(");
                for field in fields {
                    let _ = writeln!(
                        out,
                        "            {}: \\data_get($result, '{}'),",
                        field.name, field.from
                    );
                }
                out.push_str("        );\n");
            }
        }
        out.push_str("    }\n");
    }
}

impl Param {
    fn read(value: &Value, at: &str) -> Result<Self, Error> {
        let param = object(value, at)?;
        let name = string(param, "name", at)?.to_owned();
        if !is_variable(&name) || name == "this" || name == "result" {
            return Err(Error(format!("{at}: `{name}` isn't a parameter name")));
        }
        let declared = string(param, "type", at)?;
        let kind = match declared {
            "inbox_file" => ParamKind::InboxFile,
            "upload" => ParamKind::Upload { nullable: false },
            "?upload" => ParamKind::Upload { nullable: true },
            _ => {
                let (php, doc) = php_type(declared, &format!("{at}.type"))?;
                ParamKind::Typed { php, doc }
            }
        };
        let default = match param.get("default") {
            None => None,
            Some(value) => Some(php_literal(value).ok_or_else(|| {
                Error(format!(
                    "{at}.default: a default is a string, a number, a boolean or null"
                ))
            })?),
        };
        if matches!(kind, ParamKind::InboxFile) && default.is_some() {
            return Err(Error(format!("{at}: an inbox file has no default")));
        }
        if matches!(kind, ParamKind::Upload { nullable: false }) && default.is_some() {
            return Err(Error(format!("{at}: an upload has no default")));
        }

        Ok(Self {
            name,
            kind,
            default,
        })
    }

    fn signature(&self) -> String {
        let php = match &self.kind {
            ParamKind::Typed { php, .. } => php.as_str(),
            ParamKind::InboxFile => "string",
            ParamKind::Upload { nullable: false } => "\\Illuminate\\Http\\UploadedFile",
            ParamKind::Upload { nullable: true } => "?\\Illuminate\\Http\\UploadedFile",
        };
        match &self.default {
            Some(default) => format!("{php} ${} = {default}", self.name),
            None => format!("{php} ${}", self.name),
        }
    }
}

/// The call expression: a target and a chain of method calls.
fn render_call(call: &Map<String, Value>, params: &[Param], at: &str) -> Result<String, Error> {
    let on = object(
        call.get("on")
            .ok_or_else(|| Error(format!("{at}: needs `on`")))?,
        &format!("{at}.on"),
    )?;
    let chain = call
        .get("chain")
        .map(|chain| {
            chain
                .as_array()
                .map(Vec::as_slice)
                .ok_or_else(|| Error(format!("{at}.chain: must be a list")))
        })
        .transpose()?
        .unwrap_or_default();

    let (mut expression, statics) = if let Some(param) = on.get("param") {
        let name = param
            .as_str()
            .ok_or_else(|| Error(format!("{at}.on.param: must be a parameter name")))?;
        param_reference(name, params, &format!("{at}.on.param"))?;
        (format!("${name}"), false)
    } else if let Some(function) = on.get("function") {
        let function = function
            .as_str()
            .ok_or_else(|| Error(format!("{at}.on.function: must be a function name")))?;
        let bare = function.trim_start_matches('\\');
        if !is_namespace(bare) {
            return Err(Error(format!(
                "{at}.on.function: `{function}` isn't a function name"
            )));
        }
        let short = bare.rsplit('\\').next().unwrap_or(bare);
        if DENIED_FUNCTIONS.contains(&short.to_ascii_lowercase().as_str()) {
            return Err(Error(format!(
                "{at}.on.function: `{function}` is never called by an adapter"
            )));
        }
        let args = render_args(on.get("args"), params, &format!("{at}.on.args"))?;
        (format!("\\{bare}({args})"), false)
    } else if let Some(class) = on.get("class") {
        (
            format!("\\{}", qualified_class(class, &format!("{at}.on.class"))?),
            true,
        )
    } else if let Some(class) = on.get("container") {
        let class = qualified_class(class, &format!("{at}.on.container"))?;
        (format!("\\app(\\{class}::class)"), false)
    } else {
        return Err(Error(format!(
            "{at}.on: needs `param`, `function`, `class` or `container`"
        )));
    };
    if statics && chain.is_empty() {
        return Err(Error(format!(
            "{at}: a call on a class needs a static method in `chain`"
        )));
    }
    if chain.is_empty() && on.get("function").is_none() {
        return Err(Error(format!("{at}.chain: needs at least one method call")));
    }

    for (index, step) in chain.iter().enumerate() {
        let step_at = format!("{at}.chain[{index}]");
        let step = object(step, &step_at)?;
        let method = string(step, "method", &step_at)?;
        if !is_method_name(method) || method.starts_with("__") {
            return Err(Error(format!(
                "{step_at}.method: `{method}` isn't a method name an adapter may call"
            )));
        }
        let args = render_args(step.get("args"), params, &format!("{step_at}.args"))?;
        let operator = if statics && index == 0 { "::" } else { "->" };
        expression = format!("{expression}{operator}{method}({args})");
    }

    Ok(expression)
}

fn render_args(args: Option<&Value>, params: &[Param], at: &str) -> Result<String, Error> {
    let Some(args) = args else {
        return Ok(String::new());
    };
    let args = args
        .as_array()
        .ok_or_else(|| Error(format!("{at}: must be a list")))?;
    let mut rendered = Vec::new();
    let mut named_seen = false;
    for (index, arg) in args.iter().enumerate() {
        let arg_at = format!("{at}[{index}]");
        let arg = object(arg, &arg_at)?;
        let value = if let Some(name) = arg.get("param") {
            let name = name
                .as_str()
                .ok_or_else(|| Error(format!("{arg_at}.param: must be a parameter name")))?;
            param_reference(name, params, &format!("{arg_at}.param"))?;
            format!("${name}")
        } else if let Some(value) = arg.get("value") {
            php_literal(value).ok_or_else(|| {
                Error(format!(
                    "{arg_at}.value: a literal is a string, a number, a boolean or null"
                ))
            })?
        } else {
            return Err(Error(format!("{arg_at}: needs `param` or `value`")));
        };
        match arg.get("named") {
            Some(named) => {
                let named = named
                    .as_str()
                    .filter(|named| is_variable(named))
                    .ok_or_else(|| Error(format!("{arg_at}.named: must be an argument name")))?;
                named_seen = true;
                rendered.push(format!("{named}: {value}"));
            }
            None if named_seen => {
                return Err(Error(format!(
                    "{arg_at}: a positional argument can't follow a named one"
                )));
            }
            None => rendered.push(value),
        }
    }
    Ok(rendered.join(", "))
}

fn param_reference(name: &str, params: &[Param], at: &str) -> Result<(), Error> {
    if params.iter().any(|param| param.name == name) {
        Ok(())
    } else {
        Err(Error(format!(
            "{at}: `{name}` isn't one of the method's parameters"
        )))
    }
}

fn qualified_class(value: &Value, at: &str) -> Result<String, Error> {
    let class = value
        .as_str()
        .map(|class| class.trim_start_matches('\\'))
        .filter(|class| is_namespace(class))
        .ok_or_else(|| Error(format!("{at}: must be a fully qualified class name")))?;
    Ok(class.to_owned())
}

/// A PHP parameter or return type, and its PHPDoc type when PHP's own type isn't precise
/// (`list<int>` is `array` with `@param list<int>`).
fn php_type(declared: &str, at: &str) -> Result<(String, Option<String>), Error> {
    if let Some(scalar) = scalar_type(declared) {
        return Ok((scalar, None));
    }
    let (nullable, inner) = declared
        .strip_prefix('?')
        .map_or((false, declared), |inner| (true, inner));
    let question = if nullable { "?" } else { "" };
    if let Some(item) = inner
        .strip_prefix("list<")
        .and_then(|rest| rest.strip_suffix('>'))
    {
        let item = scalar_type(item).filter(|item| !item.starts_with('?'));
        return item.map_or_else(
            || {
                Err(Error(format!(
                    "{at}: a list holds int, float, string or bool"
                )))
            },
            |item| Ok((format!("{question}array"), Some(format!("list<{item}>")))),
        );
    }
    if let Some(item) = inner
        .strip_prefix("array<string, ")
        .and_then(|rest| rest.strip_suffix('>'))
    {
        let item = scalar_type(item).filter(|item| !item.starts_with('?'));
        return item.map_or_else(
            || {
                Err(Error(format!(
                    "{at}: a map holds int, float, string or bool"
                )))
            },
            |item| {
                Ok((
                    format!("{question}array"),
                    Some(format!("array<string, {item}>")),
                ))
            },
        );
    }
    let class = inner.trim_start_matches('\\');
    if is_namespace(class) && class.contains('\\') {
        return Ok((format!("{question}\\{class}"), None));
    }

    Err(Error(format!(
        "{at}: `{declared}` isn't a type an adapter can take: int, float, string, bool, list<...>, array<string, ...>, a fully qualified class (a model with a morph alias, a backed enum, a data class), `?` for null, or inbox_file"
    )))
}

fn scalar_type(declared: &str) -> Option<String> {
    let (question, inner) = declared
        .strip_prefix('?')
        .map_or(("", declared), |inner| ("?", inner));
    matches!(inner, "int" | "float" | "string" | "bool").then(|| format!("{question}{inner}"))
}

/// A JSON scalar as a PHP literal.
fn php_literal(value: &Value) -> Option<String> {
    match value {
        Value::Null => Some("null".to_owned()),
        Value::Bool(value) => Some(value.to_string()),
        Value::Number(number) => {
            if number.is_i64() || number.is_u64() {
                Some(number.to_string())
            } else {
                let float = number.as_f64()?;
                float.is_finite().then(|| {
                    let text = format!("{float:?}");
                    if text.contains(['.', 'e', 'E']) {
                        text
                    } else {
                        format!("{text}.0")
                    }
                })
            }
        }
        Value::String(text) => Some(format!(
            "'{}'",
            text.replace('\\', "\\\\").replace('\'', "\\'")
        )),
        Value::Array(_) | Value::Object(_) => None,
    }
}

fn result_file(namespace: &str, header: &str, class: &str, fields: &[Field]) -> String {
    let mut out = header.to_owned();
    let _ = writeln!(out, "namespace {namespace};\n");
    out.push_str("/**\n * A package call's result, as plain data (adapter_call).\n */\n");
    let _ = writeln!(
        out,
        "final class {class}\n{{\n    public function __construct("
    );
    for field in fields {
        let _ = writeln!(
            out,
            "        public readonly {} ${},",
            field.php, field.name
        );
    }
    out.push_str("    ) {\n    }\n}\n");
    out
}

fn doc_lines(out: &mut String, indent: &str, text: &str) {
    for line in text.lines() {
        let line = line.replace("*/", "* /");
        if line.trim().is_empty() {
            let _ = writeln!(out, "{indent} *");
        } else {
            let _ = writeln!(out, "{indent} * {}", line.trim_end());
        }
    }
}

fn object<'a>(value: &'a Value, at: &str) -> Result<&'a Map<String, Value>, Error> {
    value
        .as_object()
        .ok_or_else(|| Error(format!("{at}: must be an object")))
}

fn string<'a>(object: &'a Map<String, Value>, key: &str, at: &str) -> Result<&'a str, Error> {
    object
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| Error(format!("{at}: needs a string `{key}`")))
}

fn optional_string(
    object: &Map<String, Value>,
    key: &str,
    at: &str,
) -> Result<Option<String>, Error> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(Error(format!("{at}.{key}: must be a string"))),
    }
}

fn is_variable(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|char| char.is_ascii_alphanumeric() || char == '_')
        && name.len() <= 64
}

fn is_method_name(name: &str) -> bool {
    is_variable(name) && name.starts_with(|first: char| first.is_ascii_alphabetic())
}

fn is_class_name(name: &str) -> bool {
    is_variable(name)
        && name.starts_with(|first: char| first.is_ascii_uppercase())
        && !RESERVED.contains(&name.to_ascii_lowercase().as_str())
}

fn is_service(name: &str) -> bool {
    let mut bytes = name.bytes();
    name.len() <= 64
        && bytes.next().is_some_and(|first| first.is_ascii_lowercase())
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// `Vendor\Package\Class` (or a function's namespaced name): segments that are identifiers and
/// not reserved words.
pub(crate) fn is_namespace(name: &str) -> bool {
    !name.is_empty()
        && name.split('\\').all(|segment| {
            is_variable(segment) && !RESERVED.contains(&segment.to_ascii_lowercase().as_str())
        })
}
