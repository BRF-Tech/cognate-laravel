//! `cargo cognate bridge adapters --host go`: a Go package host's adapters and schema from a
//! `cognate.bridge-adapters/2` manifest (`docs/bridge-peers.md`, "Generating").
//!
//! For each Go-hosted adapter, the generator writes a Go function per method that reads the
//! call's arguments strictly (`bridge.Arg`), makes exactly the manifest's call and returns its
//! result, the registry `bridge.NewHost` serves (`Adapters()`), and `schema.json`: the host's
//! schema, in the PHP app's schema format with the same canonical digest, written from the
//! manifest because Go has no `#[Expose]` to reflect. A method's result is assigned to a variable
//! of its declared type, so a package whose signature differs from the manifest fails to compile
//! rather than answering something else.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use serde_json::{Map, Value, json};

use crate::Error;
use crate::manifest::{Arg, GoAdapter, GoCall, GoMethod, GoTarget, Returns, Type};

/// The import path of the bridge's Go package, which the generated code uses.
pub const BRIDGE_IMPORT: &str = "github.com/brf-tech/cognate-laravel/go/bridge";

/// One generated file: its name in the output directory and its content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoFile {
    /// `adapters.go` or `schema.json`.
    pub name: String,
    /// The file's content.
    pub content: String,
}

/// The Go host's files for a manifest's Go-hosted adapters, in the Go package `package`.
///
/// # Errors
///
/// Fails when the manifest isn't a valid `/1` or `/2` manifest, has no Go-hosted adapter, or the
/// package name isn't a lowercase Go identifier.
pub fn generate_go_host(manifest: &Value, package: &str) -> Result<Vec<GoFile>, Error> {
    let parsed = crate::manifest::parse(manifest)?;
    if parsed.go.is_empty() {
        return Err(Error(
            "the manifest has no Go-hosted adapters (`\"host\": \"go\"`)".into(),
        ));
    }
    let lowercase = package
        .bytes()
        .next()
        .is_some_and(|first| first.is_ascii_lowercase())
        && package
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit());
    if !lowercase || package.len() > 64 {
        return Err(Error(format!(
            "`{package}` isn't a Go package name: lowercase letters and digits"
        )));
    }

    let schema = schema(&parsed.go);
    let mut text = serde_json::to_string_pretty(&schema)
        .map_err(|error| Error(format!("the schema couldn't be written: {error}")))?;
    text.push('\n');

    Ok(vec![
        GoFile {
            name: "adapters.go".to_owned(),
            content: go_source(&parsed.go, package, parsed.format),
        },
        GoFile {
            name: "schema.json".to_owned(),
            content: text,
        },
    ])
}

/// The schema of Go-hosted adapters: the PHP app's schema format (`docs/bridge.md`, "Schema"),
/// with `host`, and per method what callers must know (`acting_as`, `context`, `db`,
/// `timeout_ms`, the declared `errors`), and its digest.
#[must_use]
pub fn schema(adapters: &[GoAdapter]) -> Value {
    let mut services = Map::new();
    for adapter in adapters {
        let mut methods = Map::new();
        for method in &adapter.methods {
            methods.insert(method.name.clone(), method_schema(method));
        }
        let mut service = Map::new();
        if let Some(description) = &adapter.description {
            service.insert("description".into(), Value::String(description.clone()));
        }
        service.insert(
            "package".into(),
            json!({ "module": adapter.module, "version": adapter.version }),
        );
        service.insert("methods".into(), Value::Object(methods));
        services.insert(adapter.service.clone(), Value::Object(service));
    }
    let mut document = json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "protocol": crate::PROTOCOL,
        "host": "go",
        "services": services,
        "$defs": {},
    });
    let digest = crate::digest(&document);
    document["digest"] = Value::String(digest);
    document
}

fn method_schema(method: &GoMethod) -> Value {
    let mut properties = Map::new();
    let mut required = Vec::new();
    for param in &method.params {
        properties.insert(param.name.clone(), type_schema(&param.ty));
        if param.default.is_none() {
            required.push(Value::String(param.name.clone()));
        }
    }
    let order: Vec<Value> = method
        .params
        .iter()
        .map(|param| Value::String(param.name.clone()))
        .collect();
    let returns = match &method.returns {
        Returns::Void => json!({ "type": "null" }),
        Returns::Value(ty) => type_schema(ty),
        Returns::Download { .. } => {
            json!({ "type": "string", "contentEncoding": "binary", "x-cognate-bridge-download": true })
        }
    };

    let mut schema = Map::new();
    if let Some(description) = &method.description {
        schema.insert("description".into(), Value::String(description.clone()));
    }
    schema.insert("idempotent".into(), Value::Bool(method.idempotent));
    schema.insert(
        "acting_as".into(),
        Value::String(method.acting_as.name().into()),
    );
    schema.insert(
        "context".into(),
        Value::String(method.context.name().into()),
    );
    schema.insert("db".into(), Value::String(method.db.name().into()));
    if let Some(timeout) = method.timeout_ms {
        schema.insert("timeout_ms".into(), Value::from(timeout));
    }
    schema.insert(
        "params".into(),
        json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
            "x-cognate-order": order,
        }),
    );
    schema.insert("returns".into(), returns);
    if !method.errors.is_empty() {
        let errors: Vec<Value> = method
            .errors
            .iter()
            .map(|error| {
                let mut entry = Map::new();
                entry.insert("code".into(), Value::String(error.code.clone()));
                entry.insert("status".into(), Value::from(error.status));
                entry.insert("message".into(), Value::String(error.message.clone()));
                if let Some(field) = &error.field {
                    entry.insert("field".into(), Value::String(field.clone()));
                }
                if let Some(class) = &error.php_class {
                    entry.insert("exception".into(), Value::String(class.clone()));
                }
                Value::Object(entry)
            })
            .collect();
        schema.insert("errors".into(), Value::Array(errors));
    }
    Value::Object(schema)
}

fn type_schema(ty: &Type) -> Value {
    match ty {
        Type::Int => json!({ "type": "integer" }),
        Type::Float => json!({ "type": "number" }),
        Type::String => json!({ "type": "string" }),
        Type::Bool => json!({ "type": "boolean" }),
        Type::Nullable(inner) => json!({ "anyOf": [type_schema(inner), { "type": "null" }] }),
        Type::List(item) => json!({ "type": "array", "items": type_schema(item) }),
        Type::Map(item) => json!({ "type": "object", "additionalProperties": type_schema(item) }),
    }
}

fn go_type(ty: &Type) -> String {
    match ty {
        Type::Int => "int64".to_owned(),
        Type::Float => "float64".to_owned(),
        Type::String => "string".to_owned(),
        Type::Bool => "bool".to_owned(),
        Type::Nullable(inner) => format!("*{}", go_type(inner)),
        Type::List(item) => format!("[]{}", go_type(item)),
        Type::Map(item) => format!("map[string]{}", go_type(item)),
    }
}

/// A Go string literal: `"`, `\` and control characters escaped, the rest as it is (valid UTF-8
/// from the manifest's JSON).
fn go_string(text: &str) -> String {
    let mut out = String::from('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => {
                let _ = write!(out, "\\x{:02x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A JSON scalar as a Go constant of `ty`: numbers and booleans as they are, strings quoted, null
/// as nil, and a nullable type's value through `bridge.Ptr`.
fn go_literal(value: &Value, ty: &Type) -> String {
    match (value, ty) {
        (Value::Null, _) => "nil".to_owned(),
        (value, Type::Nullable(inner)) => {
            format!(
                "bridge.Ptr[{}]({})",
                go_type(inner),
                go_literal(value, inner)
            )
        }
        (Value::String(text), _) => go_string(text),
        (Value::Bool(flag), _) => flag.to_string(),
        (Value::Number(number), Type::Float) if number.is_i64() || number.is_u64() => {
            format!("{number}.0")
        }
        (Value::Number(number), _) => number.to_string(),
        (Value::Array(_) | Value::Object(_), _) => "nil".to_owned(),
    }
}

/// An argument literal without a declared type: a JSON scalar as an untyped Go constant.
fn go_constant(value: &Value) -> String {
    match value {
        Value::Null => "nil".to_owned(),
        Value::String(text) => go_string(text),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        Value::Array(_) | Value::Object(_) => "nil".to_owned(),
    }
}

fn go_source(adapters: &[GoAdapter], package: &str, format: &str) -> String {
    let mut imports: Vec<(&str, &str)> = Vec::new();
    for adapter in adapters {
        for (name, path) in &adapter.imports {
            if !imports.contains(&(name.as_str(), path.as_str())) {
                imports.push((name.as_str(), path.as_str()));
            }
        }
    }
    imports.sort_unstable_by(|a, b| a.1.cmp(b.1).then(a.0.cmp(b.0)));
    let timed = adapters
        .iter()
        .flat_map(|adapter| &adapter.methods)
        .any(|method| method.timeout_ms.is_some());

    let mut out = String::new();
    let _ = write!(
        out,
        "// Code generated by `cargo cognate bridge adapters --host go` from the adapter manifest
// ({format}). DO NOT EDIT.

// Package {package} is the Go package host's adapters: the calls the manifest describes, the
// registry bridge.NewHost serves, and its schema (schema.json).
package {package}

import (
\t\"context\"
\t_ \"embed\"
"
    );
    if timed {
        out.push_str("\t\"time\"\n");
    }
    let _ = write!(out, "\n\t\"{BRIDGE_IMPORT}\"\n");
    if !imports.is_empty() {
        out.push('\n');
        for (name, path) in &imports {
            let _ = writeln!(out, "\t{name} {}", go_string(path));
        }
    }
    out.push_str(
        ")

//go:embed schema.json
var schema []byte

// Adapters returns the adapters and their schema, for bridge.NewHost.
func Adapters() *bridge.Adapters {
\treturn &bridge.Adapters{Schema: schema, Services: services}
}

var services = []bridge.Service{
",
    );
    for adapter in adapters {
        let _ = writeln!(
            out,
            "\t{{Name: {}, Methods: []bridge.Method{{",
            go_string(&adapter.service)
        );
        for method in &adapter.methods {
            let mut fields = vec![format!("Name: {}", go_string(&method.name))];
            if method.idempotent {
                fields.push("Idempotent: true".to_owned());
            }
            fields.push(format!("ActingAs: {}", go_string(method.acting_as.name())));
            fields.push(format!("Context: {}", go_string(method.context.name())));
            fields.push(format!("DB: {}", go_string(method.db.name())));
            if let Some(timeout) = method.timeout_ms {
                fields.push(format!("Timeout: {timeout} * time.Millisecond"));
            }
            if matches!(method.returns, Returns::Download { .. }) {
                fields.push("Download: true".to_owned());
            }
            if !method.errors.is_empty() {
                let errors: Vec<String> = method
                    .errors
                    .iter()
                    .map(|error| {
                        let mut entry = vec![
                            format!("Err: {}.{}", error.package, error.name),
                            format!("Code: {}", go_string(&error.code)),
                            format!("Status: {}", error.status),
                            format!("Message: {}", go_string(&error.message)),
                        ];
                        if let Some(field) = &error.field {
                            entry.push(format!("Field: {}", go_string(field)));
                        }
                        if let Some(class) = &error.php_class {
                            entry.push(format!("Exception: {}", go_string(class)));
                        }
                        format!("{{{}}}", entry.join(", "))
                    })
                    .collect();
                fields.push(format!(
                    "Errors: []bridge.DeclaredError{{{}}}",
                    errors.join(", ")
                ));
            }
            fields.push(format!("Run: {}", run_name(&adapter.service, &method.name)));
            let _ = writeln!(out, "\t\t{{{}}},", fields.join(", "));
        }
        out.push_str("\t}},\n");
    }
    out.push_str("}\n");

    for adapter in adapters {
        for method in &adapter.methods {
            out.push('\n');
            run_function(&mut out, adapter, method);
        }
    }
    out
}

fn run_name(service: &str, method: &str) -> String {
    format!("run_{service}_{method}")
}

fn run_function(out: &mut String, adapter: &GoAdapter, method: &GoMethod) {
    let description = method
        .description
        .as_deref()
        .map(|text| text.lines().next().unwrap_or_default().trim().to_owned())
        .filter(|text| !text.is_empty());
    let _ = write!(
        out,
        "// {} makes the call of {}.{}",
        run_name(&adapter.service, &method.name),
        adapter.service,
        method.name
    );
    match description {
        Some(text) => {
            let _ = writeln!(out, ": {text}");
        }
        None => out.push_str(".\n"),
    }
    if let Some(source) = &method.source {
        let _ = writeln!(out, "// Source: {source}");
    }
    let _ = writeln!(
        out,
        "func {}(ctx context.Context, call *bridge.Call) (any, error) {{",
        run_name(&adapter.service, &method.name)
    );

    for param in &method.params {
        let ty = go_type(&param.ty);
        match &param.default {
            None => {
                let _ = writeln!(
                    out,
                    "\targ_{} := bridge.Arg[{ty}](call, {})",
                    param.name,
                    go_string(&param.name)
                );
            }
            Some(default) => {
                let _ = writeln!(
                    out,
                    "\targ_{} := bridge.ArgOr[{ty}](call, {}, {})",
                    param.name,
                    go_string(&param.name),
                    go_literal(default, &param.ty)
                );
            }
        }
    }
    let mut declared = BTreeSet::new();
    for arg in method_args(&method.call) {
        match arg {
            Arg::UserId if declared.insert("user_id".to_owned()) => {
                out.push_str("\tuser_id := call.UserID()\n");
            }
            Arg::UserAttribute(name) if declared.insert(format!("user_attr_{name}")) => {
                let _ = writeln!(
                    out,
                    "\tuser_attr_{name} := call.UserAttribute({})",
                    go_string(name)
                );
            }
            Arg::TenantId if declared.insert("tenant_id".to_owned()) => {
                out.push_str("\ttenant_id := call.TenantID()\n");
            }
            _ => {}
        }
    }
    out.push_str("\tif err := call.Done(); err != nil {\n\t\treturn nil, err\n\t}\n");

    let call = &method.call;
    let (package, name) = match &call.target {
        GoTarget::Function { package, name } | GoTarget::New { package, name } => (package, name),
    };
    let mut steps = vec![(
        format!("{package}.{name}({})", args(call.ctx, &call.args)),
        call.returns_error,
    )];
    for (index, step) in call.chain.iter().enumerate() {
        steps.push((
            format!("v{index}.{}({})", step.method, args(step.ctx, &step.args)),
            step.returns_error,
        ));
    }
    let void = matches!(method.returns, Returns::Void);
    let last = steps.len() - 1;
    for (index, (expression, returns_error)) in steps.iter().enumerate() {
        if index == last && void {
            if *returns_error {
                let _ = writeln!(
                    out,
                    "\tif err := {expression}; err != nil {{\n\t\treturn nil, err\n\t}}"
                );
            } else {
                let _ = writeln!(out, "\t{expression}");
            }
        } else if *returns_error {
            let _ = writeln!(
                out,
                "\tv{index}, err := {expression}\n\tif err != nil {{\n\t\treturn nil, err\n\t}}"
            );
        } else {
            let _ = writeln!(out, "\tv{index} := {expression}");
        }
    }

    match &method.returns {
        Returns::Void => out.push_str("\n\treturn nil, nil\n"),
        Returns::Value(ty) => {
            let _ = writeln!(
                out,
                "\tvar result {} = v{last}\n\n\treturn result, nil",
                go_type(ty)
            );
        }
        Returns::Download { name, content_type } => {
            let field = |arg: &Option<Arg>| match arg {
                Some(Arg::Value(value)) => go_constant(value),
                Some(Arg::Param(param)) => format!("arg_{param}"),
                _ => "\"\"".to_owned(),
            };
            let _ = writeln!(
                out,
                "\tvar content []byte = v{last}\n\n\treturn bridge.Download{{Name: {}, Type: {}, Bytes: content}}, nil",
                field(name),
                field(content_type)
            );
        }
    }
    out.push_str("}\n");
}

/// Every argument of a call and its chain, in order.
fn method_args(call: &GoCall) -> Vec<&Arg> {
    call.args
        .iter()
        .chain(call.chain.iter().flat_map(|step| step.args.iter()))
        .collect()
}

fn args(ctx: bool, args: &[Arg]) -> String {
    let mut rendered = Vec::new();
    if ctx {
        rendered.push("ctx".to_owned());
    }
    for arg in args {
        rendered.push(match arg {
            Arg::Param(name) => format!("arg_{name}"),
            Arg::Value(value) => go_constant(value),
            Arg::UserId => "user_id".to_owned(),
            Arg::UserAttribute(name) => format!("user_attr_{name}"),
            Arg::TenantId => "tenant_id".to_owned(),
        });
    }
    rendered.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn go_literals() {
        assert_eq!(go_string("a\"b\\c\nd\u{1}é"), "\"a\\\"b\\\\c\\nd\\x01é\"");
        assert_eq!(go_literal(&json!(256), &Type::Int), "256");
        assert_eq!(go_literal(&json!(2), &Type::Float), "2.0");
        assert_eq!(go_literal(&json!(1.5), &Type::Float), "1.5");
        assert_eq!(
            go_literal(&json!(256), &Type::Nullable(Box::new(Type::Int))),
            "bridge.Ptr[int64](256)"
        );
        assert_eq!(
            go_literal(&json!(null), &Type::Nullable(Box::new(Type::Int))),
            "nil"
        );
        assert_eq!(
            go_type(&Type::Nullable(Box::new(Type::List(Box::new(
                Type::String
            ))))),
            "*[]string"
        );
        assert_eq!(go_type(&Type::Map(Box::new(Type::Bool))), "map[string]bool");
    }
}
