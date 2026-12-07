//! Cognate for Laravel: writes typed Rust clients from a PHP app's bridge schema.
//!
//! The PHP side (`php artisan cognate:schema`, or `GET /_cognate-bridge/schema`) describes each
//! `#[Expose]` method in JSON Schema with a few `x-cognate-*` keys. [`generate`] turns that into
//! one Rust module: request and result types, and a client per service whose async methods call
//! [`cognate::PhpBridge`]. `cargo cognate bridge generate` is the command around it.
//!
//! The module only depends on the `cognate` crate. It carries the schema's digest as
//! `SCHEMA_DIGEST`; every call sends it, so the PHP app refuses calls from clients generated from
//! another schema (`409 schema_mismatch`), and `PhpBridgeServiceProvider::expecting` checks it at
//! boot.
//!
//! [`cognate::PhpBridge`]: https://docs.rs/cognate

pub mod adapters;
pub mod go_host;
pub mod manifest;
pub mod php_client;

pub use adapters::{ADAPTERS_FORMAT, PhpFile, generate_adapters};
pub use go_host::{GoFile, generate_go_host};
pub use manifest::{ADAPTERS_FORMAT_V2, Host, Manifest, parse as parse_manifest};
pub use php_client::generate_php_clients;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write as _};

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// The protocol the generated clients speak.
pub const PROTOCOL: &str = "cognate.bridge/1";

/// A schema the generator can't use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

fn error<T>(message: impl Into<String>) -> Result<T, Error> {
    Err(Error(message.into()))
}

/// The schema document from a file or a `/_cognate-bridge/schema` answer: the document itself, or the
/// bridge's `{"ok": true, "result": ...}` around it.
#[must_use]
pub fn unwrap_schema(value: Value) -> Value {
    match value {
        Value::Object(mut object)
            if object.get("ok") == Some(&Value::Bool(true)) && object.contains_key("result") =>
        {
            object.remove("result").unwrap_or(Value::Null)
        }
        other => other,
    }
}

/// The schema's digest, as the PHP side computes it: `sha256:` and the SHA-256 of the canonical
/// JSON of the document without its `digest` key and without any `description`.
#[must_use]
pub fn digest(schema: &Value) -> String {
    let mut document = schema.clone();
    if let Value::Object(object) = &mut document {
        object.remove("digest");
    }
    let canonical = canonical_json(&strip_descriptions(document));

    format!(
        "sha256:{}",
        hex::encode(Sha256::digest(canonical.as_bytes()))
    )
}

fn strip_descriptions(value: Value) -> Value {
    match value {
        Value::Object(object) => Value::Object(
            object
                .into_iter()
                .filter(|(key, _)| key != "description")
                .map(|(key, value)| (key, strip_descriptions(value)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.into_iter().map(strip_descriptions).collect()),
        other => other,
    }
}

/// Canonical JSON: object keys sorted bytewise, no whitespace, `/` and non-ASCII characters
/// unescaped. The same bytes as the PHP side's `Cognate\Bridge\Schema\Canonical::encode`. The keys
/// are sorted here, whatever order `serde_json` keeps (`preserve_order` may be on).
#[must_use]
pub fn canonical_json(value: &Value) -> String {
    let mut out = String::new();
    write_canonical(value, &mut out);
    out
}

fn write_canonical(value: &Value, out: &mut String) {
    match value {
        Value::Object(object) => {
            let sorted: BTreeMap<&str, &Value> = object
                .iter()
                .map(|(key, value)| (key.as_str(), value))
                .collect();
            out.push('{');
            for (index, (key, value)) in sorted.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(key.to_owned()).to_string());
                out.push(':');
                write_canonical(value, out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_canonical(item, out);
            }
            out.push(']');
        }
        scalar => out.push_str(&scalar.to_string()),
    }
}

/// Writes the Rust module for a schema document.
///
/// # Errors
///
/// Fails when the document isn't a `cognate.bridge/1` schema, its digest doesn't match its
/// content, or it uses a type or a name the generator can't map.
pub fn generate(schema: &Value) -> Result<String, Error> {
    let document = schema
        .as_object()
        .ok_or_else(|| Error("the schema must be a JSON object".to_owned()))?;
    match document.get("protocol").and_then(Value::as_str) {
        Some(PROTOCOL) => {}
        Some(other) => {
            return error(format!(
                "the schema is for `{other}`; this generator writes `{PROTOCOL}` clients"
            ));
        }
        None => return error("this isn't a Cognate bridge schema: it has no `protocol`"),
    }
    let declared = document
        .get("digest")
        .and_then(Value::as_str)
        .ok_or_else(|| Error("the schema has no `digest`".to_owned()))?;
    let computed = digest(schema);
    if declared != computed {
        return error(format!(
            "the schema's digest is {declared}, but its content hashes to {computed}: was it edited by hand?"
        ));
    }

    let empty = Map::new();
    let defs = object_at(document, "$defs", "/$defs")?.unwrap_or(&empty);
    let services = object_at(document, "services", "/services")?.unwrap_or(&empty);

    let mut generator = Generator {
        defs,
        out: String::new(),
        names: BTreeSet::new(),
    };
    generator.header(&computed);
    for (name, definition) in sorted(defs) {
        generator.definition(name, definition)?;
    }
    for (name, service) in sorted(services) {
        generator.service(name, service)?;
    }

    Ok(generator.out)
}

fn object_at<'a>(
    object: &'a Map<String, Value>,
    key: &str,
    pointer: &str,
) -> Result<Option<&'a Map<String, Value>>, Error> {
    match object.get(key) {
        None => Ok(None),
        Some(Value::Object(map)) => Ok(Some(map)),
        Some(_) => error(format!("{pointer} must be an object")),
    }
}

fn sorted(map: &Map<String, Value>) -> BTreeMap<&str, &Value> {
    map.iter()
        .map(|(key, value)| (key.as_str(), value))
        .collect()
}

/// Names the generated module uses itself, which a PHP class must not take.
const RESERVED_TYPES: &[&str] = &[
    "BTreeMap",
    "BridgeError",
    "CallOptions",
    "PhpBridge",
    "Value",
    "Map",
    "Option",
    "Some",
    "None",
    "Result",
    "Ok",
    "Err",
    "String",
    "Vec",
    "Box",
    "Self",
    "Into",
    "From",
    "Clone",
    "Copy",
    "Debug",
    "Default",
    "PartialEq",
    "Eq",
    "Hash",
    "Send",
    "Sync",
    "Sized",
    "Iterator",
    "ToString",
    "ToOwned",
    "Drop",
    "Fn",
    "FnMut",
    "FnOnce",
];

const KEYWORDS: &[&str] = &[
    "as", "break", "const", "continue", "else", "enum", "extern", "false", "fn", "for", "if",
    "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "static",
    "struct", "trait", "true", "type", "unsafe", "use", "where", "while", "async", "await", "dyn",
    "abstract", "become", "box", "do", "final", "macro", "override", "priv", "typeof", "unsized",
    "virtual", "yield", "try", "gen",
];

/// A field, parameter or function name: raw for keywords, suffixed for the four that can't be raw.
fn identifier(name: &str) -> String {
    match name {
        "self" | "Self" | "super" | "crate" => format!("{name}_"),
        keyword if KEYWORDS.contains(&keyword) => format!("r#{keyword}"),
        other => other.to_owned(),
    }
}

/// `fileName` -> `file_name`, `HTTPCode` -> `http_code`, `user_id` -> `user_id`.
fn snake_case(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (index, &current) in chars.iter().enumerate() {
        if current.is_uppercase() {
            let previous = index.checked_sub(1).map(|i| chars[i]);
            let next = chars.get(index + 1).copied();
            let boundary = match previous {
                Some(previous) if previous.is_lowercase() || previous.is_ascii_digit() => true,
                Some(previous) if previous.is_uppercase() => next.is_some_and(char::is_lowercase),
                _ => false,
            };
            if boundary && !out.ends_with('_') {
                out.push('_');
            }
            out.extend(current.to_lowercase());
        } else {
            out.push(current);
        }
    }
    out
}

/// `media_library` -> `MediaLibrary`, `HIGH_PRIORITY` -> `HighPriority`, `inProgress` -> `InProgress`.
fn pascal_case(name: &str) -> String {
    name.split(['_', '-', ' '])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let lowered;
            let part = if part.chars().all(|c| !c.is_lowercase()) {
                lowered = part.to_lowercase();
                lowered.as_str()
            } else {
                part
            };
            let mut chars = part.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect::<String>())
                .unwrap_or_default()
        })
        .collect()
}

fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn rust_string(value: &str) -> String {
    format!("{value:?}")
}

fn doc(out: &mut String, indent: &str, text: &str) {
    for line in text.lines() {
        if line.trim().is_empty() {
            let _ = writeln!(out, "{indent}///");
        } else {
            let _ = writeln!(out, "{indent}/// {}", line.trim_end());
        }
    }
}

/// A Rust type for a schema node, and what a method parameter of that type looks like.
struct RustType {
    name: String,
    nullable: bool,
    string: bool,
    datetime: bool,
    /// A file sent with the call (`x-cognate-upload`): a parameter of its own.
    upload: bool,
    /// A binary result (`x-cognate-bridge-download`): a method's whole result.
    download: bool,
}

struct Generator<'a> {
    defs: &'a Map<String, Value>,
    out: String,
    names: BTreeSet<String>,
}

impl Generator<'_> {
    fn header(&mut self, digest: &str) {
        let _ = write!(
            self.out,
            "\
// @generated by `cargo cognate bridge generate` from the PHP app's bridge schema.
// Do not edit: generate it again when an #[Expose] signature changes on the PHP side.

#![allow(clippy::all, clippy::pedantic, dead_code, missing_docs, unused_imports)]

use ::cognate::__private::{{serde, serde_json}};
use ::cognate::{{BridgeError, CallOptions, PhpBridge}};
use ::std::collections::BTreeMap;

/// The digest of the schema these clients were generated from. Every call sends it, so the PHP
/// app refuses calls from clients of another schema, and
/// `PhpBridgeServiceProvider::expecting(SCHEMA_DIGEST)` checks it when the app boots.
pub const SCHEMA_DIGEST: &str = {};
",
            rust_string(digest)
        );
    }

    fn claim(&mut self, name: &str, pointer: &str) -> Result<(), Error> {
        if !is_identifier(name) {
            return error(format!("{pointer}: `{name}` isn't a valid Rust type name"));
        }
        if RESERVED_TYPES.contains(&name) {
            return error(format!(
                "{pointer}: the generated module needs the name `{name}` itself; rename the PHP class"
            ));
        }
        if !self.names.insert(name.to_owned()) {
            return error(format!("{pointer}: two generated types are named `{name}`"));
        }
        Ok(())
    }

    /// The Rust type of a schema node.
    fn rust_type(&self, node: &Value, pointer: &str) -> Result<RustType, Error> {
        let plain = |name: &str| RustType {
            name: name.to_owned(),
            nullable: false,
            string: false,
            datetime: false,
            upload: false,
            download: false,
        };
        let object = node
            .as_object()
            .ok_or_else(|| Error(format!("{pointer}: a type must be an object")))?;

        if let Some(Value::Array(any_of)) = object.get("anyOf") {
            let [inner, null] = any_of.as_slice() else {
                return error(format!("{pointer}: only `anyOf: [T, null]` is supported"));
            };
            if null.get("type").and_then(Value::as_str) != Some("null") {
                return error(format!("{pointer}: only `anyOf: [T, null]` is supported"));
            }
            let inner = self.rust_type(inner, &format!("{pointer}/anyOf/0"))?;
            if inner.download {
                return error(format!("{pointer}: a download result can't be null"));
            }
            return Ok(RustType {
                name: format!("Option<{}>", inner.name),
                nullable: true,
                string: false,
                datetime: inner.datetime,
                upload: inner.upload,
                download: false,
            });
        }
        if let Some(reference) = object.get("$ref").and_then(Value::as_str) {
            let name = reference.strip_prefix("#/$defs/").ok_or_else(|| {
                Error(format!(
                    "{pointer}: only local `#/$defs/...` references are supported"
                ))
            })?;
            if !self.defs.contains_key(name) {
                return error(format!("{pointer}: `{reference}` isn't defined"));
            }
            return Ok(plain(name));
        }

        if object.get("x-cognate-upload") == Some(&Value::Bool(true)) {
            return Ok(RustType {
                upload: true,
                ..plain("::cognate::Upload")
            });
        }
        if object.get("x-cognate-bridge-download") == Some(&Value::Bool(true)) {
            return Ok(RustType {
                download: true,
                ..plain("::cognate::Download")
            });
        }

        match object.get("type").and_then(Value::as_str) {
            Some("integer") => Ok(plain("i64")),
            Some("number") => Ok(plain("f64")),
            Some("boolean") => Ok(plain("bool")),
            Some("null") => Ok(plain("()")),
            Some("string") => Ok(RustType {
                string: true,
                datetime: object.get("format").and_then(Value::as_str) == Some("date-time"),
                ..plain("String")
            }),
            Some("array") => {
                let items = object
                    .get("items")
                    .ok_or_else(|| Error(format!("{pointer}: an array needs `items`")))?;
                let item = self.rust_type(items, &format!("{pointer}/items"))?;
                Ok(plain(&format!("Vec<{}>", item.name)))
            }
            Some("object") => match object.get("additionalProperties") {
                Some(values @ Value::Object(_)) if !object.contains_key("properties") => {
                    let value =
                        self.rust_type(values, &format!("{pointer}/additionalProperties"))?;
                    Ok(plain(&format!("BTreeMap<String, {}>", value.name)))
                }
                _ => error(format!(
                    "{pointer}: an inline object type isn't supported; the PHP side names data classes under $defs"
                )),
            },
            Some(other) => error(format!("{pointer}: the type `{other}` isn't supported")),
            None => error(format!(
                "{pointer}: the type has no `type`, `$ref` or `anyOf`"
            )),
        }
    }

    fn definition(&mut self, name: &str, definition: &Value) -> Result<(), Error> {
        let pointer = format!("/$defs/{name}");
        self.claim(name, &pointer)?;
        let object = definition
            .as_object()
            .ok_or_else(|| Error(format!("{pointer} must be an object")))?;

        if object.contains_key("x-cognate-model") {
            self.model(name, object, &pointer)
        } else if object.contains_key("enum") {
            self.enumeration(name, object, &pointer)
        } else {
            self.data(name, object, &pointer)
        }
    }

    fn model(
        &mut self,
        name: &str,
        object: &Map<String, Value>,
        pointer: &str,
    ) -> Result<(), Error> {
        let alias = object
            .get("x-cognate-model")
            .and_then(Value::as_str)
            .ok_or_else(|| Error(format!("{pointer}/x-cognate-model must be a string")))?;
        let key = match object.pointer_type("properties", "id") {
            Some("integer") => "i64",
            Some("string") => "String",
            _ => {
                return error(format!(
                    "{pointer}/properties/id must be an integer or a string"
                ));
            }
        };
        let derives = if key == "i64" {
            "Debug, Clone, Copy, PartialEq, Eq, Hash"
        } else {
            "Debug, Clone, PartialEq, Eq, Hash"
        };
        let (param, conversion) = if key == "i64" {
            ("i64", "id")
        } else {
            ("impl Into<String>", "id.into()")
        };
        let alias_literal = rust_string(alias);

        let _ = write!(
            self.out,
            "
/// A `{alias}` model, by key. It crosses the bridge as `{{\"type\": {alias_literal}, \"id\": ...}}`, and
/// the PHP side loads the model.
#[derive({derives})]
pub struct {name} {{
    pub id: {key},
}}

impl {name} {{
    /// The model's morph alias on the PHP side.
    pub const TYPE: &'static str = {alias_literal};

    pub fn new(id: {param}) -> Self {{
        Self {{ id: {conversion} }}
    }}
}}

impl serde::Serialize for {name} {{
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {{
        ::cognate::__private::serialize_model_ref(Self::TYPE, &self.id, serializer)
    }}
}}

impl<'de> serde::Deserialize<'de> for {name} {{
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {{
        ::cognate::__private::deserialize_model_ref(Self::TYPE, deserializer).map(|id| Self {{ id }})
    }}
}}
"
        );
        Ok(())
    }

    fn enumeration(
        &mut self,
        name: &str,
        object: &Map<String, Value>,
        pointer: &str,
    ) -> Result<(), Error> {
        let values = object
            .get("enum")
            .and_then(Value::as_array)
            .ok_or_else(|| Error(format!("{pointer}/enum must be an array")))?;
        if values.is_empty() {
            return error(format!("{pointer}: an enum needs at least one case"));
        }
        let case_names: Vec<Option<&str>> = match object
            .get("x-cognate-cases")
            .and_then(Value::as_array)
        {
            Some(names) if names.len() == values.len() => names.iter().map(Value::as_str).collect(),
            _ => vec![None; values.len()],
        };
        let integer = object.get("type").and_then(Value::as_str) == Some("integer");

        let mut variants = Vec::new();
        let mut seen = BTreeSet::new();
        for (index, (value, case)) in values.iter().zip(case_names).enumerate() {
            let fallback = match value {
                Value::String(text) => pascal_case(text),
                Value::Number(number) => format!("V{}", number.to_string().replace('-', "Minus")),
                _ => {
                    return error(format!(
                        "{pointer}/enum/{index} must be a string or an integer"
                    ));
                }
            };
            let mut variant = case.map(pascal_case).unwrap_or(fallback);
            if !is_identifier(&variant) || variant.starts_with('_') {
                variant = format!("V{variant}");
            }
            if !is_identifier(&variant) {
                return error(format!(
                    "{pointer}/enum/{index}: no Rust name for this case"
                ));
            }
            if !seen.insert(variant.clone()) {
                return error(format!(
                    "{pointer}: two cases are both named `{variant}` in Rust"
                ));
            }
            if integer && !value.is_i64() {
                return error(format!("{pointer}/enum/{index} must be an integer"));
            }
            if !integer && !value.is_string() {
                return error(format!("{pointer}/enum/{index} must be a string"));
            }
            variants.push((variant, value.clone()));
        }

        if integer {
            let _ = write!(
                self.out,
                "\n#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]\npub enum {name} {{\n"
            );
            for (variant, value) in &variants {
                let _ = writeln!(self.out, "    /// `{value}`\n    {variant},");
            }
            let _ = write!(
                self.out,
                "}}\n\nimpl {name} {{\n    /// The case's value on the PHP side.\n    pub const fn value(self) -> i64 {{\n        match self {{\n"
            );
            for (variant, value) in &variants {
                let _ = writeln!(self.out, "            Self::{variant} => {value},");
            }
            let _ = write!(
                self.out,
                "        }}\n    }}\n\n    /// The case with this value.\n    pub const fn from_value(value: i64) -> Option<Self> {{\n        match value {{\n"
            );
            for (variant, value) in &variants {
                let _ = writeln!(self.out, "            {value} => Some(Self::{variant}),");
            }
            let _ = write!(
                self.out,
                "            _ => None,
        }}
    }}
}}

impl serde::Serialize for {name} {{
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {{
        serializer.serialize_i64(self.value())
    }}
}}

impl<'de> serde::Deserialize<'de> for {name} {{
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {{
        let value = <i64 as serde::Deserialize>::deserialize(deserializer)?;
        Self::from_value(value)
            .ok_or_else(|| <D::Error as serde::de::Error>::custom(format!(\"{{value}} is not a valid {name}\")))
    }}
}}
"
            );
        } else {
            let _ = write!(
                self.out,
                "\n#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]\n#[serde(crate = \"::cognate::__private::serde\")]\npub enum {name} {{\n"
            );
            for (variant, value) in &variants {
                let _ = writeln!(
                    self.out,
                    "    #[serde(rename = {})]\n    {variant},",
                    rust_string(value.as_str().unwrap_or_default())
                );
            }
            let _ = writeln!(self.out, "}}");
        }
        Ok(())
    }

    fn data(
        &mut self,
        name: &str,
        object: &Map<String, Value>,
        pointer: &str,
    ) -> Result<(), Error> {
        if object.get("type").and_then(Value::as_str) != Some("object") {
            return error(format!(
                "{pointer}: a definition must be a model, an enum or an object"
            ));
        }
        let empty = Map::new();
        let properties =
            object_at(object, "properties", &format!("{pointer}/properties"))?.unwrap_or(&empty);
        let order = order(object, properties, pointer)?;
        let required = required(object);

        let mut fields = String::new();
        let mut field_names = BTreeSet::new();
        for property in &order {
            let property_pointer = format!("{pointer}/properties/{property}");
            let node = &properties[property.as_str()];
            let rust = self.rust_type(node, &property_pointer)?;
            let field = identifier(&snake_case(property));
            if !field_names.insert(field.clone()) {
                return error(format!(
                    "{property_pointer}: two properties are both `{field}` in Rust"
                ));
            }
            if let Some(description) = node.get("description").and_then(Value::as_str) {
                doc(&mut fields, "    ", description);
            }
            if rust.datetime {
                let _ = writeln!(fields, "    /// An RFC 3339 date-time.");
            }
            let raw_field = field.trim_start_matches("r#");
            if raw_field != property {
                let _ = writeln!(fields, "    #[serde(rename = {})]", rust_string(property));
            }
            let field_type = if required.contains(property.as_str()) {
                rust.name
            } else {
                let _ = writeln!(
                    fields,
                    "    #[serde(default, skip_serializing_if = \"Option::is_none\")]"
                );
                if rust.nullable {
                    rust.name
                } else {
                    format!("Option<{}>", rust.name)
                }
            };
            let _ = writeln!(fields, "    pub {field}: {field_type},");
        }

        let _ = write!(
            self.out,
            "\n#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]\n#[serde(crate = \"::cognate::__private::serde\")]\npub struct {name} {{\n{fields}}}\n"
        );
        Ok(())
    }

    fn service(&mut self, service: &str, definition: &Value) -> Result<(), Error> {
        let pointer = format!("/services/{service}");
        if !service
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase())
            || !is_identifier(service)
        {
            return error(format!("{pointer}: `{service}` isn't a valid service name"));
        }
        let client = format!("{}Client", pascal_case(service));
        self.claim(&client, &pointer)?;
        let function = identifier(service);
        let empty = Map::new();
        let methods = definition
            .as_object()
            .and_then(|object| object.get("methods"))
            .and_then(Value::as_object)
            .unwrap_or(&empty);

        let _ = write!(
            self.out,
            "
/// The `{service}` service.
pub fn {function}(bridge: &dyn PhpBridge) -> {client}<'_> {{
    {client}::new(bridge)
}}

/// The `{service}` service's exposed methods.
#[derive(Clone)]
pub struct {client}<'a> {{
    bridge: &'a dyn PhpBridge,
    options: CallOptions,
}}

impl<'a> {client}<'a> {{
    pub fn new(bridge: &'a dyn PhpBridge) -> Self {{
        Self {{ bridge, options: CallOptions::new() }}
    }}

    /// The same client, with these options for its calls, such as an `Idempotency-Key` or a
    /// timeout. The schema digest and the idempotent flag are always the generated ones.
    pub fn with_options(mut self, options: CallOptions) -> Self {{
        self.options = options;
        self
    }}

    /// The same client, running its calls as this PHP user (`PhpUser`): PHP sets it on the guard
    /// for each call, so `auth()->user()`, gates and policies see it.
    pub fn acting_as(mut self, user: &::cognate::PhpUserData) -> Self {{
        self.options = self.options.acting_as(user);
        self
    }}
"
        );

        let mut method_names = BTreeSet::new();
        for (method, schema) in sorted(methods) {
            let rust_name = identifier(&snake_case(method));
            if matches!(rust_name.as_str(), "new" | "with_options" | "acting_as") {
                return error(format!(
                    "{pointer}/methods/{method}: `{rust_name}` is taken by the generated client; rename the PHP method or expose it under another name"
                ));
            }
            if !method_names.insert(rust_name.clone()) {
                return error(format!(
                    "{pointer}/methods/{method}: two methods are both `{rust_name}` in Rust"
                ));
            }
            self.method(
                service,
                method,
                &rust_name,
                schema,
                &format!("{pointer}/methods/{method}"),
            )?;
        }
        let _ = writeln!(self.out, "}}");
        Ok(())
    }

    fn method(
        &mut self,
        service: &str,
        method: &str,
        rust_name: &str,
        schema: &Value,
        pointer: &str,
    ) -> Result<(), Error> {
        let object = schema
            .as_object()
            .ok_or_else(|| Error(format!("{pointer} must be an object")))?;
        let idempotent = object
            .get("idempotent")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let params = object
            .get("params")
            .and_then(Value::as_object)
            .ok_or_else(|| Error(format!("{pointer}/params must be an object")))?;
        let empty = Map::new();
        let properties = object_at(
            params,
            "properties",
            &format!("{pointer}/params/properties"),
        )?
        .unwrap_or(&empty);
        let order = order(params, properties, &format!("{pointer}/params"))?;
        let required = required(params);
        let returns = object
            .get("returns")
            .ok_or_else(|| Error(format!("{pointer}/returns is missing")))?;
        let returns = self.rust_type(returns, &format!("{pointer}/returns"))?;
        if returns.upload {
            return error(format!(
                "{pointer}/returns: an upload is a parameter, not a result"
            ));
        }
        let requires_user = object.get("acting_as").and_then(Value::as_str) == Some("required");
        // A package host's schema (docs/bridge-peers.md) says more about a method: its budget,
        // whether it touches the host's database, whether it runs in the caller's tenant. A PHP
        // app's schema has none of these keys, so its clients are written as before.
        let mut extra_options = String::new();
        let mut extra_docs = Vec::new();
        if let Some(timeout) = object.get("timeout_ms").and_then(Value::as_u64) {
            let _ = write!(
                extra_options,
                ".timeout_or(::std::time::Duration::from_millis({timeout}))"
            );
            extra_docs.push(format!(
                "Its budget is {timeout} ms, unless the options give a timeout."
            ));
        }
        if matches!(
            object.get("db").and_then(Value::as_str),
            Some("read" | "write")
        ) {
            extra_options.push_str(".touches_database(true)");
            extra_docs.push(
                "Touches the host's database: refused inside an open transaction.".to_owned(),
            );
        }
        if object.get("context").and_then(Value::as_str) == Some("tenant") {
            extra_options.push_str(".needs_tenant(true)");
            extra_docs.push(
                "Runs in the caller's tenant: refused outside one (`cognate::with_context`)."
                    .to_owned(),
            );
        }

        let mut signature = String::new();
        let mut body = String::new();
        let mut arg_names = BTreeSet::new();
        let mut uploads = false;
        for param in &order {
            let param_pointer = format!("{pointer}/params/properties/{param}");
            let rust = self.rust_type(&properties[param.as_str()], &param_pointer)?;
            if rust.download {
                return error(format!(
                    "{param_pointer}: a download is a result, not a parameter"
                ));
            }
            if rust.upload {
                uploads = true;
                let variable = identifier(&snake_case(param));
                if !arg_names.insert(variable.clone())
                    || matches!(variable.as_str(), "args" | "options" | "result")
                {
                    return error(format!(
                        "{param_pointer}: the parameter name `{variable}` clashes in Rust"
                    ));
                }
                let key = rust_string(param);
                let _ = write!(signature, ", {variable}: {}", rust.name);
                if rust.nullable || !required.contains(param.as_str()) {
                    let _ = writeln!(
                        body,
                        "        if let Some({variable}) = {variable} {{\n            args.insert({key}.into(), options.attach({variable}));\n        }}"
                    );
                } else {
                    let _ = writeln!(
                        body,
                        "        args.insert({key}.into(), options.attach({variable}));"
                    );
                }
                continue;
            }
            let variable = identifier(&snake_case(param));
            if !arg_names.insert(variable.clone())
                || matches!(variable.as_str(), "args" | "options" | "result")
            {
                return error(format!(
                    "{param_pointer}: the parameter name `{variable}` clashes in Rust"
                ));
            }
            let key = rust_string(param);
            if required.contains(param.as_str()) {
                if rust.string && !rust.nullable {
                    let _ = write!(signature, ", {variable}: impl Into<String>");
                    let _ = writeln!(body, "        let {variable}: String = {variable}.into();");
                } else {
                    let _ = write!(signature, ", {variable}: {}", rust.name);
                }
                let _ = writeln!(
                    body,
                    "        args.insert({key}.into(), ::cognate::__private::encode(&{variable})?);"
                );
            } else {
                let param_type = if rust.nullable {
                    rust.name
                } else {
                    format!("Option<{}>", rust.name)
                };
                let _ = write!(signature, ", {variable}: {param_type}");
                let _ = writeln!(
                    body,
                    "        if let Some({variable}) = {variable} {{\n            args.insert({key}.into(), ::cognate::__private::encode(&{variable})?);\n        }}"
                );
            }
        }

        self.out.push('\n');
        if let Some(description) = object.get("description").and_then(Value::as_str) {
            doc(&mut self.out, "    ", description);
            let _ = writeln!(self.out, "    ///");
        }
        let retry = if idempotent {
            "Idempotent: retried after a transient error."
        } else {
            "Not idempotent: never retried, unless the options carry an `Idempotency-Key`."
        };
        let _ = writeln!(self.out, "    /// `{service}.{method}`. {retry}");
        if order.iter().any(|param| !required.contains(param.as_str())) {
            let _ = writeln!(
                self.out,
                "    /// A `None` argument leaves the parameter out, so the PHP default applies."
            );
        }
        if requires_user {
            let _ = writeln!(
                self.out,
                "    /// Needs a user: call `.acting_as(&user)` first (PHP answers 401 `unauthenticated` without one)."
            );
        }
        if returns.download {
            let _ = writeln!(
                self.out,
                "    /// Returns a file: its bytes stream, checked against PHP's signature."
            );
        }
        for line in &extra_docs {
            let _ = writeln!(self.out, "    /// {line}");
        }
        let args = if order.is_empty() {
            "let args"
        } else {
            "let mut args"
        };
        let guard = if requires_user {
            format!(
                "        if self.options.acting_as.is_none() {{\n            return Err(BridgeError::Config({}.to_owned()));\n        }}\n",
                rust_string(&format!(
                    "`{service}.{method}` needs a user: call `.acting_as(&user)` first"
                ))
            )
        } else {
            String::new()
        };
        let call = if returns.download {
            format!(
                "        self.bridge\n            .download_with({}, {}, serde_json::Value::Object(args), options)\n            .await\n",
                rust_string(service),
                rust_string(method),
            )
        } else {
            format!(
                "        let result = self\n            .bridge\n            .call_with({}, {}, serde_json::Value::Object(args), options)\n            .await?;\n        ::cognate::__private::decode(result)\n",
                rust_string(service),
                rust_string(method),
            )
        };
        if uploads {
            let _ = write!(
                self.out,
                "    pub async fn {rust_name}(&self{signature}) -> Result<{}, BridgeError> {{
{guard}        let mut options = self.options.clone().schema(SCHEMA_DIGEST).idempotent({idempotent}){extra_options};
        {args} = serde_json::Map::new();
{body}{call}    }}
",
                returns.name,
            );
        } else {
            let _ = write!(
                self.out,
                "    pub async fn {rust_name}(&self{signature}) -> Result<{}, BridgeError> {{
{guard}        {args} = serde_json::Map::new();
{body}        let options = self.options.clone().schema(SCHEMA_DIGEST).idempotent({idempotent}){extra_options};
{call}    }}
",
                returns.name,
            );
        }
        Ok(())
    }
}

/// The property order: `x-cognate-order`, which must name every property once.
fn order(
    object: &Map<String, Value>,
    properties: &Map<String, Value>,
    pointer: &str,
) -> Result<Vec<String>, Error> {
    let order: Vec<String> = match object.get("x-cognate-order").and_then(Value::as_array) {
        Some(names) => names
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        None => sorted(properties)
            .keys()
            .map(|key| (*key).to_owned())
            .collect(),
    };
    let named: BTreeSet<&str> = order.iter().map(String::as_str).collect();
    let present: BTreeSet<&str> = properties.keys().map(String::as_str).collect();
    if named != present || named.len() != order.len() {
        return error(format!(
            "{pointer}/x-cognate-order must name each property once"
        ));
    }
    for name in &order {
        if !is_identifier(name) {
            return error(format!("{pointer}/properties: `{name}` has no Rust name"));
        }
    }
    Ok(order)
}

fn required(object: &Map<String, Value>) -> BTreeSet<&str> {
    object
        .get("required")
        .and_then(Value::as_array)
        .map(|names| names.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

trait PointerType {
    fn pointer_type(&self, first: &str, second: &str) -> Option<&str>;
}

impl PointerType for Map<String, Value> {
    fn pointer_type(&self, first: &str, second: &str) -> Option<&str> {
        self.get(first)?.get(second)?.get("type")?.as_str()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn names() {
        assert_eq!(snake_case("fileName"), "file_name");
        assert_eq!(snake_case("HTTPCode"), "http_code");
        assert_eq!(snake_case("generatedConversions"), "generated_conversions");
        assert_eq!(snake_case("user_id"), "user_id");
        assert_eq!(snake_case("page2Title"), "page2_title");
        assert_eq!(pascal_case("media_library"), "MediaLibrary");
        assert_eq!(pascal_case("HIGH_PRIORITY"), "HighPriority");
        assert_eq!(pascal_case("inProgress"), "InProgress");
        assert_eq!(pascal_case("Low"), "Low");
        assert_eq!(identifier("type"), "r#type");
        assert_eq!(identifier("self"), "self_");
        assert_eq!(identifier("post"), "post");
    }

    #[test]
    fn canonical_json_sorts_keys_and_keeps_unicode_and_slashes() {
        let value = json!({ "b": [1, { "z": null, "a": "ü/\n" }], "a": {}, "": 1.0 });

        assert_eq!(
            canonical_json(&value),
            r#"{"":1.0,"a":{},"b":[1,{"a":"ü/\n","z":null}]}"#
        );
    }

    #[test]
    fn the_digest_ignores_descriptions_and_the_digest_key() {
        let schema = json!({ "protocol": PROTOCOL, "services": {}, "$defs": {} });
        let described = json!({ "protocol": PROTOCOL, "services": {}, "$defs": {}, "description": "x", "digest": "sha256:old" });

        assert_eq!(digest(&schema), digest(&described));
        assert_ne!(digest(&schema), digest(&json!({ "protocol": PROTOCOL })));
    }

    fn with_digest(mut schema: Value) -> Value {
        let computed = digest(&schema);
        schema["digest"] = Value::String(computed);
        schema
    }

    #[test]
    fn schemas_must_be_bridge_schemas_with_a_matching_digest() {
        assert!(generate(&json!([])).is_err());
        assert!(generate(&json!({ "protocol": "cognate.bridge/2" })).is_err());
        assert!(
            generate(&json!({ "protocol": PROTOCOL, "services": {}, "digest": "sha256:0" }))
                .unwrap_err()
                .to_string()
                .contains("edited by hand")
        );
        assert!(
            generate(&with_digest(
                json!({ "protocol": PROTOCOL, "services": {}, "$defs": {} })
            ))
            .is_ok()
        );
    }

    #[test]
    fn wrapped_answers_are_unwrapped() {
        let schema = json!({ "protocol": PROTOCOL });

        assert_eq!(
            unwrap_schema(json!({ "ok": true, "result": schema.clone() })),
            schema
        );
        assert_eq!(unwrap_schema(schema.clone()), schema);
    }

    #[test]
    fn names_the_module_needs_are_refused() {
        let schema = with_digest(json!({
            "protocol": PROTOCOL,
            "services": {},
            "$defs": { "Result": { "type": "object", "properties": {}, "required": [], "x-cognate-order": [] } },
        }));

        assert!(
            generate(&schema)
                .unwrap_err()
                .to_string()
                .contains("rename the PHP class")
        );
    }

    #[test]
    fn unsupported_types_are_refused_with_their_pointer() {
        let schema = with_digest(json!({
            "protocol": PROTOCOL,
            "services": { "media": { "methods": { "add": {
                "idempotent": false,
                "params": { "type": "object", "properties": { "x": { "type": "object", "properties": {} } }, "required": ["x"], "x-cognate-order": ["x"] },
                "returns": { "type": "null" },
            }}}},
            "$defs": {},
        }));

        let message = generate(&schema).unwrap_err().to_string();
        assert!(
            message.starts_with("/services/media/methods/add/params/properties/x:"),
            "{message}"
        );
    }
}
