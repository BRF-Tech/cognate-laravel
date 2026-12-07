//! The adapter manifest, `cognate.bridge-adapters/2`: package calls that a host app serves for the
//! others (`docs/bridge-peers.md`, "Declaring an adapter").
//!
//! A `/2` manifest is a superset of `/1`: each adapter names its `host` (`php` by default,
//! `rust` or `go`), and a `/1` file reads as a `/2` file whose adapters are all PHP-hosted.
//! [`parse`] checks the whole manifest: PHP-hosted adapters with the `/1` grammar
//! ([`crate::adapters`]), Go-hosted ones with the Go grammar below, and refuses what no generator
//! writes yet, naming the place and the reason. Nothing in a manifest is code: names are checked
//! against each language's identifier rules, literals are JSON scalars, and each host language has
//! a deny list.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use crate::Error;
use crate::adapters::{ADAPTERS_FORMAT, check_php_adapter, is_namespace};

/// The `/2` manifest format.
pub const ADAPTERS_FORMAT_V2: &str = "cognate.bridge-adapters/2";

/// Import paths a Go adapter may never import: they run commands, reach the system or the
/// runtime around the type system, or load code.
const GO_DENIED_IMPORTS: &[&str] = &["os/exec", "syscall", "unsafe", "plugin", "reflect"];

/// Go's keywords and the predeclared names generated code relies on: no import alias or
/// parameter may take them.
const GO_RESERVED: &[&str] = &[
    "break",
    "case",
    "chan",
    "const",
    "continue",
    "default",
    "defer",
    "else",
    "fallthrough",
    "for",
    "func",
    "go",
    "goto",
    "if",
    "import",
    "interface",
    "map",
    "package",
    "range",
    "return",
    "select",
    "struct",
    "switch",
    "type",
    "var",
    "bool",
    "string",
    "int64",
    "float64",
    "error",
    "nil",
    "true",
    "false",
    "len",
    "make",
    "new",
    "append",
    "panic",
    "recover",
    "any",
    "bridge",
    "context",
    "ctx",
    "call",
    "result",
    "err",
    "time",
    "schema",
    "services",
    "content",
    "embed",
];

/// Prefixes of the names generated Go code declares itself (`arg_text`, `user_id`, `run_x_y`), and
/// its result variables (`v0`, `v1`, ...): no import alias may take them.
fn is_generated_name(name: &str) -> bool {
    ["arg_", "user_", "tenant_", "run_"]
        .iter()
        .any(|prefix| name.starts_with(prefix))
        || name
            .strip_prefix('v')
            .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit()))
}

/// The longest budget a manifest may give a call: ten minutes.
pub const MAX_TIMEOUT_MS: u64 = 600_000;

/// Who serves an adapter's calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Host {
    /// The Laravel PHP app (`#[Expose]` adapter classes).
    Php,
    /// A Laravel Rust app.
    Rust,
    /// A Laravel Go app.
    Go,
}

impl Host {
    /// The host's name in a manifest, a schema and a call chain.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Php => "php",
            Self::Rust => "rust",
            Self::Go => "go",
        }
    }
}

/// A checked manifest.
#[derive(Debug, Clone)]
pub struct Manifest {
    /// `cognate.bridge-adapters/1` or `/2`.
    pub format: &'static str,
    /// The PHP namespace of PHP-hosted adapters, when there are any.
    pub namespace: Option<String>,
    /// The PHP-hosted adapters, as written (with their position in `adapters`): the PHP
    /// generator ([`crate::generate_adapters`]) reads them.
    pub php: Vec<(usize, Value)>,
    /// The Go-hosted adapters.
    pub go: Vec<GoAdapter>,
}

/// A Go-hosted adapter: a service whose methods call a Go package.
#[derive(Debug, Clone, PartialEq)]
pub struct GoAdapter {
    /// The bridge service name.
    pub service: String,
    /// Documentation.
    pub description: Option<String>,
    /// The Go module the package comes from, and its pinned version.
    pub module: String,
    /// The module's version, such as `v1.4.0`.
    pub version: String,
    /// Package names (as the calls write them) to import paths.
    pub imports: BTreeMap<String, String>,
    /// The methods, in manifest order.
    pub methods: Vec<GoMethod>,
}

/// One method of a Go-hosted adapter.
#[derive(Debug, Clone, PartialEq)]
pub struct GoMethod {
    /// The exposed name.
    pub name: String,
    /// Documentation.
    pub description: Option<String>,
    /// Where the call came from (documentation).
    pub source: Option<String>,
    /// Safe to repeat: clients retry it.
    pub idempotent: bool,
    /// Whether the call names a user.
    pub acting_as: ActingAs,
    /// Whether the call runs in the caller's tenant.
    pub context: Context,
    /// Whether the package touches the app's database.
    pub db: Db,
    /// The call's budget, end to end; the host's cap when `None`.
    pub timeout_ms: Option<u64>,
    /// The parameters, in call order.
    pub params: Vec<Param>,
    /// The Go call.
    pub call: GoCall,
    /// What the call returns.
    pub returns: Returns,
    /// Errors the package returns that map to a bridge code.
    pub errors: Vec<DeclaredError>,
}

/// Whether a call names a user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActingAs {
    /// Never: a user named in the call is refused.
    None,
    /// The call may name one.
    Optional,
    /// The call must name one (`401 unauthenticated` otherwise).
    Required,
}

impl ActingAs {
    /// The manifest and schema word.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Optional => "optional",
            Self::Required => "required",
        }
    }
}

/// Whether a call runs in the caller's tenant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    /// No tenant.
    None,
    /// The caller's tenant, required.
    Tenant,
}

impl Context {
    /// The manifest and schema word.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Tenant => "tenant",
        }
    }
}

/// Whether a package touches the app's database. `read` and `write` calls are refused inside an
/// open transaction, in every caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Db {
    /// Never: allowed inside a transaction.
    None,
    /// Reads.
    Read,
    /// Writes.
    Write,
}

impl Db {
    /// The manifest and schema word.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Read => "read",
            Self::Write => "write",
        }
    }
}

/// A parameter.
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    /// The argument's name on the wire.
    pub name: String,
    /// Its type.
    pub ty: Type,
    /// The value when the call leaves it out; `None`: required.
    pub default: Option<Value>,
}

/// A bridge type a Go adapter takes or returns in this version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    /// `int`: a JSON integer, `int64` in Go.
    Int,
    /// `float`: a JSON number, `float64` in Go.
    Float,
    /// `string`.
    String,
    /// `bool`.
    Bool,
    /// `?T`: `T` or `null`, `*T` in Go.
    Nullable(Box<Self>),
    /// `list<T>`: a JSON array, `[]T` in Go.
    List(Box<Self>),
    /// `array<string, T>`: a JSON object, `map[string]T` in Go.
    Map(Box<Self>),
}

impl Type {
    /// The type as a manifest writes it.
    #[must_use]
    pub fn manifest(&self) -> String {
        match self {
            Self::Int => "int".to_owned(),
            Self::Float => "float".to_owned(),
            Self::String => "string".to_owned(),
            Self::Bool => "bool".to_owned(),
            Self::Nullable(inner) => format!("?{}", inner.manifest()),
            Self::List(item) => format!("list<{}>", item.manifest()),
            Self::Map(item) => format!("array<string, {}>", item.manifest()),
        }
    }

    /// Whether a JSON value is a value of this type.
    #[must_use]
    pub fn admits(&self, value: &Value) -> bool {
        match (self, value) {
            (Self::Int, Value::Number(number)) => number.is_i64(),
            (Self::Float, Value::Number(_))
            | (Self::String, Value::String(_))
            | (Self::Bool, Value::Bool(_))
            | (Self::Nullable(_), Value::Null) => true,
            (Self::Nullable(inner), value) => inner.admits(value),
            (Self::List(item), Value::Array(items)) => items.iter().all(|value| item.admits(value)),
            (Self::Map(item), Value::Object(entries)) => {
                entries.values().all(|value| item.admits(value))
            }
            _ => false,
        }
    }
}

/// A Go call: a function, or a constructor followed by method calls.
#[derive(Debug, Clone, PartialEq)]
pub struct GoCall {
    /// `pkg.Func` or `pkg.NewX`.
    pub target: GoTarget,
    /// Passes the call's `context.Context` first.
    pub ctx: bool,
    /// The arguments after the context.
    pub args: Vec<Arg>,
    /// The function's last result is an `error`.
    pub returns_error: bool,
    /// Method calls on the result, in order.
    pub chain: Vec<GoStep>,
}

/// What a Go call starts from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoTarget {
    /// `pkg.Func(...)`: its result is the call's (or the chain's receiver).
    Function {
        /// The import's package name.
        package: String,
        /// The exported function.
        name: String,
    },
    /// `pkg.NewX(...)`: a value the chain's methods are called on.
    New {
        /// The import's package name.
        package: String,
        /// The exported constructor.
        name: String,
    },
}

/// One method call of a chain.
#[derive(Debug, Clone, PartialEq)]
pub struct GoStep {
    /// The exported method.
    pub method: String,
    /// Passes the call's `context.Context` first.
    pub ctx: bool,
    /// The arguments after the context.
    pub args: Vec<Arg>,
    /// The method's last result is an `error`.
    pub returns_error: bool,
}

/// An argument of a call.
#[derive(Debug, Clone, PartialEq)]
pub enum Arg {
    /// A parameter's value.
    Param(String),
    /// A JSON scalar or null.
    Value(Value),
    /// The acting user's key, as text (`{"user": "id"}`).
    UserId,
    /// One of the acting user's attributes, as text (`{"user": "attributes.<name>"}`).
    UserAttribute(String),
    /// The tenant's ID (`{"tenant": "id"}`).
    TenantId,
}

/// What a method returns.
#[derive(Debug, Clone, PartialEq)]
pub enum Returns {
    /// Nothing: the call's result, if any, is dropped.
    Void,
    /// A value of this type.
    Value(Type),
    /// A file: the call returns its bytes (`[]byte`).
    Download {
        /// The file name: a literal or a parameter.
        name: Option<Arg>,
        /// The media type: a literal or a parameter.
        content_type: Option<Arg>,
    },
}

/// An error the package returns that crosses as a bridge code instead of `500`.
#[derive(Debug, Clone, PartialEq)]
pub struct DeclaredError {
    /// The import's package name of the sentinel error.
    pub package: String,
    /// The exported sentinel, matched with `errors.Is`.
    pub name: String,
    /// The bridge code.
    pub code: String,
    /// The answer's status.
    pub status: u16,
    /// The message the caller sees.
    pub message: String,
    /// The field a validation error is about.
    pub field: Option<String>,
    /// The PHP class callers see as the answer's `exception`, for an `application_error` only:
    /// every other code is Laravel's own class to every caller (the host names it).
    pub php_class: Option<String>,
}

/// The codes a declared error may take, with their status (`0`: the declaration gives it).
/// Callers map each to a fixed class of their own; the host names the PHP class and its chain.
pub const DECLARED_CODES: &[(&str, u16)] = &[
    ("validation_failed", 422),
    ("http_error", 0),
    ("model_not_found", 404),
    ("forbidden", 403),
    ("unauthenticated", 401),
    ("application_error", 500),
];

/// Reads and checks a `/1` or `/2` manifest.
///
/// # Errors
///
/// Fails, naming the place and the reason, when the manifest isn't one, describes something its
/// host's grammar doesn't allow, or uses what no generator writes yet.
pub fn parse(manifest: &Value) -> Result<Manifest, Error> {
    let top = object(manifest, "the manifest")?;
    let format = match top.get("format").and_then(Value::as_str) {
        Some(ADAPTERS_FORMAT) => ADAPTERS_FORMAT,
        Some(ADAPTERS_FORMAT_V2) => ADAPTERS_FORMAT_V2,
        _ => {
            return Err(Error(format!(
                "the manifest's `format` must be `{ADAPTERS_FORMAT}` or `{ADAPTERS_FORMAT_V2}`"
            )));
        }
    };
    let v2 = format == ADAPTERS_FORMAT_V2;
    // A `/1` manifest is read as it always was; a `/2` manifest has no key a generator ignores.
    if v2 {
        for key in top.keys() {
            if !matches!(key.as_str(), "format" | "namespace" | "adapters") {
                return Err(Error(format!("the manifest has an unknown key `{key}`")));
            }
        }
    }
    let adapters = top
        .get("adapters")
        .and_then(Value::as_array)
        .ok_or_else(|| Error("the manifest needs an `adapters` list".into()))?;

    let mut services = BTreeSet::new();
    let mut php = Vec::new();
    let mut go = Vec::new();
    for (index, adapter) in adapters.iter().enumerate() {
        let at = format!("adapters[{index}]");
        let fields = object(adapter, &at)?;
        let service = string(fields, "service", &at)?;
        if !services.insert(service.to_owned()) {
            return Err(Error(format!(
                "{at}: the service `{service}` is described twice"
            )));
        }
        let host = match fields.get("host") {
            None => Host::Php,
            Some(_) if !v2 => {
                return Err(Error(format!(
                    "{at}.host: `host` is a {ADAPTERS_FORMAT_V2} key"
                )));
            }
            Some(Value::String(host)) => match host.as_str() {
                "php" => Host::Php,
                "go" => Host::Go,
                "rust" => Host::Rust,
                other => {
                    return Err(Error(format!(
                        "{at}.host: `{other}` isn't a host: php, rust or go"
                    )));
                }
            },
            Some(_) => return Err(Error(format!("{at}.host: must be a string"))),
        };
        match host {
            Host::Php => {
                if v2 {
                    check_php_keys(fields, &at)?;
                }
                php.push((index, adapter.clone()));
            }
            Host::Go => go.push(GoAdapter::read(fields, &at)?),
            Host::Rust => {
                return Err(Error(format!(
                    "{at}.host: Rust-hosted adapters aren't generated yet (bridge step 4)"
                )));
            }
        }
    }

    let namespace = match top.get("namespace") {
        None if php.is_empty() => None,
        _ => Some(string(top, "namespace", "the manifest")?.to_owned()),
    };
    if let Some(namespace) = &namespace
        && !is_namespace(namespace)
    {
        return Err(Error(format!(
            "`namespace` `{namespace}` isn't a PHP namespace"
        )));
    }
    for (index, adapter) in &php {
        check_php_adapter(adapter, &format!("adapters[{index}]"))?;
    }

    Ok(Manifest {
        format,
        namespace,
        php,
        go,
    })
}

/// A PHP-hosted adapter takes the `/1` keys (and `host`): the `/2` keys PHP hosts don't honor
/// yet are refused rather than ignored.
fn check_php_keys(adapter: &Map<String, Value>, at: &str) -> Result<(), Error> {
    for key in adapter.keys() {
        if !matches!(
            key.as_str(),
            "service" | "class" | "package" | "description" | "methods" | "host"
        ) {
            return Err(Error(format!(
                "{at}.{key}: not a key of PHP-hosted adapters (yet)"
            )));
        }
    }
    for (index, method) in adapter
        .get("methods")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .enumerate()
    {
        let Some(method) = method.as_object() else {
            continue;
        };
        for key in method.keys() {
            if !matches!(
                key.as_str(),
                "name"
                    | "description"
                    | "source"
                    | "idempotent"
                    | "acting_as"
                    | "params"
                    | "call"
                    | "returns"
            ) {
                return Err(Error(format!(
                    "{at}.methods[{index}].{key}: not a key of PHP-hosted adapters (yet)"
                )));
            }
        }
    }
    Ok(())
}

impl GoAdapter {
    fn read(adapter: &Map<String, Value>, at: &str) -> Result<Self, Error> {
        for key in adapter.keys() {
            if !matches!(
                key.as_str(),
                "service" | "host" | "package" | "imports" | "description" | "methods"
            ) {
                return Err(Error(format!(
                    "{at}.{key}: not a key of a Go-hosted adapter"
                )));
            }
        }
        let service = string(adapter, "service", at)?.to_owned();
        if !is_service(&service) {
            return Err(Error(format!(
                "{at}: the service `{service}` must be lowercase letters, digits and underscores"
            )));
        }
        let description = optional_string(adapter, "description", at)?;

        let package_at = format!("{at}.package");
        let package = object(
            adapter.get("package").ok_or_else(|| {
                Error(format!(
                    "{at}: needs `package`: {{\"module\": ..., \"version\": ...}}"
                ))
            })?,
            &package_at,
        )?;
        let module = string(package, "module", &package_at)?.to_owned();
        if !is_import_path(&module) {
            return Err(Error(format!(
                "{package_at}.module: `{module}` isn't a Go module path"
            )));
        }
        let version = string(package, "version", &package_at)?.to_owned();
        if !is_version(&version) {
            return Err(Error(format!(
                "{package_at}.version: `{version}` isn't a pinned version such as v1.4.0"
            )));
        }

        let mut imports = BTreeMap::new();
        let imports_at = format!("{at}.imports");
        for (name, path) in object(
            adapter
                .get("imports")
                .ok_or_else(|| Error(format!("{at}: needs `imports`")))?,
            &imports_at,
        )? {
            let path = path
                .as_str()
                .ok_or_else(|| Error(format!("{imports_at}.{name}: must be an import path")))?;
            if !is_go_identifier(name)
                || GO_RESERVED.contains(&name.as_str())
                || is_generated_name(name)
            {
                return Err(Error(format!(
                    "{imports_at}: `{name}` can't name an import in generated code"
                )));
            }
            if !is_import_path(path) {
                return Err(Error(format!(
                    "{imports_at}.{name}: `{path}` isn't an import path"
                )));
            }
            if GO_DENIED_IMPORTS
                .iter()
                .any(|denied| path == *denied || path.starts_with(&format!("{denied}/")))
            {
                return Err(Error(format!(
                    "{imports_at}.{name}: `{path}` is never imported by an adapter"
                )));
            }
            imports.insert(name.clone(), path.to_owned());
        }
        if imports.is_empty() {
            return Err(Error(format!("{imports_at}: needs at least one package")));
        }

        let methods = adapter
            .get("methods")
            .and_then(Value::as_array)
            .ok_or_else(|| Error(format!("{at}: needs a `methods` list")))?;
        let mut read = Vec::new();
        let mut names = BTreeSet::new();
        for (index, method) in methods.iter().enumerate() {
            let method_at = format!("{at}.methods[{index}]");
            let method = GoMethod::read(method, &imports, &method_at)?;
            if !names.insert(method.name.to_ascii_lowercase()) {
                return Err(Error(format!(
                    "{method_at}: the method `{}` is described twice",
                    method.name
                )));
            }
            read.push(method);
        }
        if read.is_empty() {
            return Err(Error(format!("{at}: has no methods")));
        }
        let used: BTreeSet<&str> = read.iter().flat_map(GoMethod::packages).collect();
        for name in imports.keys() {
            if !used.contains(name.as_str()) {
                return Err(Error(format!(
                    "{imports_at}.{name}: imported but no call uses it"
                )));
            }
        }

        Ok(Self {
            service,
            description,
            module,
            version,
            imports,
            methods: read,
        })
    }
}

impl GoMethod {
    fn read(value: &Value, imports: &BTreeMap<String, String>, at: &str) -> Result<Self, Error> {
        let method = object(value, at)?;
        for key in method.keys() {
            if !matches!(
                key.as_str(),
                "name"
                    | "description"
                    | "source"
                    | "idempotent"
                    | "acting_as"
                    | "context"
                    | "db"
                    | "timeout_ms"
                    | "params"
                    | "call"
                    | "returns"
                    | "errors"
            ) {
                return Err(Error(format!("{at}.{key}: not a key of a method")));
            }
        }
        let name = string(method, "name", at)?.to_owned();
        if !is_method_name(&name) {
            return Err(Error(format!(
                "{at}: `{name}` isn't a method name the bridge exposes (letters, digits, `_`, starting with a letter)"
            )));
        }
        let description = optional_string(method, "description", at)?;
        let source = optional_string(method, "source", at)?;
        let idempotent = match method.get("idempotent") {
            None => false,
            Some(Value::Bool(value)) => *value,
            Some(_) => return Err(Error(format!("{at}.idempotent: must be true or false"))),
        };
        let acting_as = match word(method, "acting_as", at)? {
            None | Some("none") => ActingAs::None,
            Some("optional") => ActingAs::Optional,
            Some("required") => ActingAs::Required,
            Some(other) => {
                return Err(Error(format!(
                    "{at}.acting_as: `{other}` isn't none, optional or required"
                )));
            }
        };
        let context = match word(method, "context", at)? {
            None | Some("none") => Context::None,
            Some("tenant") => Context::Tenant,
            Some(other) => {
                return Err(Error(format!(
                    "{at}.context: `{other}` isn't none or tenant"
                )));
            }
        };
        let db = match word(method, "db", at)? {
            None | Some("none") => Db::None,
            Some("read") => Db::Read,
            Some("write") => Db::Write,
            Some(other) => {
                return Err(Error(format!(
                    "{at}.db: `{other}` isn't none, read or write"
                )));
            }
        };
        let timeout_ms = match method.get("timeout_ms") {
            None => None,
            Some(value) => Some(
                value
                    .as_u64()
                    .filter(|ms| (1..=MAX_TIMEOUT_MS).contains(ms))
                    .ok_or_else(|| {
                        Error(format!(
                            "{at}.timeout_ms: an integer from 1 to {MAX_TIMEOUT_MS}"
                        ))
                    })?,
            ),
        };

        let mut params = Vec::new();
        let mut seen = BTreeSet::new();
        let mut optional_seen = false;
        for (index, param) in method
            .get("params")
            .map(|params| {
                params
                    .as_array()
                    .ok_or_else(|| Error(format!("{at}.params: must be a list")))
            })
            .transpose()?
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
            params.push(param);
        }

        let scope = Scope {
            params: &params,
            imports,
            acting_as,
            context,
        };
        let call = GoCall::read(
            method
                .get("call")
                .ok_or_else(|| Error(format!("{at}: needs a `call`")))?,
            &scope,
            &format!("{at}.call"),
        )?;
        let returns = match method.get("returns") {
            None => Returns::Void,
            Some(returns) => Returns::read(returns, &scope, &format!("{at}.returns"))?,
        };
        let mut errors = Vec::new();
        for (index, declared) in method
            .get("errors")
            .map(|errors| {
                errors
                    .as_array()
                    .ok_or_else(|| Error(format!("{at}.errors: must be a list")))
            })
            .transpose()?
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .enumerate()
        {
            let error_at = format!("{at}.errors[{index}]");
            let declared = DeclaredError::read(declared, &scope, &error_at)?;
            if errors.iter().any(|known: &DeclaredError| {
                known.package == declared.package && known.name == declared.name
            }) {
                return Err(Error(format!(
                    "{error_at}.is: `{}.{}` is declared twice",
                    declared.package, declared.name
                )));
            }
            errors.push(declared);
        }
        for param in &params {
            let used = call
                .args
                .iter()
                .chain(call.chain.iter().flat_map(|step| step.args.iter()))
                .chain(match &returns {
                    Returns::Download { name, content_type } => {
                        name.iter().chain(content_type.iter()).collect::<Vec<_>>()
                    }
                    _ => Vec::new(),
                })
                .any(|arg| *arg == Arg::Param(param.name.clone()));
            if !used {
                return Err(Error(format!(
                    "{at}.params: `{}` isn't passed to the call (Go refuses an unused variable)",
                    param.name
                )));
            }
        }
        if !errors.is_empty()
            && !call.returns_error
            && !call.chain.iter().any(|step| step.returns_error)
        {
            return Err(Error(format!(
                "{at}.errors: the call returns no error to match (`returns_error`)"
            )));
        }

        Ok(Self {
            name,
            description,
            source,
            idempotent,
            acting_as,
            context,
            db,
            timeout_ms,
            params,
            call,
            returns,
            errors,
        })
    }

    /// The import names the method's calls and errors use.
    fn packages(&self) -> Vec<&str> {
        let mut packages = vec![match &self.call.target {
            GoTarget::Function { package, .. } | GoTarget::New { package, .. } => package.as_str(),
        }];
        packages.extend(self.errors.iter().map(|error| error.package.as_str()));
        packages
    }
}

/// What a call's arguments may refer to.
struct Scope<'a> {
    params: &'a [Param],
    imports: &'a BTreeMap<String, String>,
    acting_as: ActingAs,
    context: Context,
}

impl Param {
    fn read(value: &Value, at: &str) -> Result<Self, Error> {
        let param = object(value, at)?;
        for key in param.keys() {
            if !matches!(key.as_str(), "name" | "type" | "default") {
                return Err(Error(format!("{at}.{key}: not a key of a parameter")));
            }
        }
        let name = string(param, "name", at)?.to_owned();
        if !is_parameter(&name) {
            return Err(Error(format!(
                "{at}: `{name}` isn't a parameter name (letters, digits, `_`, starting with a letter)"
            )));
        }
        let ty = parse_type(string(param, "type", at)?, &format!("{at}.type"))?;
        let default = match param.get("default") {
            None => None,
            Some(value) => {
                if value.is_array() || value.is_object() {
                    return Err(Error(format!(
                        "{at}.default: a default is a string, a number, a boolean or null"
                    )));
                }
                if !ty.admits(value) {
                    return Err(Error(format!(
                        "{at}.default: `{value}` isn't a {}",
                        ty.manifest()
                    )));
                }
                Some(value.clone())
            }
        };

        Ok(Self { name, ty, default })
    }
}

/// A Go host's type. Data classes, enums, models, dates and files are refused with "not yet".
fn parse_type(declared: &str, at: &str) -> Result<Type, Error> {
    let not_yet = || {
        Error(format!(
            "{at}: `{declared}` isn't a type Go-hosted adapters take yet: int, float, string, bool, `?` for null, list<...> and array<string, ...> of those"
        ))
    };
    if let Some(inner) = declared.strip_prefix('?') {
        let inner = parse_type(inner, at)?;
        if matches!(inner, Type::Nullable(_)) {
            return Err(not_yet());
        }
        return Ok(Type::Nullable(Box::new(inner)));
    }
    if let Some(item) = declared
        .strip_prefix("list<")
        .and_then(|rest| rest.strip_suffix('>'))
    {
        return Ok(Type::List(Box::new(scalar(item).ok_or_else(not_yet)?)));
    }
    if let Some(item) = declared
        .strip_prefix("array<string, ")
        .and_then(|rest| rest.strip_suffix('>'))
    {
        return Ok(Type::Map(Box::new(scalar(item).ok_or_else(not_yet)?)));
    }
    scalar(declared).ok_or_else(not_yet)
}

fn scalar(declared: &str) -> Option<Type> {
    match declared {
        "int" => Some(Type::Int),
        "float" => Some(Type::Float),
        "string" => Some(Type::String),
        "bool" => Some(Type::Bool),
        _ => None,
    }
}

impl GoCall {
    fn read(value: &Value, scope: &Scope<'_>, at: &str) -> Result<Self, Error> {
        let call = object(value, at)?;
        for key in call.keys() {
            if !matches!(
                key.as_str(),
                "function" | "new" | "ctx" | "args" | "returns_error" | "chain"
            ) {
                return Err(Error(format!("{at}.{key}: not a key of a Go call")));
            }
        }
        let target = match (call.get("function"), call.get("new")) {
            (Some(function), None) => {
                let (package, name) = qualified(function, scope, &format!("{at}.function"))?;
                GoTarget::Function { package, name }
            }
            (None, Some(new)) => {
                let (package, name) = qualified(new, scope, &format!("{at}.new"))?;
                GoTarget::New { package, name }
            }
            _ => {
                return Err(Error(format!(
                    "{at}: needs exactly one of `function` (pkg.Func) and `new` (pkg.NewX)"
                )));
            }
        };
        let ctx = flag(call, "ctx", at)?;
        let returns_error = flag(call, "returns_error", at)?;
        let args = read_args(call.get("args"), scope, &format!("{at}.args"))?;
        let mut chain = Vec::new();
        for (index, step) in call
            .get("chain")
            .map(|chain| {
                chain
                    .as_array()
                    .ok_or_else(|| Error(format!("{at}.chain: must be a list")))
            })
            .transpose()?
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .enumerate()
        {
            let step_at = format!("{at}.chain[{index}]");
            let step = object(step, &step_at)?;
            for key in step.keys() {
                if !matches!(key.as_str(), "method" | "ctx" | "args" | "returns_error") {
                    return Err(Error(format!(
                        "{step_at}.{key}: not a key of a method call"
                    )));
                }
            }
            let method = string(step, "method", &step_at)?.to_owned();
            if !is_exported(&method) {
                return Err(Error(format!(
                    "{step_at}.method: `{method}` isn't an exported Go method"
                )));
            }
            chain.push(GoStep {
                method,
                ctx: flag(step, "ctx", &step_at)?,
                args: read_args(step.get("args"), scope, &format!("{step_at}.args"))?,
                returns_error: flag(step, "returns_error", &step_at)?,
            });
        }
        if matches!(target, GoTarget::New { .. }) && chain.is_empty() {
            return Err(Error(format!(
                "{at}.chain: a constructor (`new`) needs at least one method call"
            )));
        }

        Ok(Self {
            target,
            ctx,
            args,
            returns_error,
            chain,
        })
    }
}

impl Returns {
    fn read(value: &Value, scope: &Scope<'_>, at: &str) -> Result<Self, Error> {
        let returns = object(value, at)?;
        match string(returns, "kind", at)? {
            "void" => {
                only(returns, &["kind"], at)?;
                Ok(Self::Void)
            }
            "value" => {
                only(returns, &["kind", "type"], at)?;
                Ok(Self::Value(parse_type(
                    string(returns, "type", at)?,
                    &format!("{at}.type"),
                )?))
            }
            "download" => {
                only(returns, &["kind", "name", "type"], at)?;
                let argument = |key: &str| -> Result<Option<Arg>, Error> {
                    let key_at = format!("{at}.{key}");
                    match returns.get(key) {
                        None | Some(Value::Null) => Ok(None),
                        Some(value) => match read_arg(value, scope, &key_at)? {
                            arg @ Arg::Value(Value::String(_)) => Ok(Some(arg)),
                            Arg::Param(name)
                                if scope.params.iter().any(|param| {
                                    param.name == name && param.ty == Type::String
                                }) =>
                            {
                                Ok(Some(Arg::Param(name)))
                            }
                            _ => Err(Error(format!(
                                "{key_at}: a string literal or a string parameter"
                            ))),
                        },
                    }
                };
                Ok(Self::Download {
                    name: argument("name")?,
                    content_type: argument("type")?,
                })
            }
            "fields" => Err(Error(format!(
                "{at}.kind: `fields` results aren't generated for Go-hosted adapters yet; return a value"
            ))),
            other => Err(Error(format!(
                "{at}.kind: `{other}` isn't void, value or download"
            ))),
        }
    }
}

impl DeclaredError {
    fn read(value: &Value, scope: &Scope<'_>, at: &str) -> Result<Self, Error> {
        let declared = object(value, at)?;
        for key in declared.keys() {
            if !matches!(
                key.as_str(),
                "is" | "code" | "status" | "message" | "field" | "php_class"
            ) {
                return Err(Error(format!("{at}.{key}: not a key of a declared error")));
            }
        }
        let (package, name) = qualified(
            declared
                .get("is")
                .ok_or_else(|| Error(format!("{at}: needs `is` (pkg.ErrX)")))?,
            scope,
            &format!("{at}.is"),
        )?;
        let code = string(declared, "code", at)?.to_owned();
        let message = optional_string(declared, "message", at)?;
        let field = optional_string(declared, "field", at)?;
        let php_class = optional_string(declared, "php_class", at)?;
        if let Some(class) = &php_class
            && !is_php_class(class)
        {
            return Err(Error(format!(
                "{at}.php_class: `{class}` isn't a fully qualified PHP class"
            )));
        }
        let status_given = match declared.get("status") {
            None => None,
            Some(value) => Some(
                value
                    .as_u64()
                    .and_then(|status| u16::try_from(status).ok())
                    .ok_or_else(|| Error(format!("{at}.status: must be an HTTP status")))?,
            ),
        };
        if field.is_some() && code != "validation_failed" {
            return Err(Error(format!(
                "{at}.field: only a validation_failed error names a field"
            )));
        }

        let Some((_, fixed)) = DECLARED_CODES.iter().find(|(known, _)| *known == code) else {
            return Err(Error(format!(
                "{at}.code: `{code}` isn't validation_failed, http_error, model_not_found, forbidden, unauthenticated or application_error"
            )));
        };
        if php_class.is_some() && code != "application_error" {
            return Err(Error(format!(
                "{at}.php_class: a {code} error is Laravel's own class to every caller; a class of its own is an application_error"
            )));
        }
        let status = if code == "http_error" {
            status_given
                .filter(|status| (400..=599).contains(status))
                .ok_or_else(|| {
                    Error(format!(
                        "{at}.status: an http_error needs a status from 400 to 599"
                    ))
                })?
        } else {
            if status_given.is_some_and(|status| status != *fixed) {
                return Err(Error(format!("{at}.status: a {code} error is {fixed}")));
            }
            *fixed
        };
        let message = match (code.as_str(), message) {
            ("validation_failed" | "http_error", None) => {
                return Err(Error(format!(
                    "{at}.message: a {code} error needs the message callers see"
                )));
            }
            (_, Some(message)) => message,
            ("model_not_found", None) => "A model the call looked up does not exist.".to_owned(),
            ("forbidden", None) => "The call refused the action.".to_owned(),
            ("unauthenticated", None) => "The call needs a user.".to_owned(),
            (_, None) => "The package call failed.".to_owned(),
        };
        if code == "validation_failed" {
            match &field {
                Some(field) if is_variable(field) => {}
                _ => {
                    return Err(Error(format!(
                        "{at}.field: a validation_failed error names the field it is about"
                    )));
                }
            }
        }

        Ok(Self {
            package,
            name,
            code,
            status,
            message,
            field,
            php_class,
        })
    }
}

fn read_args(value: Option<&Value>, scope: &Scope<'_>, at: &str) -> Result<Vec<Arg>, Error> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let args = value
        .as_array()
        .ok_or_else(|| Error(format!("{at}: must be a list")))?;
    args.iter()
        .enumerate()
        .map(|(index, arg)| read_arg(arg, scope, &format!("{at}[{index}]")))
        .collect()
}

fn read_arg(value: &Value, scope: &Scope<'_>, at: &str) -> Result<Arg, Error> {
    let arg = object(value, at)?;
    let mut keys = arg.keys();
    let (Some(key), None) = (keys.next(), keys.next()) else {
        return Err(Error(format!(
            "{at}: one of `param`, `value`, `user` or `tenant`"
        )));
    };
    let value = &arg[key.as_str()];
    match key.as_str() {
        "param" => {
            let name = value
                .as_str()
                .ok_or_else(|| Error(format!("{at}.param: must be a parameter name")))?;
            if !scope.params.iter().any(|param| param.name == name) {
                return Err(Error(format!(
                    "{at}.param: `{name}` isn't one of the method's parameters"
                )));
            }
            Ok(Arg::Param(name.to_owned()))
        }
        "value" => {
            if value.is_array() || value.is_object() {
                return Err(Error(format!(
                    "{at}.value: a literal is a string, a number, a boolean or null"
                )));
            }
            Ok(Arg::Value(value.clone()))
        }
        "user" => {
            if scope.acting_as != ActingAs::Required {
                return Err(Error(format!(
                    "{at}.user: passing the user needs `acting_as: required`"
                )));
            }
            match value.as_str() {
                Some("id") => Ok(Arg::UserId),
                Some(path) => match path.strip_prefix("attributes.") {
                    Some(name) if is_variable(name) => Ok(Arg::UserAttribute(name.to_owned())),
                    _ => Err(Error(format!("{at}.user: `id` or `attributes.<name>`"))),
                },
                None => Err(Error(format!("{at}.user: `id` or `attributes.<name>`"))),
            }
        }
        "tenant" => {
            if scope.context != Context::Tenant {
                return Err(Error(format!(
                    "{at}.tenant: passing the tenant needs `context: tenant`"
                )));
            }
            match value.as_str() {
                Some("id") => Ok(Arg::TenantId),
                _ => Err(Error(format!("{at}.tenant: `id`"))),
            }
        }
        other => Err(Error(format!(
            "{at}: `{other}` isn't `param`, `value`, `user` or `tenant`"
        ))),
    }
}

/// `pkg.Name`: an imported package and an exported name.
fn qualified(value: &Value, scope: &Scope<'_>, at: &str) -> Result<(String, String), Error> {
    let text = value
        .as_str()
        .ok_or_else(|| Error(format!("{at}: must be `pkg.Name`")))?;
    let Some((package, name)) = text.split_once('.') else {
        return Err(Error(format!("{at}: `{text}` must be `pkg.Name`")));
    };
    if !scope.imports.contains_key(package) {
        return Err(Error(format!(
            "{at}: `{package}` isn't one of the adapter's imports"
        )));
    }
    if !is_exported(name) {
        return Err(Error(format!("{at}: `{name}` isn't an exported Go name")));
    }
    Ok((package.to_owned(), name.to_owned()))
}

fn flag(object: &Map<String, Value>, key: &str, at: &str) -> Result<bool, Error> {
    match object.get(key) {
        None => Ok(false),
        Some(Value::Bool(value)) => Ok(*value),
        Some(_) => Err(Error(format!("{at}.{key}: must be true or false"))),
    }
}

fn word<'a>(object: &'a Map<String, Value>, key: &str, at: &str) -> Result<Option<&'a str>, Error> {
    match object.get(key) {
        None => Ok(None),
        Some(Value::String(word)) => Ok(Some(word)),
        Some(_) => Err(Error(format!("{at}.{key}: must be a string"))),
    }
}

fn only(object: &Map<String, Value>, keys: &[&str], at: &str) -> Result<(), Error> {
    for key in object.keys() {
        if !keys.contains(&key.as_str()) {
            return Err(Error(format!("{at}.{key}: not a key of this result")));
        }
    }
    Ok(())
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

/// A parameter: a method name's rules, and not a name the generated Go code uses itself.
fn is_parameter(name: &str) -> bool {
    is_method_name(name) && !GO_RESERVED.contains(&name)
}

fn is_service(name: &str) -> bool {
    let mut bytes = name.bytes();
    name.len() <= 64
        && bytes.next().is_some_and(|first| first.is_ascii_lowercase())
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

fn is_go_identifier(name: &str) -> bool {
    is_variable(name) && !name.starts_with('_')
}

fn is_exported(name: &str) -> bool {
    is_go_identifier(name) && name.starts_with(|first: char| first.is_ascii_uppercase())
}

/// An import path: `/`-separated segments of letters, digits and `.`, `_`, `-`, `~`; no empty,
/// `.` or `..` segment, no leading dot in a segment.
fn is_import_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 256
        && path.split('/').all(|segment| {
            !segment.is_empty()
                && !segment.starts_with('.')
                && segment
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._-~".contains(&byte))
        })
}

/// `v1.4.0`, `v0.0.0-20260101000000-abcdef123456`, `v2.0.0+incompatible`: a module version.
fn is_version(version: &str) -> bool {
    version.strip_prefix('v').is_some_and(|rest| {
        let core = rest.split(['-', '+']).next().unwrap_or_default();
        let parts: Vec<&str> = core.split('.').collect();
        parts.len() == 3
            && parts
                .iter()
                .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
            && rest
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b".-+".contains(&byte))
    })
}

fn is_php_class(name: &str) -> bool {
    let name = name.trim_start_matches('\\');
    name.contains('\\') && name.split('\\').all(is_variable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn go_manifest(method: Value) -> Value {
        json!({
            "format": ADAPTERS_FORMAT_V2,
            "adapters": [{
                "service": "textkit",
                "host": "go",
                "package": { "module": "example.com/textkit", "version": "v1.0.0" },
                "imports": { "textkit": "example.com/textkit" },
                "methods": [method],
            }],
        })
    }

    fn refused(method: Value) -> String {
        parse(&go_manifest(method))
            .expect_err("the manifest must be refused")
            .to_string()
    }

    #[test]
    fn a_go_adapter_reads_whole() {
        let manifest = parse(&go_manifest(json!({
            "name": "encode",
            "description": "Encodes text.",
            "idempotent": true,
            "acting_as": "required",
            "context": "tenant",
            "db": "read",
            "timeout_ms": 2000,
            "params": [
                { "name": "text", "type": "string" },
                { "name": "size", "type": "?int", "default": 256 },
                { "name": "tags", "type": "?list<string>", "default": null },
            ],
            "call": {
                "new": "textkit.NewEncoder",
                "args": [{ "tenant": "id" }],
                "chain": [{ "method": "Encode", "ctx": true, "args": [{ "param": "text" }, { "param": "size" }, { "param": "tags" }, { "user": "attributes.name" }, { "user": "id" }], "returns_error": true }],
            },
            "returns": { "kind": "download", "name": { "value": "code.png" }, "type": { "param": "text" } },
            "errors": [
                { "is": "textkit.ErrTooLong", "code": "validation_failed", "field": "text", "message": "Too long." },
                { "is": "textkit.ErrGone", "code": "http_error", "status": 410, "message": "Gone." },
                { "is": "textkit.ErrBroken", "code": "application_error", "php_class": "App\\Exceptions\\Broken" },
            ],
        })))
        .unwrap();

        assert_eq!(manifest.format, ADAPTERS_FORMAT_V2);
        assert!(manifest.php.is_empty() && manifest.namespace.is_none());
        let adapter = &manifest.go[0];
        assert_eq!(
            (adapter.module.as_str(), adapter.version.as_str()),
            ("example.com/textkit", "v1.0.0")
        );
        let method = &adapter.methods[0];
        assert_eq!(method.acting_as, ActingAs::Required);
        assert_eq!(method.context, Context::Tenant);
        assert_eq!(method.db, Db::Read);
        assert_eq!(method.timeout_ms, Some(2000));
        assert_eq!(method.params[1].ty, Type::Nullable(Box::new(Type::Int)));
        assert_eq!(
            method.call.chain[0].args[3],
            Arg::UserAttribute("name".into())
        );
        assert_eq!(method.call.args, [Arg::TenantId]);
        assert_eq!(method.errors[0].status, 422);
        assert_eq!(method.errors[0].php_class, None);
        assert_eq!(method.errors[0].field.as_deref(), Some("text"));
        assert_eq!(method.errors[1].status, 410);
        assert_eq!(
            method.errors[2].php_class.as_deref(),
            Some("App\\Exceptions\\Broken")
        );
        assert_eq!(method.errors[2].status, 500);
    }

    #[test]
    fn defaults_for_go_hosts_touch_nothing() {
        let manifest = parse(&go_manifest(json!({
            "name": "shout",
            "params": [{ "name": "text", "type": "string" }],
            "call": { "function": "textkit.Shout", "args": [{ "param": "text" }] },
            "returns": { "kind": "value", "type": "string" },
        })))
        .unwrap();
        let method = &manifest.go[0].methods[0];
        assert_eq!(
            (
                method.acting_as,
                method.context,
                method.db,
                method.timeout_ms,
                method.idempotent
            ),
            (ActingAs::None, Context::None, Db::None, None, false)
        );
    }

    #[test]
    fn the_go_grammar_refuses_what_it_does_not_have() {
        let call = json!({ "function": "textkit.Shout" });
        for (method, reason) in [
            (
                json!({ "name": "a", "call": { "function": "other.Shout" } }),
                "isn't one of the adapter's imports",
            ),
            (
                json!({ "name": "a", "call": { "function": "textkit.shout" } }),
                "isn't an exported Go name",
            ),
            (
                json!({ "name": "a", "call": { "function": "textkit.Shout", "new": "textkit.New" } }),
                "exactly one of",
            ),
            (
                json!({ "name": "a", "call": { "new": "textkit.NewX" } }),
                "needs at least one method call",
            ),
            (
                json!({ "name": "a", "call": { "function": "textkit.Shout", "chain": [{ "method": "do" }] } }),
                "isn't an exported Go method",
            ),
            (
                json!({ "name": "a", "call": { "function": "textkit.Shout", "args": [{ "param": "x" }] } }),
                "isn't one of the method's parameters",
            ),
            (
                json!({ "name": "a", "call": { "function": "textkit.Shout", "args": [{ "value": [1] }] } }),
                "a literal is",
            ),
            (
                json!({ "name": "a", "call": { "function": "textkit.Shout", "args": [{ "user": "id" }] } }),
                "acting_as: required",
            ),
            (
                json!({ "name": "a", "acting_as": "required", "call": { "function": "textkit.Shout", "args": [{ "user": "password" }] } }),
                "`id` or `attributes.<name>`",
            ),
            (
                json!({ "name": "a", "call": { "function": "textkit.Shout", "args": [{ "tenant": "id" }] } }),
                "context: tenant",
            ),
            (
                json!({ "name": "a", "call": { "function": "textkit.Shout", "args": [{ "param": "x", "value": 1 }] } }),
                "one of `param`",
            ),
            (
                json!({ "name": "a", "call": { "function": "textkit.Shout", "code": "x" } }),
                "not a key of a Go call",
            ),
            (
                json!({ "name": "a", "call": call, "eval": true }),
                "not a key of a method",
            ),
            (
                json!({ "name": "__a", "call": call }),
                "isn't a method name",
            ),
            (
                json!({ "name": "a", "db": "all", "call": call }),
                "isn't none, read or write",
            ),
            (
                json!({ "name": "a", "context": "user", "call": call }),
                "isn't none or tenant",
            ),
            (
                json!({ "name": "a", "acting_as": "always", "call": call }),
                "isn't none, optional or required",
            ),
            (
                json!({ "name": "a", "timeout_ms": 0, "call": call }),
                "timeout_ms",
            ),
            (
                json!({ "name": "a", "timeout_ms": 600_001, "call": call }),
                "timeout_ms",
            ),
            (
                json!({ "name": "a", "params": [{ "name": "x", "type": "App\\Models\\Post" }], "call": call }),
                "isn't a type Go-hosted adapters take yet",
            ),
            (
                json!({ "name": "a", "params": [{ "name": "x", "type": "upload" }], "call": call }),
                "`upload` isn't a type",
            ),
            (
                json!({ "name": "a", "params": [{ "name": "x", "type": "??int" }], "call": call }),
                "isn't a type",
            ),
            (
                json!({ "name": "a", "params": [{ "name": "x", "type": "list<?int>" }], "call": call }),
                "isn't a type",
            ),
            (
                json!({ "name": "a", "params": [{ "name": "x", "type": "int", "default": "1" }], "call": call }),
                "isn't a int",
            ),
            (
                json!({ "name": "a", "params": [{ "name": "x", "type": "int", "default": 1.5 }], "call": call }),
                "isn't a int",
            ),
            (
                json!({ "name": "a", "params": [{ "name": "x", "type": "int", "default": 1 }, { "name": "y", "type": "int" }], "call": call }),
                "can't follow",
            ),
            (
                json!({ "name": "a", "params": [{ "name": "ctx", "type": "int" }], "call": call }),
                "isn't a parameter name",
            ),
            (
                json!({ "name": "a", "params": [{ "name": "x", "type": "int" }, { "name": "x", "type": "int" }], "call": call }),
                "listed twice",
            ),
            (
                json!({ "name": "a", "params": [{ "name": "x", "type": "int" }], "call": call }),
                "isn't passed to the call",
            ),
            (
                json!({ "name": "a", "call": call, "returns": { "kind": "fields", "class": "R", "fields": [] } }),
                "aren't generated for Go-hosted adapters yet",
            ),
            (
                json!({ "name": "a", "call": call, "returns": { "kind": "value", "type": "App\\Dto" } }),
                "isn't a type",
            ),
            (
                json!({ "name": "a", "params": [{ "name": "n", "type": "int" }], "call": call, "returns": { "kind": "download", "name": { "param": "n" } } }),
                "a string literal or a string parameter",
            ),
            (
                json!({ "name": "a", "call": call, "errors": [{ "is": "textkit.ErrX", "code": "forbidden" }] }),
                "returns no error to match",
            ),
            (
                json!({ "name": "a", "call": { "function": "textkit.Shout", "returns_error": true }, "errors": [{ "is": "textkit.ErrX", "code": "teapot" }] }),
                "isn't validation_failed",
            ),
            (
                json!({ "name": "a", "call": { "function": "textkit.Shout", "returns_error": true }, "errors": [{ "is": "textkit.ErrX", "code": "validation_failed", "message": "m" }] }),
                "names the field",
            ),
            (
                json!({ "name": "a", "call": { "function": "textkit.Shout", "returns_error": true }, "errors": [{ "is": "textkit.ErrX", "code": "http_error", "message": "m" }] }),
                "needs a status from 400 to 599",
            ),
            (
                json!({ "name": "a", "call": { "function": "textkit.Shout", "returns_error": true }, "errors": [{ "is": "textkit.ErrX", "code": "forbidden", "status": 404 }] }),
                "a forbidden error is 403",
            ),
            (
                json!({ "name": "a", "call": { "function": "textkit.Shout", "returns_error": true }, "errors": [{ "is": "textkit.ErrX", "code": "forbidden", "php_class": "App\\Denied" }] }),
                "a class of its own is an application_error",
            ),
            (
                json!({ "name": "a", "call": { "function": "textkit.Shout", "returns_error": true }, "errors": [{ "is": "textkit.ErrX", "code": "application_error", "php_class": "Denied" }] }),
                "fully qualified",
            ),
            (
                json!({ "name": "a", "call": { "function": "textkit.Shout", "returns_error": true }, "errors": [{ "is": "textkit.ErrX", "code": "forbidden" }, { "is": "textkit.ErrX", "code": "forbidden" }] }),
                "declared twice",
            ),
        ] {
            let error = refused(method.clone());
            assert!(error.contains(reason), "{method}: {error}");
        }
    }

    #[test]
    fn imports_and_packages_are_checked() {
        let method = json!({ "name": "a", "call": { "function": "textkit.Shout" } });
        let with = |adapter: Value| {
            let mut manifest = go_manifest(method.clone());
            for (key, value) in adapter.as_object().unwrap() {
                manifest["adapters"][0][key] = value.clone();
            }
            parse(&manifest).map(drop).unwrap_err().to_string()
        };

        for (path, reason) in [
            ("os/exec", "never imported"),
            ("syscall", "never imported"),
            ("unsafe", "never imported"),
            ("plugin", "never imported"),
            ("reflect", "never imported"),
            ("syscall/js", "never imported"),
            ("../evil", "isn't an import path"),
            ("a//b", "isn't an import path"),
            ("a b", "isn't an import path"),
        ] {
            let error = with(json!({ "imports": { "textkit": path } }));
            assert!(error.contains(reason), "{path}: {error}");
        }
        for name in [
            "context", "time", "schema", "services", "v0", "arg_x", "run_a",
        ] {
            let error = with(json!({ "imports": { name: "example.com/textkit" } }));
            assert!(error.contains("can't name an import"), "{name}: {error}");
        }
        let error = with(
            json!({ "imports": { "textkit": "example.com/textkit", "other": "example.com/other" } }),
        );
        assert!(error.contains("imported but no call uses it"), "{error}");
        let error =
            with(json!({ "package": { "module": "example.com/textkit", "version": "latest" } }));
        assert!(error.contains("pinned version"), "{error}");
        let error = with(json!({ "package": "example.com/textkit" }));
        assert!(error.contains("must be an object"), "{error}");
        let error = with(json!({ "class": "TextkitAdapter" }));
        assert!(
            error.contains("not a key of a Go-hosted adapter"),
            "{error}"
        );
        assert!(is_version("v0.0.0-20260101000000-abcdef123456"));
        assert!(is_version("v2.0.0+incompatible"));
        assert!(!is_version("v1.2"));
    }

    #[test]
    fn hosts_formats_and_php_adapters() {
        let php = json!({ "service": "pkg", "class": "PkgAdapter", "methods": [{ "name": "run", "call": { "on": { "function": "now" } } }] });

        let v1 = json!({ "format": ADAPTERS_FORMAT, "namespace": "App\\Cognate\\Adapters", "adapters": [php] });
        let manifest = parse(&v1).unwrap();
        assert_eq!(manifest.format, ADAPTERS_FORMAT);
        assert_eq!(manifest.php.len(), 1);

        let v1_host = json!({ "format": ADAPTERS_FORMAT, "namespace": "App", "adapters": [{ "host": "php", "service": "pkg", "class": "PkgAdapter", "methods": [] }] });
        assert!(
            parse(&v1_host)
                .unwrap_err()
                .to_string()
                .contains("is a cognate.bridge-adapters/2 key")
        );

        let mut explicit = php.clone();
        explicit["host"] = json!("php");
        let v2 = json!({ "format": ADAPTERS_FORMAT_V2, "namespace": "App\\Cognate\\Adapters", "adapters": [explicit] });
        assert_eq!(parse(&v2).unwrap().php.len(), 1);

        let mut timed = php.clone();
        timed["methods"][0]["timeout_ms"] = json!(100);
        let v2 = json!({ "format": ADAPTERS_FORMAT_V2, "namespace": "App\\Cognate\\Adapters", "adapters": [timed] });
        assert!(
            parse(&v2)
                .unwrap_err()
                .to_string()
                .contains("not a key of PHP-hosted adapters (yet)")
        );

        let rust = json!({ "format": ADAPTERS_FORMAT_V2, "adapters": [{ "service": "pkg", "host": "rust", "methods": [] }] });
        assert!(parse(&rust).unwrap_err().to_string().contains("step 4"));
        let other = json!({ "format": ADAPTERS_FORMAT_V2, "adapters": [{ "service": "pkg", "host": "zig", "methods": [] }] });
        assert!(
            parse(&other)
                .unwrap_err()
                .to_string()
                .contains("isn't a host")
        );

        let mut go = go_manifest(json!({ "name": "a", "call": { "function": "textkit.Shout" } }));
        go["adapters"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "service": "textkit", "class": "X", "methods": [] }));
        assert!(
            parse(&go)
                .unwrap_err()
                .to_string()
                .contains("described twice")
        );
        let no_namespace = json!({ "format": ADAPTERS_FORMAT_V2, "adapters": [php] });
        assert!(
            parse(&no_namespace)
                .unwrap_err()
                .to_string()
                .contains("namespace")
        );
        let bad_php = json!({ "format": ADAPTERS_FORMAT_V2, "namespace": "App", "adapters": [{ "service": "pkg", "class": "PkgAdapter", "methods": [{ "name": "run", "call": { "on": { "function": "system" } } }] }] });
        assert!(
            parse(&bad_php)
                .unwrap_err()
                .to_string()
                .contains("never called")
        );
        let extra = json!({ "format": ADAPTERS_FORMAT_V2, "adapters": [], "hosts": [] });
        assert!(
            parse(&extra)
                .unwrap_err()
                .to_string()
                .contains("unknown key")
        );
        let v1_extra = json!({ "format": ADAPTERS_FORMAT, "namespace": "App", "adapters": [], "note": "kept" });
        assert!(
            parse(&v1_extra).is_ok(),
            "a /1 manifest reads as it always did"
        );
    }
}
