//! `cargo cognate bridge generate --lang php`: typed PHP stubs for a package host's schema (a Go
//! or Rust app's, `docs/bridge-peers.md`), over `Cognate\Bridge\Peer\PeerClient`.
//!
//! One final class per service, `<Service>Client`, with one method per exposed method: the
//! parameters typed and in the schema's order (an optional one is nullable and left out when
//! null, so the host's default applies), the call's options from the schema (its digest, budget,
//! whether it is idempotent, names a user, runs in the caller's tenant, touches the database),
//! and the result typed, so an answer of another type is a `TypeError`, never a wrong value.

use std::fmt::Write as _;

use serde_json::{Map, Value};

use crate::adapters::{PhpFile, is_namespace};
use crate::{Error, PROTOCOL, digest};

/// The PHP stubs of a package host's schema, in `namespace`.
///
/// # Errors
///
/// Fails when the document isn't a `cognate.bridge/1` schema with a matching digest and a `host`,
/// or uses a type the stubs don't carry yet (data classes, enums, models, files).
pub fn generate_php_clients(schema: &Value, namespace: &str) -> Result<Vec<PhpFile>, Error> {
    let document = schema
        .as_object()
        .ok_or_else(|| Error("the schema must be a JSON object".to_owned()))?;
    if document.get("protocol").and_then(Value::as_str) != Some(PROTOCOL) {
        return Err(Error(format!("this isn't a `{PROTOCOL}` schema")));
    }
    let declared = document
        .get("digest")
        .and_then(Value::as_str)
        .ok_or_else(|| Error("the schema has no `digest`".to_owned()))?;
    let computed = digest(schema);
    if declared != computed {
        return Err(Error(format!(
            "the schema's digest is {declared}, but its content hashes to {computed}: was it edited by hand?"
        )));
    }
    let host = document.get("host").and_then(Value::as_str).ok_or_else(|| {
        Error(
            "the schema has no `host`: --lang php writes clients of a package host (a Go or Rust app); PHP calls its own #[Expose] classes directly"
                .to_owned(),
        )
    })?;
    let plain_host = host.starts_with(|c: char| c.is_ascii_lowercase())
        && host.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' || byte == b'_'
        });
    if !plain_host || host == "php" {
        return Err(Error(format!("`{host}` isn't a package host's name")));
    }
    if !is_namespace(namespace) {
        return Err(Error(format!("`{namespace}` isn't a PHP namespace")));
    }
    if document
        .get("$defs")
        .and_then(Value::as_object)
        .is_some_and(|defs| !defs.is_empty())
    {
        return Err(Error(
            "the schema has $defs (data classes, enums, models), which the PHP stubs don't carry yet"
                .to_owned(),
        ));
    }
    let empty = Map::new();
    let services = document
        .get("services")
        .and_then(Value::as_object)
        .unwrap_or(&empty);

    let mut files = Vec::new();
    let mut names: Vec<&String> = services.keys().collect();
    names.sort();
    for name in names {
        let class = format!("{}Client", pascal(name));
        let content = service_class(namespace, host, name, &class, &services[name], &computed)?;
        files.push(PhpFile {
            name: format!("{class}.php"),
            content,
        });
    }
    Ok(files)
}

fn pascal(name: &str) -> String {
    name.split(['_', '-'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            chars
                .next()
                .map(|first| first.to_ascii_uppercase().to_string() + chars.as_str())
                .unwrap_or_default()
        })
        .collect()
}

fn php_string(text: &str) -> String {
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn is_variable(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && name != "this"
        && name != "options"
        && name != "args"
}

/// A schema node as a PHP type, and its PHPDoc type when PHP's own isn't precise.
struct PhpType {
    php: String,
    doc: Option<String>,
    nullable: bool,
    download: bool,
    void: bool,
}

fn php_type(node: &Value, at: &str) -> Result<PhpType, Error> {
    let plain = |php: &str| PhpType {
        php: php.to_owned(),
        doc: None,
        nullable: false,
        download: false,
        void: false,
    };
    let object = node
        .as_object()
        .ok_or_else(|| Error(format!("{at}: a type must be an object")))?;
    if let Some(Value::Array(any_of)) = object.get("anyOf") {
        if let [inner, null] = any_of.as_slice()
            && null.get("type").and_then(Value::as_str) == Some("null")
        {
            let inner = php_type(inner, &format!("{at}/anyOf/0"))?;
            if inner.nullable || inner.download || inner.void {
                return Err(Error(format!("{at}: only `anyOf: [T, null]` of a value")));
            }
            return Ok(PhpType {
                php: format!("?{}", inner.php),
                doc: inner.doc.map(|doc| format!("{doc}|null")),
                nullable: true,
                download: false,
                void: false,
            });
        }
        return Err(Error(format!("{at}: only `anyOf: [T, null]` is supported")));
    }
    if object.contains_key("$ref") {
        return Err(Error(format!(
            "{at}: data classes, enums and models aren't carried by the PHP stubs yet"
        )));
    }
    if object.get("x-cognate-bridge-download") == Some(&Value::Bool(true)) {
        return Ok(PhpType {
            download: true,
            ..plain("\\Cognate\\Bridge\\Download")
        });
    }
    if object.get("x-cognate-upload") == Some(&Value::Bool(true)) {
        return Err(Error(format!(
            "{at}: files aren't carried to package hosts yet"
        )));
    }
    let scalar = |node: &Value| -> Option<&'static str> {
        match node.get("type").and_then(Value::as_str) {
            Some("integer") => Some("int"),
            Some("number") => Some("float"),
            Some("string") => Some("string"),
            Some("boolean") => Some("bool"),
            _ => None,
        }
    };
    match object.get("type").and_then(Value::as_str) {
        Some("null") => Ok(PhpType {
            void: true,
            ..plain("void")
        }),
        Some("array") => {
            let item = object
                .get("items")
                .and_then(scalar)
                .ok_or_else(|| Error(format!("{at}: a list of scalars only")))?;
            Ok(PhpType {
                doc: Some(format!("list<{item}>")),
                ..plain("array")
            })
        }
        Some("object") if !object.contains_key("properties") => {
            let item = object
                .get("additionalProperties")
                .and_then(scalar)
                .ok_or_else(|| Error(format!("{at}: a map of scalars only")))?;
            Ok(PhpType {
                doc: Some(format!("array<string, {item}>")),
                ..plain("array")
            })
        }
        _ => scalar(node)
            .map(plain)
            .ok_or_else(|| Error(format!("{at}: a type the PHP stubs don't carry"))),
    }
}

fn service_class(
    namespace: &str,
    host: &str,
    service: &str,
    class: &str,
    definition: &Value,
    digest: &str,
) -> Result<String, Error> {
    let at = format!("/services/{service}");
    let empty = Map::new();
    let methods = definition
        .get("methods")
        .and_then(Value::as_object)
        .unwrap_or(&empty);

    let mut out = String::new();
    let _ = write!(
        out,
        "<?php

// Generated by `cargo cognate bridge generate --lang php` from the {host} host's schema. Don't edit:
// generate it again when the host's manifest changes.

declare(strict_types=1);

namespace {namespace};

use Cognate\\Bridge\\Peer\\PeerClient;
use Cognate\\Bridge\\Peer\\PeerOptions;

/**
"
    );
    match definition.get("description").and_then(Value::as_str) {
        Some(description) => doc_lines(&mut out, "", description),
        None => {
            let _ = writeln!(out, " * The `{service}` service of the {host} host.");
        }
    }
    let _ = write!(
        out,
        " */
final class {class}
{{
    /** The digest of the schema this client was generated from; the host refuses another. */
    public const SCHEMA_DIGEST = {};

    private PeerOptions $options;

    public function __construct(private readonly PeerClient $peer)
    {{
        $this->options = new PeerOptions;
    }}

    /**
     * The same client, with these options for its calls (an Idempotency-Key, a user, a tenant).
     * The schema's own options (its digest, budget, idempotency, user, tenant and database
     * rules) always apply.
     */
    public function with(PeerOptions $options): self
    {{
        $copy = clone $this;
        $copy->options = $options;

        return $copy;
    }}
",
        php_string(digest)
    );

    let mut names: Vec<&String> = methods.keys().collect();
    names.sort();
    for name in names {
        method(
            &mut out,
            host,
            service,
            name,
            &methods[name],
            &format!("{at}/methods/{name}"),
        )?;
    }
    out.push_str("}\n");
    Ok(out)
}

fn method(
    out: &mut String,
    host: &str,
    service: &str,
    name: &str,
    schema: &Value,
    at: &str,
) -> Result<(), Error> {
    if !is_variable(name) || name.starts_with("__") || name == "with" {
        return Err(Error(format!(
            "{at}: `{name}` can't be a method of the stub"
        )));
    }
    let object = schema
        .as_object()
        .ok_or_else(|| Error(format!("{at} must be an object")))?;
    let params = object
        .get("params")
        .and_then(Value::as_object)
        .ok_or_else(|| Error(format!("{at}/params must be an object")))?;
    let empty = Map::new();
    let properties = params
        .get("properties")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let order: Vec<&str> = params
        .get("x-cognate-order")
        .and_then(Value::as_array)
        .map(|names| names.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if order.len() != properties.len() || order.iter().any(|name| !properties.contains_key(*name)) {
        return Err(Error(format!(
            "{at}/params/x-cognate-order must name each property once"
        )));
    }
    let required: Vec<&str> = params
        .get("required")
        .and_then(Value::as_array)
        .map(|names| names.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let returns = php_type(
        object
            .get("returns")
            .ok_or_else(|| Error(format!("{at}/returns is missing")))?,
        &format!("{at}/returns"),
    )?;

    let mut signature = Vec::new();
    let mut tags = Vec::new();
    let mut body = String::new();
    let mut required_args = Vec::new();
    let mut optional_args = Vec::new();
    for param in &order {
        if !is_variable(param) {
            return Err(Error(format!(
                "{at}/params/{param}: no PHP variable for this name"
            )));
        }
        let ty = php_type(
            &properties[*param],
            &format!("{at}/params/properties/{param}"),
        )?;
        if ty.download || ty.void {
            return Err(Error(format!("{at}/params/{param}: not a parameter type")));
        }
        let optional = !required.contains(param);
        let php = if optional && !ty.nullable {
            format!("?{}", ty.php)
        } else {
            ty.php.clone()
        };
        if let Some(doc) = &ty.doc {
            let doc = if optional && !ty.nullable {
                format!("{doc}|null")
            } else {
                doc.clone()
            };
            tags.push(format!("@param  {doc}  ${param}"));
        }
        if optional {
            signature.push(format!("{php} ${param} = null"));
            optional_args.push(*param);
        } else {
            signature.push(format!("{php} ${param}"));
            required_args.push(*param);
        }
    }
    let _ = write!(body, "        $args = [");
    let _ = write!(
        body,
        "{}",
        required_args
            .iter()
            .map(|param| format!("{} => ${param}", php_string(param)))
            .collect::<Vec<_>>()
            .join(", ")
    );
    body.push_str("];\n");
    for param in &optional_args {
        let _ = writeln!(
            body,
            "        if (${param} !== null) {{\n            $args[{}] = ${param};\n        }}",
            php_string(param)
        );
    }

    let mut options = String::from("$this->options->withSchema(self::SCHEMA_DIGEST)");
    if object.get("idempotent").and_then(Value::as_bool) == Some(true) {
        options.push_str("->idempotent()");
    }
    if let Some(timeout) = object.get("timeout_ms").and_then(Value::as_u64) {
        let _ = write!(options, "->timeoutMs({timeout})");
    }
    if let Some(mode @ ("optional" | "required")) = object.get("acting_as").and_then(Value::as_str)
    {
        let _ = write!(options, "->actingAs({})", php_string(mode));
    }
    if object.get("context").and_then(Value::as_str) == Some("tenant") {
        options.push_str("->needsTenant()");
    }
    if let Some(db @ ("read" | "write")) = object.get("db").and_then(Value::as_str) {
        let _ = write!(options, "->db({})", php_string(db));
    }

    let mut doc = Vec::new();
    if let Some(description) = object.get("description").and_then(Value::as_str) {
        doc.push(description.to_owned());
    }
    if optional_args.is_empty() {
        doc.push(format!("`{service}.{name}` on the {host} host."));
    } else {
        doc.push(format!(
            "`{service}.{name}` on the {host} host; an optional argument left null takes the host's default."
        ));
    }
    if let Some(returns_doc) = &returns.doc {
        tags.push(format!("@return {returns_doc}"));
    }
    out.push_str("\n    /**\n");
    for (index, paragraph) in doc.iter().enumerate() {
        if index > 0 {
            out.push_str("     *\n");
        }
        doc_lines(out, "    ", paragraph);
    }
    if !tags.is_empty() {
        out.push_str("     *\n");
        for tag in &tags {
            let _ = writeln!(out, "     * {tag}");
        }
    }
    out.push_str("     */\n");
    let _ = writeln!(
        out,
        "    public function {name}({}): {}\n    {{",
        signature.join(", "),
        returns.php
    );
    out.push_str(&body);
    let target = format!(
        "{}, {}, {}, $args, {options}",
        php_string(host),
        php_string(service),
        php_string(name)
    );
    if returns.download {
        let _ = writeln!(out, "\n        return $this->peer->download({target});");
    } else if returns.void {
        let _ = writeln!(out, "\n        $this->peer->call({target});");
    } else {
        let _ = writeln!(out, "\n        return $this->peer->call({target});");
    }
    out.push_str("    }\n");
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn schema(services: Value, host: Option<&str>) -> Value {
        let mut schema = json!({ "protocol": PROTOCOL, "services": services, "$defs": {} });
        if let Some(host) = host {
            schema["host"] = json!(host);
        }
        schema["digest"] = Value::String(digest(&schema));
        schema
    }

    #[test]
    fn php_schemas_and_unsupported_types_are_refused() {
        let error = generate_php_clients(&schema(json!({}), None), "App\\Peers")
            .unwrap_err()
            .to_string();
        assert!(error.contains("has no `host`"), "{error}");
        let error = generate_php_clients(&schema(json!({}), Some("php")), "App\\Peers")
            .unwrap_err()
            .to_string();
        assert!(error.contains("isn't a package host"), "{error}");
        let error = generate_php_clients(&schema(json!({}), Some("go")), "App\\class")
            .unwrap_err()
            .to_string();
        assert!(error.contains("isn't a PHP namespace"), "{error}");
        let refs = json!({ "kit": { "methods": { "a": {
            "params": { "type": "object", "properties": { "x": { "$ref": "#/$defs/X" } }, "required": ["x"], "x-cognate-order": ["x"] },
            "returns": { "type": "null" },
        }}}});
        let error = generate_php_clients(&schema(refs, Some("go")), "App\\Peers")
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("aren't carried by the PHP stubs yet"),
            "{error}"
        );
        let mut edited = schema(json!({}), Some("go"));
        edited["host"] = json!("rust");
        assert!(
            generate_php_clients(&edited, "App\\Peers")
                .unwrap_err()
                .to_string()
                .contains("edited by hand")
        );
    }
}
